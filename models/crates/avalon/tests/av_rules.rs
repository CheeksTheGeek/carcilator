// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per Avalon checker rule (Avalon-MM, Avalon-ST, interrupts). Each scenario is a legal trace (`mutate = false`: zero
//! violations) plus exactly one mutation (`mutate = true`: must trigger the named rule). The catalogue gate compares
//! `docs/ref/avalon/rules.md` with the three `Rule` enums in both directions and prints its match counts.

#![allow(clippy::type_complexity, clippy::field_reassign_with_default)]

mod common;

use avalon::credit::{self, CrCfg, CrSnk, CrSrc, CrXf};
use avalon::irq;
use avalon::mm::{self, AvM, AvS, AvXf, AvmCfg};
use avalon::st::{self, StCfg, StSrc, StXf};

// ---------------------------------------------------------------------------------------------------------------------
// Avalon-MM

struct Tb {
    ck: mm::Checker,
    m: AvM,
    s: AvS,
    x: AvXf,
}

fn base() -> AvmCfg {
    let mut c = AvmCfg::new(4);
    c.burst_bits = 5;
    c.wrv = true;
    c.response = true;
    c.lock = true;
    c.constant_burst = true;
    c.max_pending_reads = 2;
    c.max_pending_writes = 2;
    c
}

impl Tb {
    fn new(cfg: AvmCfg) -> Tb {
        let mut t = Tb { ck: mm::Checker::new(cfg), m: AvM { burstcount: 1, byteenable: 0xf, writedata: vec![0; 4], ..Default::default() }, s: AvS { readdata: vec![0; 4], ..Default::default() }, x: AvXf::default() };
        t.ck.sample(false, &t.m, &t.s, &t.x);
        t.tick();
        t
    }
    fn tick(&mut self) {
        self.ck.sample(true, &self.m, &self.s, &self.x);
        self.s.readdatavalid = false;
        self.s.writeresponsevalid = false;
    }
    fn idle(&mut self) {
        self.m.read = false;
        self.m.write = false;
        self.m.beginbursttransfer = false;
        self.tick();
    }
    fn read(&mut self, addr: u64, n: u32) {
        self.m.read = true;
        self.m.write = false;
        self.m.address = addr;
        self.m.burstcount = n;
        self.s.waitrequest = false;
        self.tick();
        self.m.read = false;
    }
    fn write(&mut self, addr: u64, n: u32) {
        self.m.write = true;
        self.m.read = false;
        self.m.address = addr;
        self.m.burstcount = n;
        self.s.waitrequest = false;
        self.tick();
        self.m.write = false;
    }
    fn rdv(&mut self) {
        self.s.readdatavalid = true;
        self.tick();
    }
    fn wrv(&mut self) {
        self.s.writeresponsevalid = true;
        self.tick();
    }
}

type MmScenario = fn(bool) -> mm::Checker;

fn mm_scenarios() -> Vec<(mm::Rule, MmScenario)> {
    use mm::Rule::*;
    let mut v: Vec<(mm::Rule, MmScenario)> = Vec::new();
    v.push((ReadAndWrite, |m| {
        let mut t = Tb::new(base());
        t.m.read = true;
        t.m.write = m;
        t.tick();
        t.ck
    }));
    v.push((HoldChange, |m| {
        let mut t = Tb::new(base());
        t.m.read = true;
        t.m.address = 8;
        t.s.waitrequest = true;
        t.tick();
        if m {
            t.m.address = 9;
        }
        t.s.waitrequest = false;
        t.tick();
        t.ck
    }));
    v.push((CmdDropped, |m| {
        let mut t = Tb::new(base());
        t.m.read = true;
        t.s.waitrequest = true;
        t.tick();
        t.m.read = !m;
        t.s.waitrequest = false;
        t.tick();
        t.ck
    }));
    v.push((AllowanceExceeded, |m| {
        let mut c = base();
        c.allowance = 1;
        let mut t = Tb::new(c);
        t.m.write = true;
        t.s.waitrequest = true;
        t.tick(); // command 1 of the run: allowed
        t.m.write = m; // command 2 of the run: not allowed
        t.tick();
        t.ck
    }));
    v.push((ByteenableGap, |m| {
        let mut t = Tb::new(base());
        t.m.byteenable = if m { 0b1011 } else { 0b0110 };
        t.write(1, 1);
        t.ck
    }));
    v.push((BurstcountZero, |m| {
        let mut t = Tb::new(base());
        t.write(1, if m { 0 } else { 1 });
        t.ck
    }));
    v.push((BurstcountTooLarge, |m| {
        let mut t = Tb::new(base());
        t.read(1, if m { 17 } else { 16 });
        t.ck
    }));
    v.push((BurstFieldsChange, |m| {
        let mut t = Tb::new(base());
        t.write(4, 2);
        t.m.write = true;
        t.m.address = if m { 5 } else { 4 };
        t.tick();
        t.ck
    }));
    v.push((ReadInsideWriteBurst, |m| {
        let mut t = Tb::new(base());
        t.write(4, 2);
        if m {
            t.read(4, 1);
        } else {
            t.write(4, 2);
        }
        t.ck
    }));
    v.push((BurstBoundary, |m| {
        let mut c = base();
        c.burst_boundary = true;
        let mut t = Tb::new(c);
        t.read(if m { 0x24 } else { 0x20 }, 4);
        t.ck
    }));
    v.push((BeginBurstMisplaced, |m| {
        let mut c = base();
        c.beginburst = true;
        let mut t = Tb::new(c);
        t.m.beginbursttransfer = true;
        t.write(4, 2);
        t.m.beginbursttransfer = m;
        t.write(4, 2);
        t.ck
    }));
    v.push((BeginBurstMissing, |m| {
        let mut c = base();
        c.beginburst = true;
        let mut t = Tb::new(c);
        t.m.beginbursttransfer = !m;
        t.read(4, 4);
        t.ck
    }));
    v.push((ReadDataValidExcess, |m| {
        let mut t = Tb::new(base());
        if !m {
            t.read(1, 1);
            t.idle();
        }
        t.rdv();
        t.ck
    }));
    v.push((ReadTooEarly, |m| {
        let mut t = Tb::new(base());
        t.m.read = true;
        t.m.address = 2;
        t.s.waitrequest = false;
        t.s.readdatavalid = m; // in the cycle of the command itself
        t.tick();
        t.m.read = false;
        if !m {
            t.rdv();
        }
        t.ck
    }));
    v.push((PendingReadsExceeded, |m| {
        let mut t = Tb::new(base());
        t.read(1, 1);
        t.read(2, 1);
        if m {
            t.read(3, 1);
        }
        t.ck
    }));
    v.push((WriteRespExcess, |m| {
        let mut t = Tb::new(base());
        if !m {
            t.write(1, 1);
            t.idle();
        }
        t.wrv();
        t.ck
    }));
    v.push((WriteRespTooEarly, |m| {
        let mut t = Tb::new(base());
        t.m.write = true;
        t.s.waitrequest = false;
        t.s.writeresponsevalid = m;
        t.tick();
        t.m.write = false;
        if !m {
            t.wrv();
        }
        t.ck
    }));
    v.push((PendingWritesExceeded, |m| {
        let mut t = Tb::new(base());
        t.write(1, 1);
        t.write(2, 1);
        if m {
            t.write(3, 1);
        }
        t.ck
    }));
    v.push((ResponseSameCycle, |m| {
        let mut t = Tb::new(base());
        t.read(1, 1);
        t.write(2, 1);
        t.idle();
        if m {
            t.s.readdatavalid = true;
            t.s.writeresponsevalid = true;
            t.tick();
        } else {
            t.rdv();
            t.wrv();
        }
        t.ck
    }));
    v.push((ReservedResponse, |m| {
        let mut t = Tb::new(base());
        t.read(1, 1);
        t.idle();
        t.s.response = u8::from(m);
        t.rdv();
        t.ck
    }));
    v.push((LockIdle, |m| {
        let mut t = Tb::new(base());
        t.m.lock = m;
        t.idle();
        t.ck
    }));
    v.push((LockNotReleased, |m| {
        let mut t = Tb::new(base());
        t.m.lock = true;
        t.read(1, 1);
        t.idle();
        t.rdv();
        t.m.lock = m; // the final command of the sequence keeps lock asserted
        t.write(1, 1);
        t.m.lock = false;
        t.wrv();
        t.ck.finish();
        t.ck
    }));
    v.push((BurstNeedsPipeline, |m| {
        let mut c = base();
        c.rdv = !m;
        let mut t = Tb::new(c);
        t.idle();
        t.ck
    }));
    v.push((SignalNotConfigured, |m| {
        let mut c = base();
        c.burst_bits = 0;
        c.rdv = !m;
        c.read_latency = 2;
        let mut t = Tb::new(c);
        t.s.readdatavalid = m;
        t.tick();
        t.ck
    }));
    v.push((XCtl, |m| {
        let mut t = Tb::new(base());
        t.x.read = m;
        t.tick();
        t.ck
    }));
    v.push((XWait, |m| {
        let mut t = Tb::new(base());
        t.m.read = true;
        t.x.waitrequest = m;
        t.tick();
        t.ck
    }));
    v.push((XResp, |m| {
        let mut t = Tb::new(base());
        t.read(1, 1);
        t.idle();
        t.x.rdv = m;
        t.rdv();
        t.ck
    }));
    v.push((Timeout, |m| {
        let mut c = base();
        c.timeout = 10;
        let mut t = Tb::new(c);
        t.m.read = true;
        t.s.waitrequest = true;
        for _ in 0..(if m { 12 } else { 5 }) {
            t.tick();
        }
        t.s.waitrequest = false;
        t.tick();
        t.ck
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::new(base());
        t.read(1, 1);
        if !m {
            t.idle();
            t.rdv();
        }
        t.ck.finish();
        t.ck
    }));
    v
}

// ---------------------------------------------------------------------------------------------------------------------
// Avalon-ST

struct StTb {
    ck: st::Checker,
    m: StSrc,
    x: StXf,
}

impl StTb {
    fn new(cfg: StCfg) -> StTb {
        let n = cfg.symbols;
        let mut t = StTb { ck: st::Checker::new(cfg), m: StSrc { data: vec![0; n], ..Default::default() }, x: StXf::default() };
        t.ck.sample(false, false, &t.m, &t.x);
        t
    }
    fn tick(&mut self, ready: bool) {
        self.ck.sample(true, ready, &self.m, &self.x);
    }
    fn beat(&mut self, ready: bool, sop: bool, eop: bool) {
        self.m.valid = true;
        self.m.sop = sop;
        self.m.eop = eop;
        self.tick(ready);
        self.m.valid = false;
    }
}

type StScenario = fn(bool) -> st::Checker;

fn st_scenarios() -> Vec<(st::Rule, StScenario)> {
    use st::Rule::*;
    let mut v: Vec<(st::Rule, StScenario)> = Vec::new();
    v.push((ValidNotReadyCycle, |m| {
        let mut c = StCfg::new(4);
        c.ready_latency = 1;
        c.ready_allowance = 1;
        let mut t = StTb::new(c);
        if m {
            t.beat(false, true, true); // valid with no ready one cycle earlier
        } else {
            t.tick(true);
            t.beat(false, true, true); // ready was asserted a cycle ago
        }
        t.ck
    }));
    v.push((SopInPacket, |m| {
        let mut t = StTb::new(StCfg::new(4));
        t.beat(true, true, false);
        t.beat(true, m, true);
        t.ck
    }));
    v.push((DataOutsidePacket, |m| {
        let mut t = StTb::new(StCfg::new(4));
        t.beat(true, !m, true);
        t.ck
    }));
    v.push((EmptyTooLarge, |m| {
        let mut t = StTb::new(StCfg::new(4));
        t.m.empty = if m { 4 } else { 3 };
        t.beat(true, true, true);
        t.ck
    }));
    v.push((ChannelRange, |m| {
        let mut c = StCfg::new(4);
        c.max_channel = 3;
        c.channel_bits = 2;
        let mut t = StTb::new(c);
        t.m.channel = if m { 4 } else { 3 };
        t.beat(true, true, true);
        t.ck
    }));
    v.push((ReadyLatencyAllowance, |m| {
        let mut c = StCfg::new(4);
        c.ready_latency = 2;
        c.ready_allowance = if m { 1 } else { 2 };
        let mut t = StTb::new(c);
        t.tick(true);
        t.ck
    }));
    v.push((ReadyParams, |m| {
        let mut c = StCfg::new(4);
        c.ready_latency = if m { 9 } else { 8 };
        c.ready_allowance = 9;
        c.ready_allowance = if m { 9 } else { 8 };
        let mut t = StTb::new(c);
        t.tick(true);
        t.ck
    }));
    v.push((XValid, |m| {
        let mut t = StTb::new(StCfg::new(4));
        t.x.valid = m;
        t.tick(true);
        t.ck
    }));
    v.push((XReady, |m| {
        let mut t = StTb::new(StCfg::new(4));
        t.x.ready = m;
        t.tick(true);
        t.ck
    }));
    v.push((XPayload, |m| {
        let mut t = StTb::new(StCfg::new(4));
        t.x.payload = m;
        t.beat(true, true, true);
        t.ck
    }));
    v.push((Timeout, |m| {
        let mut c = StCfg::new(4);
        c.timeout = 10;
        let mut t = StTb::new(c);
        t.m.valid = true;
        t.m.sop = true;
        t.m.eop = true;
        for _ in 0..(if m { 12 } else { 5 }) {
            t.tick(false);
        }
        t.tick(true);
        t.ck
    }));
    v.push((PacketOpenAtEnd, |m| {
        let mut t = StTb::new(StCfg::new(4));
        t.beat(true, true, !m);
        t.ck.finish();
        t.ck
    }));
    v
}

// ---------------------------------------------------------------------------------------------------------------------
// interrupts

fn irq_scenarios() -> Vec<(irq::Rule, fn(bool) -> irq::Checker)> {
    use irq::Rule::*;
    let v: Vec<(irq::Rule, fn(bool) -> irq::Checker)> = vec![
        (IrqDropped, |m| {
            let mut ck = irq::Checker::new(4);
            ck.sample(false, 0, 0, false);
            ck.sample(true, 0b0010, 0, false);
            ck.sample(true, 0b0010, if m { 0 } else { 0b0010 }, false);
            ck.sample(true, 0, 0, false);
            ck
        }),
        (XIrq, |m| {
            let mut ck = irq::Checker::new(4);
            ck.sample(false, 0, 0, false);
            ck.sample(true, 0, 0, m);
            ck
        }),
    ];
    v
}

// ---------------------------------------------------------------------------------------------------------------------
// Avalon-ST credit interface

fn credit_scenarios() -> Vec<(credit::Rule, fn(bool) -> credit::Checker)> {
    use credit::Rule::*;
    fn beat() -> CrSrc {
        CrSrc { beat: st::StSrc { valid: true, data: vec![0; 4], sop: true, eop: true, ..Default::default() }, return_credit: false }
    }
    fn upd(c: u32) -> CrSnk {
        CrSnk { update: true, credit: c }
    }
    let idle = CrSrc { beat: st::StSrc { data: vec![0; 4], ..Default::default() }, return_credit: false };
    let _ = &idle;
    let v: Vec<(credit::Rule, fn(bool) -> credit::Checker)> = vec![
        (ValidWithoutCredit, |m| {
            let mut ck = credit::Checker::new(CrCfg::new(4, 8));
            let x = CrXf::default();
            ck.sample(false, &CrSrc::default(), &CrSnk::default(), &x);
            // clean: the credit arrives in cycle 1, the beat follows in cycle 2; mutation: the beat is in the cycle of the update
            ck.sample(true, &if m { beat() } else { CrSrc::default() }, &upd(2), &x);
            ck.sample(true, &beat(), &CrSnk::default(), &x);
            ck
        }),
        (CreditOverflow, |m| {
            let mut ck = credit::Checker::new(CrCfg::new(4, 3));
            let x = CrXf::default();
            ck.sample(false, &CrSrc::default(), &CrSnk::default(), &x);
            ck.sample(true, &CrSrc::default(), &upd(3), &x);
            // a second update with nothing used: 3 + 1 > 3 (mutation) or after one beat (clean)
            ck.sample(true, &if m { CrSrc::default() } else { beat() }, &CrSnk::default(), &x);
            ck.sample(true, &CrSrc::default(), &upd(1), &x);
            ck
        }),
        (UpdateWithData, |m| {
            let mut ck = credit::Checker::new(CrCfg::new(4, 2));
            let x = CrXf::default();
            ck.sample(false, &CrSrc::default(), &CrSnk::default(), &x);
            ck.sample(true, &CrSrc::default(), &upd(2), &x);
            // all maxCredit credits are outstanding and a beat arrives: an update in that cycle is forbidden (a one-credit update would also
            // be legal arithmetic, so the rule is the restriction itself)
            ck.sample(true, &beat(), &if m { upd(1) } else { CrSnk::default() }, &x);
            ck
        }),
        (ReturnWithoutCredit, |m| {
            let mut ck = credit::Checker::new(CrCfg::new(4, 4));
            let x = CrXf::default();
            ck.sample(false, &CrSrc::default(), &CrSnk::default(), &x);
            if !m {
                ck.sample(true, &CrSrc::default(), &upd(2), &x);
            }
            ck.sample(true, &CrSrc { return_credit: true, ..Default::default() }, &CrSnk::default(), &x);
            ck
        }),
        (CreditRange, |m| {
            let mut ck = credit::Checker::new(CrCfg::new(4, 8));
            let x = CrXf::default();
            ck.sample(false, &CrSrc::default(), &CrSnk::default(), &x);
            ck.sample(true, &CrSrc::default(), &upd(if m { 9 } else { 8 }), &x);
            ck
        }),
        (XUnknown, |m| {
            let mut ck = credit::Checker::new(CrCfg::new(4, 8));
            ck.sample(false, &CrSrc::default(), &CrSnk::default(), &CrXf::default());
            ck.sample(true, &CrSrc::default(), &CrSnk::default(), &CrXf { update: m, ..Default::default() });
            ck
        }),
        (Timeout, |m| {
            let mut cfg = CrCfg::new(4, 8);
            cfg.timeout = 10;
            let mut ck = credit::Checker::new(cfg);
            ck.sample(false, &CrSrc::default(), &CrSnk::default(), &CrXf::default());
            for _ in 0..(if m { 12 } else { 5 }) {
                ck.sample(true, &CrSrc::default(), &CrSnk::default(), &CrXf::default());
            }
            ck
        }),
    ];
    v
}

#[test]
fn every_rule_has_a_clean_trace_and_a_triggering_mutation() {
    for (rule, f) in &credit_scenarios() {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" | "));
        let dirty = f(true);
        assert!(dirty.fired(*rule), "{rule:?} ({}): mutation did not trigger it; got {:?}", rule.id(), dirty.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
    for (rule, f) in &mm_scenarios() {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" | "));
        let dirty = f(true);
        assert!(dirty.fired(*rule), "{rule:?} ({}): mutation did not trigger it; got {:?}", rule.id(), dirty.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
    for (rule, f) in &st_scenarios() {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" | "));
        let dirty = f(true);
        assert!(dirty.fired(*rule), "{rule:?} ({}): mutation did not trigger it; got {:?}", rule.id(), dirty.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
    for (rule, f) in &irq_scenarios() {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {:?}", clean.violations);
        assert!(f(true).fired(*rule), "{rule:?}: mutation did not trigger it");
    }
}

#[test]
fn scenario_tables_cover_every_rule_exactly_once() {
    let mut seen = std::collections::HashSet::new();
    for (r, _) in &mm_scenarios() {
        assert!(seen.insert(r.id()), "{r:?} has two scenarios");
    }
    for r in mm::Rule::all() {
        assert!(seen.contains(r.id()), "{r:?} has no negative scenario");
    }
    let mut seen = std::collections::HashSet::new();
    for (r, _) in &st_scenarios() {
        assert!(seen.insert(r.id()), "{r:?} has two scenarios");
    }
    for r in st::Rule::all() {
        assert!(seen.contains(r.id()), "{r:?} has no negative scenario");
    }
    let ids: Vec<_> = credit_scenarios().iter().map(|(r, _)| r.id()).collect();
    for r in credit::Rule::all() {
        assert!(ids.contains(&r.id()), "{r:?} has no negative scenario");
    }
    let ids: Vec<_> = irq_scenarios().iter().map(|(r, _)| r.id()).collect();
    for r in irq::Rule::all() {
        assert!(ids.contains(&r.id()), "{r:?} has no negative scenario");
    }
}

#[test]
fn rule_ids_are_unique_and_cited() {
    let mut ids = std::collections::HashSet::new();
    let all: Vec<(&str, &str)> = mm::Rule::all().map(|r| (r.id(), r.cite())).chain(st::Rule::all().map(|r| (r.id(), r.cite()))).chain(irq::Rule::all().map(|r| (r.id(), r.cite()))).chain(credit::Rule::all().map(|r| (r.id(), r.cite()))).collect();
    for (id, cite) in all {
        assert!(ids.insert(id), "duplicate id {id}");
        assert!(!cite.is_empty() && id != "?");
    }
}

#[test]
fn catalogue_matches_checkers() {
    let (rows, nc) = common::parse_catalogue(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/avalon/rules.md"));
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = mm::Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).chain(st::Rule::all().map(|r| (r.id().to_string(), format!("{r:?}")))).chain(irq::Rule::all().map(|r| (r.id().to_string(), format!("{r:?}")))).chain(credit::Rule::all().map(|r| (r.id().to_string(), format!("{r:?}")))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/avalon/rules.md and the Rule enums disagree (id, name)");
    assert!(!rows.is_empty() && nc.len() >= 8);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("avalon catalogue: {} checked rules matched against {} Rule variants (MM {}, ST {}, IRQ {}), {} not-checkable rows", rows.len(), b.len(), mm::Rule::all().count(), st::Rule::all().count(), irq::Rule::all().count(), nc.len());
}

// ---- limits (`lit:` mutants of tools/mutate/run.sh: each limit is offset by one and a test must notice)

/// First tick (1-based) at which a Timeout is reported, or None within `max` ticks.
fn mm_first_timeout(n: u32, max: u32) -> Option<u32> {
    let mut c = base();
    c.timeout = n;
    let mut t = Tb::new(c);
    t.m.read = true;
    t.s.waitrequest = true;
    for k in 1..=max {
        t.tick();
        if t.ck.fired(mm::Rule::Timeout) {
            return Some(k);
        }
    }
    None
}

fn st_first_timeout(n: u32, max: u32) -> Option<u32> {
    let mut c = StCfg::new(4);
    c.timeout = n;
    let mut t = StTb::new(c);
    t.m.valid = true;
    t.m.sop = true;
    t.m.eop = true;
    for k in 1..=max {
        t.tick(false);
        if t.ck.fired(st::Rule::Timeout) {
            return Some(k);
        }
    }
    None
}

fn cr_first_timeout(n: u32, max: u32) -> Option<u32> {
    let mut cfg = CrCfg::new(4, 8);
    cfg.timeout = n;
    let mut ck = credit::Checker::new(cfg);
    ck.sample(false, &CrSrc::default(), &CrSnk::default(), &CrXf::default());
    for k in 1..=max {
        ck.sample(true, &CrSrc::default(), &CrSnk::default(), &CrXf::default());
        if ck.fired(credit::Rule::Timeout) {
            return Some(k);
        }
    }
    None
}

#[test]
fn timeouts_are_reported_at_exactly_the_documented_cycle() {
    for n in [3u32, 10] {
        // MM SYS-1 / ST SSYS-1: "more than `timeout` cycles": the stall counter counts every tick of the held command / valid, so the tick
        // after the limit (`timeout` + 1) is the first reported
        assert_eq!(mm_first_timeout(n, n + 5), Some(n + 1), "MM timeout {n}");
        assert_eq!(st_first_timeout(n, n + 5), Some(n + 1), "ST timeout {n}");
        // CR CSYS-1: "no data and no update for `timeout` cycles": reported on the `timeout`-th idle cycle
        assert_eq!(cr_first_timeout(n, n + 5), Some(n), "CR timeout {n}");
    }
}

#[test]
fn beginbursttransfer_is_required_from_burstcount_two_up() {
    for (burstcount, bad) in [(1u32, false), (2, true), (3, true)] {
        let mut c = base();
        c.beginburst = true;
        let mut t = Tb::new(c);
        t.read(0x20, burstcount);
        assert_eq!(t.ck.fired(mm::Rule::BeginBurstMissing), bad, "burstcount {burstcount}: {:?}", t.ck.violations);
    }
}

#[test]
fn burst_boundary_applies_from_burstcount_two_up() {
    // AV: a burst (burstcount > 1) starts on a maxBurst-word boundary (maxBurst 16 here); a single word may be anywhere
    for (burstcount, bad) in [(1u32, false), (2, true), (4, true)] {
        let mut c = base();
        c.burst_boundary = true;
        let mut t = Tb::new(c);
        t.read(0x21, burstcount);
        assert_eq!(t.ck.fired(mm::Rule::BurstBoundary), bad, "burstcount {burstcount}: {:?}", t.ck.violations);
    }
}

#[test]
fn st_ready_allowance_window_is_exactly_the_configured_length() {
    // readyLatency 0, readyAllowance 2: after ready has been up, valid may be transferred for two cycles with ready LOW, the third is no transfer
    let mut c = StCfg::new(4);
    c.ready_allowance = 2;
    let mut t = StTb::new(c);
    t.tick(true);
    t.m.valid = true;
    t.m.sop = true;
    t.m.eop = true;
    let before = t.ck.stats.transfers;
    t.tick(false);
    assert_eq!(t.ck.stats.transfers, before + 1, "allowance cycle 1");
    t.tick(false);
    assert_eq!(t.ck.stats.transfers, before + 2, "allowance cycle 2");
    t.tick(false);
    assert_eq!(t.ck.stats.transfers, before + 2, "the third cycle with ready LOW is no transfer");
    // readyLatency 1, readyAllowance 2: valid with ready LOW is legal for two cycles after the ready cycle, then not
    let mut c = StCfg::new(4);
    c.ready_latency = 1;
    c.ready_allowance = 2;
    let mut t = StTb::new(c);
    t.tick(true);
    t.tick(false);
    t.m.valid = true;
    t.m.sop = true;
    t.m.eop = true;
    for _ in 0..2 {
        t.tick(false);
        assert!(!t.ck.fired(st::Rule::ValidNotReadyCycle), "{:?}", t.ck.violations);
    }
    t.tick(false);
    assert!(t.ck.fired(st::Rule::ValidNotReadyCycle), "{:?}", t.ck.violations);
}

// ---- second report sites of rules whose scenario above reaches another site (found by tools/mutate/run.sh: the site was never reached)

#[test]
fn writeresponsevalid_without_the_signal_is_a_configuration_violation() {
    let mut c = base();
    c.wrv = false;
    let mut t = Tb::new(c);
    t.s.writeresponsevalid = true;
    t.tick();
    let got: Vec<_> = t.ck.violations.iter().map(|v| v.rule).collect();
    assert_eq!(got, vec![mm::Rule::SignalNotConfigured], "{:?}", t.ck.violations);
}
