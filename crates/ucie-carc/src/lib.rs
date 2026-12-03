// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UCIe link partner and rule checker as a Carcilator foreign module.
//!
//! `UcieEnv` is CLOCKED (`carc_clock = "clk"`, one tick of 125 ps per clock). It is the second die of the link: the `ucie::phy::Phy` model of a Standard Package x16 module,
//! connected through the pins to the user's module (`rtl/ucie_ref/ucie_die.sv`) over a board that is straight or lane-reversed (`BOARD_REV`). The `ucie::chk::Checker` watches the pins
//! of both modules and their LTSM states (`sv_state`, the monitor output of the module). In ACTIVE both dies send flit chunks with a counter pattern (block n, lane p carries `n + p`)
//! and check what they receive.
//!
//! Every pin group of the module has an output-enable; the foreign module rebuilds the four-state pin from value and enable (enable 0 = Z). Parameters: `MS` (ticks in one
//! millisecond of the timers, 8,000,000 for the specification values), `BOARD_REV`, `MAXRATE`, `CONT`, `TRAFFIC`. Plusargs: `+UCIE_SETTLE=ticks` (run this long after the first violation,
//! default 6000, shorter than every scaled timer), `+UCIE_RUN=ticks` (time in ACTIVE with traffic, default 30000), `+UCIE_WATCH=ticks` (watchdog), `+UCIE_QUIET`.
//! Output lines: `UCIE VIOLATION [<instance>] <id> <Name> t=<ps> ps: <message>` (at most 40), then `UCIE E2E PASS [<instance>] <counters>` or `UCIE E2E FAIL [<instance>]: <reason>`,
//! then `UCIE RULES [<instance>] <sorted ids>`, then `$finish`. A watchdog is never a pass of a fault run.

use carcilator_rt::foreign::{Foreign, Init, Io};
use ucie::chk::Checker;
use ucie::link::{Channel, wire};
use ucie::phy::{Phy, PhyCfg, RDI_ACTIVE};
use ucie::pins::{Dir, Geometry, Level, Lv};
use ucie::seq_table::S_ACTIVE;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("ucie-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("ucie-carc: instance {} has no output port `{n}`", init.instance))
}

struct Ports {
    sv_sb_d: usize,
    sv_sb_ck: usize,
    sv_data: usize,
    sv_vld: usize,
    sv_ckp: usize,
    sv_ckn: usize,
    sv_trk: usize,
    oe_data: usize,
    oe_vld: usize,
    oe_ck: usize,
    oe_trk: usize,
    sv_state: usize,
    blocks_tx: usize,
    blocks_rx: usize,
    blocks_bad: usize,
    rx_sb_d: usize,
    rx_sb_ck: usize,
    rx_data: usize,
    rx_vld: usize,
    rx_ckp: usize,
    rx_ckn: usize,
    rx_trk: usize,
}

pub struct UcieEnv {
    p: Ports,
    g: Geometry,
    phy: Phy,
    chk: Checker,
    ch: Channel,
    t: u64,
    settle: u64,
    run: u64,
    watch: u64,
    quiet: bool,
    inst: String,
    first_v: Option<u64>,
    printed: usize,
    active_since: Option<u64>,
    tx_n: u64,
    rx_n: u64,
    rx_bad: u64,
    traffic: bool,
    done: bool,
    sv_state: u8,
    sv_blocks: (u32, u32, u32),
    trace: bool,
    last_states: (u8, u8),
}

fn lvl(io: &Io<'_>, i: usize) -> Level {
    let b = io.input(i);
    let (v, u) = (b.val_plane().first().copied().unwrap_or(0) & 1, b.unk_plane().first().copied().unwrap_or(0) & 1);
    match (v, u) {
        (0, 0) => Level::Lo,
        (1, 0) => Level::Hi,
        (1, 1) => Level::Z,
        _ => Level::X,
    }
}

fn vec(io: &Io<'_>, i: usize, mask: u128) -> Lv {
    let b = io.input(i);
    let (v, u) = (b.val_plane().first().copied().unwrap_or(0), b.unk_plane().first().copied().unwrap_or(0));
    Lv { v: u128::from(v) & mask, u: u128::from(u) & mask }
}

fn set_lvl(io: &mut Io<'_>, i: usize, l: Level) {
    let (v, u) = match l {
        Level::Lo => (0, 0),
        Level::Hi => (1, 0),
        Level::Z => (1, 1),
        Level::X => (0, 1),
    };
    io.set_output_planes(i, &[v], &[u]);
}

impl UcieEnv {
    fn sv_dir(&self, io: &Io<'_>) -> Dir {
        let mask = self.g.mask();
        let oe = |i: usize| lvl(io, i);
        let (od, ov, oc, ot) = (oe(self.p.oe_data), oe(self.p.oe_vld), oe(self.p.oe_ck), oe(self.p.oe_trk));
        let gate = |l: Level, on: Level| match on {
            Level::Hi => l,
            Level::Lo => Level::Z,
            _ => Level::X,
        };
        let mut data = vec(io, self.p.sv_data, mask);
        match od {
            Level::Hi => {}
            Level::Lo => data = Lv::all_z(self.g.lanes()),
            _ => data = Lv::all_x(self.g.lanes()),
        }
        Dir {
            sb_d: lvl(io, self.p.sv_sb_d),
            sb_ck: lvl(io, self.p.sv_sb_ck),
            sb_drd: Level::Z,
            sb_ckrd: Level::Z,
            data,
            vld: gate(lvl(io, self.p.sv_vld), ov),
            rdvld: Level::Z,
            ckp: gate(lvl(io, self.p.sv_ckp), oc),
            ckn: gate(lvl(io, self.p.sv_ckn), oc),
            trk: gate(lvl(io, self.p.sv_trk), ot),
            rdck: Level::Z,
        }
    }

    fn drive(&self, io: &mut Io<'_>, d: &Dir) {
        set_lvl(io, self.p.rx_sb_d, d.sb_d);
        set_lvl(io, self.p.rx_sb_ck, d.sb_ck);
        io.set_output_planes(self.p.rx_data, &[d.data.v as u64], &[d.data.u as u64]);
        set_lvl(io, self.p.rx_vld, d.vld);
        set_lvl(io, self.p.rx_ckp, d.ckp);
        set_lvl(io, self.p.rx_ckn, d.ckn);
        set_lvl(io, self.p.rx_trk, d.trk);
    }

    fn finish(&mut self, io: &mut Io<'_>, fail: Option<String>) {
        if self.done {
            return;
        }
        self.done = true;
        let ids = self.chk.rule_ids();
        let inst = self.inst.clone();
        let line = match (&fail, ids.is_empty()) {
            (Some(why), _) => format!("UCIE E2E FAIL [{inst}]: {why}\n"),
            (None, false) => format!("UCIE E2E FAIL [{inst}]: rule violations\n"),
            (None, true) => format!(
                "UCIE E2E PASS [{inst}] active=1 rust_blocks_tx={} rust_blocks_rx={} sv_blocks_tx={} sv_blocks_rx={} msgs={} frames={} id_windows={} lfsr_windows={} rust_msgs_rx={}\n",
                self.tx_n, self.rx_n, self.sv_blocks.0, self.sv_blocks.1, self.chk.msgs, self.chk.frames, self.chk.id_windows, self.chk.lfsr_windows, self.phy.stats.msgs_rx
            ),
        };
        io.print(&line);
        io.print(&format!("UCIE RULES [{inst}] {}\n", ids.join(" ")));
        io.finish();
    }
}

impl Foreign for UcieEnv {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> UcieEnv {
        let p = Ports {
            sv_sb_d: idx_in(init, "sv_sb_d"),
            sv_sb_ck: idx_in(init, "sv_sb_ck"),
            sv_data: idx_in(init, "sv_data"),
            sv_vld: idx_in(init, "sv_vld"),
            sv_ckp: idx_in(init, "sv_ckp"),
            sv_ckn: idx_in(init, "sv_ckn"),
            sv_trk: idx_in(init, "sv_trk"),
            oe_data: idx_in(init, "sv_data_oe"),
            oe_vld: idx_in(init, "sv_vld_oe"),
            oe_ck: idx_in(init, "sv_ck_oe"),
            oe_trk: idx_in(init, "sv_trk_oe"),
            sv_state: idx_in(init, "sv_state"),
            blocks_tx: idx_in(init, "sv_blocks_tx"),
            blocks_rx: idx_in(init, "sv_blocks_rx"),
            blocks_bad: idx_in(init, "sv_blocks_bad"),
            rx_sb_d: idx_out(init, "rx_sb_d"),
            rx_sb_ck: idx_out(init, "rx_sb_ck"),
            rx_data: idx_out(init, "rx_data"),
            rx_vld: idx_out(init, "rx_vld"),
            rx_ckp: idx_out(init, "rx_ckp"),
            rx_ckn: idx_out(init, "rx_ckn"),
            rx_trk: idx_out(init, "rx_trk"),
        };
        let g = Geometry::STD16;
        let ms = init.param_int("MS").unwrap_or(20_000) as u64;
        let mut cfg = PhyCfg::new(g, ms);
        cfg.max_rate = init.param_int("MAXRATE").unwrap_or(1) as u8;
        cfg.cont = init.param_int("CONT").unwrap_or(0) != 0;
        let mut phy = Phy::new(cfg);
        phy.rdi_req = RDI_ACTIVE;
        let ch = Channel { reversed: init.param_int("BOARD_REV").unwrap_or(0) != 0, stuck: Vec::new() };
        let num = |n: &str, d: u64| init.plusarg(n).and_then(|s| s.parse().ok()).unwrap_or(d);
        UcieEnv {
            p,
            g,
            phy,
            chk: {
                let mut c = Checker::new(g, ms);
                c.strict_initial_reset = true;
                c
            },
            ch,
            t: 0,
            settle: num("UCIE_SETTLE=", 6000),
            run: num("UCIE_RUN=", 30_000),
            watch: num("UCIE_WATCH=", 3_000_000),
            quiet: init.test_plusarg("UCIE_QUIET"),
            inst: init.instance.to_string(),
            first_v: None,
            printed: 0,
            active_since: None,
            tx_n: 0,
            rx_n: 0,
            rx_bad: 0,
            traffic: init.param_int("TRAFFIC").unwrap_or(1) != 0,
            done: false,
            sv_state: 0,
            sv_blocks: (0, 0, 0),
            trace: init.test_plusarg("UCIE_TRACE"),
            last_states: (0, 0),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let d = Dir::reset(self.g);
        self.drive(io, &d);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.done {
            let d = Dir::reset(self.g);
            self.drive(io, &d);
            return;
        }
        self.t += 1;
        let sv = self.sv_dir(io);
        let sv_seen = wire(self.g, &sv, &self.ch);
        let st_in = io.input_u64(self.p.sv_state) as u8;
        self.sv_state = if io.input_has_x(self.p.sv_state) { 0xEE } else { st_in };
        self.sv_blocks = (io.input_u64(self.p.blocks_tx) as u32, io.input_u64(self.p.blocks_rx) as u32, io.input_u64(self.p.blocks_bad) as u32);
        let out = self.phy.step(&sv_seen);
        // the module's outputs are unknown until its reset has been applied (the first clock edges)
        if self.t > 8 {
            self.chk.tick(&out, &sv, self.phy.st, self.sv_state);
        } else {
            let idle = Dir::reset(self.g);
            self.chk.tick(&idle, &idle, 0, 0);
        }
        if self.trace && (self.phy.st, self.sv_state) != self.last_states {
            self.last_states = (self.phy.st, self.sv_state);
            io.print(&format!("UCIE STATE t={} rust={:02x} sv={:02x}\n", self.t, self.phy.st, self.sv_state));
        }
        let rx_pins = wire(self.g, &out, &self.ch);
        self.drive(io, &rx_pins);
        // traffic and its check in ACTIVE
        if self.phy.is_active() {
            self.active_since.get_or_insert(self.t);
            if self.traffic && self.t % 40 == 0 && self.phy.tx_ready() {
                let n = self.phy.chunk_bytes();
                let blk = self.tx_n;
                self.phy.tx_chunk((0..n).map(|p| blk.wrapping_add(p as u64) as u8).collect());
                self.tx_n += 1;
            }
            while let Some(b) = self.phy.rx_chunk() {
                let blk = self.rx_n;
                let ok = b.iter().enumerate().all(|(p, x)| *x == blk.wrapping_add(p as u64) as u8);
                self.rx_n += 1;
                if !ok {
                    self.rx_bad += 1;
                }
            }
        }
        // report new violations
        while self.printed < self.chk.v.len() && self.printed < 40 {
            if !self.quiet {
                let v = &self.chk.v[self.printed];
                io.print(&format!("UCIE VIOLATION [{}] {}\n", self.inst, v));
            }
            self.printed += 1;
            self.first_v.get_or_insert(self.t);
        }
        if let Some(t0) = self.first_v
            && self.t - t0 >= self.settle
        {
            self.finish(io, None);
            return;
        }
        if self.t >= self.watch {
            self.finish(io, Some(format!("watchdog at {} ticks (rust state {:02x}, sv state {:02x})", self.t, self.phy.st, self.sv_state)));
            return;
        }
        if let Some(a) = self.active_since
            && self.t - a >= self.run
            && self.phy.st == S_ACTIVE
            && self.sv_state == S_ACTIVE
        {
            if self.rx_bad > 0 || self.sv_blocks.2 > 0 {
                self.finish(io, Some(format!("flit chunks received wrongly (rust {} sv {})", self.rx_bad, self.sv_blocks.2)));
            } else if self.traffic && (self.rx_n == 0 || self.sv_blocks.1 == 0) {
                self.finish(io, Some(format!("no flit chunks received (rust {} sv {})", self.rx_n, self.sv_blocks.1)));
            } else {
                self.finish(io, None);
            }
        }
    }
}
