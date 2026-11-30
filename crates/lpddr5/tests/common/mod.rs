// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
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
            org: Org::B16,
            wck_on: true,
            wdata: HashMap::new(),
            rlog: HashMap::new(),
            rdqs_log: HashMap::new(),
            last_cmd_gc: 0,
            wl: 0,
            rl: 0,
            dq_extra: None,
        };
        b.power_up();
        b.program(org, ckr);
        b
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
            let t = self.t0 + u * self.tck / n;
            let gui = self.gc * n + u;
            if u == 0 {
                self.pins.ck_t = Bits::known(1);
                self.pins.ck_c = Bits::known(0);
                self.pins.cs = Bits::known(cs as u32);
                self.pins.ca = Bits::known(r1 as u32);
            } else if u == self.ckr as u64 {
                self.pins.ck_t = Bits::known(0);
                self.pins.ck_c = Bits::known(1);
                self.pins.ca = Bits::known(f1 as u32);
                self.pins.cs = Bits::known(0);
            }
            if self.wck_on {
                let hi = gui % 2 == 0;
                self.pins.wck_t = Bits::known(if hi { 3 } else { 0 });
                self.pins.wck_c = Bits::known(if hi { 0 } else { 3 });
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
                self.pins.dmi = Bits::x(2);
                self.pins.rdqs_t = Bits::x(2);
            }
            let o = self.dev.eval(t, &self.pins);
            if o.dq_oe != 0 || o.dmi_oe != 0 {
                self.rlog.insert(gui, (o.dq, o.dmi, o.dq_oe, o.dmi_oe));
                self.rdqs_log.insert(gui, (o.rdqs_t, o.rdqs_c));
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
