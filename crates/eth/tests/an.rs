// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Auto-negotiation (Clause 73): DME pages at the pins at every limit of Table 73-2 (exact to the picosecond), base pages and next pages, the priority and FEC resolution,
//! the acknowledge and nonce rules, the arbitration diagram with its timers, and a negative for every `AnRule` that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::an::*;
use eth::rules::AnRule;
use periph::{MS, Ps};

/// The timing knobs of one DME transmitter (the same as eth_dme_tx.sv).
#[derive(Clone, Copy)]
struct K {
    t1: i64,
    del1: i64,
    del2: i64,
    spanx: i64,
    cj: i64,
    doff: i64,
    gend: i64,
}

const NOM: K = K { t1: 3200, del1: 12800, del2: 12800, spanx: 0, cj: 0, doff: 3200, gend: 6400 };

fn edges(pages: &[(u64, bool)], k: K, drop_clock: Option<(usize, usize)>) -> Vec<Ps> {
    let mut v = Vec::new();
    let mut t0 = 1000i64;
    for (pg, &(bits, rnd)) in pages.iter().enumerate() {
        v.push(t0 as Ps);
        v.push((t0 + k.del1) as Ps);
        let mut tc = t0 + k.del1 + k.del2 + k.spanx;
        for i in 0..49usize {
            if i > 0 {
                tc += 2 * k.t1 + if i % 2 == 1 { k.cj } else { -k.cj };
            }
            if drop_clock != Some((pg, i)) {
                v.push(tc as Ps);
            }
            let one = if i < 48 { bits >> i & 1 == 1 } else { rnd };
            if one {
                v.push((tc + k.doff) as Ps);
            }
        }
        t0 = tc + k.gend;
    }
    // the first transition of the page after the last one, so that the last page is judged
    v.push(t0 as Ps);
    v
}

fn pages_n(n: usize) -> Vec<(u64, bool)> {
    let rnd = randomizer(0x5A, 4, n);
    (0..n).map(|i| (if i % 4 == 0 { 0 } else if i % 4 == 1 { 0xFFFF_FFFF_FFFF } else { 0x1234_5678_9ABC ^ (i as u64 * 0x1111) & 0xFFFF_FFFF_FFFF }, rnd[i])).collect()
}

fn judge(k: K, n: usize) -> DmeChecker {
    let mut c = DmeChecker::new();
    for e in edges(&pages_n(n), k, None) {
        c.edge(e);
    }
    c
}

#[test]
fn pages_decode_back_with_the_right_transition_counts() {
    let p = pages_n(24);
    let mut c = DmeChecker::new();
    for e in edges(&p, NOM, None) {
        c.edge(e);
    }
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    assert_eq!(c.pages.len(), 24);
    for (pg, &(bits, rnd)) in c.pages.iter().zip(&p) {
        assert_eq!((pg.bits, pg.rnd), (bits, rnd));
        assert_eq!(pg.transitions as u64, 2 + 49 + bits.count_ones() as u64 + u64::from(rnd));
    }
    // T4 at both limits: an all-zero page has 51 transitions (page 0 has a random bit of 0 or 1: pick the pages without), an all-ones page with the bit set has 100
    assert!(c.pages.iter().any(|x| x.transitions == 51 || x.transitions == 52));
    assert!(c.pages.iter().any(|x| x.transitions >= 99));
    let page = edges(&[(0xFFFF_FFFF_FFFF, true)], NOM, None);
    assert_eq!(page.len(), 100 + 1);
    let page = edges(&[(0, false)], NOM, None);
    assert_eq!(page.len(), 51 + 1);
}

fn ids(c: &DmeChecker) -> Vec<&'static str> {
    c.log.ids()
}

#[test]
fn every_limit_of_table_73_2_to_the_picosecond() {
    let n = 20;
    // T6: both delimiter distances 12.6 .. 13.0 ns (the sum is kept, so the period stays right)
    for (d1, d2, ok) in [(13000, 12600, true), (12600, 13000, true), (13001, 12599, false), (12599, 13001, false)] {
        let c = judge(K { del1: d1, del2: d2, ..NOM }, n);
        assert_eq!(c.log.is_empty(), ok, "delimiter {d1} / {d2}: {:?}", c.log.v);
        if !ok {
            assert_eq!(ids(&c), vec![AnRule::Delimiter.id()]);
        }
    }
    // T2: clock spacing 6.2 .. 6.6 ns (alternating around 6.4 ns)
    for (cj, ok) in [(200, true), (201, false)] {
        let c = judge(K { cj, ..NOM }, n);
        assert_eq!(c.log.is_empty(), ok, "clock jitter {cj}: {:?}", c.log.v);
        if !ok {
            assert_eq!(ids(&c), vec![AnRule::ClockSpacing.id()]);
        }
    }
    // T3: clock to data 3.0 .. 3.4 ns
    for (d, ok) in [(3000, true), (3400, true), (2999, false), (3401, false)] {
        let c = judge(K { doff: d, ..NOM }, n);
        assert_eq!(c.log.is_empty(), ok, "data offset {d}: {:?}", c.log.v);
        if !ok {
            assert_eq!(ids(&c), vec![AnRule::DataSpacing.id()]);
        }
    }
    // T5: page start to page start 338.8 .. 339.6 ns (the gap after the last clock transition changes, the period stays right)
    for (g, ok) in [(6800, true), (6000, true), (6801, false), (5999, false)] {
        let c = judge(K { gend: g, ..NOM }, n);
        assert_eq!(c.log.is_empty(), ok, "end gap {g}: {:?}", c.log.v);
        if !ok {
            assert_eq!(ids(&c), vec![AnRule::PageWidth.id()]);
        }
    }
    // T1: 3.2 ns +- 0.01 % over the 104 positions: 33 ps of the 332.8 ns pass, 34 fail (page width changes by the same amount, far inside T5)
    for (x, ok) in [(33, true), (-33, true), (34, false), (-34, false)] {
        let c = judge(K { spanx: x, ..NOM }, n);
        assert_eq!(c.log.is_empty(), ok, "span {x}: {:?}", c.log.v);
        if !ok {
            assert_eq!(ids(&c), vec![AnRule::BitPeriod.id()]);
        }
    }
    // T1 as a different period of the whole page
    let c = judge(K { t1: 3201, del1: 12804, del2: 12804, doff: 3201, gend: 6402, ..NOM }, n);
    assert_eq!(ids(&c), vec![AnRule::BitPeriod.id()], "{:?}", c.log.v);
}

#[test]
fn structure_and_randomizer_negatives() {
    // a missing clock transition
    let mut c = DmeChecker::new();
    for e in edges(&pages_n(12), NOM, Some((3, 16))) {
        c.edge(e);
    }
    assert_eq!(ids(&c), vec![AnRule::Structure.id()], "{:?}", c.log.v);
    // a 49th bit that is always 1
    let mut p = pages_n(40);
    p.iter_mut().for_each(|x| x.1 = true);
    let mut c = DmeChecker::new();
    for e in edges(&p, NOM, None) {
        c.edge(e);
    }
    assert_eq!(ids(&c), vec![AnRule::Randomizer.id()], "{:?}", c.log.v);
    // both generators are accepted
    for taps in [4u8, 1] {
        let rnd = randomizer(0x2B, taps, 40);
        let p: Vec<(u64, bool)> = (0..40).map(|i| (0x1111 * i as u64, rnd[i])).collect();
        let mut c = DmeChecker::new();
        for e in edges(&p, NOM, None) {
            c.edge(e);
        }
        assert!(c.log.is_empty(), "taps {taps}: {:?}", c.log.v);
    }
}

fn bp(sel: u8, echo: u8, ack: bool, nonce: u8, tech: u32, fec: u8) -> u64 {
    BasePage { selector: sel, echoed: echo, c: 2, rf: false, ack, np: false, nonce, tech, fec }.bits()
}

#[test]
fn base_page_layout_and_next_page_layout() {
    let b = BasePage { selector: 1, echoed: 0x0A, c: 2, rf: false, ack: true, np: true, nonce: 0x15, tech: 0x405, fec: 0b1010 };
    let bits = b.bits();
    assert_eq!(BasePage::from_bits(bits), b);
    assert_eq!(bits & 0x1F, 1);
    assert_eq!(bits >> 5 & 0x1F, 0x0A);
    assert_eq!(bits >> 14 & 1, 1);
    assert_eq!(bits >> 16 & 0x1F, 0x15);
    assert_eq!(bits >> 21 & 0x7FFFFF, 0x405);
    // F2 F3 F0 F1 in D44..D47
    assert_eq!(bits >> 44 & 0xF, 0b1010, "F3 and F1 set: D45 and D47");
    let n = NextPage { code: 1, t: true, ack2: false, mp: true, ack: false, np: false, unformatted: 0x1234 };
    assert_eq!(NextPage::from_bits(n.bits()), n);
}

#[test]
fn priority_resolution_follows_table_73_5() {
    // every technology beats all lower ones; reserved bits are ignored
    for (i, &hi) in PRIORITY.iter().enumerate() {
        for &lo in &PRIORITY[i + 1..] {
            assert_eq!(hcd(1 << hi | 1 << lo, 1 << hi | 1 << lo), Some(hi));
        }
        assert_eq!(hcd(1 << hi, 1 << hi | 0x7F_0000), Some(hi));
    }
    assert_eq!(hcd(1 << 10, 1 << 2), None);
    assert_eq!(hcd(0x7F_0000, 0x7F_0000), None);
    // 25GBASE-KR / CR (A10) over 25GBASE-KR-S (A9) over 10GBASE-KR (A2)
    assert_eq!(hcd(1 << 10 | 1 << 9 | 1 << 2, 1 << 9 | 1 << 2), Some(9));
    assert_eq!(PRIORITY.len(), 16);
}

#[test]
fn fec_resolution_follows_73_6_5() {
    // bits: F0 = 1, F1 = 2, F2 (RS-FEC requested) = 4, F3 (BASE-R requested) = 8
    assert_eq!(fec_resolve(10, 0, 0), Fec::None);
    assert_eq!(fec_resolve(10, 4, 0), Fec::Rs);
    assert_eq!(fec_resolve(10, 8, 0), Fec::BaseR);
    assert_eq!(fec_resolve(10, 8, 4), Fec::Rs);
    assert_eq!(fec_resolve(9, 4, 0), Fec::BaseR);
    assert_eq!(fec_resolve(9, 8, 0), Fec::BaseR);
    assert_eq!(fec_resolve(9, 0, 0), Fec::None);
    for h in [2u8, 3, 4, 5] {
        assert_eq!(fec_resolve(h, 3, 1), Fec::BaseR, "both advertise F0, one requests F1");
        assert_eq!(fec_resolve(h, 1, 1), Fec::None);
        assert_eq!(fec_resolve(h, 3, 0), Fec::None, "the partner does not advertise F0");
        assert_eq!(fec_resolve(h, 2, 3), Fec::None, "the local end does not advertise F0");
    }
    assert_eq!(fec_resolve(0, 15, 15), Fec::None);
    assert_eq!(fec_resolve(13, 15, 15), Fec::None);
}

#[test]
fn resolution_judge_negatives() {
    let rs = |j: &mut ResolutionJudge, h: Option<u8>, f: Fec| j.judge(0, 1 << 10 | 1 << 2, 1 << 10, 4, 0, h, f);
    let mut j = ResolutionJudge::new();
    rs(&mut j, Some(10), Fec::Rs);
    assert!(j.log.is_empty());
    rs(&mut j, Some(2), Fec::Rs);
    assert_eq!(j.log.ids(), vec![AnRule::Priority.id()]);
    let mut j = ResolutionJudge::new();
    rs(&mut j, Some(10), Fec::BaseR);
    assert_eq!(j.log.ids(), vec![AnRule::Fec.id()]);
}

fn exchange(f: impl Fn(usize, usize, u64) -> u64) -> AnChecker {
    let mut c = AnChecker::new();
    for p in 0..12usize {
        for who in 0..2usize {
            let ack = p >= 4;
            let nonce = if who == 0 { 0x15 } else { 0x0A };
            let echo = if ack { if who == 0 { 0x0A } else { 0x15 } } else { 0 };
            let bits = bp(1, echo, ack, nonce, 1 << 10 | 1 << 2, 0);
            c.base(p as u64 * 1_000_000 + who as u64, who, f(p, who, bits));
        }
    }
    c.finish(100_000_000);
    c
}

#[test]
fn a_clean_exchange_and_every_content_rule_negative() {
    let c = exchange(|_, _, b| b);
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    for &rule in AnRule::ALL {
        match rule {
            AnRule::BasePage => {
                let c = exchange(|_, w, b| if w == 0 { (b & !0x1F) | 0b10000 } else { b });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let c = exchange(|_, w, b| if w == 0 { b | 1 << (21 + 16) } else { b });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let c = exchange(|_, w, b| if w == 0 { b | 1 << 12 } else { b });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            AnRule::Nonce => {
                // a wrong echo
                let c = exchange(|p, w, b| if w == 0 && p >= 4 { (b & !(0x1F << 5)) | 0x0B << 5 } else { b });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                // a non-zero echo while Ack is zero
                let c = exchange(|p, w, b| if w == 0 && p < 4 { b | 3 << 5 } else { b });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                // the nonce changes while acknowledging
                let c = exchange(|p, w, b| if w == 1 && p == 8 { (b & !(0x1F << 16)) | 0x01 << 16 } else { b });
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
            }
            AnRule::Acknowledge => {
                // Ack on the second page, before three consistent pages were received
                let c = exchange(|p, w, b| if w == 0 && p == 1 { b | 1 << 14 | 0x0A << 5 } else { b });
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
                // Ack after only two consistent pages
                let mut c = AnChecker::new();
                for p in 0..2 {
                    c.base(p, 1, bp(1, 0, false, 0x0A, 4, 0));
                }
                c.base(10, 0, bp(1, 0, false, 0x15, 4, 0));
                c.base(11, 0, bp(1, 0x0A, true, 0x15, 4, 0));
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
                // exactly three consistent pages are enough
                let mut c = AnChecker::new();
                for p in 0..3 {
                    c.base(p, 1, bp(1, 0, false, 0x0A, 4, 0));
                }
                c.base(10, 0, bp(1, 0, false, 0x15, 4, 0));
                c.base(11, 0, bp(1, 0x0A, true, 0x15, 4, 0));
                assert!(c.log.is_empty(), "{:?}", c.log.v);
                // only three pages with Ack before the exchange moves on; six are the minimum
                for (n, ok) in [(5usize, false), (6, true)] {
                    let mut c = AnChecker::new();
                    for p in 0..4 {
                        c.base(p, 1, bp(1, 0, false, 0x0A, 4, 0));
                    }
                    for p in 0..n {
                        c.base(10 + p as u64, 0, bp(1, 0x0A, true, 0x15, 4, 0));
                    }
                    c.base(99, 0, bp(1, 0, false, 0x15, 4 | 2, 0));
                    assert_eq!(c.log.is_empty(), ok, "{n} acknowledged pages: {:?}", c.log.v);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn next_pages() {
    let base = BasePage { selector: 1, c: 0, np: true, ..Default::default() };
    let mut c = NextPageChecker::new(&base);
    // the first next page toggles to the inverse of D11 (0 here): T = 1; a new page toggles; a repeat does not; Null pages while the partner continues
    let pages = [
        NextPage { code: 5, t: true, mp: true, np: true, ..Default::default() },
        NextPage { code: 5, t: true, mp: true, np: true, ack: true, ..Default::default() },
        NextPage { code: 0x123, t: false, mp: false, np: false, unformatted: 0xABCD, ..Default::default() },
        NextPage { code: NULL_MESSAGE, t: true, mp: true, np: false, ..Default::default() },
        NextPage { code: NULL_MESSAGE, t: true, mp: true, np: false, ack: true, ..Default::default() },
    ];
    for (i, p) in pages.iter().enumerate() {
        c.page(i as u64, p, true);
    }
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    // negatives: wrong first toggle, toggle change without a new page, no toggle with a new page, something else than Null pages while the partner continues
    let first = |t: bool| {
        let mut c = NextPageChecker::new(&base);
        c.page(0, &NextPage { code: 5, t, mp: true, np: true, ..Default::default() }, true);
        c
    };
    assert_eq!(first(false).log.ids(), vec![AnRule::NextPage.id()]);
    let mut c = first(true);
    c.page(1, &NextPage { code: 5, t: false, mp: true, np: true, ..Default::default() }, true);
    assert_eq!(c.log.ids(), vec![AnRule::NextPage.id()]);
    let mut c = first(true);
    c.page(1, &NextPage { code: 6, t: true, mp: true, np: true, ..Default::default() }, true);
    assert_eq!(c.log.ids(), vec![AnRule::NextPage.id()]);
    let mut c = first(true);
    c.page(1, &NextPage { code: 7, t: false, mp: true, np: false, ..Default::default() }, true);
    assert!(c.log.is_empty(), "the last page of an end may carry information");
    c.page(2, &NextPage { code: 8, t: true, mp: true, np: false, ..Default::default() }, true);
    assert_eq!(c.log.ids(), vec![AnRule::NextPage.id()]);
    c.page(3, &NextPage { code: 9, t: false, mp: true, np: false, ..Default::default() }, false);
    assert_eq!(c.log.v.len(), 1, "no Null page is needed once the partner has no more pages");
}

fn inp() -> ArbInput {
    ArbInput { ability_match: false, acknowledge_match: false, consistency_match: true, nonce_match: false, ack_nonce_match: true, ack_finished: false, np_rx: false, np_tx: false, an_receive_idle: false, hcd_link_ok: false, restart: false }
}

#[test]
fn arbitration_diagram_and_its_timers() {
    let mut a = Arbitration::new();
    a.step(0, &inp());
    assert_eq!(a.state, ArbState::AbilityDetect);
    a.step(10, &ArbInput { ability_match: true, ..inp() });
    assert_eq!(a.state, ArbState::AckDetect);
    assert!(a.transmit_ack);
    a.step(20, &ArbInput { acknowledge_match: true, ..inp() });
    assert_eq!(a.state, ArbState::CompleteAck);
    a.step(30, &ArbInput { ack_finished: true, np_rx: true, ..inp() });
    assert_eq!(a.state, ArbState::NextPageWait);
    a.step(40, &ArbInput { ack_finished: true, ..inp() });
    assert_eq!(a.state, ArbState::GoodCheck);
    assert!(a.an_link_good);
    // link_fail_inhibit_timer 500 ms: without link the exchange is abandoned at the timer (1 ps earlier it is not)
    for (d, gone) in [(500 * MS - 1, false), (500 * MS, true)] {
        let mut b = Arbitration::new();
        b.step(0, &inp());
        b.step(1, &ArbInput { ability_match: true, ..inp() });
        b.step(2, &ArbInput { acknowledge_match: true, ..inp() });
        b.step(3, &ArbInput { ack_finished: true, ..inp() });
        assert_eq!(b.state, ArbState::GoodCheck);
        b.step(3 + d, &inp());
        assert_eq!(b.state == ArbState::TransmitDisable, gone, "inhibit {d}");
    }
    // break_link_timer 60 ms in TRANSMIT DISABLE
    for (d, back) in [(60 * MS - 1, false), (60 * MS, true)] {
        let mut b = Arbitration::new();
        b.step(0, &inp());
        b.step(1, &ArbInput { ability_match: true, nonce_match: true, ..inp() });
        assert_eq!(b.state, ArbState::TransmitDisable);
        b.step(1 + d, &inp());
        assert_eq!(b.state == ArbState::Enable, back, "break link {d}");
    }
    // the judge
    let mut j = ArbJudge::new();
    j.step(0, &inp(), ArbState::AbilityDetect);
    j.step(10, &ArbInput { ability_match: true, ..inp() }, ArbState::AckDetect);
    assert!(j.log.is_empty());
    j.step(20, &ArbInput { acknowledge_match: true, ..inp() }, ArbState::GoodCheck);
    assert_eq!(j.log.ids(), vec![AnRule::Arbitration.id()]);
}

#[test]
fn one_sided_limits() {
    // a delimiter distance 1 ps over / under its limit with the other distance nominal (the bit period rule reports too: only the delimiter rule is asked for)
    for (d1, d2) in [(13001i64, 12800i64), (12599, 12800), (12800, 13001), (12800, 12599)] {
        let c = judge(K { del1: d1, del2: d2, ..NOM }, 12);
        assert!(c.log.ids().contains(&AnRule::Delimiter.id()), "{d1}/{d2}: {:?}", c.log.v);
    }
    // a single clock gap 1 ps over / under its limit (all later transitions shift)
    for (shift, bad) in [(201i64, true), (200, false), (-201, true), (-200, false)] {
        let pages: Vec<(u64, bool)> = (0..10).map(|_| (0u64, false)).collect();
        let mut e = edges(&pages, NOM, None);
        for t in e.iter_mut().skip(10) {
            *t = (*t as i64 + shift) as Ps;
        }
        let mut c = DmeChecker::new();
        for t in e {
            c.edge(t);
        }
        assert_eq!(c.log.ids().contains(&AnRule::ClockSpacing.id()), bad, "single gap shifted by {shift}: {:?}", c.log.v);
    }
    // the transition count of a page can only be 51 .. 100 (a page with another count is a structure error)
    let c = judge(NOM, 4);
    assert!(c.pages.iter().all(|p| (51..=100).contains(&p.transitions)));
}
