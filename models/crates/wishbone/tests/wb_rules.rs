// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per Wishbone checker rule. Each scenario is a legal trace (`mutate = false`: zero violations) plus exactly one
//! mutation (`mutate = true`: must trigger the named rule). The catalogue gate compares `docs/ref/wishbone/rules.md` with the `Rule` enum
//! in both directions and prints its match counts.

#![allow(clippy::type_complexity, clippy::field_reassign_with_default)]

mod common;

use wishbone::check::*;
use wishbone::*;

struct Tb {
    ck: Checker,
    m: WbM,
    s: WbS,
    x: WbXf,
}

impl Tb {
    /// Reset for two cycles, then one idle cycle.
    fn new(cfg: WbCfg) -> Tb {
        let mut t = Tb { ck: Checker::new(cfg), m: WbM::default(), s: WbS::default(), x: WbXf::default() };
        t.ck.sample(true, &t.m, &t.s, &t.x);
        t.ck.sample(true, &t.m, &t.s, &t.x);
        t.tick();
        t
    }
    fn tick(&mut self) {
        self.ck.sample(false, &self.m, &self.s, &self.x);
    }
    /// present a request (CYC, STB) with the given fields; no response
    fn req(&mut self, we: bool, adr: u64, cti: u8) {
        self.m.cyc = true;
        self.m.stb = true;
        self.m.we = we;
        self.m.adr = adr;
        self.m.sel = 0xf;
        self.m.dat = if we { 0x1234 } else { 0 };
        self.m.cti = cti;
        self.s.ack = false;
        self.s.err = false;
        self.s.rty = false;
        self.s.stall = false;
    }
    /// terminate with ACK in this cycle
    fn ack(&mut self) {
        self.s.ack = true;
        self.tick();
        self.s.ack = false;
    }
    /// one standard-mode beat: a wait cycle and the acknowledge
    fn beat(&mut self, we: bool, adr: u64, cti: u8) {
        self.req(we, adr, cti);
        self.tick();
        self.ack();
    }
    fn end_cycle(&mut self) {
        self.m.cyc = false;
        self.m.stb = false;
        self.s = WbS::default();
        self.tick();
    }
}

type Scenario = fn(bool) -> Checker;

fn c4() -> WbCfg {
    WbCfg::new(4)
}
fn p4() -> WbCfg {
    let mut c = WbCfg::new(4);
    c.pipelined = true;
    c
}

fn scenarios() -> Vec<(Rule, Scenario)> {
    use Rule::*;
    let mut v: Vec<(Rule, Scenario)> = Vec::new();
    v.push((ResetNotNegated, |m| {
        let mut ck = Checker::new(c4());
        let mut mm = WbM::default();
        ck.sample(true, &mm, &WbS::default(), &WbXf::default());
        mm.cyc = m;
        ck.sample(true, &mm, &WbS::default(), &WbXf::default());
        ck
    }));
    v.push((StbWithoutCyc, |m| {
        let mut t = Tb::new(c4());
        t.req(false, 1, 0);
        t.m.cyc = !m;
        t.tick();
        t.ck
    }));
    v.push((CycDroppedEarly, |m| {
        let mut t = Tb::new(c4());
        t.req(false, 1, 0);
        t.tick();
        if m {
            t.end_cycle();
        } else {
            t.ack();
        }
        t.ck
    }));
    v.push((StbDroppedEarly, |m| {
        let mut t = Tb::new(c4());
        t.req(true, 1, 0);
        t.tick();
        if m {
            t.m.stb = false;
            t.tick();
        } else {
            t.ack();
        }
        t.ck
    }));
    v.push((RequestChange, |m| {
        let mut t = Tb::new(c4());
        t.req(true, 1, 0);
        t.tick();
        if m {
            t.m.adr = 2;
        }
        t.ack();
        t.ck
    }));
    v.push((MultipleTerm, |m| {
        let mut t = Tb::new(c4());
        t.req(false, 1, 0);
        t.s.ack = true;
        t.s.err = m;
        t.tick();
        t.ck
    }));
    v.push((TermWithoutStb, |m| {
        let mut t = Tb::new(c4());
        t.m.cyc = true;
        t.s.ack = m;
        t.tick();
        t.ck
    }));
    v.push((UnsupportedTerm, |m| {
        let mut c = c4();
        c.err = false;
        let mut t = Tb::new(c);
        t.req(false, 1, 0);
        t.s.err = m;
        t.s.ack = !m;
        t.tick();
        t.ck
    }));
    v.push((CycDropOutstanding, |m| {
        let mut t = Tb::new(p4());
        t.req(false, 1, 0);
        t.tick(); // accepted
        t.m.stb = false;
        if m {
            t.end_cycle();
        } else {
            t.s.ack = true;
            t.tick();
            t.s.ack = false;
            t.end_cycle();
        }
        t.ck
    }));
    v.push((AckWithoutRequest, |m| {
        let mut t = Tb::new(p4());
        t.m.cyc = true;
        t.s.ack = m;
        t.tick();
        t.ck
    }));
    v.push((ReservedCti, |m| {
        let mut t = Tb::new(c4());
        t.beat(false, 1, if m { 3 } else { CTI_EOB });
        t.ck
    }));
    v.push((ConstBurstBreak, |m| {
        let mut t = Tb::new(c4());
        t.beat(true, 5, CTI_CONST);
        t.beat(true, if m { 6 } else { 5 }, CTI_EOB);
        t.ck
    }));
    v.push((IncBurstBreak, |m| {
        let mut t = Tb::new(c4());
        t.beat(false, 5, CTI_INC);
        t.beat(false, if m { 9 } else { 6 }, CTI_EOB);
        t.ck
    }));
    v.push((BurstNotEnded, |m| {
        let mut t = Tb::new(c4());
        t.beat(false, 5, CTI_CONST);
        if !m {
            t.beat(false, 5, CTI_EOB);
        }
        t.end_cycle();
        t.ck
    }));
    v.push((BteChange, |m| {
        let mut t = Tb::new(c4());
        t.m.bte = 1;
        t.beat(false, 4, CTI_INC);
        t.m.bte = if m { 2 } else { 1 };
        t.beat(false, 5, CTI_INC);
        t.beat(false, 6, CTI_EOB);
        t.ck
    }));
    v.push((CycleTagChange, |m| {
        let mut c = c4();
        c.tgc_bits = 2;
        let mut t = Tb::new(c);
        t.m.tgc = 1;
        t.beat(false, 1, 0);
        if m {
            t.m.tgc = 2;
        }
        t.beat(false, 2, 0);
        t.ck
    }));
    v.push((DataWidth, |m| {
        let mut t = Tb::new(WbCfg::new(if m { 3 } else { 4 }));
        t.beat(false, 1, 0);
        t.ck
    }));
    v.push((BteNeedsCti, |m| {
        let mut c = c4();
        c.cti = false;
        let mut t = Tb::new(c);
        t.m.bte = u8::from(m);
        t.beat(false, 1, 0);
        t.ck
    }));
    v.push((XCycStb, |m| {
        let mut t = Tb::new(c4());
        t.x.stb = m;
        t.tick();
        t.ck
    }));
    v.push((XCtl, |m| {
        let mut t = Tb::new(c4());
        t.req(true, 1, 0);
        t.x.ctl = m;
        t.tick();
        t.x.ctl = false;
        t.ack();
        t.ck
    }));
    v.push((XTerm, |m| {
        let mut t = Tb::new(c4());
        t.req(false, 1, 0);
        t.x.term = m;
        t.tick();
        t.x.term = false;
        t.ack();
        t.ck
    }));
    v.push((XRdat, |m| {
        let mut t = Tb::new(c4());
        t.req(false, 1, 0);
        t.tick();
        t.x.rdat = m;
        t.ack();
        t.ck
    }));
    v.push((XStall, |m| {
        let mut t = Tb::new(p4());
        t.req(false, 1, 0);
        t.x.stall = m;
        t.tick();
        t.x.stall = false;
        t.m.stb = false;
        t.s.ack = true;
        t.tick();
        t.ck
    }));
    v.push((Timeout, |m| {
        let mut c = c4();
        c.timeout = 10;
        let mut t = Tb::new(c);
        t.req(false, 1, 0);
        for _ in 0..(if m { 12 } else { 5 }) {
            t.tick();
        }
        t.ack();
        t.ck
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::new(c4());
        if m {
            t.req(false, 1, 0);
            t.tick();
        } else {
            t.beat(false, 1, 0);
            t.end_cycle();
        }
        t.ck.finish();
        t.ck
    }));
    v.push((LockWithoutCyc, |m| {
        let mut t = Tb::new(c4());
        t.m.lock = true;
        t.m.cyc = true;
        t.m.stb = false;
        t.tick();
        if m {
            t.m.cyc = false;
            t.tick();
        }
        t.ck
    }));
    v.push((LockInterrupted, |m| {
        // master 0 holds LOCK_O in a started cycle; master 1 waits. The grant stays with master 0 (clean) or moves to master 1 (mutation).
        let mut ck = Checker::new(c4());
        let req = |lock: bool| WbM { cyc: true, stb: true, adr: 0x10, sel: 0xf, lock, ..Default::default() };
        let waiting = WbM { cyc: true, stb: true, adr: 0x20, sel: 0xf, ..Default::default() };
        let ms = [req(true), waiting.clone()];
        let idle = [WbS::default(), WbS::default()];
        for step in 0..3 {
            let g: u32 = if m && step == 2 { 0b10 } else { 0b01 };
            let sl = if g == 0b01 { ms[0].clone() } else { ms[1].clone() };
            ck.sample_ic(&IcSample { masters: &ms, to_masters: &idle, slaves: &[sl], grant: &[g], shared: true });
        }
        ck
    }));
    v.push((TermToNonOwner, |m| {
        let mut ck = Checker::new(c4());
        let ms = [WbM { cyc: true, stb: true, adr: 0x10, sel: 0xf, ..Default::default() }, WbM { cyc: true, stb: true, adr: 0x20, sel: 0xf, ..Default::default() }];
        let to = [WbS { ack: true, ..Default::default() }, WbS { ack: m, ..Default::default() }];
        ck.sample_ic(&IcSample { masters: &ms, to_masters: &to, slaves: &[ms[0].clone()], grant: &[0b01], shared: true });
        ck
    }));
    v.push((RouteMismatch, |m| {
        let mut ck = Checker::new(c4());
        let ms = [WbM { cyc: true, stb: true, we: true, adr: 0x10, sel: 0xf, dat: 7, ..Default::default() }, WbM::default()];
        let mut sl = ms[0].clone();
        if m {
            sl.adr ^= 1;
        }
        ck.sample_ic(&IcSample { masters: &ms, to_masters: &[WbS::default(), WbS::default()], slaves: &[sl], grant: &[0b01], shared: true });
        ck
    }));
    v.push((GrantNotExclusive, |m| {
        let mut ck = Checker::new(c4());
        let ms = [WbM { cyc: true, stb: true, adr: 0x10, sel: 0xf, ..Default::default() }, WbM { cyc: true, stb: true, adr: 0x20, sel: 0xf, ..Default::default() }];
        let g = if m { 0b11 } else { 0b01 };
        ck.sample_ic(&IcSample { masters: &ms, to_masters: &[WbS::default(), WbS::default()], slaves: &[ms[0].clone()], grant: &[g], shared: true });
        ck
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
    let (rows, nc) = common::parse_catalogue(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/wishbone/rules.md"));
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/wishbone/rules.md and the check::Rule enum disagree (id, name)");
    assert!(!rows.is_empty() && nc.len() >= 8);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("wishbone catalogue: {} checked rules matched against {} Rule variants, {} not-checkable rows", rows.len(), Rule::all().count(), nc.len());
}

// ---- pipelined mode variants of the shared held-request rules

#[test]
fn pipelined_stall_holds_the_request() {
    for (mutate, rule) in [(false, None), (true, Some(Rule::RequestChange))] {
        let mut t = Tb::new(p4());
        t.req(true, 1, 0);
        t.s.stall = true;
        t.tick();
        if mutate {
            t.m.dat = 0x99;
        }
        t.s.stall = false;
        t.tick(); // accepted
        t.m.stb = false;
        t.s.ack = true;
        t.tick();
        t.s.ack = false;
        t.end_cycle();
        match rule {
            None => assert!(t.ck.violations.is_empty(), "{:?}", t.ck.violations),
            Some(r) => assert!(t.ck.fired(r)),
        }
    }
}

#[test]
fn pipelined_stb_dropped_while_stalled() {
    let mut t = Tb::new(p4());
    t.req(false, 1, 0);
    t.s.stall = true;
    t.tick();
    t.m.stb = false;
    t.tick();
    assert!(t.ck.fired(Rule::StbDroppedEarly));
}

#[test]
fn anticipated_ack_is_legal_inside_a_burst_only() {
    let mut t = Tb::new(c4());
    t.beat(false, 5, CTI_INC);
    // the Master pauses (STB LOW) while the Slave's acknowledge for the next beat is up
    t.m.stb = false;
    t.s.ack = true;
    t.tick();
    t.tick();
    t.req(false, 6, CTI_EOB);
    t.s.ack = true;
    t.tick();
    t.s.ack = false;
    t.end_cycle();
    assert!(t.ck.violations.is_empty(), "{:?}", t.ck.violations);
    assert!(t.ck.stats.anticipated >= 2);
}

#[test]
fn wrap_addresses() {
    assert_eq!((4..8).map(|a| next_adr(a, 1)).collect::<Vec<_>>(), vec![5, 6, 7, 4]);
    assert_eq!(next_adr(7, 2), 0);
    assert_eq!(next_adr(15, 3), 0);
    assert_eq!(next_adr(15, 0), 16);
}

// ---- report sites of a rule that the one-per-rule scenario table above does not reach (found by tools/mutate/run.sh: site never reached;
// docs/ref/wishbone/mutation-report.md). Each test has a clean twin (no violation at all) and the mutation (exactly that rule).

fn rules_of(ck: &Checker) -> Vec<Rule> {
    ck.violations.iter().map(|v| v.rule).collect()
}

#[test]
fn reset_not_negated_at_the_first_edge_after_reset() {
    for mutate in [false, true] {
        let mut ck = Checker::new(c4());
        let idle = WbM::default();
        ck.sample(true, &idle, &WbS::default(), &WbXf::default());
        ck.sample(true, &idle, &WbS::default(), &WbXf::default());
        let m = WbM { cyc: mutate, stb: mutate, adr: 1, sel: 0xf, ..Default::default() };
        ck.sample(false, &m, &WbS::default(), &WbXf::default());
        assert_eq!(rules_of(&ck), if mutate { vec![Rule::ResetNotNegated] } else { vec![] }, "{:?}", ck.violations);
    }
}

#[test]
fn burst_type_must_continue_with_its_own_type_or_end() {
    // RULE 4.30: a constant burst beat is followed by CONST or EOB, an incrementing one by INC or EOB
    for (first, next, bad) in [(CTI_CONST, CTI_CONST, false), (CTI_CONST, CTI_INC, true), (CTI_INC, CTI_CONST, true), (CTI_INC, CTI_INC, false)] {
        let mut t = Tb::new(c4());
        t.beat(false, 5, first);
        t.beat(false, if first == CTI_INC { 6 } else { 5 }, next);
        assert_eq!(t.ck.fired(Rule::BurstNotEnded), bad, "CTI {first} then {next}: {:?}", t.ck.violations);
    }
}

fn ic(ck: &mut Checker, ms: &[WbM], slaves: &[WbM], grant: &[u32], shared: bool) {
    let idle: Vec<WbS> = ms.iter().map(|_| WbS::default()).collect();
    ck.sample_ic(&IcSample { masters: ms, to_masters: &idle, slaves, grant, shared });
}

#[test]
fn shared_bus_grants_every_slave_to_the_same_master() {
    // ARB-4, second clause: two slaves, one master each on a shared bus
    let ms = [WbM { cyc: true, stb: true, adr: 0x10, sel: 0xf, ..Default::default() }, WbM { cyc: true, stb: true, adr: 0x20, sel: 0xf, ..Default::default() }];
    let sl = [ms[0].clone(), ms[1].clone()];
    let mut clean = Checker::new(c4());
    ic(&mut clean, &ms, &[ms[0].clone(), ms[0].clone()], &[0b01, 0b01], true);
    assert!(clean.violations.is_empty(), "{:?}", clean.violations);
    let mut bad = Checker::new(c4());
    ic(&mut bad, &ms, &sl, &[0b01, 0b10], true);
    assert!(bad.fired(Rule::GrantNotExclusive), "{:?}", bad.violations);
    // a crossbar may grant different masters to different slaves
    let mut xbar = Checker::new(c4());
    ic(&mut xbar, &ms, &sl, &[0b01, 0b10], false);
    assert!(!xbar.fired(Rule::GrantNotExclusive), "{:?}", xbar.violations);
}

#[test]
fn slave_sees_cyc_only_from_a_granted_master() {
    // ARB-3, first clause: CYC at a slave that no master is granted to
    let ms = [WbM { cyc: true, stb: true, adr: 0x10, sel: 0xf, ..Default::default() }, WbM::default()];
    let mut clean = Checker::new(c4());
    ic(&mut clean, &ms, &[ms[0].clone()], &[0b01], true);
    assert!(clean.violations.is_empty(), "{:?}", clean.violations);
    let mut bad = Checker::new(c4());
    ic(&mut bad, &ms, &[ms[0].clone()], &[0], true);
    assert!(bad.fired(Rule::RouteMismatch), "{:?}", bad.violations);
}

// ---- limits (`lit:` mutants: each is offset by one)

#[test]
fn timeout_fires_on_the_cycle_after_the_limit_and_not_before() {
    // SYS-1: `timeout` cycles without progress are tolerated, the next one is reported
    for n in [3u32, 10] {
        for waits in [n - 1, n, n + 1, n + 2] {
            let mut c = c4();
            c.timeout = n;
            let mut t = Tb::new(c);
            t.req(false, 1, 0);
            for _ in 0..waits {
                t.tick();
            }
            assert_eq!(t.ck.fired(Rule::Timeout), waits > n, "timeout {n}, {waits} stalled cycles: {:?}", t.ck.violations);
        }
    }
}

#[test]
fn reserved_cti_encodings_are_exactly_011_to_110() {
    for cti in 0..8u8 {
        let mut c = c4();
        c.cti = true;
        let mut t = Tb::new(c);
        t.beat(false, 1, cti);
        assert_eq!(t.ck.fired(Rule::ReservedCti), (3..=6).contains(&cti), "CTI {cti}");
    }
}

#[test]
fn only_the_first_reset_sample_may_show_the_drive_of_the_cycle_before() {
    // RST-1: the first sample with RST_I asserted shows the registers of the cycle that ends at the reset edge; from the second on CYC / STB are negated
    for (drive_in_first, drive_in_second, bad) in [(true, false, false), (false, true, true), (true, true, true), (false, false, false)] {
        let mut ck = Checker::new(c4());
        let busy = WbM { cyc: true, stb: true, adr: 1, sel: 0xf, ..Default::default() };
        let idle = WbM::default();
        ck.sample(true, if drive_in_first { &busy } else { &idle }, &WbS::default(), &WbXf::default());
        ck.sample(true, if drive_in_second { &busy } else { &idle }, &WbS::default(), &WbXf::default());
        assert_eq!(ck.fired(Rule::ResetNotNegated), bad, "first {drive_in_first} second {drive_in_second}: {:?}", ck.violations);
    }
}

#[test]
fn at_most_one_termination_per_cycle_and_at_most_one_master_per_slave() {
    // TM-1: ACK + ERR + RTY at most one
    for (ack, err, rty, bad) in [(true, false, false, false), (true, true, false, true), (false, true, true, true), (true, true, true, true)] {
        let mut c = c4();
        c.err = true;
        c.rty = true;
        let mut t = Tb::new(c);
        t.req(false, 1, 0);
        t.tick();
        t.s.ack = ack;
        t.s.err = err;
        t.s.rty = rty;
        t.tick();
        assert_eq!(t.ck.fired(Rule::MultipleTerm), bad, "ack {ack} err {err} rty {rty}: {:?}", t.ck.violations);
    }
    // ARB-4: one master per slave: one bit set is legal, two are not
    let ms = [WbM { cyc: true, stb: true, adr: 0x10, sel: 0xf, ..Default::default() }, WbM::default(), WbM::default()];
    for (grant, bad) in [(0b001u32, false), (0b100, false), (0b011, true), (0b101, true), (0b111, true)] {
        let mut ck = Checker::new(c4());
        let sl = if grant == 0b001 { ms[0].clone() } else { WbM::default() };
        ic(&mut ck, &ms, &[sl], &[grant], false);
        assert_eq!(ck.fired(Rule::GrantNotExclusive), bad, "grant {grant:#b}: {:?}", ck.violations);
    }
}
