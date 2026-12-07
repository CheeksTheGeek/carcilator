// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! A minimal controller at the pins for the Rust tests: clock + WCK generation on the UI grid, every command through the Table 201 encoder, write data
//! on the WCK crossings and read capture from the device's outputs. The reference for driving the model.
#![allow(dead_code)]

use lpddr5::command::{CasOps, Cmd};
use lpddr5::encode::encode;
use lpddr5::generated::{MR1_WL, MR2_RL, NWR, SYNC_RD, SYNC_WR};
use lpddr5::rules::Violation;
use lpddr5::timing::{rate_mbps, Options};
use lpddr5::{Bits, CheckMode, Config, Device, Kind, Org, PinsIn, Rule, Width};
use std::collections::HashMap;

pub struct Bench {
    pub dev: Device,
    pub pins: PinsIn,
    /// Time of the next tick's first UI slot (ps).
    pub t0: u64,
    /// Number of ticks (CK cycles) done so far.
    pub gc: u64,
    pub tck: u64,
    pub ckr: u8,
    pub org: Org,
    pub wck_on: bool,
    pub wdata: HashMap<u64, (u16, u8, u8, u8)>,
    pub rlog: HashMap<u64, (Bits, Bits, u32, u32)>,
    pub rdqs_log: HashMap<u64, (Bits, Bits)>,
    /// Cycle (tick index) of the most recent command.
    pub last_cmd_gc: u64,
    pub wl: u64,
    pub rl: u64,
    pub dq_extra: Option<u32>,
    /// Known value of the DMI pins in the slots that carry no write data (None = unknown).
    pub dmi_extra: Option<u32>,
    /// Unknown bits injected into the next command's R1 CA values.
    pub ca_unk: u32,
    /// WCK toggle plan (when `wck_on` is false): (first UI slot, number of transitions).
    pub wck_plan: Vec<(u64, u64)>,
    pub wck_lvl: bool,
    /// Shift (ps) of the CK falling edge (duty cycle tests).
    pub skew_fall: i64,
    /// Keep CS high in the falling-edge slot (long CS pulses for the power-down exit).
    pub hold_cs: bool,
    /// Shift (ps, |x| < 300) of the planned WCK edges against the UI grid (leveling tests).
    pub wck_shift: i64,
    /// Times (ps) at which the outputs are recorded in `probe_log` (the device is evaluated there with the pins held; `probe`).
    pub probe_times: std::collections::BTreeSet<u64>,
    pub probe_log: Vec<(u64, lpddr5::PinsOut)>,
    /// Scheduled changes of the DQ / DMI pins that are held in the slots without write data: time (ps) -> (DQ, DMI). They take effect at exactly that time
    /// (between two UI slots when it is not on the grid): the device is evaluated there.
    pub events: std::collections::BTreeMap<u64, (u32, u32)>,
    last_eval: u64,
}

pub fn cfg_for(kind: Kind, width: Width, tck: u64) -> Config {
    let grade = if kind == Kind::L5 { 6400 } else { 8533 };
    let mut c = Config::new(kind, width, 16, tck, grade).unwrap();
    c.options = Options { check: CheckMode::Report, init_div: 1000, ..Options::default() };
    c
}

impl Bench {
    /// Power up, initialize and program the mode registers for (`org`, `ckr`) at the clock `tck`.
    pub fn new(kind: Kind, width: Width, tck: u64, org: Org, ckr: u8) -> Bench {
        Bench::with_cfg(cfg_for(kind, width, tck), org, ckr)
    }

    pub fn with_cfg(cfg: Config, org: Org, ckr: u8) -> Bench {
        let tck = cfg.tck_ps;
        let mut b = Bench {
            dev: Device::new(cfg),
            pins: PinsIn::default(),
            t0: 0,
            gc: 0,
            tck,
            ckr,
            probe_times: Default::default(),
            probe_log: vec![],
            events: Default::default(),
            last_eval: 0,
            org: Org::B16,
            wck_on: true,
            wdata: HashMap::new(),
            rlog: HashMap::new(),
            rdqs_log: HashMap::new(),
            last_cmd_gc: 0,
            wl: 0,
            rl: 0,
            dq_extra: None,
            dmi_extra: None,
            ca_unk: 0,
            wck_plan: vec![],
            wck_lvl: false,
            skew_fall: 0,
            hold_cs: false,
            wck_shift: 0,
        };
        b.power_up();
        b.program(org, ckr);
        b
    }

    /// A bench that has not been powered up (initialization tests drive it by hand).
    pub fn raw(cfg: Config, ckr: u8) -> Bench {
        let mut b = Bench::with_cfg_noinit(cfg);
        b.ckr = ckr;
        b
    }

    fn with_cfg_noinit(cfg: Config) -> Bench {
        let tck = cfg.tck_ps;
        Bench {
            dev: Device::new(cfg),
            pins: PinsIn::default(),
            t0: 0,
            gc: 0,
            tck,
            ckr: 4,
            probe_times: Default::default(),
            probe_log: vec![],
            events: Default::default(),
            last_eval: 0,
            org: Org::B16,
            wck_on: false,
            wdata: HashMap::new(),
            rlog: HashMap::new(),
            rdqs_log: HashMap::new(),
            last_cmd_gc: 0,
            wl: 0,
            rl: 0,
            dq_extra: None,
            dmi_extra: None,
            ca_unk: 0,
            wck_plan: vec![],
            wck_lvl: false,
            skew_fall: 0,
            hold_cs: false,
            wck_shift: 0,
        }
    }

    /// Evaluate the device at `t` with the current pins (no clock edge).
    pub fn poke(&mut self, t: u64) {
        self.dev.eval(t, &self.pins);
    }

    /// Record the outputs at exactly `t` ps (the device is evaluated there when the tick that spans `t` runs).
    pub fn probe(&mut self, t: u64) {
        self.probe_times.insert(t);
    }

    /// The outputs recorded at probe time `t`.
    pub fn probed(&self, t: u64) -> lpddr5::PinsOut {
        self.probe_log.iter().find(|p| p.0 == t).unwrap_or_else(|| panic!("no probe at {t}")).1
    }

    pub fn pde(&mut self) {
        self.cmd(Cmd::Pde);
        self.tick(false, 0, 0);
    }

    pub fn power_up(&mut self) {
        // RESET_n low from t = 0, CS low
        self.pins.reset_n = Bits::known(0);
        self.pins.cs = Bits::known(0);
        self.dev.eval(0, &self.pins);
        let reset_low = 300_000; // tINIT1 = 200 us / 1000
        self.t0 = reset_low;
        self.pins.reset_n = Bits::known(1);
        // CK toggling right after RESET_n (the device sees the first edge at the next tick)
        let init3 = 2_000_000; // 2 ms / 1000
        let ticks = init3 / self.tck + 8;
        for _ in 0..ticks {
            self.tick(false, 0, 0);
        }
        // first CS toggle: NOP
        self.tick(true, 0, 0);
        // tINIT5 = 2 us / 1000 = 2 ns
        self.idle(4);
    }

    /// One CK cycle on the UI grid: slots 0..2*ckr; CK rises at slot 0 and falls at slot ckr; WCK_t toggles every slot.
    pub fn tick(&mut self, cs: bool, r1: u8, f1: u8) {
        let n = 2 * self.ckr as u64;
        for u in 0..n {
            let mut t = self.t0 + u * self.tck / n;
            if u == self.ckr as u64 {
                t = (t as i64 + self.skew_fall) as u64;
            }
            let gui = self.gc * n + u;
            // probes between the previous slot and this one see the pins as they were
            let due: Vec<u64> = self.probe_times.range(self.last_eval + 1..t).copied().collect();
            for p in due {
                let o = self.dev.eval(p, &self.pins);
                self.probe_log.push((p, o));
                self.last_eval = p;
            }
            let due_ev: Vec<(u64, (u32, u32))> = self.events.range(self.last_eval + 1..t).map(|(a, b)| (*a, *b)).collect();
            for (p, (dq, dmi)) in due_ev {
                self.events.remove(&p);
                self.dq_extra = Some(dq);
                self.dmi_extra = Some(dmi);
                self.pins.dq = Bits::known(dq);
                self.pins.dmi = Bits::known(dmi);
                self.dev.eval(p, &self.pins);
                self.last_eval = p;
            }
            if let Some((dq, dmi)) = self.events.remove(&t) {
                self.dq_extra = Some(dq);
                self.dmi_extra = Some(dmi);
            }
            let mut pending_wck = None;
            let prev_pins = self.pins;
            if u == 0 {
                self.pins.ck_t = Bits::known(1);
                self.pins.ck_c = Bits::known(0);
                self.pins.cs = Bits::known(cs as u32);
                self.pins.ca = Bits::new(r1 as u32, std::mem::take(&mut self.ca_unk));
            } else if u == self.ckr as u64 {
                self.pins.ck_t = Bits::known(0);
                self.pins.ck_c = Bits::known(1);
                self.pins.ca = Bits::known(f1 as u32);
                self.pins.cs = Bits::known(self.hold_cs as u32);
            }
            if self.wck_on {
                let hi = gui % 2 == 0;
                self.pins.wck_t = Bits::known(if hi { 3 } else { 0 });
                self.pins.wck_c = Bits::known(if hi { 0 } else { 3 });
            } else if self.wck_plan.iter().any(|&(f, c)| gui >= f && gui < f + c) {
                self.wck_lvl = !self.wck_lvl;
                let nt = Bits::known(if self.wck_lvl { 3 } else { 0 });
                let nc = Bits::known(if self.wck_lvl { 0 } else { 3 });
                if self.wck_shift == 0 {
                    self.pins.wck_t = nt;
                    self.pins.wck_c = nc;
                } else if self.wck_shift < 0 {
                    let mut early = prev_pins;
                    early.wck_t = nt;
                    early.wck_c = nc;
                    self.dev.eval((t as i64 + self.wck_shift) as u64, &early);
                    self.pins.wck_t = nt;
                    self.pins.wck_c = nc;
                } else {
                    pending_wck = Some((nt, nc));
                }
            }
            if let Some(&(dq, dmi, par, _)) = self.wdata.get(&gui) {
                self.pins.dq = Bits::known(dq as u32);
                self.pins.dmi = Bits::known(dmi as u32);
                self.pins.rdqs_t = Bits::known(par as u32);
            } else {
                self.pins.dq = match self.dq_extra {
                    Some(v) => Bits::known(v),
                    None => Bits::x(16),
                };
                self.pins.dmi = match self.dmi_extra {
                    Some(v) => Bits::known(v),
                    None => Bits::x(2),
                };
                self.pins.rdqs_t = Bits::x(2);
            }
            let o = self.dev.eval(t, &self.pins);
            self.last_eval = t;
            if self.probe_times.contains(&t) {
                self.probe_log.push((t, o));
            }
            if o.dq_oe != 0 || o.dmi_oe != 0 {
                self.rlog.insert(gui, (o.dq, o.dmi, o.dq_oe, o.dmi_oe));
                self.rdqs_log.insert(gui, (o.rdqs_t, o.rdqs_c));
            }
            if let Some((nt, nc)) = pending_wck {
                self.pins.wck_t = nt;
                self.pins.wck_c = nc;
                self.dev.eval((t as i64 + self.wck_shift) as u64, &self.pins);
            }
        }
        self.t0 += self.tck;
        self.gc += 1;
    }

    pub fn cmd(&mut self, c: Cmd) {
        let (r1, f1) = encode(&c, self.org);
        self.last_cmd_gc = self.gc;
        self.tick(true, r1, f1);
    }

    /// Issue `c` at the absolute cycle `at` (idle ticks until then).
    pub fn cmd_at(&mut self, at: u64, c: Cmd) {
        self.wait_until(at);
        self.cmd(c);
    }

    pub fn act_after(&mut self, gap: u64, bank: u8, row: u32) {
        let target = self.last_cmd_gc + gap;
        self.wait_until(target);
        self.act(bank, row);
    }

    pub fn idle(&mut self, n: u64) {
        for _ in 0..n {
            self.tick(false, 0, 0);
        }
    }

    /// Issue `c` so that it lands `d` cycles after the previous command's cycle (idle ticks in between).
    pub fn cmd_after(&mut self, d: u64, c: Cmd) {
        let want = self.last_cmd_gc + d;
        while self.gc + 1 <= want {
            self.idle(1);
        }
        self.cmd(c);
    }

    pub fn viols(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.dev.violations().iter().map(|v| v.rule).collect();
        v.dedup();
        v
    }

    pub fn viol_set(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.dev.violations().iter().map(|v| v.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn clear(&mut self) -> Vec<Violation> {
        self.dev.take_violations()
    }

    pub fn mrw(&mut self, ma: u8, op: u8) {
        self.cmd(Cmd::Mrw1(ma));
        self.cmd(Cmd::Mrw2(op));
        let n = self.dev.timings().nck("tMRD").max(self.dev.timings().nck("tMRW")) + 1;
        self.idle(n);
    }

    /// Program organization, WCK:CK ratio and the latency codes legal at the current data rate.
    pub fn program(&mut self, org: Org, ckr: u8) {
        self.org = org;
        self.ckr = ckr;
        let rate = rate_mbps(self.tck, ckr);
        let cfg = self.dev.config().clone();
        // MR18 CKR[7]: 1 = 2:1
        self.mrw(18, if ckr == 2 { 0x80 } else { 0x00 });
        let om = match org {
            Org::Bg => 0u8,
            Org::B8 => 1,
            Org::B16 => 2,
        };
        self.mrw(3, om << 3 | 0b110);
        // WL from Table 204 for the band, code from Table 63 (set A)
        let wl = SYNC_WR.iter().find(|r| r.0 == ckr && rate >= r.1 && rate <= r.2).map(|r| r.3).expect("WL band");
        let wlcode = MR1_WL.iter().find(|r| r.0 == ckr && r.2 == wl).map(|r| r.1).expect("WL code");
        self.mrw(1, wlcode << 4);
        let rl = SYNC_RD.iter().find(|r| r.0 == 0 && r.1 == ckr && rate >= r.2 && rate <= r.3).expect("RL band");
        let rlcode = MR2_RL.iter().find(|r| r.0 == 0 && r.1 == ckr && r.3 == rl.4).map(|r| r.2).expect("RL code");
        let col = if cfg.width == Width::X16 { 0 } else { 1 };
        let nwr = NWR.iter().find(|r| r.0 == ckr && rate >= r.2 && rate <= r.3 && r.4[col] >= 0).map(|r| r.1).expect("nWR code");
        self.mrw(2, nwr << 4 | rlcode);
        self.wl = self.dev.latency().wl as u64;
        self.rl = self.dev.latency().rl as u64;
        self.clear();
    }

    // ------------------------------------------------------------------ command helpers
    pub fn cas(&mut self, ws_wr: bool, ws_rd: bool, ws_fs: bool) {
        self.cmd(Cmd::Cas(CasOps { ws_wr, ws_rd, ws_fs, dc: 0, wrx: false, wxsa: false, wxsb_b3: false }));
    }

    pub fn act(&mut self, bank: u8, row: u32) {
        self.cmd(Cmd::Act1 { bank, row_hi: (row >> 11) as u8 });
        self.cmd(Cmd::Act2 { row_lo: (row & 0x7ff) as u16 });
    }

    pub fn pre(&mut self, bank: Option<u8>) {
        self.cmd(Cmd::Pre { bank });
    }

    /// CAS(WS_WR) + WR of a BL16 burst; the 16 UI of `data` go out WL cycles after the WR.
    pub fn write16(&mut self, bank: u8, col: u8, data: &[u16; 16]) {
        self.cas(true, false, false);
        let wr_gc = self.gc;
        self.cmd(Cmd::Wr { bank, c: col, ap: false, bl32: false });
        let n = 2 * self.ckr as u64;
        let base = (wr_gc + self.wl) * n;
        for (k, d) in data.iter().enumerate() {
            self.wdata.insert(base + k as u64, (*d, 0, 0, 0));
        }
    }

    /// CAS(WS_RD) + RD, then run until the burst has been captured.
    pub fn read16(&mut self, bank: u8, col: u8) -> Vec<Bits> {
        self.cas(false, true, false);
        let rd_gc = self.gc;
        self.cmd(Cmd::Rd { bank, c: col, ap: false, bl32: false, b4: false });
        let n = 2 * self.ckr as u64;
        let base = (rd_gc + self.rl) * n;
        self.idle(self.rl + 8);
        (0..16).map(|k| self.rlog.get(&(base + k)).map(|e| e.0).unwrap_or(Bits::x(16))).collect()
    }

    pub fn sched_write(&mut self, wr_gc: u64, data: &[u16; 16]) {
        let n = 2 * self.ckr as u64;
        let base = (wr_gc + self.wl) * n;
        for (k, d) in data.iter().enumerate() {
            self.wdata.insert(base + k as u64, (*d, 0, 0, 0));
        }
    }

    pub fn wait_until(&mut self, target_gc: u64) {
        while self.gc < target_gc {
            self.idle(1);
        }
    }

    /// A read (CAS(WS_RD) + RD; the RD lands `gap` cycles after the most recent command, gap >= 2).
    pub fn rd_after(&mut self, gap: u64, bank: u8, col: u8) {
        let target = self.last_cmd_gc + gap;
        self.wait_until(target - 1);
        self.cas(false, true, false);
        self.cmd(Cmd::Rd { bank, c: col, ap: false, bl32: false, b4: false });
    }

    pub fn rd_nocas_after(&mut self, gap: u64, bank: u8, col: u8) {
        let target = self.last_cmd_gc + gap;
        self.wait_until(target);
        self.cmd(Cmd::Rd { bank, c: col, ap: false, bl32: false, b4: false });
    }

    pub fn wr_after(&mut self, gap: u64, bank: u8, col: u8) {
        let target = self.last_cmd_gc + gap;
        self.wait_until(target - 1);
        self.cas(true, false, false);
        let gc = self.gc;
        self.cmd(Cmd::Wr { bank, c: col, ap: false, bl32: false });
        self.sched_write(gc, &pattern(col as u16));
    }

    pub fn wr_nocas_after(&mut self, gap: u64, bank: u8, col: u8) {
        let target = self.last_cmd_gc + gap;
        self.wait_until(target);
        let gc = self.gc;
        self.cmd(Cmd::Wr { bank, c: col, ap: false, bl32: false });
        self.sched_write(gc, &pattern(col as u16));
    }

    pub fn mwr_nocas_after(&mut self, gap: u64, bank: u8, col: u8) {
        let target = self.last_cmd_gc + gap;
        self.wait_until(target);
        let gc = self.gc;
        self.cmd(Cmd::Mwr { bank, c: col, ap: false });
        self.sched_write(gc, &pattern(col as u16));
    }

    /// Activate `bank` (ACT-1, ACT-2) at least `settle` cycles after the previous command.
    pub fn open(&mut self, bank: u8, row: u32, settle: u64) {
        self.idle(settle);
        self.act(bank, row);
    }

    /// CAS(WS_WR) + WR / WR32 / MWR with explicit DQ, DMI and RDQS_t parity per UI (the burst goes out WL cycles after the command).
    pub fn write_ex(&mut self, bank: u8, col: u8, bl32: bool, mwr: bool, data: &[u16], dmi: &[u8], par: &[u8]) {
        self.cas(true, false, false);
        let gc = self.gc;
        if mwr {
            self.cmd(Cmd::Mwr { bank, c: col, ap: false });
        } else {
            self.cmd(Cmd::Wr { bank, c: col, ap: false, bl32 });
        }
        let n = 2 * self.ckr as u64;
        let base = (gc + self.wl) * n;
        for (k, d) in data.iter().enumerate() {
            self.wdata.insert(base + k as u64, (*d, dmi.get(k).copied().unwrap_or(0), par.get(k).copied().unwrap_or(0), 0));
        }
    }

    /// CAS(WS_RD) + RD / RD32 and the captured (DQ, DMI) of every UI.
    pub fn read_ex(&mut self, bank: u8, col: u8, bl32: bool) -> Vec<(Bits, Bits)> {
        self.cas(false, true, false);
        let gc = self.gc;
        self.cmd(Cmd::Rd { bank, c: col, ap: false, bl32, b4: false });
        let n = 2 * self.ckr as u64;
        let base = (gc + self.rl) * n;
        self.idle(self.rl + 12);
        let ui = if bl32 || self.org == Org::B8 { 32 } else { 16 };
        (0..ui).map(|k| self.rlog.get(&(base + k)).map(|e| (e.0, e.1)).unwrap_or((Bits::x(16), Bits::x(2)))).collect()
    }

    /// Run `n` cycles without commands.
    pub fn run(&mut self, n: u64) {
        self.idle(n);
    }
}

pub fn pattern(seed: u16) -> [u16; 16] {
    let mut d = [0u16; 16];
    for (i, x) in d.iter_mut().enumerate() {
        *x = seed.wrapping_mul(0x9e37).wrapping_add((i as u16).wrapping_mul(0x1357)) ^ 0xa5a5;
    }
    d
}
