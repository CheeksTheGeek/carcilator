// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared test harness: a controller driving `Ddr5Phy` (the device model at the pins) with both checkers running (the DFI checker on the bundle,
//! the JESD79-5 device checker at the pins), and a seeded random traffic generator with a data oracle.
#![allow(dead_code)]

use std::collections::{BTreeSet, HashMap};

use ddr5::{Config, Width};
use ddr5_mc::{Ddr5Mc, Fault, McConfig, RefreshMode, Request};
use dfi::Checker;
use dfi_phy::ddr5::{Ddr5Phy, classify};
use dfi_phy::DfiOut;

pub struct Rig {
    pub phy: Ddr5Phy,
    pub mc: Ddr5Mc,
    pub chk: Checker,
    last: DfiOut,
    pub steps: u64,
    pub reads_ok: u64,
    pub reads_bad: u64,
    expect: HashMap<u32, [u16; 16]>,
    pub write_acks: u64,
    /// Every command word the controller put on the DFI: (memory clock, first CA word of the command), in order.
    pub cmd_log: Vec<(i64, u16)>,
    /// DFI clock (step index) at which the controller first saw `dfi_init_complete`, and at which its initialization sequence finished.
    pub init_seen: Option<u64>,
    pub init_done_at: Option<u64>,
    /// Every response with the DFI clock (step index) it was popped at.
    pub resp_log: Vec<(u64, ddr5_mc::Response)>,
    /// DFI clocks from the first clock the PHY's update request was visible to the controller to the clock the controller's acknowledge was driven.
    pub phyupd_lat: Vec<u64>,
    upd_since: Option<u64>,
    upd_active: bool,
}

pub struct Spec {
    pub width: Width,
    pub density: u32,
    pub grade: u32,
    pub bin: char,
    pub refresh: RefreshMode,
    pub fault: Fault,
    pub max_postpone: u32,
    pub rfm: bool,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec { width: Width::X8, density: 16, grade: 4800, bin: 'B', refresh: RefreshMode::AllBank, fault: Fault::None, max_postpone: 2, rfm: true }
    }
}

impl Rig {
    pub fn new(s: &Spec) -> Rig {
        let cfg = Config::new(s.width, s.density, s.grade, s.bin).unwrap();
        let phy = Ddr5Phy::new(cfg);
        let link = phy.link();
        let mut mcfg = McConfig::new(cfg);
        mcfg.refresh = s.refresh;
        mcfg.fault = s.fault;
        mcfg.max_postpone = s.max_postpone;
        mcfg.rfm = s.rfm;
        let mc = Ddr5Mc::new(mcfg, &link);
        let chk = Checker::new(link, Box::new(classify)).unwrap();
        Rig { phy, mc, chk, last: DfiOut::default(), steps: 0, reads_ok: 0, reads_bad: 0, expect: HashMap::new(), write_acks: 0, cmd_log: Vec::new(), init_seen: None, init_done_at: None, resp_log: Vec::new(), phyupd_lat: Vec::new(), upd_since: None, upd_active: false }
    }

    /// One DFI clock of the closed loop.
    pub fn step(&mut self) {
        if self.init_seen.is_none() && self.last.phy.init_complete {
            self.init_seen = Some(self.steps);
        }
        let d = self.mc.step(&self.last);
        if self.init_done_at.is_none() && self.mc.init_done {
            self.init_done_at = Some(self.steps);
        }
        for (p, c) in d.mc.cmd.iter().enumerate().take(2) {
            if c.cs & 1 != 0 {
                self.cmd_log.push((2 * self.steps as i64 + p as i64, c.cmdaddr as u16));
            }
        }
        if self.last.phy.phyupd_req && !self.upd_active {
            self.upd_active = true;
            self.upd_since = Some(self.steps);
        }
        if !self.last.phy.phyupd_req {
            self.upd_active = false;
        }
        if d.mc.phyupd_ack && let Some(s0) = self.upd_since.take() {
            self.phyupd_lat.push(self.steps - s0);
        }
        let o = self.phy.step(&d);
        self.chk.step(&d.mc, &o.phy);
        self.last = o;
        self.steps += 1;
        while let Some(r) = self.mc.pop_response() {
            self.resp_log.push((self.steps, r));
            if r.write {
                self.write_acks += 1;
            } else {
                let e = self.expect.remove(&r.id).expect("response for an unknown read");
                if e == r.data {
                    self.reads_ok += 1;
                } else {
                    self.reads_bad += 1;
                }
            }
        }
    }

    pub fn expect_read(&mut self, id: u32, data: [u16; 16]) {
        self.expect.insert(id, data);
    }

    pub fn drain(&mut self, max: u64) {
        let mut n = 0;
        while !(self.mc.idle() && self.mc.init_done) && n < max {
            self.step();
            n += 1;
        }
        for _ in 0..80 {
            self.step();
        }
    }

    pub fn device_rules(&self) -> BTreeSet<String> {
        self.phy.device_violations().iter().map(|v| v.rule.name().to_string()).collect()
    }
    pub fn dfi_rules(&self) -> BTreeSet<&'static str> {
        self.chk.violations().iter().map(|v| v.rule).collect()
    }
    pub fn outstanding_reads(&self) -> usize {
        self.expect.len()
    }
}

/// Seeded linear congruential generator (the model library's usual).
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

pub struct Traffic {
    pub rng: Rng,
    pub write_pct: u64,
    /// rows per bank the traffic lives in (small = row hits and conflicts)
    pub rows: u64,
    /// columns (bursts) used per row
    pub cols: u64,
    pub next_id: u32,
    written: HashMap<(u8, u8, u32, u32), [u16; 16]>,
    keys: Vec<(u8, u8, u32, u32)>,
    mask: u16,
    pub bg: u32,
    pub ba: u32,
    /// restrict traffic to this bank group when Some
    pub only_bg: Option<u8>,
    /// DFI clocks to wait after each accepted request (0 = as fast as the queues take them)
    pub gap: u64,
}

impl Traffic {
    pub fn new(seed: u64, width: Width, cfg: &Config) -> Traffic {
        let g = cfg.geometry();
        Traffic {
            rng: Rng(seed),
            write_pct: 50,
            rows: 3,
            cols: 4,
            next_id: 1,
            written: HashMap::new(),
            keys: Vec::new(),
            mask: if width == Width::X16 { 0xffff } else if width == Width::X8 { 0xff } else { 0xf },
            bg: g.bank_groups,
            ba: g.banks_per_group,
            only_bg: None,
            gap: 0,
        }
    }

    /// The next request (a read only of an address written earlier in submission order) and, for a read, its expected data.
    pub fn next(&mut self) -> (Request, Option<[u16; 16]>) {
        let id = self.next_id;
        self.next_id += 1;
        let want_write = self.keys.is_empty() || self.rng.below(100) < self.write_pct;
        if want_write {
            let bg = self.only_bg.unwrap_or(self.rng.below(self.bg as u64) as u8);
            let ba = self.rng.below(self.ba as u64) as u8;
            let row = (self.rng.below(self.rows) * 977 + 5) as u32;
            let col = (self.rng.below(self.cols) * 16) as u32;
            let mut data = [0u16; 16];
            for d in data.iter_mut() {
                *d = (self.rng.next() as u16) & self.mask;
            }
            let k = (bg, ba, row, col);
            if self.written.insert(k, data).is_none() {
                self.keys.push(k);
            }
            (Request { id, write: true, bg, ba, row, col, data }, None)
        } else {
            let k = loop {
                let k = self.keys[self.rng.below(self.keys.len() as u64) as usize];
                if self.only_bg.is_none_or(|g| g == k.0) {
                    break k;
                }
            };
            (Request { id, write: false, bg: k.0, ba: k.1, row: k.2, col: k.3, data: [0; 16] }, Some(self.written[&k]))
        }
    }
}

/// Drive `n_ops` requests (submitted as fast as the queues take them), then drain. Returns once everything has completed.
pub fn run_traffic(rig: &mut Rig, tr: &mut Traffic, n_ops: usize, max_steps: u64) {
    let mut pending: Option<(Request, Option<[u16; 16]>)> = None;
    let mut sent = 0;
    while sent < n_ops && rig.steps < max_steps {
        if pending.is_none() {
            pending = Some(tr.next());
        }
        let (r, e) = pending.take().unwrap();
        match rig.mc.submit(r) {
            Ok(()) => {
                if let Some(d) = e {
                    rig.expect_read(r.id, d);
                }
                sent += 1;
                for _ in 0..tr.gap {
                    rig.step();
                }
            }
            Err(r) => pending = Some((r, e)),
        }
        rig.step();
    }
    rig.drain(200_000);
}
