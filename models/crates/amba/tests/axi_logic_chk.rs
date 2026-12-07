// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the AXI monitor (`amba::check`): the handshake statistics, the watchdog (per channel and per quiet interval), what a reset clears, the
//! outstanding-transaction bookkeeping (writes, reads, pending write data, locked sequences, atomic IDs, read-data ownership) and the conditions of the
//! request rules, each isolated. Oracle: IHI0022 (H) and IHI0051 (L) as cited in the monitor's rule table.

#![allow(clippy::type_complexity)]

use amba::check::{Checker, Rule};
use amba::types::*;

fn cfg(p: Proto) -> Cfg {
    Cfg::new(p, 4)
}

fn rq(id: u32, addr: u64, len: u8, size: u8) -> Req {
    Req { id, addr, len, size, burst: INCR, cache: 2, prot: 0, ..Default::default() }
}

fn beat(last: bool) -> WBeat {
    WBeat { data: vec![0; 4], strb: 0xf, last, ..Default::default() }
}

fn s(c: &mut Checker, f: &dyn Fn(&mut MgrSig, &mut SubSig)) {
    let (mut m, mut sb) = (MgrSig::default(), SubSig::default());
    f(&mut m, &mut sb);
    c.sample(true, &m, &sb, &Xf::default());
}

fn idle(c: &mut Checker) {
    s(c, &|_, _| {});
}

fn aw(c: &mut Checker, r: &Req) {
    s(c, &|m, sb| {
        m.awvalid = true;
        m.aw = r.clone();
        sb.awready = true;
    });
}

fn ar(c: &mut Checker, r: &Req) {
    s(c, &|m, sb| {
        m.arvalid = true;
        m.ar = r.clone();
        sb.arready = true;
    });
}

fn w(c: &mut Checker, b: &WBeat) {
    s(c, &|m, sb| {
        m.wvalid = true;
        m.w = b.clone();
        sb.wready = true;
    });
}

fn bresp(c: &mut Checker, id: u32, resp: u8) {
    s(c, &|m, sb| {
        sb.bvalid = true;
        sb.b = BResp { id, resp, ..Default::default() };
        m.bready = true;
    });
}

fn rbeat(c: &mut Checker, id: u32, resp: u8, last: bool) {
    s(c, &|m, sb| {
        sb.rvalid = true;
        sb.r = RBeat { id, resp, last, data: vec![0; 4], ..Default::default() };
        m.rready = true;
    });
}

fn rst(c: &mut Checker, n: usize) {
    for _ in 0..n {
        c.sample(false, &MgrSig::default(), &SubSig::default(), &Xf::default());
    }
}

fn fresh(k: Cfg) -> Checker {
    let mut c = Checker::new(k);
    rst(&mut c, 3);
    idle(&mut c);
    c
}

fn count(c: &Checker, r: Rule) -> usize {
    c.violations.iter().filter(|v| v.rule == r).count()
}

fn names(c: &Checker) -> Vec<String> {
    c.violations.iter().map(|v| v.to_string()).collect()
}

#[test]
fn citations_are_distinct_per_rule_and_known_for_a_few() {
    let mut seen = std::collections::BTreeSet::new();
    for r in Rule::all() {
        assert_ne!(r.cite(), "?", "{r:?}");
        assert_ne!(r.id(), "?", "{r:?}");
        seen.insert(r.cite());
    }
    assert!(seen.len() >= 25, "{} distinct citations", seen.len());
    assert_eq!(Rule::BurstReserved.cite(), "H Table A3-3; L Table A3.9");
    assert_eq!(Rule::ExclAlign.cite(), "H A7.2.4; L A6.3.3");
    assert_eq!(Rule::WlastMismatch.cite(), "H A3.2.2, A3.4.1");
    assert_eq!(Rule::BurstReserved.id(), "REQ-1");
}

#[test]
fn a_fresh_monitor_numbers_its_samples_from_one_and_checks_the_lite_width_once() {
    let mut c = Checker::new(Cfg::new(Proto::Axi4Lite, 3));
    for _ in 0..4 {
        idle(&mut c);
    }
    assert_eq!(count(&c, Rule::LiteWidth), 1);
    assert_eq!(c.violations[0].cycle, 1);
    assert!(c.violations[0].msg.starts_with("AXI4-Lite data width is 24 bits"), "{}", c.violations[0].msg);
    assert_eq!(c.stats.samples, 4);
    for (bytes, bad) in [(4usize, false), (8, false), (16, true), (2, true), (3, true)] {
        let mut c = Checker::new(Cfg::new(Proto::Axi4Lite, bytes));
        idle(&mut c);
        assert_eq!(count(&c, Rule::LiteWidth), usize::from(bad), "{bytes} bytes");
    }
    let mut c = Checker::new(cfg(Proto::Axi4));
    s(&mut c, &|m, _| m.awvalid = true);
    idle(&mut c);
    s(&mut c, &|m, _| m.awvalid = true);
    assert_eq!(c.violations.iter().map(|v| (v.rule, v.cycle)).collect::<Vec<_>>(), vec![(Rule::ValidDrop, 2)], "{:?}", names(&c));
    assert_eq!(c.stats.samples, 3);
}

#[test]
fn outstanding_counts_writes_reads_and_pending_write_data() {
    let mut c = fresh(cfg(Proto::Axi4));
    assert_eq!(c.outstanding(), 0);
    aw(&mut c, &rq(1, 0x100, 0, 2));
    assert_eq!(c.outstanding(), 1);
    ar(&mut c, &rq(2, 0x200, 0, 2));
    assert_eq!(c.outstanding(), 2);
    let mut c2 = fresh(cfg(Proto::Axi4));
    w(&mut c2, &beat(true));
    assert_eq!(c2.outstanding(), 1, "a write data beat without an address");
    ar(&mut c2, &rq(2, 0x200, 0, 2));
    aw(&mut c2, &rq(3, 0x300, 0, 2));
    assert_eq!(c2.outstanding(), 2, "the data was bound to the write");
    c2.finish();
    assert_eq!(count(&c2, Rule::OutstandingAtEnd), 1);
    let mut c3 = fresh(cfg(Proto::Axi4));
    w(&mut c3, &beat(true));
    c3.finish();
    assert_eq!(count(&c3, Rule::WriteDataNoAddr), 1);
    assert_eq!(count(&c3, Rule::OutstandingAtEnd), 0);
}

#[test]
fn handshake_statistics_are_exact_for_every_channel() {
    // per sample, per channel: (valid, ready): hs, valid_stall, ready_idle, idle
    for ch in 0..5usize {
        let mut c = fresh(cfg(Proto::Axi4));
        let base = c.stats.clone();
        let drive = |c: &mut Checker, v: bool, r: bool| {
            s(c, &|m, sb| match ch {
                0 => (m.awvalid, sb.awready) = (v, r),
                1 => (m.wvalid, sb.wready) = (v, r),
                2 => (sb.bvalid, m.bready) = (v, r),
                3 => (m.arvalid, sb.arready) = (v, r),
                _ => (sb.rvalid, m.rready) = (v, r),
            });
        };
        // a VALID that is waiting and then accepted would raise rules about payloads; the statistics do not care
        drive(&mut c, true, true);
        drive(&mut c, true, false);
        drive(&mut c, true, false);
        drive(&mut c, false, true);
        drive(&mut c, false, true);
        drive(&mut c, false, true);
        drive(&mut c, false, false);
        drive(&mut c, false, false);
        drive(&mut c, false, false);
        drive(&mut c, false, false);
        let (hs, vs, ri, id) = (c.stats.hs[ch] - base.hs[ch], c.stats.valid_stall[ch] - base.valid_stall[ch], c.stats.ready_idle[ch] - base.ready_idle[ch], c.stats.idle[ch] - base.idle[ch]);
        assert_eq!((hs, vs, ri, id), (1, 2, 3, 7), "channel {ch}");
        for other in 0..5usize {
            if other != ch {
                assert_eq!((c.stats.hs[other] - base.hs[other], c.stats.valid_stall[other] - base.valid_stall[other], c.stats.ready_idle[other] - base.ready_idle[other], c.stats.idle[other] - base.idle[other]), (0, 0, 0, 10), "channel {other} while driving {ch}");
            }
        }
    }
}

#[test]
fn watchdog_per_channel_and_per_quiet_interval() {
    // a channel whose VALID waits T cycles for READY
    for t in [1u32, 2, 5] {
        let mut k = cfg(Proto::Axi4);
        k.timeout = t;
        let mut c = fresh(k);
        let mut first = None;
        for i in 1..=20u32 {
            s(&mut c, &|m, _| {
                m.awvalid = true;
                m.aw = rq(1, 0, 0, 2);
            });
            if first.is_none() && count(&c, Rule::Timeout) > 0 {
                first = Some(i);
            }
        }
        assert_eq!(first, Some(t), "timeout {t}");
        assert_eq!(count(&c, Rule::Timeout), 1);
    }
    // a READY cycle (a handshake) restarts the count
    let mut k = cfg(Proto::Axi4);
    k.timeout = 3;
    let mut c = fresh(k.clone());
    let stalled = |c: &mut Checker, n: usize| {
        for _ in 0..n {
            s(c, &|m, _| {
                m.arvalid = true;
                m.ar = rq(1, 0, 0, 2);
            });
        }
    };
    stalled(&mut c, 2);
    ar(&mut c, &rq(1, 0, 0, 2));
    stalled(&mut c, 2);
    assert_eq!(count(&c, Rule::Timeout), 0, "{:?}", names(&c));
    // a reset restarts it too
    let mut c = fresh(k.clone());
    stalled(&mut c, 2);
    rst(&mut c, 2);
    idle(&mut c);
    stalled(&mut c, 2);
    assert_eq!(count(&c, Rule::Timeout), 0, "{:?}", names(&c));
    let mut c = fresh(k.clone());
    stalled(&mut c, 2);
    rst(&mut c, 2);
    stalled(&mut c, 2);
    assert_eq!(count(&c, Rule::Timeout), 0, "the stall counters are cleared by the reset: {:?}", names(&c));
    // the quiet interval: a transaction outstanding and no handshake for T cycles; progress of any channel restarts it
    for t in [1u32, 2, 4] {
        let mut k = cfg(Proto::Axi4);
        k.timeout = t;
        let mut c = fresh(k);
        // AW accepted (the write needs its data): activity on that sample, then T idle samples
        aw(&mut c, &rq(1, 0x100, 1, 2));
        let mut first = None;
        for i in 1..=20u32 {
            idle(&mut c);
            if first.is_none() && count(&c, Rule::Timeout) > 0 {
                first = Some(i);
            }
        }
        assert_eq!(first, Some(t), "quiet interval {t}");
    }
    let mut k = cfg(Proto::Axi4);
    k.timeout = 4;
    let progress: Vec<(&str, Box<dyn Fn(&mut Checker)>)> = vec![
        ("W", Box::new(|c| w(c, &beat(false)))),
        ("AW", Box::new(|c| aw(c, &rq(3, 0x300, 0, 2)))),
        ("AR", Box::new(|c| ar(c, &rq(4, 0x400, 0, 2)))),
        ("B", Box::new(|c| bresp(c, 2, OKAY))),
        ("R", Box::new(|c| rbeat(c, 4, OKAY, false))),
    ];
    for (name, f) in progress {
        let mut c = fresh(k.clone());
        aw(&mut c, &rq(1, 0x100, 3, 2));
        aw(&mut c, &rq(2, 0x180, 0, 2));
        w(&mut c, &beat(false));
        w(&mut c, &beat(false));
        w(&mut c, &beat(false));
        w(&mut c, &beat(true));
        w(&mut c, &beat(true));
        ar(&mut c, &rq(4, 0x500, 1, 2));
        for _ in 0..3 {
            idle(&mut c);
        }
        f(&mut c);
        for _ in 0..3 {
            idle(&mut c);
        }
        assert_eq!(count(&c, Rule::Timeout), 0, "progress by {name}: {:?}", names(&c));
        idle(&mut c);
        assert_eq!(count(&c, Rule::Timeout), 1, "progress by {name}: the quiet interval ran out");
    }
}

#[test]
fn reset_forgets_everything_the_monitor_tracks() {
    // transactions, write data
    let mut c = fresh(cfg(Proto::Axi4));
    aw(&mut c, &rq(1, 0x100, 0, 2));
    ar(&mut c, &rq(2, 0x200, 0, 2));
    rst(&mut c, 2);
    idle(&mut c);
    c.finish();
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    bresp(&mut c, 1, OKAY);
    rbeat(&mut c, 2, OKAY, true);
    assert_eq!((count(&c, Rule::BUnexpected), count(&c, Rule::RUnexpected)), (1, 1), "{:?}", names(&c));
    let mut c = fresh(cfg(Proto::Axi4));
    w(&mut c, &beat(true));
    rst(&mut c, 2);
    idle(&mut c);
    c.finish();
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // a locked sequence (AXI3)
    let mut c = fresh(cfg(Proto::Axi3));
    ar(&mut c, &Req { lock: 2, ..rq(1, 0x100, 0, 2) });
    rst(&mut c, 2);
    idle(&mut c);
    ar(&mut c, &rq(2, 0x200, 0, 2));
    assert_eq!(count(&c, Rule::LockedIdMismatch), 0, "{:?}", names(&c));
    // an open read burst
    let mut k = cfg(Proto::Axi5);
    k.read_interleave = false;
    let mut c = fresh(k);
    ar(&mut c, &rq(1, 0x100, 1, 2));
    rbeat(&mut c, 1, OKAY, false);
    rst(&mut c, 2);
    idle(&mut c);
    ar(&mut c, &rq(2, 0x200, 1, 2));
    rbeat(&mut c, 2, OKAY, false);
    assert_eq!(count(&c, Rule::RInterleaveDisabled), 0, "{:?}", names(&c));
    // the previous sample: a VALID that was waiting before the reset
    let mut c = fresh(cfg(Proto::Axi4));
    s(&mut c, &|m, _| {
        m.arvalid = true;
        m.ar = rq(1, 0, 0, 2);
    });
    rst(&mut c, 2);
    idle(&mut c);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // every reset period has its own first edge: VALID high at the first edge after the second reset
    let mut c = fresh(cfg(Proto::Axi4));
    rst(&mut c, 2);
    s(&mut c, &|m, _| m.awvalid = true);
    assert_eq!(count(&c, Rule::ValidAfterResetEdge), 1, "{:?}", names(&c));
}

#[test]
fn read_data_without_a_request_is_told_from_read_data_at_the_edge_of_its_request() {
    let cases = |c: &mut Checker, av: bool, ard: bool, same_id: bool, via_aw: bool, atop_read: bool| {
        let id = 5;
        s(c, &|m, sb| {
            if via_aw {
                m.awvalid = av;
                sb.awready = ard;
                m.aw = Req { atop: if atop_read { 0x20 } else { 0x10 }, ..rq(if same_id { id } else { 6 }, 0x40, 0, 2) };
            } else {
                m.arvalid = av;
                sb.arready = ard;
                m.ar = rq(if same_id { id } else { 6 }, 0x40, 0, 2);
            }
            sb.rvalid = true;
            sb.r = RBeat { id, last: true, data: vec![0; 4], ..Default::default() };
            m.rready = true;
        });
    };
    for av in [false, true] {
        for ard in [false, true] {
            for same in [false, true] {
                let mut c = fresh(cfg(Proto::Axi5));
                cases(&mut c, av, ard, same, false, false);
                let before = av && ard && same;
                assert_eq!((count(&c, Rule::RBeforeAr), count(&c, Rule::RUnexpected)), (usize::from(before), usize::from(!before)), "AR: valid {av} ready {ard} same id {same}");
                for atop_read in [false, true] {
                    let mut c = fresh(cfg(Proto::Axi5));
                    cases(&mut c, av, ard, same, true, atop_read);
                    let before = av && ard && same && atop_read;
                    assert_eq!((count(&c, Rule::RBeforeAr), count(&c, Rule::RUnexpected)), (usize::from(before), usize::from(!before)), "AW: valid {av} ready {ard} same id {same} atop with read {atop_read}");
                }
            }
        }
    }
}

#[test]
fn exclusive_is_lock_1_on_axi3_and_lock_bit_0_on_axi4_and_never_on_lite() {
    // an exclusive access of 3 bytes' worth of container (not a power of two) is reported as EX-2 only when the request is exclusive
    let ex = |p: Proto, lock: u8| {
        let mut c = fresh(Cfg::new(p, 4));
        ar(&mut c, &Req { lock, ..rq(1, 0x100, 2, 2) });
        count(&c, Rule::ExclPow2)
    };
    assert_eq!((ex(Proto::Axi3, 1), ex(Proto::Axi3, 0), ex(Proto::Axi3, 2)), (1, 0, 0));
    assert_eq!((ex(Proto::Axi4, 1), ex(Proto::Axi4, 0), ex(Proto::Axi4, 3)), (1, 0, 1));
    assert_eq!((ex(Proto::Axi5, 1), ex(Proto::Axi5, 0)), (1, 0));
    assert_eq!((ex(Proto::Axi4Lite, 1), ex(Proto::Axi5Lite, 1)), (0, 0), "Lite has no exclusive access");
}

#[test]
fn atop_is_decoded_for_writes_of_atomic_interfaces_only() {
    // a read with an AWATOP-looking value, a write on an interface without atomics, a Lite write: no atomic rules, no atomic bookkeeping
    let atomic_aw = |k: Cfg, write: bool, atop: u8| {
        let mut c = fresh(k);
        if write {
            aw(&mut c, &Req { atop, ..rq(1, 0x100, 0, 2) });
        } else {
            ar(&mut c, &Req { atop, ..rq(1, 0x100, 0, 2) });
        }
        c
    };
    // a reserved value is a violation only on an AW of an atomic interface
    let c = atomic_aw(cfg(Proto::Axi5), true, 0x3f);
    assert_eq!(count(&c, Rule::AtopReserved), 1);
    let c = atomic_aw(cfg(Proto::Axi5), false, 0x3f);
    assert_eq!(count(&c, Rule::AtopReserved), 0);
    let mut k = cfg(Proto::Axi5);
    k.atomics = false;
    let c = atomic_aw(k, true, 0x3f);
    assert_eq!(count(&c, Rule::AtopReserved), 0);
    // a Compare atomic (0x31) may be a one-beat WRAP: on a read request the same WRAP length is a violation
    let mut c = fresh(cfg(Proto::Axi5));
    ar(&mut c, &Req { atop: 0x31, burst: WRAP, ..rq(1, 0x100, 0, 2) });
    assert_eq!(count(&c, Rule::WrapLen), 1, "{:?}", names(&c));
    let mut k = cfg(Proto::Axi5);
    k.atomics = false;
    let mut c = fresh(k);
    aw(&mut c, &Req { atop: 0x31, burst: WRAP, ..rq(1, 0x100, 0, 2) });
    assert_eq!(count(&c, Rule::WrapLen), 1, "{:?}", names(&c));
    // a Lite interface with atomics set decodes nothing
    let mut k = Cfg::new(Proto::Axi5Lite, 4);
    k.atomics = true;
    let mut c = fresh(k);
    aw(&mut c, &Req { atop: 0x3f, ..rq(1, 0x100, 0, 2) });
    assert_eq!(count(&c, Rule::AtopReserved), 0);
    // the atomic checks only on AW
    let mut c = fresh(cfg(Proto::Axi5));
    ar(&mut c, &Req { atop: 0x25, lock: 1, ..rq(1, 0x100, 0, 2) });
    assert_eq!(count(&c, Rule::AtopLock), 0);
}

#[test]
fn atomic_requests_track_ids_lanes_and_returned_data() {
    let store = 0x10u8;
    let load = 0x20u8;
    // an atomic load: its read data is outstanding after the write response; EXOKAY is not allowed for it
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: load, ..rq(1, 0x100, 0, 2) });
    w(&mut c, &beat(true));
    bresp(&mut c, 1, OKAY);
    assert_eq!(c.outstanding(), 1, "the read data of the load is still to come");
    // a second atomic with the same ID while the first one's read data is outstanding
    aw(&mut c, &Req { atop: store, ..rq(1, 0x140, 0, 2) });
    assert_eq!(count(&c, Rule::AtopIdDup), 1, "{:?}", names(&c));
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: load, ..rq(1, 0x100, 0, 2) });
    rbeat(&mut c, 1, EXOKAY, true);
    assert_eq!(count(&c, Rule::RExokayNonExcl), 1, "{:?}", names(&c));
    // other IDs, other kinds do not collide
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: load, ..rq(1, 0x100, 0, 2) });
    w(&mut c, &beat(true));
    bresp(&mut c, 1, OKAY);
    aw(&mut c, &Req { atop: store, ..rq(2, 0x140, 0, 2) });
    assert_eq!(count(&c, Rule::AtopIdDup), 0, "{:?}", names(&c));
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: load, ..rq(1, 0x100, 0, 2) });
    w(&mut c, &beat(true));
    bresp(&mut c, 1, OKAY);
    aw(&mut c, &Req { atop: store, ..rq(1, 0x140, 0, 2) });
    assert_eq!(count(&c, Rule::AtopIdDup), 1);
    let mut c = fresh(cfg(Proto::Axi5));
    ar(&mut c, &rq(7, 0x300, 0, 2));
    aw(&mut c, &Req { atop: store, ..rq(5, 0x140, 0, 2) });
    assert_eq!((count(&c, Rule::AtopIdDup), count(&c, Rule::AtopIdNonAtomic)), (0, 0), "{:?}", names(&c));
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: store, ..rq(6, 0x140, 0, 2) });
    aw(&mut c, &Req { atop: load, ..rq(5, 0x180, 0, 2) });
    w(&mut c, &beat(true));
    w(&mut c, &beat(true));
    bresp(&mut c, 5, OKAY);
    aw(&mut c, &Req { atop: store, ..rq(5, 0x1c0, 0, 2) });
    assert_eq!(count(&c, Rule::AtopIdDup), 1, "the load's read data of id 5 is outstanding while an atomic write of id 6 is: {:?}", names(&c));
    // an atomic and a plain transaction of one ID
    let mut c = fresh(cfg(Proto::Axi5));
    ar(&mut c, &rq(1, 0x300, 0, 2));
    aw(&mut c, &Req { atop: store, ..rq(1, 0x140, 0, 2) });
    assert_eq!(count(&c, Rule::AtopIdNonAtomic), 1);
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: store, ..rq(1, 0x140, 0, 2) });
    ar(&mut c, &rq(1, 0x300, 0, 2));
    assert_eq!(count(&c, Rule::AtopIdNonAtomic), 1);
    // a two-beat atomic must use the full bus width; the window of beat 1 is its own container
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: store, size: 1, ..rq(1, 0x102, 1, 1) });
    assert_eq!(count(&c, Rule::AtopLenSize), 1);
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: store, ..rq(1, 0x100, 1, 2) });
    assert_eq!(count(&c, Rule::AtopLenSize), 0);
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: store, ..rq(1, 0x100, 3, 1) });
    assert_eq!(count(&c, Rule::AtopLenSize), 1, "four beats of a narrow atomic");
    // the strobes of the first beat of a (narrow, hence illegal) two-beat atomic follow the window of its address
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { atop: store, ..rq(1, 0x102, 1, 1) });
    w(&mut c, &WBeat { strb: 0b1100, last: false, ..beat(false) });
    assert_eq!(count(&c, Rule::AtopStrb), 0, "{:?}", names(&c));
}

#[test]
fn wrap_cross_and_lock_rules_are_exact() {
    // WRAP lengths
    for beats in 1u32..=17 {
        let mut c = fresh(cfg(Proto::Axi4));
        aw(&mut c, &Req { burst: WRAP, ..rq(1, 0x100, (beats - 1) as u8, 2) });
        assert_eq!(count(&c, Rule::WrapLen), usize::from(!matches!(beats, 2 | 4 | 8 | 16)), "{beats} beats");
    }
    // a one-beat WRAP is allowed for a Compare atomic only
    let mut c = fresh(cfg(Proto::Axi5));
    aw(&mut c, &Req { burst: WRAP, atop: 0x31, ..rq(1, 0x100, 0, 2) });
    assert_eq!(count(&c, Rule::WrapLen), 0, "{:?}", names(&c));
    // 4 KB boundary / the maximum transaction size / the reserved burst type
    let at = |addr: u64, len: u8, size: u8, burst: u8, maxtxn: u32| {
        let mut k = cfg(Proto::Axi5);
        k.max_txn_bytes = maxtxn;
        let mut c = fresh(k);
        ar(&mut c, &Req { burst, ..rq(1, addr, len, size) });
        c
    };
    assert_eq!(count(&at(0xff0, 7, 2, INCR, 4096), Rule::Cross4K), 1);
    assert_eq!(count(&at(0xfe0, 7, 2, INCR, 4096), Rule::Cross4K), 0);
    assert_eq!(count(&at(0x100, 31, 2, INCR, 64), Rule::Cross4K), 1, "128 bytes exceed a 64-byte maximum transaction");
    assert_eq!(count(&at(0x100, 15, 2, INCR, 64), Rule::Cross4K), 0);
    assert_eq!(count(&at(0xff0, 7, 2, 3, 4096), Rule::Cross4K), 0, "the reserved burst type has no extent");
    // locked sequences (AXI3): a sequence runs while lock == 2, ends with the first transaction that has another value
    let lk = |c: &mut Checker, id: u32, lock: u8| ar(c, &Req { lock, ..rq(id, 0x100, 0, 2) });
    let mut c = fresh(cfg(Proto::Axi3));
    lk(&mut c, 1, 2);
    lk(&mut c, 1, 2);
    lk(&mut c, 1, 0);
    lk(&mut c, 2, 0);
    assert_eq!((count(&c, Rule::LockedIdMismatch), count(&c, Rule::LockedStartOutstanding)), (0, 0), "{:?}", names(&c));
    let mut c = fresh(cfg(Proto::Axi3));
    lk(&mut c, 1, 2);
    lk(&mut c, 1, 2);
    lk(&mut c, 2, 2);
    assert_eq!(count(&c, Rule::LockedIdMismatch), 1, "a transaction with lock 2 continues the sequence: {:?}", names(&c));
    let mut c = fresh(cfg(Proto::Axi3));
    lk(&mut c, 1, 2);
    lk(&mut c, 2, 0);
    assert_eq!(count(&c, Rule::LockedIdMismatch), 1);
    lk(&mut c, 3, 0);
    assert_eq!(count(&c, Rule::LockedIdMismatch), 1, "the sequence ended with the unlocking transaction");
    let mut c = fresh(cfg(Proto::Axi3));
    lk(&mut c, 1, 2);
    lk(&mut c, 1, 1);
    lk(&mut c, 2, 0);
    assert_eq!(count(&c, Rule::LockedIdMismatch), 0, "an exclusive access (lock 1) ends the sequence too: {:?}", names(&c));
    // the atomic checks run for AW of interfaces with atomics only
    let mut k = cfg(Proto::Axi5);
    k.atomics = false;
    let mut c = fresh(k);
    aw(&mut c, &Req { atop: 0x25, lock: 1, ..rq(1, 0x100, 0, 2) });
    assert_eq!(count(&c, Rule::AtopLock), 0);
}

#[test]
fn lite_write_strobes_cover_the_whole_bus() {
    let mut c = fresh(Cfg::new(Proto::Axi4Lite, 4));
    aw(&mut c, &Req { size: 2, ..rq(0, 0x10, 0, 2) });
    w(&mut c, &WBeat { strb: 0xf, last: true, data: vec![0; 4], ..Default::default() });
    assert_eq!(count(&c, Rule::WstrbLanes), 0, "{:?}", names(&c));
    let mut c = fresh(Cfg::new(Proto::Axi4Lite, 4));
    aw(&mut c, &Req { size: 2, ..rq(0, 0x10, 0, 2) });
    w(&mut c, &WBeat { strb: 0x1, last: true, data: vec![0; 4], ..Default::default() });
    assert_eq!(count(&c, Rule::WstrbLanes), 0);
    let mut c = fresh(Cfg::new(Proto::Axi4Lite, 8));
    aw(&mut c, &Req { size: 3, ..rq(0, 0x10, 0, 3) });
    w(&mut c, &WBeat { strb: 0xff, last: true, data: vec![0; 8], ..Default::default() });
    assert_eq!(count(&c, Rule::WstrbLanes), 0);
}

#[test]
fn write_interleaving_depends_on_the_depth() {
    // two writes of two beats each, their data interleaved: A0 B0 A1 B1 (WIDs)
    let run = |depth: u32| {
        let mut k = cfg(Proto::Axi3);
        k.write_interleave_depth = depth;
        let mut c = fresh(k);
        aw(&mut c, &rq(1, 0x100, 1, 2));
        aw(&mut c, &rq(2, 0x200, 1, 2));
        for (id, last) in [(1u32, false), (2, false), (1, true), (2, true)] {
            w(&mut c, &WBeat { id, last, ..beat(last) });
        }
        c
    };
    let c = run(1);
    assert_eq!((count(&c, Rule::WidMismatch) > 0, count(&c, Rule::WriteInterleave)), (true, 0), "depth 1: {:?}", names(&c));
    let c = run(2);
    assert_eq!((count(&c, Rule::WidMismatch), count(&c, Rule::WriteInterleave)), (0, 0), "depth 2: {:?}", names(&c));
    let c = run(3);
    assert_eq!((count(&c, Rule::WidMismatch), count(&c, Rule::WriteInterleave)), (0, 0), "depth 3");
    // a third write starting while two are open exceeds depth 2
    let mut k = cfg(Proto::Axi3);
    k.write_interleave_depth = 2;
    let mut c = fresh(k);
    for (i, id) in [1u32, 2, 3].into_iter().enumerate() {
        aw(&mut c, &rq(id, 0x100 * (i as u64 + 1), 1, 2));
    }
    for (id, last) in [(1u32, false), (2, false), (3, false)] {
        w(&mut c, &WBeat { id, last, ..beat(last) });
    }
    assert_eq!(count(&c, Rule::WriteInterleave), 1, "{:?}", names(&c));
}

#[test]
fn a_read_ends_at_its_last_beat_or_at_the_last_expected_beat_and_exclusive_reads_do_not_mix() {
    // RLAST early: the read is over (nothing outstanding), reported once
    let mut c = fresh(cfg(Proto::Axi4));
    ar(&mut c, &rq(1, 0x100, 1, 2));
    rbeat(&mut c, 1, OKAY, true);
    assert_eq!((count(&c, Rule::RLastMismatch), c.outstanding()), (1, 0));
    // the expected number of beats without RLAST: over too
    let mut c = fresh(cfg(Proto::Axi4));
    ar(&mut c, &rq(1, 0x100, 1, 2));
    rbeat(&mut c, 1, OKAY, false);
    assert_eq!((count(&c, Rule::RLastMismatch), c.outstanding()), (0, 1));
    rbeat(&mut c, 1, OKAY, false);
    assert_eq!((count(&c, Rule::RLastMismatch), c.outstanding()), (1, 0));
    // exclusive reads: OKAY then EXOKAY, EXOKAY then OKAY, all one kind
    for (a, b, bad) in [(OKAY, EXOKAY, 1usize), (EXOKAY, OKAY, 1), (OKAY, OKAY, 0), (EXOKAY, EXOKAY, 0)] {
        let mut c = fresh(cfg(Proto::Axi4));
        ar(&mut c, &Req { lock: 1, ..rq(1, 0x100, 1, 2) });
        rbeat(&mut c, 1, a, false);
        rbeat(&mut c, 1, b, true);
        assert_eq!(count(&c, Rule::RExclMix), bad, "{a} then {b}: {:?}", names(&c));
    }
}
