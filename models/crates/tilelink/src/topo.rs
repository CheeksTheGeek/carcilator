// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Multi-agent topologies on the crossbar ([`crate::xbar::Xbar`]), with a link checker on every link and the crossbar monitor
//! ([`crate::net::NetMon`]):
//!
//! * [`XbarSystem`]: N uncached masters (TL-UL or TL-UH) -> crossbar -> M slaves, each master with a private window in every slave
//!   (so that every master has its own shadow memory); the end state of every slave must equal the union of the shadows.
//! * [`HierSystem`]: N caching clients and uncached masters -> crossbar -> H coherent hubs, one per coherence domain (a contiguous range of
//!   blocks with its own memory and directory); the golden scoreboard of [`crate::sys`] judges data and permissions across all hubs. The hubs see
//!   several agents behind their one link (`agent_shift`), probe a client by its source prefix and hand out sinks the crossbar makes unique
//!   across the hubs.

use crate::cache::{Cache, CacheCfg, CacheFault, Golden, LINE_BYTES, init_byte};
use crate::check::{Checker, Violation};
use crate::hub::{Hub, HubCfg, HubFault};
use crate::master::{Master, MasterCfg, Win};
use crate::net::{NetMon, NetViolation};
use crate::slave::{Slave, SlaveCfg};
use crate::sys::uncached_windows;
use crate::types::*;
use crate::xbar::{AddrRange, Xbar, XbarCfg, XbarFault};

#[derive(Debug)]
pub struct NetReport {
    pub cycles: u64,
    pub finished: bool,
    /// link checker violations: (link name, violation)
    pub violations: Vec<(String, Violation)>,
    pub net: Vec<NetViolation>,
    pub scoreboard: Vec<String>,
}

impl NetReport {
    pub fn clean(&self) -> bool {
        self.finished && self.violations.is_empty() && self.net.is_empty() && self.scoreboard.is_empty()
    }
    pub fn show(&self) -> String {
        format!("finished={} violations={:?} net={:?} scoreboard={:?}", self.finished, self.violations.iter().take(3).map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>(), self.net.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>(), self.scoreboard.iter().take(3).collect::<Vec<_>>())
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct XbarSysCfg {
    pub level: Level,
    pub data_bytes: usize,
    pub n_masters: usize,
    pub n_slaves: usize,
    pub seed: u64,
    pub n_ops: u32,
    pub fault: Option<XbarFault>,
    pub warm: u64,
    /// every master also accesses a window past the last slave that no crossbar window covers (expected: decode-error responses, rule N-7)
    pub unmapped: bool,
}

impl XbarSysCfg {
    pub fn new(level: Level, data_bytes: usize, n_masters: usize, n_slaves: usize, seed: u64) -> Self {
        XbarSysCfg { level, data_bytes, n_masters, n_slaves, seed, n_ops: 300, fault: None, warm: 300, unmapped: false }
    }
    /// The slaves own `SLAVE_SPAN` bytes each from 0; master `i` owns `MASTER_SPAN` bytes of every slave.
    pub const SLAVE_SPAN: u64 = 0x1000;
    pub const MASTER_SPAN: u64 = 0x400;
}

pub struct XbarSystem {
    pub cfg: XbarSysCfg,
    pub masters: Vec<Master>,
    pub xbar: Xbar,
    pub slaves: Vec<Slave>,
    pub in_ck: Vec<Checker>,
    pub out_ck: Vec<Checker>,
    pub net: NetMon,
    pub cycles: u64,
    armed: bool,
}

impl XbarSystem {
    pub fn new(cfg: XbarSysCfg) -> Self {
        let mut inner = TlCfg::new(cfg.level, cfg.data_bytes);
        inner.source_bits = 4;
        let map = (0..cfg.n_slaves).map(|k| AddrRange { lo: k as u64 * XbarSysCfg::SLAVE_SPAN, hi: (k as u64 + 1) * XbarSysCfg::SLAVE_SPAN, out: k }).collect();
        let mut xc = XbarCfg::new(inner.clone(), cfg.n_masters, cfg.n_slaves, map);
        xc.seed = cfg.seed * 3 + 1;
        xc.fault = cfg.fault;
        let outer = xc.outer();
        let masters = (0..cfg.n_masters)
            .map(|i| {
                let mut m = MasterCfg::new(inner.clone());
                m.seed = cfg.seed * 11 + i as u64;
                m.n_ops = cfg.n_ops;
                m.max_size = 4.min(inner.max_size);
                m.ranges = (0..cfg.n_slaves).map(|k| Win { lo: k as u64 * XbarSysCfg::SLAVE_SPAN + i as u64 * XbarSysCfg::MASTER_SPAN, hi: k as u64 * XbarSysCfg::SLAVE_SPAN + (i as u64 + 1) * XbarSysCfg::MASTER_SPAN }).collect();
                if cfg.unmapped {
                    // the hole past the last slave: this master's window in it, and the whole hole answered denied
                    let hole = cfg.n_slaves as u64 * XbarSysCfg::SLAVE_SPAN;
                    m.ranges.push(Win { lo: hole + i as u64 * XbarSysCfg::MASTER_SPAN, hi: hole + (i as u64 + 1) * XbarSysCfg::MASTER_SPAN });
                    m.denied = vec![Win { lo: hole, hi: hole + XbarSysCfg::SLAVE_SPAN }];
                }
                Master::new(m)
            })
            .collect();
        let slaves = (0..cfg.n_slaves)
            .map(|k| {
                let mut s = SlaveCfg::new(outer.clone());
                s.seed = cfg.seed * 5 + k as u64;
                Slave::new(s)
            })
            .collect();
        let ck = |c: &TlCfg| {
            let mut c = c.clone();
            c.timeout = 5000;
            Checker::new(c)
        };
        XbarSystem { in_ck: (0..cfg.n_masters).map(|_| ck(&inner)).collect(), out_ck: (0..cfg.n_slaves).map(|_| ck(&outer)).collect(), net: NetMon::new(xc.clone()), xbar: Xbar::new(xc), masters, slaves, cycles: 0, armed: false, cfg }
    }

    pub fn step(&mut self, rst: bool) {
        let ms: Vec<MOut> = self.masters.iter().map(|m| m.out.clone()).collect();
        let ss: Vec<SOut> = self.slaves.iter().map(|s| s.out.clone()).collect();
        let (xi, xo) = (self.xbar.ins.clone(), self.xbar.outs.clone());
        let ins: Vec<Link> = (0..ms.len()).map(|i| Link::of(&ms[i], &xi[i])).collect();
        let outs: Vec<Link> = (0..ss.len()).map(|j| Link::of(&xo[j], &ss[j])).collect();
        for (i, l) in ins.iter().enumerate() {
            self.in_ck[i].sample(rst, l, &TlXf::default());
        }
        for (j, l) in outs.iter().enumerate() {
            self.out_ck[j].sample(rst, l, &TlXf::default());
        }
        self.net.sample(rst, &ins, &outs);
        for (i, m) in self.masters.iter_mut().enumerate() {
            m.clock(rst, &xi[i]);
        }
        for (j, s) in self.slaves.iter_mut().enumerate() {
            s.clock(rst, &xo[j]);
        }
        self.xbar.clock(rst, &ms, &ss);
        self.cycles += 1;
        if !rst && !self.armed && self.cycles >= self.cfg.warm && self.cfg.fault.is_some() {
            self.armed = true;
            self.xbar.arm_fault();
        }
    }

    pub fn done(&self) -> bool {
        self.masters.iter().all(Master::done) && self.xbar.idle() && self.slaves.iter().all(Slave::idle)
    }

    pub fn run(&mut self, max_cycles: u64) -> NetReport {
        for _ in 0..100 {
            self.step(true);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(false);
            if self.done() {
                finished = true;
                break;
            }
        }
        for _ in 0..8 {
            self.step(false);
        }
        let mut violations = Vec::new();
        for (i, c) in self.in_ck.iter_mut().enumerate() {
            c.finish();
            violations.extend(c.violations.iter().map(|v| (format!("master{i}"), v.clone())));
        }
        for (j, c) in self.out_ck.iter_mut().enumerate() {
            c.finish();
            violations.extend(c.violations.iter().map(|v| (format!("slave{j}"), v.clone())));
        }
        let mut sb: Vec<String> = self.masters.iter().enumerate().flat_map(|(i, m)| m.errors.iter().map(move |e| format!("master {i}: {e}"))).collect();
        if finished {
            // every master's shadow memory equals what the slaves hold in its windows
            for (i, m) in self.masters.iter().enumerate() {
                for w in &m.cfg.ranges {
                    let k = (w.lo / XbarSysCfg::SLAVE_SPAN) as usize;
                    if k >= self.slaves.len() {
                        continue; // the unmapped hole: nothing is stored there
                    }
                    if let Some(a) = (w.lo..w.hi).find(|&a| self.slaves[k].mem.read_byte(a) != m.shadow().read_byte(a)) {
                        sb.push(format!("master {i}: byte {a:#x} is {:#04x} in slave {k}, shadow {:#04x}", self.slaves[k].mem.read_byte(a), m.shadow().read_byte(a)));
                        break;
                    }
                }
            }
        }
        NetReport { cycles: self.cycles, finished, violations, net: self.net.violations.clone(), scoreboard: sb }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct HierCfg {
    pub data_bytes: usize,
    pub n_caches: usize,
    pub n_uncached: usize,
    pub n_hubs: usize,
    /// blocks per hub (coherence domain)
    pub lines_per_hub: usize,
    pub seed: u64,
    pub n_ops: u32,
    pub fwd_pct: u32,
    pub fault: Option<HierFault>,
    pub warm: u64,
    pub issue_pct: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierFault {
    Xbar(XbarFault),
    Hub(HubFault),
    Cache(CacheFault),
}

impl HierCfg {
    pub fn new(data_bytes: usize, n_caches: usize, n_uncached: usize, n_hubs: usize, lines_per_hub: usize, seed: u64) -> Self {
        HierCfg { data_bytes, n_caches, n_uncached, n_hubs, lines_per_hub, seed, n_ops: 300, fwd_pct: 0, fault: None, warm: 500, issue_pct: 30 }
    }
    pub fn n_agents(&self) -> usize {
        self.n_caches + self.n_uncached
    }
    pub fn n_lines(&self) -> usize {
        self.n_hubs * self.lines_per_hub
    }
}

pub struct HierSystem {
    pub cfg: HierCfg,
    pub caches: Vec<Cache>,
    pub masters: Vec<Master>,
    pub xbar: Xbar,
    pub hubs: Vec<Hub>,
    pub in_ck: Vec<Checker>,
    pub out_ck: Vec<Checker>,
    pub net: NetMon,
    pub golden: Golden,
    pub cycles: u64,
    armed: bool,
}

impl HierSystem {
    pub fn new(cfg: HierCfg) -> Self {
        let n = cfg.n_agents();
        let base = 0x8000_0000u64;
        let mut inner = TlCfg::new(Level::C, cfg.data_bytes);
        inner.source_bits = 4;
        inner.sink_bits = 3 + if cfg.n_hubs > 1 { usize::BITS - (cfg.n_hubs - 1).leading_zeros() } else { 0 };
        let map = (0..cfg.n_hubs).map(|h| AddrRange { lo: base + (h * cfg.lines_per_hub * LINE_BYTES) as u64, hi: base + ((h + 1) * cfg.lines_per_hub * LINE_BYTES) as u64, out: h }).collect();
        let mut xc = XbarCfg::new(inner.clone(), n, cfg.n_hubs, map);
        xc.seed = cfg.seed * 3 + 1;
        if let Some(HierFault::Xbar(f)) = cfg.fault {
            xc.fault = Some(f);
        }
        let outer = xc.outer();
        let golden = Golden::new(cfg.n_lines(), cfg.n_caches);
        let mixed = cfg.n_uncached > 0;
        let caches = (0..cfg.n_caches)
            .map(|i| {
                let mut c = CacheCfg::new(inner.clone(), i, cfg.n_lines());
                c.seed = cfg.seed * 31 + i as u64;
                c.n_ops = cfg.n_ops;
                c.issue_pct = cfg.issue_pct;
                if mixed {
                    c.words = (0, 4);
                    c.storeline_pct = 0;
                }
                if let Some(HierFault::Cache(f)) = cfg.fault {
                    c.fault = Some(f);
                }
                Cache::new(c, golden.clone())
            })
            .collect();
        let masters = (0..cfg.n_uncached)
            .map(|u| {
                let mut m = MasterCfg::new(inner.clone());
                m.seed = cfg.seed * 13 + 5 + u as u64;
                m.n_ops = cfg.n_ops;
                let (private, ro) = uncached_windows(base, cfg.n_lines(), u);
                m.ranges = private;
                m.ro = ro;
                m.ro_pct = 40;
                m.max_size = 4;
                m.max_out = 4;
                let mut mm = Master::new(m);
                mm.preload(&|a| init_byte(base, a));
                mm
            })
            .collect();
        let hubs = (0..cfg.n_hubs)
            .map(|h| {
                let mut hc = HubCfg::new(outer.clone(), 1, cfg.lines_per_hub);
                hc.seed = cfg.seed * 7 + 3 + h as u64;
                hc.base = base + (h * cfg.lines_per_hub * LINE_BYTES) as u64;
                hc.line_off = h * cfg.lines_per_hub;
                hc.agents_per_link = n;
                hc.agent_shift = inner.source_bits;
                hc.fwd_pct = cfg.fwd_pct;
                if let Some(HierFault::Hub(f)) = cfg.fault {
                    hc.fault = Some(f);
                }
                Hub::new(hc).with_golden(golden.clone())
            })
            .collect();
        let ck = |c: &TlCfg| {
            let mut c = c.clone();
            c.timeout = 8000;
            Checker::new(c)
        };
        HierSystem { in_ck: (0..n).map(|_| ck(&inner)).collect(), out_ck: (0..cfg.n_hubs).map(|_| ck(&outer)).collect(), net: NetMon::new(xc.clone()), xbar: Xbar::new(xc), caches, masters, hubs, golden, cycles: 0, armed: false, cfg }
    }

    pub fn step(&mut self, rst: bool) {
        let ms: Vec<MOut> = self.caches.iter().map(|c| c.out.clone()).chain(self.masters.iter().map(|m| m.out.clone())).collect();
        let ss: Vec<SOut> = self.hubs.iter().map(|h| h.outs[0].clone()).collect();
        let (xi, xo) = (self.xbar.ins.clone(), self.xbar.outs.clone());
        let ins: Vec<Link> = (0..ms.len()).map(|i| Link::of(&ms[i], &xi[i])).collect();
        let outs: Vec<Link> = (0..ss.len()).map(|j| Link::of(&xo[j], &ss[j])).collect();
        for (i, l) in ins.iter().enumerate() {
            self.in_ck[i].sample(rst, l, &TlXf::default());
        }
        for (j, l) in outs.iter().enumerate() {
            self.out_ck[j].sample(rst, l, &TlXf::default());
        }
        self.net.sample(rst, &ins, &outs);
        let nc = self.caches.len();
        for (i, c) in self.caches.iter_mut().enumerate() {
            c.clock(rst, &xi[i]);
        }
        for (u, m) in self.masters.iter_mut().enumerate() {
            m.clock(rst, &xi[nc + u]);
        }
        for (j, h) in self.hubs.iter_mut().enumerate() {
            h.clock(rst, std::slice::from_ref(&xo[j]));
        }
        self.xbar.clock(rst, &ms, &ss);
        self.cycles += 1;
        if !rst && !self.armed && self.cycles >= self.cfg.warm && self.cfg.fault.is_some() {
            self.armed = true;
            self.xbar.arm_fault();
            self.hubs.iter_mut().for_each(Hub::arm_fault);
            self.caches.iter_mut().for_each(Cache::arm_fault);
        }
    }

    pub fn done(&self) -> bool {
        self.caches.iter().all(Cache::done) && self.masters.iter().all(Master::done) && self.xbar.idle() && self.hubs.iter().all(Hub::idle)
    }

    pub fn fault_consumed(&self) -> bool {
        self.xbar.fault_done || self.hubs.iter().any(|h| h.fault_done) || self.caches.iter().any(|c| c.fault_done)
    }

    /// Per block: memory (no dirty copy) or the dirty copy equals the golden; every copy equals it; every hub's directory agrees with the clients.
    pub fn flush_check(&self) -> Vec<String> {
        let mut errs = Vec::new();
        let lph = self.cfg.lines_per_hub;
        for (h, hub) in self.hubs.iter().enumerate() {
            let range = h * lph..(h + 1) * lph;
            errs.extend(self.golden.flush_check_lines(range, &|l| hub.mem_line(l - h * lph), &|l, c| hub.dir_perm(l - h * lph, c)));
        }
        for line in 0..self.cfg.n_lines() {
            let g = self.golden.line(line);
            for (i, c) in self.caches.iter().enumerate() {
                if c.perm(line) >= Perm::B && c.line_data(line) != g {
                    errs.push(format!("client {i}: line {line} copy differs from the golden line at the end"));
                }
            }
            let dirty: Vec<usize> = (0..self.caches.len()).filter(|&i| self.caches[i].dirty(line)).collect();
            if dirty.len() > 1 || (dirty.len() == 1 && self.caches[dirty[0]].line_data(line) != g) {
                errs.push(format!("line {line}: dirty copies {dirty:?} differ from the golden line"));
            }
        }
        errs
    }

    pub fn run(&mut self, max_cycles: u64) -> NetReport {
        for _ in 0..100 {
            self.step(true);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(false);
            if self.done() {
                finished = true;
                break;
            }
        }
        for _ in 0..8 {
            self.step(false);
        }
        let mut violations = Vec::new();
        for (i, c) in self.in_ck.iter_mut().enumerate() {
            c.finish();
            violations.extend(c.violations.iter().map(|v| (format!("agent{i}"), v.clone())));
        }
        for (j, c) in self.out_ck.iter_mut().enumerate() {
            c.finish();
            violations.extend(c.violations.iter().map(|v| (format!("hub{j}"), v.clone())));
        }
        let mut sb: Vec<String> = self.caches.iter().flat_map(|c| c.errors.iter().cloned()).collect();
        sb.extend(self.masters.iter().enumerate().flat_map(|(u, m)| m.errors.iter().map(move |e| format!("uncached master {u}: {e}"))));
        sb.extend(self.hubs.iter().flat_map(|h| h.errors.iter().cloned()));
        if finished {
            sb.extend(self.flush_check());
        }
        NetReport { cycles: self.cycles, finished, violations, net: self.net.violations.clone(), scoreboard: sb }
    }
}
