// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared test harness: a controller driving `Lpddr5Phy` (the device model at the pins) with both checkers running (the DFI checker on the bundle, the JESD209-5C
//! device checker at the pins), and a seeded random traffic generator with a data oracle.
#![allow(dead_code)]

use std::collections::{BTreeSet, HashMap};

use dfi::Checker;
use dfi_phy::lpddr5::{Lpddr5Phy, classify};
use dfi_phy::DfiOut;
use lpddr5::{Config, Kind, Org, Width};
use lpddr5_mc::{Fault, Lpddr5Mc, McConfig, RefreshMode, Request};

pub struct Rig {
    pub phy: Lpddr5Phy,
    pub mc: Lpddr5Mc,
    pub chk: Checker,
    last: DfiOut,
    pub steps: u64,
    pub reads_ok: u64,
    pub reads_bad: u64,
    expect: HashMap<u32, [u16; 32]>,
    pub write_acks: u64,
    pub cmd_log: Vec<(i64, u32)>,
    pub init_done_at: Option<u64>,
    pub phyupd_lat: Vec<u64>,
    upd_since: Option<u64>,
    upd_active: bool,
}

#[derive(Clone, Copy)]
pub struct Spec {
    pub rc: usize,
    pub rd: usize,
    pub tck: u64,
    pub grade: u32,
    pub org: Org,
    pub refresh: RefreshMode,
    pub fault: Fault,
    pub max_postpone: u32,
    pub pb_batch: i64,
}

impl Spec {
    pub fn new(rc: usize, rd: usize, tck: u64, grade: u32, org: Org) -> Spec {
        Spec { rc, rd, tck, grade, org, refresh: RefreshMode::AllBank, fault: Fault::None, max_postpone: 2, pb_batch: 1 }
    }
    pub fn label(&self) -> String {
        format!("{}:{} tck{} g{} {:?} {:?}", self.rc, self.rd, self.tck, self.grade, self.org, self.refresh)
    }
}

/// The configurations of the sweep: DFI ratios x speed grades x bank architectures (Tables 12 / 13 combinations).
pub fn configs() -> Vec<Spec> {
    vec![
        Spec::new(1, 4, 1250, 6400, Org::Bg),
        Spec::new(1, 2, 1250, 6400, Org::B16),
        Spec::new(2, 4, 1250, 6400, Org::B16),
        Spec::new(1, 4, 1455, 5500, Org::Bg),
        Spec::new(1, 2, 1455, 5500, Org::B16),
        Spec::new(1, 4, 1250, 6400, Org::B8),
        Spec::new(1, 2, 1250, 6400, Org::B8),
        Spec::new(1, 2, 2500, 6400, Org::B16),
        Spec::new(1, 4, 2500, 5500, Org::B16),
    ]
}

impl Rig {
    pub fn new(s: &Spec) -> Rig {
        let phy = Lpddr5Phy::with_cfg(s.rc, s.rd, s.tck, s.grade, Some(s.org));
        let link = phy.link();
        let cfg = Config::new(Kind::L5, Width::X16, 16, s.tck, s.grade).unwrap();
        let mut mcfg = McConfig::new(cfg, s.org);
        mcfg.refresh = s.refresh;
        mcfg.fault = s.fault;
        mcfg.max_postpone = s.max_postpone;
        mcfg.pb_batch = s.pb_batch;
        let mc = Lpddr5Mc::new(mcfg, &link);
        let chk = Checker::new(link, Box::new(classify)).unwrap();
        Rig { phy, mc, chk, last: DfiOut::default(), steps: 0, reads_ok: 0, reads_bad: 0, expect: HashMap::new(), write_acks: 0, cmd_log: Vec::new(), init_done_at: None, phyupd_lat: Vec::new(), upd_since: None, upd_active: false }
    }

    /// One DFI clock of the closed loop.
    pub fn step(&mut self) {
        let d = self.mc.step(&self.last);
        if self.init_done_at.is_none() && self.mc.init_done {
            self.init_done_at = Some(self.steps);
        }
        for (p, c) in d.mc.cmd.iter().enumerate().take(self.mc.p.rc) {
            if c.cs & 1 != 0 {
                self.cmd_log.push(((self.steps * self.mc.p.rc as u64 + p as u64) as i64, c.cmdaddr));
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
            if r.write {
                self.write_acks += 1;
            } else {
                let e = self.expect.remove(&r.id).expect("response for an unknown read");
                let n = self.mc.p.beats;
                if e[..n] == r.data[..n] {
                    self.reads_ok += 1;
                } else {
                    self.reads_bad += 1;
                }
            }
        }
    }

    pub fn expect_read(&mut self, id: u32, data: [u16; 32]) {
        self.expect.insert(id, data);
    }

    pub fn drain(&mut self, max: u64) {
        let mut n = 0;
        while !(self.mc.idle() && self.mc.init_done) && n < max {
            self.step();
            n += 1;
        }
        for _ in 0..200 {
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
    /// columns used per row
    pub cols: u64,
    pub next_id: u32,
    written: HashMap<(u8, u32, u8), [u16; 32]>,
    keys: Vec<(u8, u32, u8)>,
    pub banks: u64,
    /// restrict traffic to this bank when Some
    pub only_bank: Option<u8>,
    pub gap: u64,
}

impl Traffic {
    pub fn new(seed: u64, banks: usize) -> Traffic {
        Traffic { rng: Rng(seed), write_pct: 50, rows: 3, cols: 4, next_id: 1, written: HashMap::new(), keys: Vec::new(), banks: banks as u64, only_bank: None, gap: 0 }
    }

    pub fn next(&mut self) -> (Request, Option<[u16; 32]>) {
        let id = self.next_id;
        self.next_id += 1;
        let want_write = self.keys.is_empty() || self.rng.below(100) < self.write_pct;
        if want_write {
            let bank = self.only_bank.unwrap_or(self.rng.below(self.banks) as u8);
            let row = (self.rng.below(self.rows) * 977 + 5) as u32;
            let col = (self.rng.below(self.cols) * 2) as u8;
            let mut data = [0u16; 32];
            for d in data.iter_mut() {
                *d = self.rng.next() as u16;
            }
            let k = (bank, row, col);
            if self.written.insert(k, data).is_none() {
                self.keys.push(k);
            }
            (Request { id, write: true, bank, row, col, data }, None)
        } else {
            let k = loop {
                let k = self.keys[self.rng.below(self.keys.len() as u64) as usize];
                if self.only_bank.is_none_or(|b| b == k.0) {
                    break k;
                }
            };
            (Request { id, write: false, bank: k.0, row: k.1, col: k.2, data: [0; 32] }, Some(self.written[&k]))
        }
    }
}

/// Drive `n_ops` requests (submitted as fast as the queues take them), then drain.
pub fn run_traffic(rig: &mut Rig, tr: &mut Traffic, n_ops: usize, max_steps: u64) {
    let mut pending: Option<(Request, Option<[u16; 32]>)> = None;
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
    rig.drain(400_000);
}
