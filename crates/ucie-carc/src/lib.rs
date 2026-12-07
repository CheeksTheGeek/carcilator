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
use ucie::pindef::PinDefects;
use ucie::mpg::{MpgCfg, MpgFlt};
use ucie::d2d::Adapter;
use ucie::ifc::{self, IfcChecker, Kind};
use ucie::link::{Channel, Link, wire};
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
    sv_sb_drd: usize,
    sv_sb_ckrd: usize,
    sv_data: usize,
    sv_vld: usize,
    sv_ckp: usize,
    sv_ckn: usize,
    sv_trk: usize,
    sv_rdck: usize,
    sv_rdvld: usize,
    oe_rdck: usize,
    oe_rdvld: usize,
    oe_data: usize,
    oe_vld: usize,
    oe_ck: usize,
    oe_ckn: usize,
    oe_trk: usize,
    sv_state: usize,
    blocks_tx: usize,
    blocks_rx: usize,
    blocks_bad: usize,
    crc_err: usize,
    replays: usize,
    flits_tx: usize,
    ifc: usize,
    reg: usize,
    mg: usize,
    x: usize,
    y: usize,
    rx_sb_d: usize,
    rx_sb_ck: usize,
    rx_sb_drd: usize,
    rx_sb_ckrd: usize,
    rx_data: usize,
    rx_vld: usize,
    rx_ckp: usize,
    rx_ckn: usize,
    rx_trk: usize,
    rx_rdck: usize,
    rx_rdvld: usize,
}

pub struct UcieEnv {
    p: Ports,
    g: Geometry,
    phy: Phy,
    chk: Checker,
    ch: Channel,
    /// The channel from the Rust die to the module (`ch` is the one from the module to the Rust die); `+UCIE_STUCKSV=n` / `+UCIE_STUCKRUST=n` stick lane n of the module's /
    /// the Rust die's Transmitter high (Standard Package width degrade runs).
    ch2: Channel,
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
    sv_ad: (u32, u32, u32),
    sv_ifc: u32,
    sv_reg: u32,
    sv_mg: u32,
    /// Round 7 status words of the module (`st_x`, `st_y`: no-Retry / no-format status, Runtime Link Testing and repair counters).
    sv_x: u32,
    sv_y: u32,
    /// `+UCIE_NOFMT=1`: the two dies have no common flit format; the run passes when both gave up and the Link went to TRAINERROR (UC-AD19).
    nofmt: bool,
    rltmute: bool,
    selfmbx: bool,
    /// `+UCIE_LD=n`: the run ends only after the Link went down and came back (the Rust Adapter's `ld_done`).
    ld_wait: bool,
    /// `+UCIE_HB=<ms>`: the run goes on this many ms after its work is done (the Management Transport heartbeats are observed); `+UCIE_SBMGPAR=1`: the Rust die sends one Management Port
    /// Message with a wrong Control Parity as a line error (the module's gateway must go down).
    hb_hold: u64,
    sbmgpar: bool,
    sbmgpar_sent: bool,
    /// `+UCIE_RECAL=n`: 1 the Rust die requests two Runtime Recalibration iterations, 2 the module does, 3 both; the run ends after them.
    recal: u8,
    last_ifc: u32,
    /// SELF mode: two Rust modules (Standard or Advanced Package, a failed lane) instead of the module under test.
    link: Option<Link>,
    phy_stats_self: (u64, u64, u64, u64, u64, u64),
    ad: Option<Adapter>,
    ifcs: [IfcChecker; 4],
    ifc_printed: usize,
    flip_sv: Option<u64>,
    /// The compliance registers of the Rust die the checker has been told about (the harness writes them itself: no sideband write for the checker's shadow to see).
    comp_sync: [u32; 7],
    flip_rust: Option<u64>,
    /// `+UCIE_SEED=n`: the Rust die starts up to 3 ms late and bit errors hit the line in both directions at seeded ticks after ACTIVE.
    start_at: Option<u64>,
    seed_flips_sv: Vec<u64>,
    seed_flips_rust: Vec<u64>,
    done_t: Option<u64>,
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
    let w = |p: &[u64]| u128::from(p.first().copied().unwrap_or(0)) | u128::from(p.get(1).copied().unwrap_or(0)) << 64;
    Lv { v: w(b.val_plane()) & mask, u: w(b.unk_plane()) & mask }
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
    /// SELF mode: two Rust modules over the channel, checked by the same checker.
    fn eval_self(&mut self, io: &mut Io<'_>) {
        let mut l = self.link.take().expect("self link");
        l.step();
        self.chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if let (Some(a), Some(b)) = (l.ada.as_ref(), l.adb.as_ref()) {
            self.ifcs[0].sample(a.rdi_sample(&l.a));
            self.ifcs[1].sample(a.fdi_sample());
            self.ifcs[2].sample(b.rdi_sample(&l.b));
            self.ifcs[3].sample(b.fdi_sample());
        }
        while self.printed < self.chk.v.len() && self.printed < 40 {
            if !self.quiet {
                io.print(&format!("UCIE VIOLATION [{}] {}\n", self.inst, self.chk.v[self.printed]));
            }
            self.printed += 1;
            self.first_v.get_or_insert(self.t);
        }
        let done = l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done());
        let (ca, cb) = (l.ada.as_ref().map(|a| a.cnt.clone()).unwrap_or_default(), l.adb.as_ref().map(|a| a.cnt.clone()).unwrap_or_default());
        self.sv_blocks = (cb.payload_tx as u32, cb.payload_rx_ok as u32, 0);
        self.sv_ad = (cb.crc_err as u32, cb.replays as u32, 0);
        let (bad_a, mapped) = (l.a.mbtx.map.bad.clone(), l.a.mbtx.map.functional.len());
        let finished = if let Some(t0) = self.first_v { self.t - t0 >= self.settle } else if done { self.done_t.get_or_insert(self.t); self.t - self.done_t.unwrap_or(self.t) >= 3000 } else { false };
        let watch = self.t >= self.watch;
        let st = (l.a.st, l.b.st);
        self.phy_stats_self = (ca.payload_tx, ca.payload_rx_ok, ca.crc_err, ca.replays, bad_a.len() as u64, mapped as u64);
        self.link = Some(l);
        let d = Dir::reset(self.g);
        self.drive(io, &d);
        if finished || watch {
            if let Some(t0) = self.first_v
                && self.t - t0 >= self.settle
            {
                self.finish(io, None);
            } else if watch && !done {
                self.finish(io, Some(format!("watchdog at {} ticks (states {:02x} / {:02x})", self.t, st.0, st.1)));
            } else {
                self.finish(io, None);
            }
        }
    }

    fn sv_dir(&self, io: &Io<'_>) -> Dir {
        let mask = self.g.mask();
        let oe = |i: usize| lvl(io, i);
        let (ov, oc, ot) = (oe(self.p.oe_vld), oe(self.p.oe_ck), oe(self.p.oe_trk));
        let gate = |l: Level, on: Level| match on {
            Level::Hi => l,
            Level::Lo => Level::Z,
            _ => Level::X,
        };
        // the output enable of the module is one bit per lane: 0 is Z, a bit that is unknown is X
        let mut data = vec(io, self.p.sv_data, mask);
        let oev = vec(io, self.p.oe_data, mask);
        for lane in 0..self.g.lanes() {
            let (o, u) = ((oev.v >> lane) & 1 != 0, (oev.u >> lane) & 1 != 0);
            if u {
                data.v &= !(1u128 << lane);
                data.u |= 1u128 << lane;
            } else if !o {
                data.v |= 1u128 << lane;
                data.u |= 1u128 << lane;
            }
        }
        Dir {
            sb_d: lvl(io, self.p.sv_sb_d),
            sb_ck: lvl(io, self.p.sv_sb_ck),
            sb_drd: if self.g.adv() { lvl(io, self.p.sv_sb_drd) } else { Level::Z },
            sb_ckrd: if self.g.adv() { lvl(io, self.p.sv_sb_ckrd) } else { Level::Z },
            data,
            vld: gate(lvl(io, self.p.sv_vld), ov),
            rdvld: if self.g.adv() { gate(lvl(io, self.p.sv_rdvld), oe(self.p.oe_rdvld)) } else { Level::Z },
            ckp: gate(lvl(io, self.p.sv_ckp), oc),
            ckn: gate(lvl(io, self.p.sv_ckn), oe(self.p.oe_ckn)),
            trk: gate(lvl(io, self.p.sv_trk), ot),
            rdck: if self.g.adv() { gate(lvl(io, self.p.sv_rdck), oe(self.p.oe_rdck)) } else { Level::Z },
        }
    }

    fn drive(&self, io: &mut Io<'_>, d: &Dir) {
        set_lvl(io, self.p.rx_sb_d, d.sb_d);
        set_lvl(io, self.p.rx_sb_ck, d.sb_ck);
        set_lvl(io, self.p.rx_sb_drd, d.sb_drd);
        set_lvl(io, self.p.rx_sb_ckrd, d.sb_ckrd);
        io.set_output_planes(self.p.rx_data, &[d.data.v as u64, (d.data.v >> 64) as u64], &[d.data.u as u64, (d.data.u >> 64) as u64]);
        set_lvl(io, self.p.rx_vld, d.vld);
        set_lvl(io, self.p.rx_ckp, d.ckp);
        set_lvl(io, self.p.rx_ckn, d.ckn);
        set_lvl(io, self.p.rx_trk, d.trk);
        set_lvl(io, self.p.rx_rdck, d.rdck);
        set_lvl(io, self.p.rx_rdvld, d.rdvld);
    }

    /// The Runtime Recalibration iterations the run asked for (`+UCIE_RECAL`) are through: the Rust die's requests completed, the module's requests were served.
    fn recal_done(&self) -> bool {
        (self.recal & 1 == 0 || self.phy.stats.recals_done >= 2) && (self.recal & 2 == 0 || self.phy.stats.recals_served >= 2)
    }

    fn finish(&mut self, io: &mut Io<'_>, fail: Option<String>) {
        if self.done {
            return;
        }
        self.done = true;
        let mut ids: Vec<&'static str> = self.chk.rule_ids();
        for c in &self.ifcs {
            ids.extend(c.rule_ids());
        }
        ids.sort_unstable();
        ids.dedup();
        let inst = self.inst.clone();
        let line = match (&fail, ids.is_empty()) {
            (Some(why), _) => format!("UCIE E2E FAIL [{inst}]: {why}\n"),
            (None, false) => format!("UCIE E2E FAIL [{inst}]: rule violations\n"),
            (None, true) => {
                let c = self.ad.as_ref().map(|a| a.cnt.clone()).unwrap_or_default();
                if self.link.is_some() {
                    let (ptx, prx, crc, rep, nbad, nlanes) = self.phy_stats_self;
                    let mg_mtp = self.link.as_ref().map_or((0, 0), |l| {
                        let (a, b) = (l.ada.as_ref(), l.adb.as_ref());
                        let main = a.and_then(|x| x.mpg.as_ref()).map_or(0, |m| m.mtp_rx) + b.and_then(|x| x.mpg.as_ref()).map_or(0, |m| m.mtp_rx);
                        let sb = a.and_then(|x| x.mpg_sb.as_ref()).map_or(0, |m| m.mtp_rx) + b.and_then(|x| x.mpg_sb.as_ref()).map_or(0, |m| m.mtp_rx);
                        (main, sb)
                    });
                    io.print(&format!("UCIE E2E PASS [{inst}] active=1 self_a_payload_tx={ptx} self_a_payload_rx={prx} self_b_payload_rx={} self_a_crc_err={crc} self_a_replays={rep} repaired_lanes={nbad} functional_lanes={nlanes} msgs={} frames={} id_windows={} lfsr_windows={} flits={} mg_mtp_rx={} mg_sb_mtp_rx={} mg_flits={} mg_sb_msgs={}\n", self.sv_blocks.1, self.chk.msgs, self.chk.frames, self.chk.id_windows, self.chk.lfsr_windows, self.chk.flits, mg_mtp.0, mg_mtp.1, self.chk.mg_flits, self.chk.mg_sb_msgs));
                    io.print(&format!("UCIE RULES [{inst}] \n"));
                    io.finish();
                    return;
                }
                format!(
                    "UCIE E2E PASS [{inst}] active=1 rust_blocks_tx={} rust_blocks_rx={} sv_blocks_tx={} sv_blocks_rx={} msgs={} frames={} id_windows={} lfsr_windows={} rust_msgs_rx={} flits={} rust_payload_tx={} rust_payload_rx={} rust_crc_err={} rust_replays={} sv_payload_tx={} sv_payload_rx={} sv_crc_err={} sv_replays={} rdi_changes={} fdi_changes={} rust_reg_ok={} sv_reg_ok={} f2_flits={} pds_tokens={} raw_words={} pm_l1_in={} pm_l1_out={} pm_l2_in={} pm_l2_out={} shp_exits={} rust_shp_exits={} rust_stk1_rx={} rust_nop_ins={} rust_io_rx={} rust_cm_rx={} rust_arb_rx={} rust_dlp_bad={} degrades={} mbx_ok={} retrains={} mg_sv_sb_rx={} mg_sv_mb_rx={} mg_rust_sb_rx={} mg_rust_mb_rx={} sbfe_up={} repairs={} sv_mbx_ok={} trainerrors={} comp_ok={} recals={} mg_hb={} pm_ad_rsp={} pm_ad_nak={} pm_ad_exit={} rdi_stalls={} fdi_stalls={} inv_pe_rust={} inv_pe_sv={} nofmt_down={} nr_rust={} nr_sv={} rlt_ins_rust={} rlt_chk_rust={} rlt_err_rust={} rlt_ins_sv={} rlt_chk_sv={} rlt_err_sv={} rlt_nak_rust={} rlt_nak_sv={} rlt_req_rust={} rlt_req_sv={} ato_rust={} ato_sv={} ckrep_tx={} ckrep_rx={} valrep_tx={} valrep_rx={} reg_extra={} dlrep_rust_tx={} dlrep_rust_rx={} dlrep_sv_tx={} dlrep_sv_rx={} sbres_rust={} sbres_sv={}\n",
                    self.tx_n, self.rx_n, self.sv_blocks.0, self.sv_blocks.1, self.chk.msgs, self.chk.frames, self.chk.id_windows, self.chk.lfsr_windows, self.phy.stats.msgs_rx, self.chk.flits,
                    c.payload_tx, c.payload_rx_ok, c.crc_err, c.replays, self.sv_blocks.0, self.sv_blocks.1, self.sv_ad.0, self.sv_ad.1, self.ifcs[0].changes + self.ifcs[2].changes, self.ifcs[1].changes + self.ifcs[3].changes,
                    self.ad.as_ref().map_or(0, |a| a.reg_results.len()), self.sv_reg & 0xff, self.chk.f2_flits, self.chk.pds_tokens, self.chk.raw_words, self.chk.pm_l1_in, self.chk.pm_l1_out, self.chk.pm_l2_in, self.chk.pm_l2_out, self.chk.shp_exits, self.ad.as_ref().map_or(0, |a| a.shp_exits), c.stack_rx[1], c.nop_ins, c.kind_rx[0], c.kind_rx[1], c.kind_rx[2], c.dlp_bad, self.chk.degrades, self.ad.as_ref().map_or(0, |a| a.mbx_ok), self.chk.retrains, (self.sv_mg >> 8) & 0xff, (self.sv_mg >> 16) & 0xff, self.ad.as_ref().and_then(|a| a.mpg_sb.as_ref()).map_or(0, |m| m.mtp_rx), self.ad.as_ref().and_then(|a| a.mpg.as_ref()).map_or(0, |m| m.mtp_rx), u8::from(self.phy.sb_mgmt_up()), self.chk.repairs, (self.sv_mg >> 4) & 0xf, self.chk.trainerrors, self.ad.as_ref().and_then(|a| a.comp.as_ref()).map_or(0, |c| c.ok), self.chk.recals, self.chk.mg_hb, self.chk.pm_ad_rsp, self.chk.pm_ad_nak, self.chk.pm_ad_exit, self.ifcs[0].stalls + self.ifcs[2].stalls, self.ifcs[1].stalls + self.ifcs[3].stalls,
                    c.inv_pe, self.sv_x & 0xf, c.inv_pe_down + u64::from((self.sv_x >> 4) & 0xf), u8::from(self.ad.as_ref().is_some_and(|a| a.nr)), (self.sv_x >> 8) & 1,
                    c.rlt_ins, c.rlt_chk, c.rlt_err, self.sv_y & 0xff, (self.sv_y >> 8) & 0xff, (self.sv_y >> 16) & 0xff, c.rlt_nak_rx, (self.sv_y >> 28) & 0xf, c.rlt_req, (self.sv_y >> 24) & 0xf,
                    self.ad.as_ref().map_or(0, |a| a.regs.read(1, 0x2c) & 0xf), (self.sv_x >> 12) & 0xf,
                    u8::from(self.phy.mbtx.ck_remap != ucie::ckrepair::Remap::NORMAL), u8::from(self.phy.mbrx.rx_remap != ucie::ckrepair::Remap::NORMAL), u8::from(self.phy.mbtx.val_repaired), u8::from(self.phy.mbrx.val_repaired),
                    self.ad.as_ref().map_or(0, |a| a.reg_results.len().saturating_sub(ucie::d2d::reg_test_ops().len())),
                    self.phy.lane_repairs().0, self.phy.lane_repairs().1, (self.sv_x >> 20) & 0xf, (self.sv_x >> 24) & 0xf,
                    self.phy.sb_res.unwrap_or(0), self.phy.sb_peer_res.unwrap_or(0)
                )
            }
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
            sv_sb_drd: idx_in(init, "sv_sb_drd"),
            sv_sb_ckrd: idx_in(init, "sv_sb_ckrd"),
            sv_data: idx_in(init, "sv_data"),
            sv_vld: idx_in(init, "sv_vld"),
            sv_ckp: idx_in(init, "sv_ckp"),
            sv_ckn: idx_in(init, "sv_ckn"),
            sv_trk: idx_in(init, "sv_trk"),
            sv_rdck: idx_in(init, "sv_rdck"),
            sv_rdvld: idx_in(init, "sv_rdvld"),
            oe_rdck: idx_in(init, "sv_rdck_oe"),
            oe_rdvld: idx_in(init, "sv_rdvld_oe"),
            oe_data: idx_in(init, "sv_data_oe"),
            oe_vld: idx_in(init, "sv_vld_oe"),
            oe_ck: idx_in(init, "sv_ck_oe"),
            oe_ckn: idx_in(init, "sv_ckn_oe"),
            oe_trk: idx_in(init, "sv_trk_oe"),
            sv_state: idx_in(init, "sv_state"),
            blocks_tx: idx_in(init, "sv_blocks_tx"),
            blocks_rx: idx_in(init, "sv_blocks_rx"),
            blocks_bad: idx_in(init, "sv_blocks_bad"),
            crc_err: idx_in(init, "sv_crc_err"),
            replays: idx_in(init, "sv_replays"),
            flits_tx: idx_in(init, "sv_flits_tx"),
            ifc: idx_in(init, "sv_ifc"),
            reg: idx_in(init, "sv_reg"),
            mg: idx_in(init, "sv_mg"),
            x: idx_in(init, "sv_x"),
            y: idx_in(init, "sv_y"),
            rx_sb_d: idx_out(init, "rx_sb_d"),
            rx_sb_ck: idx_out(init, "rx_sb_ck"),
            rx_sb_drd: idx_out(init, "rx_sb_drd"),
            rx_sb_ckrd: idx_out(init, "rx_sb_ckrd"),
            rx_data: idx_out(init, "rx_data"),
            rx_vld: idx_out(init, "rx_vld"),
            rx_ckp: idx_out(init, "rx_ckp"),
            rx_ckn: idx_out(init, "rx_ckn"),
            rx_trk: idx_out(init, "rx_trk"),
            rx_rdck: idx_out(init, "rx_rdck"),
            rx_rdvld: idx_out(init, "rx_rdvld"),
        };
        // ADV: an Advanced Package x64 module (the Rust die too); with SELF = 1 two Rust dies, else the module under test is the SystemVerilog x64 module
        let g = if init.param_int("ADV").unwrap_or(0) != 0 {
            Geometry::ADV64
        } else if init.param_int("LANES").unwrap_or(16) == 8 {
            Geometry::STD8
        } else {
            Geometry::STD16
        };
        let ms = init.param_int("MS").unwrap_or(20_000) as u64;
        let mut cfg = PhyCfg::new(g, ms);
        cfg.max_rate = init.param_int("MAXRATE").unwrap_or(1) as u8;
        cfg.cont = init.param_int("CONT").unwrap_or(0) != 0;
        // `+UCIE_SBFE=1`: Sideband Feature Extensions are advertised and negotiated in MBINIT.PARAM (SFES, MTP bit); without it the sideband Management Transport path is declared by the harness
        let sbfe = init.plusarg("UCIE_SBFE=").is_some_and(|v| v != "0");
        // `+UCIE_NOSFES` / `+UCIE_NOMTP`: this die does not advertise SFES / the MTP bit (the module's side of a negotiation that fails or is partial)
        cfg.sfes = sbfe && !init.test_plusarg("UCIE_NOSFES");
        cfg.mtp = sbfe && !init.test_plusarg("UCIE_NOMTP");
        cfg.sbfe_neg = sbfe;
        let mut phy = Phy::new(cfg);
        phy.rdi_req = RDI_ACTIVE;
        if init.plusarg("UCIE_RECAL=").and_then(|v| v.parse::<u8>().ok()).is_some_and(|v| v & 1 != 0) {
            phy.recal_plan = 2;
        }
        let mut ch = Channel { reversed: init.param_int("BOARD_REV").unwrap_or(0) != 0, ..Channel::default() };
        let mut ch2 = ch.clone();
        // `+UCIE_PINDEF_SV=` / `+UCIE_PINDEF_RUST=` (and `+UCIE_PINDEF_AB=` / `_BA=` between the two Rust dies of a SELF run): defects of the clock, track and Valid pins of the channel,
        // `ckp:lo,trk:hi,vld:lo,short=ckp+ckn` (Advanced Package repair); the checker is told the same defects
        let pindef = |n: &str| init.plusarg(n).map(PinDefects::parse).unwrap_or_default();
        let selfmode = init.param_int("SELF").unwrap_or(0) != 0;
        ch.pins = pindef("UCIE_PINDEF_SV=");
        ch2.pins = pindef("UCIE_PINDEF_RUST=");
        let (pd_a, pd_b) = if selfmode { (pindef("UCIE_PINDEF_AB="), pindef("UCIE_PINDEF_BA=")) } else { (ch2.pins.clone(), ch.pins.clone()) };
        // stuck data lanes: one lane number or a comma separated list (Transmitter physical lanes of the direction, stuck high at the Receiver)
        let lanes = |n: &str| -> Vec<usize> { init.plusarg(n).map(|v| v.split(',').filter_map(|x| x.trim().parse::<usize>().ok()).collect()).unwrap_or_default() };
        ch.stuck.extend(lanes("UCIE_STUCKSV=").into_iter().map(|l| (l, Level::Hi)));
        ch.stuck_late.extend(lanes("UCIE_LATESV=").into_iter().map(|l| (l, Level::Hi)));
        ch2.stuck.extend(lanes("UCIE_STUCKRUST=").into_iter().map(|l| (l, Level::Hi)));
        ch2.stuck_late.extend(lanes("UCIE_LATERUST=").into_iter().map(|l| (l, Level::Hi)));
        ch.stuck_retest.extend(lanes("UCIE_RETESTSV=").into_iter().map(|l| (l, Level::Hi)));
        ch2.stuck_retest.extend(lanes("UCIE_RETESTRUST=").into_iter().map(|l| (l, Level::Hi)));
        ch.heal_arm = init.plusarg("UCIE_HEALSV=").is_some();
        ch2.heal_arm = init.plusarg("UCIE_HEALRUST=").is_some();
        let num = |n: &str, d: u64| init.plusarg(n).and_then(|s| s.parse().ok()).unwrap_or(d);
        let (mut start_at, mut seed_flips_sv, mut seed_flips_rust) = (None, Vec::new(), Vec::new());
        if let Some(seed) = init.plusarg("UCIE_SEED=").and_then(|v| v.parse::<u64>().ok()) {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut next = |n: u64| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x % n
            };
            start_at = Some(4 * ms + next(3 * ms));
            phy.set_start(false);
            seed_flips_sv = (0..4).map(|_| 50 + next(8000)).collect();
            seed_flips_rust = (0..4).map(|_| 50 + next(8000)).collect();
        }
        UcieEnv {
            start_at,
            seed_flips_sv,
            seed_flips_rust,
            p,
            g,
            phy,
            chk: {
                let mut c = Checker::new(g, ms);
                c.declare_pin_defects(0, pd_a.clone());
                c.declare_pin_defects(1, pd_b.clone());
                c.strict_initial_reset = true;
                c.mbx_local[1] = init.plusarg("UCIE_SELFMBX=").is_some_and(|v| v != "0");
                c.flit_mode = init.param_int("ADAPTER").unwrap_or(1) != 0 || init.param_int("SELF").unwrap_or(0) != 0;
                // `+UCIE_SBMGMT=<vcs>`: the sideband Management Transport path is declared negotiated (SELF runs)
                c.sb_mgmt = init.plusarg("UCIE_SBMGMT=").is_some() && !init.test_plusarg("UCIE_SBUNDECL") && !init.plusarg("UCIE_SBFE=").is_some_and(|v| v != "0");
                // the Link Control registers as software wrote them before the Link trained (module 0 is the Rust die, module 1 the SV module)
                for (k, n) in [(0, "UCIE_LC_RUST="), (1, "UCIE_LC_SV=")] {
                    if let Some(v) = init.plusarg(n).and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
                        c.set_link_control(k, v);
                    }
                }
                // the Error and Link Testing Control registers (9.5.3.9) as software wrote them before the Link trained (Runtime Link Testing, 3.9)
                for (k, n) in [(0, "UCIE_RLT_RUST="), (1, "UCIE_RLT_SV=")] {
                    if let Some(v) = init.plusarg(n).and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
                        c.set_rlt_control(k, v | 4);
                    }
                }
                c
            },
            ch,
            ch2,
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
            sv_ad: (0, 0, 0),
            sv_ifc: 0,
            sv_reg: 0,
            sv_mg: 0,
            sv_x: 0,
            sv_y: 0,
            nofmt: init.test_plusarg("UCIE_NOFMT"),
            rltmute: init.test_plusarg("UCIE_RLTMUTE"),
            selfmbx: init.plusarg("UCIE_SELFMBX=").is_some_and(|v| v != "0"),
            ld_wait: init.plusarg("UCIE_LD=").is_some_and(|v| v != "0"),
            hb_hold: init.plusarg("UCIE_HB=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * ms,
            sbmgpar: init.plusarg("UCIE_SBMGPAR=").is_some_and(|v| v != "0"),
            sbmgpar_sent: false,
            recal: init.plusarg("UCIE_RECAL=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0),
            last_ifc: 0,
            link: if init.param_int("SELF").unwrap_or(0) != 0 {
                let mut ca = PhyCfg::new(g, ms);
                ca.cont = init.param_int("CONT").unwrap_or(0) != 0;
                ca.sfes = sbfe;
                ca.mtp = sbfe;
                ca.sbfe_neg = sbfe;
                let mut l = Link::new(ca.clone(), ca, init.param_int("BOARD_REV").unwrap_or(0) != 0);
                l.a_to_b.pins = pd_a.clone();
                l.b_to_a.pins = pd_b.clone();
                let bad = init.param_int("BAD").unwrap_or(-1);
                if bad >= 0 {
                    l.a_to_b.stuck.push((bad as usize, Level::Hi));
                }
                let (total, fmt) = (init.param_int("TOTAL").unwrap_or(200) as u64, init.plusarg("UCIE_FORMAT=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(3));
                let (mut aa, mut ab) = (Adapter::with_format(total, fmt), Adapter::with_format(total, fmt));
                // Management Transport: `+UCIE_MGMT=<vcs>` on the mainband (Management flits), `+UCIE_SBMGMT=<vcs>` on the sideband; defects of the gateway of die B by name:
                // `+UCIE_MGFAULT=init|overdraw|badvc|reserved` (mainband) and `+UCIE_SBFAULT=...` (sideband)
                let vcs = |n: &str| init.plusarg(n).and_then(|v| v.parse::<u8>().ok()).map(|v| v.clamp(1, 8));
                if let Some(v) = vcs("UCIE_MGMT=") {
                    aa = aa.with_mgmt(MpgCfg::new(v));
                    ab = ab.with_mgmt(MpgCfg::new(v));
                }
                if let Some(v) = vcs("UCIE_SBMGMT=") {
                    aa = aa.with_sb_mgmt(MpgCfg::new(v));
                    ab = ab.with_sb_mgmt(MpgCfg::new(v));
                }
                let flt = |n: &str| {
                    init.plusarg(n).and_then(|v| match v {
                        "init" => Some(MpgFlt::InitFirst),
                        "overdraw" => Some(MpgFlt::Overdraw),
                        "badvc" => Some(MpgFlt::BadVc),
                        "reserved" => Some(MpgFlt::Reserved),
                        "infinite" => Some(MpgFlt::InfiniteLate),
                        "nohb" => Some(MpgFlt::NoHeartbeat),
                        "keep" => Some(MpgFlt::KeepSending),
                        "noidone" => Some(MpgFlt::NoInitDone),
                        _ => None,
                    })
                };
                ab.flt_mpg = flt("UCIE_MGFAULT=");
                ab.flt_mpg_sb = flt("UCIE_SBFAULT=");
                l.ada = Some(aa);
                l.adb = Some(ab);
                Some(l)
            } else {
                None
            },
            phy_stats_self: (0, 0, 0, 0, 0, 0),
            ad: if init.param_int("ADAPTER").unwrap_or(1) != 0 {
                let fmt = init.plusarg("UCIE_FORMAT=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(3);
                let total = init.param_int("TOTAL").unwrap_or(200) as u64;
                // `+UCIE_CXL=1|2|3|4` (CXL 256B + 68B, 68B only, 256B + LatOpt Fmt5, 256B + LatOpt Fmt6), `+UCIE_CXLTYPE=0..3` (io, io + cache, io + cache + mem, io + mem) and
                // `+UCIE_ROLE=up` (the module is the Upstream Port, the Rust die the Downstream Port) select the CXL flit mapping (UCIe 3.2.1.2, 3.3)
                let cxl = init.plusarg("UCIE_CXL=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
                let mut a = if cxl != 0 {
                    let t = init.plusarg("UCIE_CXLTYPE=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(2);
                    let cfg = ucie::d2d::CxlCfg {
                        mode256: cxl != 2,
                        mode68: true,
                        lat5: cxl == 3,
                        lat6: cxl == 4,
                        io: true,
                        cache: t == 1 || t == 2,
                        mem: t == 2 || t == 3,
                        dp: init.test_plusarg("UCIE_ROLE=up"),
                    };
                    Adapter::with_cxl(total, cfg)
                } else {
                    Adapter::with_format(total, fmt)
                };
                // `+UCIE_ADV_RUST=<hex>`: the whole {AdvCap.Adapter} word of the Rust die (the SV module has `+UCIE_ADV_SV`), for negotiations between unequal capabilities
                if let Some(v) = init.plusarg("UCIE_ADV_RUST=").and_then(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
                    a.adv = v;
                }
                // `+UCIE_MUX=1`: Multi_Protocol_Enable (two Streaming stacks multiplexed over the Adapter, UCIe 3.1)
                if init.plusarg("UCIE_MUX=").is_some_and(|v| v != "0") {
                    a = a.with_mux();
                }
                // Management Transport against the module: `+UCIE_MGMT=<vcs>` mainband (Management flits), `+UCIE_SBMGMT=<vcs>` sideband (negotiated with `+UCIE_SBFE=1`)
                if let Some(v) = init.plusarg("UCIE_MGMT=").and_then(|v| v.parse::<u8>().ok()) {
                    a = a.with_mgmt(MpgCfg::new(v.clamp(1, 8)));
                }
                if let Some(v) = init.plusarg("UCIE_SBMGMT=").and_then(|v| v.parse::<u8>().ok()) {
                    a = a.with_sb_mgmt(MpgCfg::new(v.clamp(1, 8)));
                    // `+UCIE_SBFAULT=noidone|nohb|keep`: the Rust die's gateway never sends Init Done / sends no heartbeat / keeps sending after its timeout
                    a.flt_mpg_sb = init.plusarg("UCIE_SBFAULT=").and_then(|v| match v {
                        "noidone" => Some(MpgFlt::NoInitDone),
                        "nohb" => Some(MpgFlt::NoHeartbeat),
                        "keep" => Some(MpgFlt::KeepSending),
                        _ => None,
                    });
                }
                // `+UCIE_MBX=1`: the Rust die drives the module's Sideband Mailbox (five transactions on the Rust die's own registers)
                if init.plusarg("UCIE_MBX=").is_some_and(|v| v != "0") {
                    a = a.with_mbx_script();
                }
                // `+UCIE_COMP=n`: the Rust die is the golden die of a compliance scenario against the module (`ucie::d2d::CompScript`)
                if let Some(k) = init.plusarg("UCIE_COMP=").and_then(|v| v.parse::<u8>().ok()) {
                    a = a.with_comp_script(k);
                }
                // `+UCIE_LC_RUST=<hex>` / `+UCIE_LC_SV=<hex>`: the UCIe Link Control register of a die as software wrote it before the Link trained (the flit format enables, 9.5.1.5)
                if let Some(v) = init.plusarg("UCIE_LC_RUST=").and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
                    a = a.with_link_control(v);
                }
                // `+UCIE_NOFMT=2`: the Rust die never gives up a parameter exchange without a common format either (the module's defect, fault 207, is then not pulled down by the Rust die's TRAINERROR)
                if init.plusarg("UCIE_NOFMT=").is_some_and(|v| v == "2") {
                    a.flt_nofmt = true;
                }
                // `+UCIE_RLT_RUST=<hex>`: the Error and Link Testing Control register of the Rust die; `+UCIE_RLT=<n>`: after the batch the Rust die takes the Link through a Retrain (the Runtime
                // Link Testing negotiation) and n more flits run each way; `+UCIE_RLT_BAD=1`: the Rust die corrupts one parity byte on purpose (the module must log it)
                if let Some(v) = init.plusarg("UCIE_RLT_RUST=").and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
                    a = a.with_rlt(v);
                }
                if let Some(n) = init.plusarg("UCIE_RLT=").and_then(|v| v.parse::<u64>().ok()) {
                    a = a.with_rlt_plan(n);
                    a.rlt_reads = true;
                    a.rlt_early = true;
                    // with a PM plan the Link goes through L1 (and back through a Retrain) instead of the Retrain of the plan
                    a.rlt_l1 = init.plusarg("UCIE_PM=").is_some_and(|v| v != "0");
                    if let Some(v) = init.plusarg("UCIE_RLT_SV=").and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
                        a = a.with_rlt_peer(v);
                    }
                }
                a.rlt_inject_bad = init.test_plusarg("UCIE_RLT_BAD");
                // `+UCIE_RLTMUTE=1`: the Rust die never answers a {ParityFeature.Req} (the module's requester times out after 8 ms, logs it and takes the Link down)
                if init.test_plusarg("UCIE_RLTMUTE") {
                    a.flt_rlt = Some(ucie::d2d::RltFlt::Mute);
                }
                // `+UCIE_LD=1|2`: the Rust die asks for LinkReset / Disabled after its batch (3 / 4: the module does, `ucie_die.sv`); the Link goes down and comes back with a second batch
                match init.plusarg("UCIE_LD=").and_then(|v| v.parse::<u8>().ok()) {
                    Some(1) => a = a.with_link_down(ucie::phy::RDI_LINKRESET),
                    Some(2) => a = a.with_link_down(ucie::phy::RDI_DISABLED),
                    Some(5) => a = a.with_link_down(ucie::d2d::LD_SB_CP),
                    Some(6) => a = a.with_link_down(ucie::d2d::LD_SB_DP),
                    Some(7) => a = a.with_link_down(ucie::d2d::LD_NR_CRC),
                    _ => {}
                }
                // `+UCIE_SHPMUTE=1`: the Rust die sends no flit in its first Sequence Number Handshake Phase (the module times out after 128 flits and requests Retrain, 3.8)
                if init.plusarg("UCIE_SHPMUTE=").is_some_and(|v| v == "1") {
                    a.flt_shp = Some(ucie::d2d::ShpFlt::MuteOnce);
                }
                // register accesses to the module (UCIe 9.5.1 / 9.5.3 tables)
                for op in ucie::d2d::reg_test_ops() {
                    a.reg_access(op);
                }
                if g.adv() {
                    // 9.5.3.39 Clock, Track, Valid and Sideband Repair of the module (the checker judges the value, UC-RG5)
                    a.extra_reads = true;
                    a.reg_access(ucie::d2d::RegOp { write: false, cfg: false, addr: 0x1134, data: 0 });
                }
                a.pm_plan = match init.plusarg("UCIE_PM=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0) {
                    1 => vec![ucie::phy::RDI_L1],
                    2 => vec![ucie::phy::RDI_L2],
                    3 => vec![ucie::phy::RDI_L1, ucie::phy::RDI_L2],
                    _ => Vec::new(),
                };
                Some(a)
            } else {
                None
            },
            ifcs: [IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi), IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi)],
            ifc_printed: 0,
            flip_sv: init.plusarg("UCIE_FLIPSV=").and_then(|v| v.parse().ok()),
            comp_sync: [0; 7],
            flip_rust: init.plusarg("UCIE_FLIPRUST=").and_then(|v| v.parse().ok()),
            done_t: None,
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
        if self.start_at == Some(self.t) {
            self.phy.set_start(true);
        }
        if self.link.is_some() {
            self.eval_self(io);
            return;
        }
        let sv = self.sv_dir(io);
        // `+UCIE_LATESV=n` / `+UCIE_LATERUST=n`: lane n of the module's / the Rust die's Transmitter sticks high once the Rust die is in an MBTRAIN state (it passed the MBINIT test)
        if matches!(self.phy.st, 0x30..=0x3c) {
            self.ch.late_on = true;
            self.ch2.late_on = true;
        }
        // `+UCIE_RETESTSV=n` / `+UCIE_RETESTRUST=n`: lane n of the module's / the Rust die's Transmitter sticks high once the Transmitter repair of its direction has been applied in
        // MBINIT.REPAIRMB (the Rust die is in state 0x25 and holds the module's {Apply repair req} / has applied its own), so only the test repeated after the repair fails
        if self.phy.st == 0x25 {
            let (own, peer) = self.phy.lane_repairs();
            self.ch.retest_on |= peer > 0;
            self.ch2.retest_on |= own > 0;
        }
        // `+UCIE_HEALSV=1` / `+UCIE_HEALRUST=1`: the stuck lanes of `+UCIE_STUCKSV` / `+UCIE_STUCKRUST` heal at the first TRAINERROR
        if self.chk.trainerrors >= 1 {
            self.ch.heal_on |= self.ch.heal_arm;
            self.ch2.heal_on |= self.ch2.heal_arm;
        }
        let mut sv_seen = wire(self.g, &sv, &self.ch);
        let st_in = io.input_u64(self.p.sv_state) as u8;
        self.sv_state = if io.input_has_x(self.p.sv_state) { 0xEE } else { st_in };
        self.sv_blocks = (io.input_u64(self.p.blocks_tx) as u32, io.input_u64(self.p.blocks_rx) as u32, io.input_u64(self.p.blocks_bad) as u32);
        self.sv_ad = (io.input_u64(self.p.crc_err) as u32, io.input_u64(self.p.replays) as u32, io.input_u64(self.p.flits_tx) as u32);
        self.sv_ifc = if io.input_has_x(self.p.ifc) { 0 } else { io.input_u64(self.p.ifc) as u32 };
        self.sv_reg = if io.input_has_x(self.p.reg) { 0 } else { io.input_u64(self.p.reg) as u32 };
        self.sv_mg = if io.input_has_x(self.p.mg) { 0 } else { io.input_u64(self.p.mg) as u32 };
        self.sv_x = if io.input_has_x(self.p.x) { 0 } else { io.input_u64(self.p.x) as u32 };
        self.sv_y = if io.input_has_x(self.p.y) { 0 } else { io.input_u64(self.p.y) as u32 };
        // bit errors of the line (a legal channel defect, not a rule violation): the lane 3 bit towards the Rust die / towards the module
        if let (Some(a), Some(n)) = (self.active_since, self.flip_sv)
            && self.t - a >= n
            && (self.t - a - n).is_multiple_of(997)
            && self.t - a - n < 20_000
        {
            sv_seen.data.v ^= 1 << 3;
        }
        if let Some(a) = self.active_since
            && self.seed_flips_sv.contains(&(self.t - a))
        {
            sv_seen.data.v ^= 1 << 3;
        }
        self.phy.stall_auto = self.ad.is_none();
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
        let mut rx_pins = wire(self.g, &out, &self.ch2);
        if let (Some(a), Some(n)) = (self.active_since, self.flip_rust)
            && self.t - a >= n
            && (self.t - a - n).is_multiple_of(997)
            && self.t - a - n < 20_000
        {
            rx_pins.data.v ^= 1 << 3;
        }
        if let Some(a) = self.active_since
            && self.seed_flips_rust.contains(&(self.t - a))
        {
            rx_pins.data.v ^= 1 << 3;
        }
        self.drive(io, &rx_pins);
        // the Die-to-Die adapter of the Rust die and the interface checkers
        if let Some(ad) = self.ad.as_mut() {
            ad.msgs(&mut self.phy);
            ad.data(&mut self.phy);
            if std::mem::take(&mut ad.line_err_pending) {
                self.chk.declare_line_error(0);
            }
            if std::mem::take(&mut ad.flit_err_pending) {
                self.chk.declare_flit_error_at_tx(0);
            }
            if std::mem::take(&mut ad.rlt_err_pending) {
                self.chk.declare_parity_error_at_tx(0);
            }
            if let Some(v) = ad.rlt_local_write.take() {
                self.chk.set_rlt_control(0, v);
            }
            for (k, off) in [ucie::d2d::CI_ACM, ucie::d2d::CI_FLIT_TX, ucie::d2d::CI_FLIT_TX + 4, ucie::d2d::CI_LSI0, ucie::d2d::CI_LSI1, ucie::d2d::CI_RETRY, ucie::d2d::CI_RETRY + 4].into_iter().enumerate() {
                let v = ad.regs.read(2, off);
                if v != self.comp_sync[k] {
                    self.comp_sync[k] = v;
                    self.chk.local_write(0, off, v);
                }
            }
            if self.t > 8 {
                self.ifcs[0].sample(ad.rdi_sample(&self.phy));
                self.ifcs[1].sample(ad.fdi_sample());
            }
        }
        if self.trace && self.t > 8 && self.sv_ifc != self.last_ifc {
            self.last_ifc = self.sv_ifc;
            io.print(&format!("UCIE IFC t={} sv_ifc={:06x}\n", self.t, self.sv_ifc));
        }
        if self.t > 8 {
            let v = self.sv_ifc;
            let f = |lo: u32, w: u32| ((v >> lo) & ((1 << w) - 1)) as u8;
            self.ifcs[2].sample(ifc::Sample { req: f(0, 4), sts: f(4, 4), irdy: v >> 8 & 1 != 0, trdy: v >> 9 & 1 != 0, rx_req: false, rx_sts: false, stallreq: v >> 20 & 1 != 0, stallack: v >> 21 & 1 != 0 });
            self.ifcs[3].sample(ifc::Sample { req: f(10, 4), sts: f(14, 4), irdy: false, trdy: false, rx_req: v >> 18 & 1 != 0, rx_sts: v >> 19 & 1 != 0, stallreq: v >> 22 & 1 != 0, stallack: v >> 23 & 1 != 0 });
        }
        // counter traffic and its check in ACTIVE (without the adapter)
        if self.phy.is_active() {
            self.active_since.get_or_insert(self.t);
            if self.ad.is_none() {
                if self.traffic && self.t.is_multiple_of(40) && self.phy.tx_ready() {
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
        }
        // report new violations (the pin checker first, then the interface checkers)
        while self.printed < self.chk.v.len() && self.printed < 40 {
            if !self.quiet {
                let v = &self.chk.v[self.printed];
                io.print(&format!("UCIE VIOLATION [{}] {}\n", self.inst, v));
            }
            self.printed += 1;
            self.first_v.get_or_insert(self.t);
        }
        let n_ifc: usize = self.ifcs.iter().map(|c| c.v.len()).sum();
        if n_ifc > self.ifc_printed {
            for (k, c) in self.ifcs.iter().enumerate() {
                for v in &c.v {
                    if !self.quiet && self.ifc_printed < 40 {
                        io.print(&format!("UCIE VIOLATION [{}] {} (interface {})\n", self.inst, v, ["rust rdi", "rust fdi", "sv rdi", "sv fdi"][k]));
                    }
                }
            }
            self.ifc_printed = n_ifc;
            self.first_v.get_or_insert(self.t);
        }
        if let Some(t0) = self.first_v
            && self.t - t0 >= self.settle
        {
            self.finish(io, None);
            return;
        }
        if self.t >= self.watch {
            let why = self.ad.as_ref().map_or(String::new(), |ad| {
                format!(
                    "; done={} comp={} reg_done={} sv_reg={:#x} sv_mg={:#x} rust_payload tx {} rx {} of {}, sv blocks tx {} rx {}, rust fmt {} fin {:#x}, sv crc_err {} replays {}",
                    ad.done(),
                    ad.comp_done(),
                    ad.reg_done(),
                    self.sv_reg,
                    self.sv_mg,
                    ad.cnt.payload_tx,
                    ad.cnt.payload_rx_ok,
                    ad.total,
                    self.sv_blocks.0,
                    self.sv_blocks.1,
                    ad.fmt,
                    ad.fin,
                    self.sv_ad.0,
                    self.sv_ad.1
                )
            });
            self.finish(io, Some(format!("watchdog at {} ticks (rust state {:02x}, sv state {:02x}){}", self.t, self.phy.st, self.sv_state, why)));
            return;
        }
        if let Some(ad) = self.ad.as_ref() {
            // done: the Rust adapter has sent and received everything and the module has received all of the Rust die's payload flits
            let regs_ok = ad.reg_done() && (self.sv_reg & 0xff) == 63 && (self.sv_reg >> 8) == 0;
            // Management Transport: the module's gateways are idle (or not in use) and the Rust die received every MTP of the enabled paths
            let mg_want = |m: Option<&ucie::mpg::Mpg>| m.map_or(0, |m| if m.down.is_some() || m.flt_is_noinit() { 0 } else { u64::from(m.enabled.unwrap_or(0)) * 12 });
            let mg_ok = (self.sv_mg & 3) == 3 && ad.mpg.as_ref().is_none_or(|m| m.mtp_rx >= mg_want(Some(m))) && ad.mpg_sb.as_ref().is_none_or(|m| m.mtp_rx >= mg_want(Some(m))) && (self.sv_mg >> 24) == 0 && u64::from((self.sv_mg >> 8) & 0xff) >= mg_want(ad.mpg_sb.as_ref()) && u64::from((self.sv_mg >> 16) & 0xff) >= mg_want(ad.mpg.as_ref()) && (!self.selfmbx || (self.sv_mg >> 4) & 0xf == 5);
            if self.rltmute {
                // the module's {ParityFeature.Req} was never answered: its 8 ms handshake timeout was logged (Adapter Timeout 0001b) and the Link went to TRAINERROR (UC-RL2 judges that it waited)
                if ((self.sv_x >> 12) & 0xf) >= 1 && self.chk.trainerrors >= 1 && self.t - *self.done_t.get_or_insert(self.t) >= 3000 {
                    self.finish(io, None);
                }
                return;
            }
            if self.nofmt {
                // no common format: both Adapters flagged Invalid Parameter Exchange and the Link went down (one of them timed out, the other followed)
                let gave_up = ad.cnt.inv_pe >= 1 && (self.sv_x & 0xf) >= 1 && ad.cnt.inv_pe_down + u64::from((self.sv_x >> 4) & 0xf) >= 1 && self.chk.trainerrors >= 1;
                if gave_up && self.t - *self.done_t.get_or_insert(self.t) >= 3000 {
                    self.finish(io, None);
                }
                return;
            }
            if ad.done() && ad.comp_done() && (!self.ld_wait || ad.ld_done) && self.recal_done() && mg_ok && regs_ok && self.sv_blocks.1 as u64 >= ad.total && self.sv_blocks.0 as u64 >= ad.total {
                let t0 = *self.done_t.get_or_insert(self.t);
                if self.sbmgpar && !self.sbmgpar_sent && self.t - t0 >= 100 {
                    // a Management Port Message whose Control Parity is wrong on the line: the module's gateway invokes the Heartbeat timeout flow
                    self.sbmgpar_sent = true;
                    let (h, _) = ucie::mpg::sb_encode(&ucie::mpg::Mpm::Credit { rxq: 0, a: None, b: None });
                    self.phy.push_sideband_mpm(ucie::sb::seal(h, None) ^ (1 << 62), &[]);
                    self.chk.declare_line_error(0);
                }
                if self.t - t0 >= 3000 + self.hb_hold {
                    let rr = &ad.reg_results;
                    let want = ucie::d2d::reg_expect(&ucie::d2d::reg_test_ops());
                    let reg_ok = (rr.len() == want.len() || ((ad.mbx_script_on() || ad.comp_script_on() || ad.extra_reads) && rr.len() > want.len())) && rr.iter().zip(&want).all(|(r, w)| r.1 == w.0 && (r.1 != 0 || r.2 == w.1 || (w.1.is_none() && r.2.is_some())));
                    if !reg_ok {
                        self.finish(io, Some(format!("register accesses answered wrongly: {:?}", rr.iter().map(|r| (r.1, r.2)).collect::<Vec<_>>())));
                    } else if ad.mbx_script_on() && (ad.mbx_ok != 5 || ad.mbx_bad != 0) {
                        self.finish(io, Some(format!("Sideband Mailbox transactions answered wrongly (ok {} bad {})", ad.mbx_ok, ad.mbx_bad)));
                    } else if ad.comp.as_ref().is_some_and(|c| c.bad != 0) {
                        self.finish(io, Some(format!("compliance script: {} checks failed ({} passed) {}", ad.comp.as_ref().map_or(0, |c| c.bad), ad.comp.as_ref().map_or(0, |c| c.ok), ad.comp.as_ref().map_or(String::new(), |c| c.note.clone()))));
                    } else if ad.mismatch || ad.cnt.payload_bad > 0 || self.sv_blocks.2 > 0 {
                        self.finish(io, Some(format!("flit payload received wrongly (rust {} sv {} fincap mismatch {})", ad.cnt.payload_bad, self.sv_blocks.2, ad.mismatch)));
                    } else {
                        self.finish(io, None);
                    }
                }
            }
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
