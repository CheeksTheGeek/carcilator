// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per APB checker rule. Each scenario is a legal trace (`mutate = false`: zero violations) plus exactly one
//! mutation (`mutate = true`: must trigger the named rule). The catalogue gate compares `docs/ref/apb/rules.md` with the `Rule` enum
//! in both directions and prints its match counts.

#![allow(clippy::type_complexity, clippy::field_reassign_with_default)]

use amba::apb::*;

struct Tb {
    ck: Checker,
    m: ApbM,
    s: ApbS,
    x: ApbXf,
}

impl Tb {
    /// Reset for two cycles, then one idle cycle.
    fn new(cfg: ApbCfg) -> Tb {
        let mut t = Tb { ck: Checker::new(cfg), m: ApbM::default(), s: ApbS { pready: true, ..Default::default() }, x: ApbXf::default() };
        t.ck.sample(false, &t.m, &t.s, &t.x);
        t.ck.sample(false, &t.m, &t.s, &t.x);
        t.tick();
        t
    }
    fn tick(&mut self) {
        self.ck.sample(true, &self.m, &self.s, &self.x);
    }
    /// SETUP cycle of a transfer.
    fn setup(&mut self, write: bool, addr: u64, data: u32) {
        self.m.psel = true;
        self.m.penable = false;
        self.m.pwrite = write;
        self.m.paddr = addr;
        self.m.pwdata = if write { data } else { 0 };
        self.m.pstrb = if write && self.ck.cfg().has_strb() { 0xf } else { 0 };
        self.s.pready = false;
        self.tick();
    }
    /// ACCESS cycle with `PREADY` as given.
    fn access(&mut self, ready: bool) {
        self.m.penable = true;
        self.s.pready = ready;
        self.tick();
        if ready {
            self.end();
        }
    }
    fn end(&mut self) {
        self.m.psel = false;
        self.m.penable = false;
        self.s.pready = true;
        self.s.pslverr = false;
    }
    /// A full legal transfer with `waits` wait states.
    fn xfer(&mut self, write: bool, addr: u64, data: u32, waits: u32) {
        self.setup(write, addr, data);
        for _ in 0..waits {
            self.access(false);
        }
        self.access(true);
    }
}

type Scenario = fn(bool) -> Checker;

fn a3() -> ApbCfg {
    ApbCfg::new(Version::Apb3, 4)
}
fn a4() -> ApbCfg {
    ApbCfg::new(Version::Apb4, 4)
}
fn a5() -> ApbCfg {
    let mut c = ApbCfg::new(Version::Apb5, 4);
    c.wakeup = true;
    c.pnse = true;
    c.user_req_bits = 4;
    c.user_data_bits = 8;
    c.user_resp_bits = 2;
    c
}

/// SETUP then ACCESS (one wait state), applying `f` to the ACCESS cycle's signals when mutating.
fn changed(cfg: ApbCfg, write: bool, f: fn(&mut ApbM)) -> impl Fn(bool) -> Checker {
    move |m| {
        let mut t = Tb::new(cfg.clone());
        t.setup(write, 0x100, 0xdead_beef);
        if m {
            f(&mut t.m);
        }
        t.access(false);
        t.access(true);
        t.ck
    }
}

fn scenarios() -> Vec<(Rule, Scenario)> {
    use Rule::*;
    let mut v: Vec<(Rule, Scenario)> = Vec::new();
    v.push((ResetNotIdle, |m| {
        let mut ck = Checker::new(a4());
        let mut mm = ApbM::default();
        mm.psel = m;
        ck.sample(false, &mm, &ApbS::default(), &ApbXf::default());
        ck
    }));
    v.push((EnableWithoutSel, |m| {
        let mut t = Tb::new(a4());
        t.m.penable = m;
        t.tick();
        t.ck
    }));
    v.push((SetupNotOneCycle, |m| {
        let mut t = Tb::new(a4());
        t.setup(true, 0x10, 1);
        if m {
            t.tick(); // a second SETUP cycle
        }
        t.access(true);
        t.ck
    }));
    v.push((AccessNoSetup, |m| {
        let mut t = Tb::new(a4());
        if m {
            t.m.psel = true;
            t.m.pwrite = true;
            t.m.penable = true;
            t.s.pready = true;
            t.tick();
        } else {
            t.xfer(true, 0x10, 1, 0);
        }
        t.ck
    }));
    v.push((AccessAbandoned, |m| {
        let mut t = Tb::new(a3());
        t.setup(false, 0x10, 0);
        t.access(false);
        if m {
            t.m.psel = false;
            t.m.penable = false;
            t.s.pready = true;
            t.tick();
        } else {
            t.access(true);
        }
        t.ck
    }));
    v.push((PaddrChange, |m| changed(a4(), true, |x| x.paddr = 0x104)(m)));
    v.push((PwriteChange, |m| changed(a4(), true, |x| x.pwrite = false)(m)));
    v.push((PwdataChange, |m| changed(a4(), true, |x| x.pwdata ^= 1)(m)));
    v.push((PstrbChange, |m| changed(a4(), true, |x| x.pstrb = 0x3)(m)));
    v.push((PprotChange, |m| changed(a4(), true, |x| x.pprot = 5)(m)));
    v.push((PauserChange, |m| changed(a5(), true, |x| x.pauser = 7)(m)));
    v.push((PwuserChange, |m| changed(a5(), true, |x| x.pwuser = 7)(m)));
    v.push((WakeupDropped, |m| {
        let mut t = Tb::new(a5());
        t.m.pwakeup = true;
        t.setup(true, 0x10, 1);
        if m {
            t.m.pwakeup = false;
        }
        t.access(true);
        t.ck
    }));
    v.push((PstrbOnRead, |m| {
        let mut t = Tb::new(a4());
        t.setup(false, 0x10, 0);
        t.m.pstrb = u8::from(m);
        t.access(true);
        t.ck
    }));
    v.push((DataWidth, |m| {
        let mut ck = Checker::new(ApbCfg::new(Version::Apb4, if m { 3 } else { 4 }));
        ck.sample(false, &ApbM::default(), &ApbS::default(), &ApbXf::default());
        ck
    }));
    v.push((FeatureVersion, |m| {
        let mut c = a4();
        c.wakeup = m;
        let mut ck = Checker::new(c);
        ck.sample(false, &ApbM::default(), &ApbS::default(), &ApbXf::default());
        ck
    }));
    v.push((PnseNeedsPprot, |m| {
        let mut c = a5();
        c.pprot = !m;
        let mut ck = Checker::new(c);
        ck.sample(false, &ApbM::default(), &ApbS::default(), &ApbXf::default());
        ck
    }));
    v.push((XSel, |m| {
        let mut t = Tb::new(a4());
        t.x.sel = m;
        t.tick();
        t.ck
    }));
    v.push((XReady, |m| {
        let mut t = Tb::new(a4());
        t.setup(true, 0x10, 1);
        t.x.ready = m;
        t.access(true);
        t.ck
    }));
    v.push((XCtl, |m| {
        let mut t = Tb::new(a4());
        t.x.ctl = m;
        t.setup(true, 0x10, 1);
        t.x.ctl = false;
        t.access(true);
        t.ck
    }));
    v.push((XRdata, |m| {
        let mut t = Tb::new(a4());
        t.setup(false, 0x10, 0);
        t.x.rdata = m;
        t.access(true);
        t.ck
    }));
    v.push((XErr, |m| {
        let mut t = Tb::new(a4());
        t.setup(false, 0x10, 0);
        t.x.err = m;
        t.access(true);
        t.ck
    }));
    v.push((Timeout, |m| {
        let mut c = a4();
        c.timeout = 10;
        let mut t = Tb::new(c);
        t.setup(true, 0x10, 1);
        for _ in 0..(if m { 12 } else { 5 }) {
            t.access(false);
        }
        t.access(true);
        t.ck
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::new(a4());
        if m {
            t.setup(true, 0x10, 1);
        } else {
            t.xfer(true, 0x10, 1, 0);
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

/// Parse a rules.md: (checked rows as (ID, Name), not-checkable rows as (ID, shortest cell length)).
pub fn parse_catalogue(path: &str) -> (Vec<(String, String)>, Vec<(String, usize)>) {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut rows = Vec::new();
    let mut nc = Vec::new();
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
    (rows, nc)
}

#[test]
fn catalogue_matches_checker() {
    let (rows, nc) = parse_catalogue(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/apb/rules.md"));
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/apb/rules.md and the apb::Rule enum disagree (id, name)");
    assert!(!rows.is_empty() && nc.len() >= 8);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("apb catalogue: {} checked rules matched against {} Rule variants, {} not-checkable rows", rows.len(), Rule::all().count(), nc.len());
}

/// Report-site test (site-level mutation run, tools/mutate/run.sh): RST-1 is also reported at the first edge that samples PRESETn HIGH.
#[test]
fn site_psel_high_at_the_first_edge_after_reset() {
    let mut ck = Checker::new(a4());
    let idle = ApbM::default();
    let s = ApbS { pready: true, ..Default::default() };
    ck.sample(false, &idle, &s, &ApbXf::default());
    let m = ApbM { psel: true, ..Default::default() };
    ck.sample(true, &m, &s, &ApbXf::default());
    assert!(ck.violations.iter().any(|v| v.rule == Rule::ResetNotIdle && v.msg.contains("first edge after reset")), "{:?}", ck.violations);
    // the same trace with PSEL LOW at that edge is clean
    let mut ck = Checker::new(a4());
    ck.sample(false, &idle, &s, &ApbXf::default());
    ck.sample(true, &idle, &s, &ApbXf::default());
    assert!(ck.violations.is_empty(), "{:?}", ck.violations);
}

/// An ACCESS phase longer than `timeout` cycles is reported on the (timeout + 1)-th wait and not before.
#[test]
fn site_access_watchdog_fires_on_exactly_the_cycle_after_the_limit() {
    let fired = |waits: u32| {
        let mut c = a4();
        c.timeout = 10;
        let mut t = Tb::new(c);
        t.setup(true, 0x10, 1);
        for _ in 0..waits {
            t.access(false);
        }
        t.ck.fired(Rule::Timeout)
    };
    assert!(!fired(10), "reported at the limit itself");
    assert!(fired(11), "not reported one cycle after the limit");
}
