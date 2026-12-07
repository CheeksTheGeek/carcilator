// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per AHB checker rule. Each scenario is a legal trace (`mutate = false`: zero violations) plus exactly one
//! mutation (`mutate = true`: must trigger the named rule). The catalogue gate compares `docs/ref/ahb/rules.md` with the `Rule` enum
//! in both directions and prints its match counts.

#![allow(clippy::type_complexity, clippy::field_reassign_with_default)]

use amba::ahb::check::{Checker, Rule};
use amba::ahb::*;

struct Tb {
    ck: Checker,
    m: AhbM,
    s: AhbS,
    x: AhbXf,
}

const W: u8 = 2; // word

impl Tb {
    /// Reset for two cycles, then one idle cycle. The bus is 4 bytes wide.
    fn new(cfg: AhbCfg) -> Tb {
        let bus = cfg.data_bytes;
        let mut t = Tb { ck: Checker::new(cfg), m: AhbM { hwdata: vec![0; bus], hsize: W, hprot: 3, hwstrb: 0xf, ..Default::default() }, s: AhbS { hrdata: vec![0; bus], ..Default::default() }, x: AhbXf::default() };
        t.ck.sample(false, &t.m, &t.s, &t.x);
        t.ck.sample(false, &t.m, &t.s, &t.x);
        t.tick();
        t
    }
    fn tick(&mut self) {
        self.ck.sample(true, &self.m, &self.s, &self.x);
    }
    /// One cycle presenting `(trans, addr)` with the current control signals.
    fn cyc(&mut self, trans: u8, addr: u64) {
        self.m.htrans = trans;
        self.m.haddr = addr;
        self.tick();
    }
    fn ctl(&mut self, write: bool, size: u8, burst: u8) {
        self.m.hwrite = write;
        self.m.hsize = size;
        self.m.hburst = burst;
    }
    /// A zero-wait SINGLE then IDLE.
    fn single(&mut self, addr: u64, write: bool) {
        self.ctl(write, W, SINGLE);
        self.cyc(NONSEQ, addr);
        self.cyc(IDLE, 0);
    }
    /// A zero-wait burst of `n` beats (NONSEQ then SEQ), then IDLE.
    fn burst(&mut self, kind: u8, size: u8, start: u64, n: u32, write: bool) {
        self.ctl(write, size, kind);
        let mut a = start;
        for i in 0..n {
            self.cyc(if i == 0 { NONSEQ } else { SEQ }, a);
            a = amba::ahb::addr::next_addr(a, size, kind);
        }
        self.cyc(IDLE, 0);
    }
    /// One wait cycle: presents `(trans, addr)` with HREADY LOW, then restores HREADY.
    fn wait(&mut self, trans: u8, addr: u64) {
        self.s.hready = false;
        self.cyc(trans, addr);
        self.s.hready = true;
    }
}

type Scenario = fn(bool) -> Checker;

fn lite() -> AhbCfg {
    AhbCfg::lite(4)
}
fn a5() -> AhbCfg {
    AhbCfg::ahb5(4)
}

/// INCR4 words from 0x100: NONSEQ, SEQ, then (mutated: `f`) a changed SEQ control signal.
fn ctl_change(cfg: AhbCfg, f: fn(&mut AhbM)) -> impl Fn(bool) -> Checker {
    move |m| {
        let mut t = Tb::new(cfg.clone());
        t.ctl(true, W, INCR4);
        t.cyc(NONSEQ, 0x100);
        if m {
            f(&mut t.m);
        }
        t.cyc(SEQ, 0x104);
        t.cyc(SEQ, 0x108);
        t.cyc(SEQ, 0x10c);
        t.cyc(IDLE, 0);
        t.ck
    }
}

fn scenarios() -> Vec<(Rule, Scenario)> {
    use Rule::*;
    let mut v: Vec<(Rule, Scenario)> = Vec::new();
    v.push((TransNotIdleInReset, |m| {
        let mut ck = Checker::new(lite());
        let mut mm = AhbM::default();
        mm.htrans = if m { NONSEQ } else { IDLE };
        ck.sample(false, &mm, &AhbS::default(), &AhbXf::default());
        ck
    }));
    v.push((ReadyLowInReset, |m| {
        let mut ck = Checker::new(lite());
        let mut s = AhbS::default();
        s.hready = !m;
        ck.sample(false, &AhbM::default(), &s, &AhbXf::default());
        ck
    }));
    v.push((SeqOutsideBurst, |m| {
        let mut t = Tb::new(lite());
        if m {
            t.cyc(SEQ, 0x100);
        } else {
            t.single(0x100, false);
        }
        t.ck
    }));
    v.push((BusyOutsideBurst, |m| {
        let mut t = Tb::new(lite());
        if m {
            t.cyc(BUSY, 0x100);
        } else {
            t.ctl(false, W, INCR4);
            t.cyc(NONSEQ, 0x100);
            t.cyc(BUSY, 0x104);
            t.cyc(SEQ, 0x104);
            t.cyc(SEQ, 0x108);
            t.cyc(SEQ, 0x10c);
            t.cyc(IDLE, 0);
        }
        t.ck
    }));
    v.push((FixedBurstEarlyEnd, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, INCR4);
        t.cyc(NONSEQ, 0x100);
        t.cyc(SEQ, 0x104);
        if m {
            t.cyc(IDLE, 0);
        } else {
            t.cyc(SEQ, 0x108);
            t.cyc(SEQ, 0x10c);
            t.cyc(IDLE, 0);
        }
        t.ck
    }));
    v.push((WriteChange, |m| ctl_change(lite(), |x| x.hwrite = false)(m)));
    v.push((SizeChange, |m| ctl_change(lite(), |x| x.hsize = 1)(m)));
    v.push((BurstChange, |m| ctl_change(lite(), |x| x.hburst = INCR8)(m)));
    v.push((ProtChange, |m| ctl_change(lite(), |x| x.hprot = 5)(m)));
    v.push((NonsecChange, |m| ctl_change(a5(), |x| x.hnonsec = true)(m)));
    v.push((SeqAddress, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, WRAP4);
        t.cyc(NONSEQ, 0x38);
        t.cyc(SEQ, 0x3c);
        t.cyc(SEQ, if m { 0x40 } else { 0x30 });
        t.cyc(SEQ, 0x34);
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((BusyAddress, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, INCR4);
        t.cyc(NONSEQ, 0x100);
        t.cyc(BUSY, if m { 0x108 } else { 0x104 });
        t.cyc(SEQ, 0x104);
        t.cyc(SEQ, 0x108);
        t.cyc(SEQ, 0x10c);
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((Unaligned, |m| {
        let mut t = Tb::new(lite());
        t.single(if m { 0x101 } else { 0x100 }, false);
        t.ck
    }));
    v.push((SizeExceedsBus, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, if m { 3 } else { 2 }, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((Cross1K, |m| {
        let mut t = Tb::new(lite());
        t.burst(INCR4, W, if m { 0x3f8 } else { 0x3f0 }, 4, false);
        t.ck
    }));
    v.push((HprotInvalid, |m| {
        let mut t = Tb::new(a5());
        t.m.hprot = if m { 0x0f } else { 0x0b };
        t.single(0x100, false);
        t.ck
    }));
    v.push((WaitTransChange, |m| {
        let mut t = Tb::new(lite());
        t.single(0x100, false); // NONSEQ, IDLE
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x200); // accepted at the next edge; its data phase is the wait below
        t.wait(IDLE, 0x300);
        t.wait(if m { SEQ } else { NONSEQ }, 0x400);
        t.cyc(NONSEQ, 0x400);
        t.ck
    }));
    v.push((WaitAddrChange, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.wait(NONSEQ, 0x200);
        t.cyc(NONSEQ, if m { 0x300 } else { 0x200 });
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((WaitCtlChange, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.wait(NONSEQ, 0x200);
        t.m.hwrite = m;
        t.cyc(NONSEQ, 0x200);
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((WdataUnstable, |m| {
        let mut t = Tb::new(lite());
        t.ctl(true, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.m.hwdata = vec![1, 2, 3, 4];
        t.wait(IDLE, 0);
        if m {
            t.m.hwdata = vec![1, 2, 3, 5];
        }
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((ErrorSingleCycle, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.s.hresp = true;
        if !m {
            t.s.hready = false;
            t.cyc(IDLE, 0);
            t.s.hready = true;
        }
        t.cyc(IDLE, 0);
        t.s.hresp = false;
        t.ck
    }));
    v.push((ErrorIncomplete, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.s.hresp = true;
        t.s.hready = false;
        t.cyc(IDLE, 0);
        t.s.hready = true;
        t.s.hresp = !m;
        t.cyc(IDLE, 0);
        t.s.hresp = false;
        t.ck
    }));
    v.push((IdleBusyResponse, |m| {
        let mut t = Tb::new(lite());
        t.s.hready = !m;
        t.cyc(IDLE, 0);
        t.s.hready = true;
        t.ck
    }));
    v.push((ExclBurstType, |m| {
        let mut t = Tb::new(a5());
        t.m.hexcl = true;
        t.ctl(false, W, if m { INCR4 } else { SINGLE });
        t.cyc(NONSEQ, 0x100);
        t.m.hexcl = false;
        t.m.hburst = SINGLE;
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((ExclMultiBeat, |m| {
        let mut t = Tb::new(a5());
        t.m.hexcl = true;
        t.ctl(false, W, INCR);
        t.cyc(NONSEQ, 0x100);
        t.m.hexcl = false;
        if m {
            t.cyc(SEQ, 0x104);
        }
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((ExclAlign, |m| {
        let mut t = Tb::new(a5());
        t.m.hexcl = true;
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, if m { 0x102 } else { 0x100 });
        t.m.hexcl = false;
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((ExclOutstanding, |m| {
        let mut t = Tb::new(a5());
        t.m.hexcl = true;
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        if m {
            t.cyc(NONSEQ, 0x100);
            t.m.hexcl = false;
            t.cyc(IDLE, 0);
        } else {
            t.m.hexcl = false;
            t.cyc(IDLE, 0);
            t.m.hexcl = true;
            t.cyc(NONSEQ, 0x100);
            t.m.hexcl = false;
            t.cyc(IDLE, 0);
        }
        t.ck
    }));
    v.push((ExokayNotReady, |m| {
        let mut t = Tb::new(a5());
        t.m.hexcl = true;
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.m.hexcl = false;
        t.s.hexokay = true;
        if m {
            t.wait(IDLE, 0);
        }
        t.cyc(IDLE, 0);
        t.s.hexokay = false;
        t.ck
    }));
    v.push((ExokayNonExcl, |m| {
        let mut t = Tb::new(a5());
        t.m.hexcl = !m;
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.m.hexcl = false;
        t.s.hexokay = true;
        t.cyc(IDLE, 0);
        t.s.hexokay = false;
        t.ck
    }));
    v.push((ExokayWithError, |m| {
        let mut t = Tb::new(a5());
        t.m.hexcl = true;
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.m.hexcl = false;
        t.s.hresp = true;
        t.s.hready = false;
        t.s.hexokay = m;
        t.cyc(IDLE, 0);
        t.s.hready = true;
        t.s.hexokay = false;
        t.cyc(IDLE, 0);
        t.s.hresp = false;
        t.ck
    }));
    v.push((ExokayNoReservation, |m| {
        let mut t = Tb::new(a5());
        let excl = |t: &mut Tb, write: bool, okay: bool| {
            t.m.hexcl = true;
            t.ctl(write, W, SINGLE);
            t.cyc(NONSEQ, 0x100);
            t.m.hexcl = false;
            t.s.hexokay = okay;
            t.cyc(IDLE, 0);
            t.s.hexokay = false;
            t.cyc(IDLE, 0);
        };
        if !m {
            excl(&mut t, false, true);
        }
        excl(&mut t, true, true);
        t.ck
    }));
    v.push((LockedRegion, |m| {
        let mut cfg = lite();
        cfg.regions = vec![(0, 0x400), (0x400, 0x800)];
        let mut t = Tb::new(cfg);
        t.m.hmastlock = true;
        t.single(0x100, false);
        t.m.hmastlock = true;
        t.ctl(true, W, SINGLE);
        t.cyc(NONSEQ, if m { 0x500 } else { 0x104 });
        t.m.hmastlock = false;
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((LockedMasterChange, |m| {
        let mut t = Tb::new(a5());
        t.m.hmastlock = true;
        t.m.hmaster = 1;
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.m.hmaster = if m { 2 } else { 1 };
        t.ctl(true, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.m.hmastlock = false;
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((XTrans, |m| {
        let mut t = Tb::new(lite());
        t.x.trans = m;
        t.tick();
        t.ck
    }));
    v.push((XAddr, |m| {
        let mut t = Tb::new(lite());
        t.x.addr = m;
        t.tick();
        t.ck
    }));
    v.push((XReady, |m| {
        let mut t = Tb::new(lite());
        t.x.ready = m;
        t.tick();
        t.ck
    }));
    v.push((XResp, |m| {
        let mut t = Tb::new(lite());
        t.x.resp = m;
        t.tick();
        t.ck
    }));
    v.push((XCtl, |m| {
        let mut t = Tb::new(lite());
        t.x.ctl = m;
        t.single(0x100, false);
        t.ck
    }));
    v.push((XWdata, |m| {
        let mut t = Tb::new(lite());
        t.ctl(true, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.x.wdata = m;
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((XRdata, |m| {
        let mut t = Tb::new(lite());
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        t.x.rdata = m;
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((CfgDataWidth, |m| {
        let mut ck = Checker::new(AhbCfg::lite(if m { 3 } else { 4 }));
        ck.sample(false, &AhbM::default(), &AhbS::default(), &AhbXf::default());
        ck
    }));
    v.push((Timeout, |m| {
        let mut c = lite();
        c.timeout = 10;
        let mut t = Tb::new(c);
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        for _ in 0..(if m { 12 } else { 5 }) {
            t.wait(IDLE, 0);
        }
        t.cyc(IDLE, 0);
        t.ck
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::new(lite());
        if m {
            t.ctl(false, W, SINGLE);
            t.cyc(NONSEQ, 0x100);
        } else {
            t.single(0x100, false);
        }
        t.ck.finish();
        t.ck
    }));
    v
}

#[test]
fn every_rule_has_a_clean_trace_and_a_triggering_mutation() {
    let sc = scenarios();
    for (rule, f) in &sc {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" | "));
        let dirty = f(true);
        assert!(dirty.fired(*rule), "{rule:?} ({}): mutation did not trigger it; got {:?}", rule.id(), dirty.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
}

#[test]
fn scenario_table_covers_every_rule_exactly_once() {
    let sc = scenarios();
    let mut seen = std::collections::HashSet::new();
    for (r, _) in &sc {
        assert!(seen.insert(*r), "{r:?} has two scenarios");
    }
    for r in Rule::all() {
        assert!(seen.contains(&r), "{r:?} has no negative scenario");
    }
    assert_eq!(seen.len(), Rule::all().count());
}

#[test]
fn rule_ids_are_unique_and_cited() {
    let mut ids = std::collections::HashSet::new();
    for r in Rule::all() {
        assert!(ids.insert(r.id()), "duplicate id {}", r.id());
        assert!(!r.cite().is_empty() && r.id() != "?");
    }
}

#[test]
fn catalogue_matches_checker() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/ahb/rules.md");
    let text = std::fs::read_to_string(path).expect("docs/ref/ahb/rules.md");
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut nc: Vec<(String, usize)> = Vec::new();
    for line in text.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 5 {
            continue;
        }
        let id = cells[1];
        let is_id = id.split_once('-').is_some_and(|(p, n)| !p.is_empty() && p.chars().all(|c| c.is_ascii_uppercase()) && n.parse::<u32>().is_ok());
        if !is_id {
            continue;
        }
        if id.starts_with("NC-") {
            nc.push((id.to_string(), cells[2].len().min(cells[4].len())));
        } else {
            rows.push((id.to_string(), cells[2].to_string()));
        }
    }
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/ahb/rules.md and the ahb::Rule enum disagree (id, name)");
    assert!(!rows.is_empty() && nc.len() >= 10);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("ahb catalogue: {} checked rules matched against {} Rule variants, {} not-checkable rows", rows.len(), Rule::all().count(), nc.len());
}

/// Report-site tests: a rule reported from several places must be caught at each of them (site-level mutation run, tools/mutate/run.sh).
fn said(ck: &Checker, rule: Rule, text: &str) -> bool {
    ck.violations.iter().any(|v| v.rule == rule && v.msg.contains(text))
}

#[test]
fn site_incr_burst_crosses_1k_on_a_seq_beat() {
    let mut t = Tb::new(lite());
    t.ctl(false, W, INCR);
    t.cyc(NONSEQ, 0x3fc);
    t.cyc(SEQ, 0x400);
    t.cyc(IDLE, 0);
    assert!(said(&t.ck, Rule::Cross1K, "reached 0x400, across a 1KB boundary"), "{:?}", t.ck.violations);
}

#[test]
fn site_busy_in_an_exclusive_transfer() {
    let mut t = Tb::new(a5());
    t.m.hexcl = true;
    t.ctl(false, W, INCR);
    t.cyc(NONSEQ, 0x100);
    t.m.hexcl = false;
    t.cyc(BUSY, 0x104);
    t.cyc(IDLE, 0);
    assert!(said(&t.ck, Rule::ExclMultiBeat, "BUSY in an exclusive transfer"), "{:?}", t.ck.violations);
}

#[test]
fn site_fixed_burst_abandoned_by_nonseq() {
    let mut t = Tb::new(lite());
    t.ctl(false, W, INCR4);
    t.cyc(NONSEQ, 0x100);
    t.cyc(SEQ, 0x104);
    t.cyc(NONSEQ, 0x200);
    t.cyc(IDLE, 0);
    assert!(said(&t.ck, Rule::FixedBurstEarlyEnd, "abandoned after 2 of 4 beats by NONSEQ"), "{:?}", t.ck.violations);
}

#[test]
fn site_fixed_burst_unfinished_at_the_end() {
    let mut t = Tb::new(lite());
    t.ctl(false, W, INCR4);
    t.cyc(NONSEQ, 0x100);
    t.cyc(SEQ, 0x104);
    t.cyc(BUSY, 0x108);
    t.cyc(BUSY, 0x108);
    t.ck.finish();
    assert!(said(&t.ck, Rule::OutstandingAtEnd, "fixed-length burst is unfinished"), "{:?}", t.ck.violations);
}

#[test]
fn site_unaligned_seq_beat() {
    let mut t = Tb::new(lite());
    t.ctl(false, W, INCR4);
    t.cyc(NONSEQ, 0x100);
    t.cyc(SEQ, 0x105);
    t.cyc(IDLE, 0);
    assert!(t.ck.violations.iter().any(|v| v.rule == Rule::Unaligned && v.msg.ends_with("0x105 is not aligned")), "{:?}", t.ck.violations);
}

/// HREADY LOW for more than `timeout` cycles is reported on the (timeout + 1)-th cycle and not before.
#[test]
fn watchdog_fires_on_exactly_the_cycle_after_the_limit() {
    let first = |waits: u32| {
        let mut c = lite();
        c.timeout = 10;
        let mut t = Tb::new(c);
        t.ctl(false, W, SINGLE);
        t.cyc(NONSEQ, 0x100);
        for _ in 0..waits {
            t.wait(IDLE, 0);
        }
        t.ck.fired(Rule::Timeout)
    };
    assert!(!first(10), "reported at the limit itself");
    assert!(first(11), "not reported one cycle after the limit");
}

#[test]
fn data_bus_of_128_bytes_is_the_widest_and_256_is_not_allowed() {
    let t = Tb::new(AhbCfg::lite(128));
    assert!(!t.ck.fired(Rule::CfgDataWidth), "{:?}", t.ck.violations);
    let t = Tb::new(AhbCfg::lite(256));
    assert!(t.ck.fired(Rule::CfgDataWidth), "{:?}", t.ck.violations);
}

#[test]
fn size_wider_than_a_one_byte_ahb_bus_is_flagged() {
    let mut t = Tb::new(AhbCfg::lite(1));
    t.ctl(false, 0, SINGLE);
    t.cyc(NONSEQ, 0x100);
    t.cyc(IDLE, 0);
    assert!(!t.ck.fired(Rule::SizeExceedsBus), "{:?}", t.ck.violations);
    let mut t = Tb::new(AhbCfg::lite(1));
    t.ctl(false, 1, SINGLE);
    t.cyc(NONSEQ, 0x100);
    t.cyc(IDLE, 0);
    assert!(said(&t.ck, Rule::SizeExceedsBus, "exceeds the 1-byte bus"), "{:?}", t.ck.violations);
}
