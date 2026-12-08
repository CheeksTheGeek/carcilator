// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rig of the lpddr4-mc tests: the controller + device link, a data scoreboard and a seeded random traffic generator.
#![allow(dead_code)]

use std::collections::{BTreeSet, HashMap};

use lpddr4::{Config, Options, Rule};
use lpddr4_mc::{Fault, Link, McConfig, Page, Request};
pub use lpddr4_mc::RefreshMode;

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub rate: u32,
    pub density: u32,
    pub tck: i64,
    pub refresh: RefreshMode,
    pub page: Page,
    pub max_postpone: u32,
    pub pb_batch: i64,
    pub fault: Fault,
    /// DFI frequency ratio 1:`ratio` (memory clocks per DFI clock).
    pub ratio: usize,
}

impl Spec {
    pub fn new(rate: u32, density: u32, tck: i64) -> Spec {
        Spec { rate, density, tck, refresh: RefreshMode::AllBank, page: Page::Open, max_postpone: 2, pb_batch: 1, fault: Fault::None, ratio: 2 }
    }
    pub fn label(&self) -> String {
        format!("LPDDR4-{} {}Gb {}ps 1:{} {:?} {:?} postpone {} batch {} {:?}", self.rate, self.density, self.tck, self.ratio, self.refresh, self.page, self.max_postpone, self.pb_batch, self.fault)
    }
    pub fn mc_config(&self) -> McConfig {
        let mut cfg = Config::new(self.rate, self.density, 1, self.tck).unwrap();
        cfg.opts = Options { t_init1_ps: 50_000, t_init3_ps: 100_000, ..Options::default() };
        let mut m = McConfig::new(cfg);
        m.refresh = self.refresh;
        m.page = self.page;
        m.max_postpone = self.max_postpone;
        m.pb_batch = self.pb_batch;
        m.fault = self.fault;
        m
    }
}

/// The speed classes of the sweeps: (rate, density per channel in Gb, tCK ps).
pub fn configs() -> Vec<Spec> {
    vec![Spec::new(4267, 8, 468), Spec::new(3200, 8, 625), Spec::new(3200, 16, 625), Spec::new(2133, 4, 938), Spec::new(1600, 2, 1250), Spec::new(1066, 8, 1875), Spec::new(533, 1, 3750)]
}

pub struct Rig {
    pub link: Link,
    pub spec: Spec,
    pub mem: HashMap<(u8, u32, u8), [u16; 16]>,
    pub expect: HashMap<u32, [u16; 16]>,
    pub reads_ok: u64,
    pub reads_bad: u64,
    pub writes_done: u64,
    pub next_id: u32,
}

impl Rig {
    pub fn new(spec: &Spec) -> Rig {
        Rig { link: Link::with_ratio(spec.mc_config(), spec.ratio), spec: *spec, mem: HashMap::new(), expect: HashMap::new(), reads_ok: 0, reads_bad: 0, writes_done: 0, next_id: 1 }
    }

    pub fn step(&mut self) {
        self.link.tick();
        while let Some(r) = self.link.mc.pop_response() {
            if r.write {
                self.writes_done += 1;
            } else if let Some(want) = self.expect.remove(&r.id) {
                if want == r.data {
                    self.reads_ok += 1;
                } else {
                    self.reads_bad += 1;
                }
            }
        }
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.link.rules().into_iter().collect()
    }

    pub fn dfi_rules(&self) -> BTreeSet<&'static str> {
        self.link.dfi_rules()
    }

    pub fn rule_names(&self) -> BTreeSet<String> {
        self.rules().iter().map(|r| r.name().to_string()).collect()
    }

    pub fn dump(&self, what: &str) {
        for v in self.link.violations().iter().take(4) {
            eprintln!("{what}: DEVICE {v}");
        }
        for v in self.link.dfi_violations().iter().take(4) {
            eprintln!("{what}: DFI {} {}", v.rule, v.detail);
        }
    }
}

/// A seeded random traffic generator over a small footprint (a few rows per bank, few columns) so rows are reused (hits) and conflict (misses).
pub struct Traffic {
    s: u64,
    pub write_pct: u64,
    pub rows: u64,
    pub cols: u64,
    pub banks: u64,
}

impl Traffic {
    pub fn new(seed: u64) -> Traffic {
        Traffic { s: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, write_pct: 50, rows: 3, cols: 8, banks: 8 }
    }
    pub fn rnd(&mut self) -> u64 {
        self.s ^= self.s << 13;
        self.s ^= self.s >> 7;
        self.s ^= self.s << 17;
        self.s
    }
}

/// Drive `ops` random requests (writes first so reads have data) and drain; returns the cycles used.
pub fn run_traffic(rig: &mut Rig, tr: &mut Traffic, ops: usize, max_cycles: u64) -> u64 {
    let mut pushed = 0;
    let mut cycles = 0;
    let mut pending: Option<Request> = None;
    while cycles < max_cycles {
        if pending.is_none() && pushed < ops && rig.link.mc.init_done {
            let bank = (tr.rnd() % tr.banks) as u8;
            let row = (tr.rnd() % tr.rows) as u32;
            let col = (tr.rnd() % tr.cols) as u8;
            let key = (bank, row, col);
            let write = !rig.mem.contains_key(&key) || tr.rnd() % 100 < tr.write_pct;
            let mut data = [0u16; 16];
            for d in data.iter_mut() {
                *d = tr.rnd() as u16;
            }
            let id = rig.next_id;
            rig.next_id += 1;
            pending = Some(Request { id, write, bank, row, col, data });
        }
        if let Some(r) = pending
            && rig.link.mc.push(r)
        {
            if r.write {
                rig.mem.insert((r.bank, r.row, r.col), r.data);
            } else {
                rig.expect.insert(r.id, rig.mem[&(r.bank, r.row, r.col)]);
            }
            pending = None;
            pushed += 1;
        }
        rig.step();
        cycles += 1;
        if pushed == ops && pending.is_none() && !rig.link.mc.busy() {
            break;
        }
    }
    for _ in 0..400 {
        rig.step();
    }
    cycles
}
