// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed unit tests of the Wishbone interconnect arbiter (`wishbone::intercon::Intercon`) driven with synthetic master / slave signals: priority and round-robin
//! order, the grant of a shared bus against a crossbar, the interruption of an unlocked cycle after `slice` beats, `LOCK_O` and CYC holding the grant (B4 2.2),
//! the statistics counters, the grant report and the injected defects.

use wishbone::intercon::{IcCfg, IcFault, Intercon};
use wishbone::*;

fn cfg(masters: usize, shared: bool, rr: bool, slice: u32) -> IcCfg {
    IcCfg { masters, windows: vec![(0, 0x100), (0x100, 0x200)], shared, round_robin: rr, slice }
}

fn req(adr: u64) -> WbM {
    WbM { cyc: true, stb: true, adr, ..Default::default() }
}

fn idle() -> WbM {
    WbM::default()
}

fn ack() -> WbS {
    WbS { ack: true, ..Default::default() }
}

fn none() -> Vec<WbS> {
    vec![WbS::default(); 2]
}

#[test]
fn priority_arbitration_grants_the_lowest_index_and_a_grant_lasts_the_cycle() {
    let mut ic = Intercon::new(cfg(3, false, false, 0));
    let ms = vec![idle(), req(0x10), req(0x20)];
    assert_eq!(ic.owner_of(0), None);
    ic.clock(false, &ms, &none());
    assert_eq!((ic.owner_of(0), ic.owner_of(1)), (Some(1), None));
    // master 2 waits while master 1 keeps CYC, beat after beat
    for _ in 0..5 {
        ic.clock(false, &ms, &[ack(), ack()]);
        assert_eq!(ic.owner_of(0), Some(1));
    }
    // master 1 drops CYC: the grant is released, the next edge grants master 2
    let ms2 = vec![idle(), idle(), req(0x20)];
    ic.clock(false, &ms2, &none());
    assert_eq!(ic.owner_of(0), None);
    ic.clock(false, &ms2, &none());
    assert_eq!(ic.owner_of(0), Some(2));
    // master 0 now asks too: the owner keeps it, and when it leaves 0 wins
    let ms3 = vec![req(0x30), idle(), req(0x20)];
    ic.clock(false, &ms3, &none());
    assert_eq!(ic.owner_of(0), Some(2));
    ic.clock(false, &[req(0x30), idle(), idle()], &none());
    ic.clock(false, &[req(0x30), idle(), idle()], &none());
    assert_eq!(ic.owner_of(0), Some(0));
    assert_eq!(ic.stats.grants, 3);
    // the two slaves have separate grants in a crossbar; both of them are granted in one edge
    let mut ic = Intercon::new(cfg(3, false, false, 0));
    ic.clock(false, &[req(0x10), req(0x110), req(0x20)], &none());
    assert_eq!((ic.owner_of(0), ic.owner_of(1)), (Some(0), Some(1)));
    assert_eq!(ic.stats.grants, 2);
    // a shared bus has one grant for every slave
    let mut ic = Intercon::new(cfg(3, true, false, 0));
    ic.clock(false, &[req(0x10), req(0x110), req(0x20)], &none());
    assert_eq!((ic.owner_of(0), ic.owner_of(1)), (Some(0), Some(0)));
    assert_eq!(ic.stats.grants, 1);
    // a request outside every window is never granted
    let mut ic = Intercon::new(cfg(2, false, false, 0));
    ic.clock(false, &[req(0x300), idle()], &none());
    assert_eq!((ic.owner_of(0), ic.owner_of(1), ic.stats.grants), (None, None, 0));
    // a master that holds CYC but asks no more... (CYC low) is not a request
    ic.clock(false, &[WbM { cyc: false, stb: true, adr: 0x10, ..Default::default() }, idle()], &none());
    assert_eq!(ic.owner_of(0), None);
}

#[test]
fn round_robin_goes_to_the_next_requester_after_the_last_owner() {
    // 3 masters, all asking: the first grant is master 0 (the "last owner" starts at the last master), then 1, then 2, then 0
    let mut ic = Intercon::new(cfg(3, true, true, 0));
    let all = vec![req(0x10), req(0x10), req(0x10)];
    let mut order = Vec::new();
    for _ in 0..4 {
        ic.clock(false, &all, &none());
        order.push(ic.owner_of(0).unwrap());
        // the owner drops CYC for one edge, the others keep asking
        let mut ms = all.clone();
        ms[order[order.len() - 1]] = idle();
        ic.clock(false, &ms, &none());
        assert_eq!(ic.owner_of(0), None);
    }
    assert_eq!(order, vec![0, 1, 2, 0]);
    // skipping a master that does not ask: after 2, master 1 asks and 0 does not: 1 is next
    let mut ic = Intercon::new(cfg(3, true, true, 0));
    ic.clock(false, &[idle(), idle(), req(0x10)], &none());
    assert_eq!(ic.owner_of(0), Some(2));
    ic.clock(false, &[idle(), idle(), idle()], &none());
    ic.clock(false, &[req(0x10), req(0x10), idle()], &none());
    assert_eq!(ic.owner_of(0), Some(0), "after owner 2 the first requester is 0 (wraps)");
    ic.clock(false, &[idle(), req(0x10), idle()], &none());
    ic.clock(false, &[idle(), req(0x10), idle()], &none());
    assert_eq!(ic.owner_of(0), Some(1));
    // the same crossbar picks per slave
    let mut ic = Intercon::new(cfg(2, false, true, 0));
    ic.clock(false, &[req(0x10), req(0x10)], &none());
    ic.clock(false, &[idle(), req(0x10)], &none());
    ic.clock(false, &[req(0x10), req(0x10)], &none());
    assert_eq!(ic.owner_of(0), Some(1), "round robin: after 0 comes 1");
}

#[test]
fn an_unlocked_classic_cycle_is_interrupted_after_slice_beats_a_locked_or_burst_cycle_is_not() {
    for slice in [1u32, 2, 3] {
        let mut ic = Intercon::new(cfg(2, true, true, slice));
        let ms = vec![req(0x10), req(0x20)];
        ic.clock(false, &ms, &none());
        assert_eq!(ic.owner_of(0), Some(0));
        // beat completions: the grant is lost exactly when the slice-th beat completes with a waiter
        for beat in 1..=slice {
            ic.clock(false, &ms, &[ack(), WbS::default()]);
            if beat < slice {
                assert_eq!(ic.owner_of(0), Some(0), "slice {slice}: beat {beat}");
            }
        }
        assert_eq!(ic.owner_of(0), None, "slice {slice}: interrupted");
        assert_eq!(ic.stats.preemptions, 1);
        // without a termination nothing is counted
        let mut ic = Intercon::new(cfg(2, true, true, slice));
        ic.clock(false, &ms, &none());
        for _ in 0..6 {
            ic.clock(false, &ms, &none());
        }
        assert_eq!(ic.owner_of(0), Some(0));
        // no waiter: no interruption
        let mut ic = Intercon::new(cfg(2, true, true, slice));
        ic.clock(false, &[req(0x10), idle()], &none());
        for _ in 0..6 {
            ic.clock(false, &[req(0x10), idle()], &[ack(), ack()]);
        }
        assert_eq!(ic.owner_of(0), Some(0));
        // slice 0 = never
    }
    let mut ic = Intercon::new(cfg(2, true, true, 0));
    ic.clock(false, &[req(0x10), req(0x20)], &none());
    for _ in 0..6 {
        ic.clock(false, &[req(0x10), req(0x20)], &[ack(), ack()]);
    }
    assert_eq!(ic.owner_of(0), Some(0));
    // the cycle kinds: LOCK_O, an incrementing / constant burst beat are never interrupted; an end-of-burst or classic beat is
    for (lock, cti, interrupted) in [(true, CTI_CLASSIC, false), (false, CTI_INC, false), (false, CTI_CONST, false), (false, CTI_EOB, true), (false, CTI_CLASSIC, true), (true, CTI_EOB, false)] {
        let mut ic = Intercon::new(cfg(2, true, true, 1));
        let own = WbM { lock, cti, ..req(0x10) };
        ic.clock(false, &[own.clone(), req(0x20)], &none());
        ic.clock(false, &[own.clone(), req(0x20)], &[ack(), ack()]);
        assert_eq!(ic.owner_of(0).is_none(), interrupted, "lock {lock} cti {cti}");
        assert_eq!(ic.stats.preemptions, u64::from(interrupted));
        assert_eq!(ic.stats.locked_while_waiting, u64::from(lock), "a beat completed inside a locked cycle while another master waited");
    }
    // the beat count restarts at every grant: slice 2, beats 1 + 1 across two grants do not add up
    let mut ic = Intercon::new(cfg(2, true, false, 2));
    ic.clock(false, &[req(0x10), idle()], &none());
    ic.clock(false, &[req(0x10), idle()], &[ack(), ack()]);
    ic.clock(false, &[idle(), idle()], &none());
    ic.clock(false, &[req(0x10), req(0x10)], &none());
    assert_eq!(ic.owner_of(0), Some(0), "granted afresh");
    ic.clock(false, &[req(0x10), req(0x10)], &[ack(), ack()]);
    assert_eq!(ic.owner_of(0), Some(0), "one beat of the new grant: not yet interrupted (the earlier beat does not count)");
    ic.clock(false, &[req(0x10), req(0x10)], &[ack(), ack()]);
    assert_eq!(ic.owner_of(0), None);
}

#[test]
fn a_terminated_beat_needs_the_owner_stb_and_the_slave_it_addresses() {
    // the beat counts only when the owner's STB meets a termination from the slave it addresses (the other slave's ACK does not count)
    let mut ic = Intercon::new(cfg(2, false, true, 1));
    let ms = vec![req(0x10), req(0x20)];
    ic.clock(false, &ms, &none());
    ic.clock(false, &ms, &[WbS::default(), ack()]);
    assert_eq!(ic.owner_of(0), Some(0), "an ACK of the other slave is not a beat of the owner");
    let ms_nostb = vec![WbM { stb: false, ..req(0x10) }, req(0x20)];
    ic.clock(false, &ms_nostb, &[ack(), ack()]);
    assert_eq!(ic.owner_of(0), Some(0), "no STB: not a beat");
    ic.clock(false, &ms, &[ack(), WbS::default()]);
    assert_eq!(ic.owner_of(0), None, "the owner's beat completed with a waiter: interrupted");
    // ERR and RTY terminate a beat too
    for t in [WbS { err: true, ..Default::default() }, WbS { rty: true, ..Default::default() }] {
        let mut ic = Intercon::new(cfg(2, false, true, 1));
        ic.clock(false, &ms, &none());
        ic.clock(false, &ms, &[t, WbS::default()]);
        assert_eq!(ic.owner_of(0), None);
    }
}

#[test]
fn parallel_cycles_count_only_two_busy_slaves() {
    let mut ic = Intercon::new(cfg(2, false, true, 0));
    let ms = vec![req(0x10), req(0x110)];
    ic.clock(false, &ms, &none());
    assert_eq!(ic.stats.parallel_cycles, 0, "no owner before the first edge");
    ic.clock(false, &ms, &none());
    assert_eq!(ic.stats.parallel_cycles, 1, "both slaves granted and strobed");
    ic.clock(false, &[req(0x10), WbM { stb: false, ..req(0x110) }], &none());
    assert_eq!(ic.stats.parallel_cycles, 1, "one of them without STB");
    ic.clock(false, &[req(0x10), idle()], &none());
    assert_eq!(ic.stats.parallel_cycles, 1);
}

#[test]
fn the_grant_report_and_the_injected_faults() {
    let ms = vec![req(0x10), req(0x20), req(0x30)];
    let mut ic = Intercon::new(cfg(3, false, false, 0));
    assert_eq!(ic.grants(&ms), vec![0, 0]);
    ic.clock(false, &ms, &none());
    assert_eq!(ic.grants(&ms), vec![0b001, 0]);
    // DoubleGrant: the grant of the owner plus the first master (from index 0) that asks and is not the owner
    ic.fault = IcFault::DoubleGrant;
    assert_eq!(ic.grants(&ms), vec![0b011, 0]);
    let ms2 = vec![idle(), idle(), req(0x30)];
    assert_eq!(ic.grants(&ms2), vec![0b101, 0], "owner 0, the only requester is 2");
    assert_eq!(ic.grants(&[idle(), idle(), idle()]), vec![0b001, 0], "nobody else asks: unchanged");
    // owner 1: the report adds master 0 (the first non-owner that asks)
    let mut ic = Intercon::new(cfg(3, true, false, 0));
    ic.clock(false, &[idle(), req(0x10), req(0x10)], &none());
    ic.fault = IcFault::DoubleGrant;
    assert_eq!(ic.grants(&[req(0x10), req(0x10), req(0x10)]), vec![0b011, 0b011]);
    assert_eq!(ic.grants(&[idle(), req(0x10), req(0x10)]), vec![0b110, 0b110]);
    // no grant, no second grant
    let mut ic = Intercon::new(cfg(3, true, false, 0));
    ic.fault = IcFault::DoubleGrant;
    assert_eq!(ic.grants(&ms), vec![0, 0]);
}

#[test]
fn steal_during_lock_moves_the_grant_and_restarts_the_beat_count() {
    let mut ic = Intercon::new(cfg(3, true, false, 2));
    ic.fault = IcFault::StealDuringLock;
    let locked = WbM { lock: true, ..req(0x10) };
    let ms = vec![locked.clone(), req(0x20), req(0x30)];
    ic.clock(false, &ms, &none());
    assert_eq!(ic.owner_of(0), Some(0));
    // the first completed beat of a locked cycle with waiters: the grant goes to the first waiter (master 1)
    ic.clock(false, &ms, &[ack(), WbS::default()]);
    assert_eq!(ic.owner_of(0), Some(1));
    assert_eq!(ic.stats.locked_while_waiting, 1);
    // the new owner's beats start from 0: with slice 2 it is interrupted at its second completed beat, not its first
    let ms_now = vec![locked, req(0x20), req(0x30)];
    ic.clock(false, &ms_now, &[ack(), WbS::default()]);
    assert_eq!(ic.owner_of(0), Some(1), "one beat of master 1");
    ic.clock(false, &ms_now, &[ack(), WbS::default()]);
    assert_eq!(ic.owner_of(0), None, "slice 2 reached");
    // without the fault a locked cycle keeps its grant
    let mut ic = Intercon::new(cfg(3, true, false, 2));
    ic.clock(false, &ms, &none());
    ic.clock(false, &ms, &[ack(), WbS::default()]);
    assert_eq!(ic.owner_of(0), Some(0));
}

#[test]
fn route_and_the_other_faults() {
    let mut ic = Intercon::new(cfg(2, false, false, 0));
    let ms = vec![WbM { we: true, dat: 0x55, ..req(0x10) }, WbM { we: true, ..req(0x110) }];
    ic.clock(false, &ms, &none());
    let ss = vec![WbS { ack: true, dat: 7, ..Default::default() }, WbS { ack: true, dat: 9, ..Default::default() }];
    let (to_m, to_s) = ic.route(&ms, &ss);
    assert_eq!((to_m[0].dat, to_m[1].dat), (7, 9));
    assert_eq!((to_s[0].adr, to_s[0].dat, to_s[1].adr), (0x10, 0x55, 0x110));
    // a master that is not the owner sees nothing; the slave sees nothing from a non-owner
    let mut ic = Intercon::new(cfg(2, true, false, 0));
    ic.clock(false, &[req(0x10), req(0x20)], &none());
    let (to_m, to_s) = ic.route(&[req(0x10), req(0x20)], &[WbS { ack: true, ..Default::default() }, WbS::default()]);
    assert_eq!((to_m[0].ack, to_m[1].ack), (true, false));
    assert_eq!(to_s[0].adr, 0x10);
    // CorruptRoute flips bit 0 of the address on a write strobe only
    ic.fault = IcFault::CorruptRoute;
    let (_, to_s) = ic.route(&[WbM { we: true, ..req(0x10) }, idle()], &none());
    assert_eq!(to_s[0].adr, 0x11);
    let (_, to_s) = ic.route(&[WbM { we: false, ..req(0x10) }, idle()], &none());
    assert_eq!(to_s[0].adr, 0x10);
    let (_, to_s) = ic.route(&[WbM { we: true, stb: false, ..req(0x10) }, idle()], &none());
    assert_eq!(to_s[0].adr, 0x10);
    // TermToWaiter shows the owner's slave termination to a strobing waiter
    ic.fault = IcFault::TermToWaiter;
    let (to_m, _) = ic.route(&[req(0x10), req(0x20)], &[WbS { ack: true, ..Default::default() }, WbS::default()]);
    assert!(to_m[0].ack && to_m[1].ack);
    let (to_m, _) = ic.route(&[req(0x10), WbM { stb: false, ..req(0x20) }], &[WbS { ack: true, ..Default::default() }, WbS::default()]);
    assert!(to_m[0].ack && !to_m[1].ack);
}

#[test]
fn reset_releases_every_grant() {
    let mut ic = Intercon::new(cfg(2, false, true, 0));
    ic.clock(false, &[req(0x10), req(0x110)], &none());
    assert!(ic.owner_of(0).is_some() && ic.owner_of(1).is_some());
    ic.clock(true, &[req(0x10), req(0x110)], &none());
    assert_eq!((ic.owner_of(0), ic.owner_of(1)), (None, None));
    // after the reset the round robin position is kept: the next grant goes after the last owner
    ic.clock(false, &[req(0x10), req(0x10)], &none());
    assert_eq!(ic.owner_of(0), Some(1), "last owner of slave 0 was master 0: master 1 is next");
}
