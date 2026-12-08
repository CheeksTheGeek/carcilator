// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Agilex 7 F/I-Series Avalon-MM front end on a recording backend: what the backend is asked to do for a command (strobes, read operations), the timing of the
//! fault mechanisms ("defined here": the spurious readdatavalid, the OrdSwap hold of 600 clocks), the ready threshold, and `idle()`. Found by the mutation round: the pin-level
//! tests do not see these because the monitor's verdict is the same for a fault that is one clock earlier or one bit different.
use agilex_emif::BEAT;
use agilex_emif::avl_bench::*;
use agilex_emif::avl_front::{ALL_LANES, AvlCfg, AvlFront, AvlIn, AvlOut};
use agilex_emif::avl_rules::{AvlFault, AvlRule};
use agilex_emif::back::{Backend, BeatOp};
use std::collections::VecDeque;

/// A backend that records every operation, answers a read in the call it is pushed in (data = the word number in every lane), and can be blocked.
struct Rec {
    can: bool,
    pushed: Vec<BeatOp>,
    out: VecDeque<[u8; BEAT]>,
    /// Reads are answered only when this is set (to keep a read pending).
    answer: bool,
    held: VecDeque<[u8; BEAT]>,
}

impl Rec {
    fn new() -> Rec {
        Rec { can: true, pushed: vec![], out: VecDeque::new(), answer: true, held: VecDeque::new() }
    }
}

impl Backend for Rec {
    fn cal(&self) -> bool {
        true
    }
    fn can_push(&self) -> bool {
        self.can
    }
    fn push(&mut self, op: BeatOp) {
        if !op.write {
            let w = [op.beat as u8; BEAT];
            if self.answer { self.out.push_back(w) } else { self.held.push_back(w) }
        }
        self.pushed.push(op);
    }
    fn pop(&mut self) -> Option<[u8; BEAT]> {
        self.out.pop_front()
    }
}

fn front(fault: AvlFault) -> (AvlFront, Rec) {
    let mut f = AvlFront::new(AvlCfg { dm: true, fault });
    let mut be = Rec::new();
    // two clocks until ready: the ready of a clock is decided one call ahead
    f.cycle(&AvlIn::default(), &mut be);
    f.cycle(&AvlIn::default(), &mut be);
    (f, be)
}

fn rd(addr: u32, bc: u8) -> AvlIn {
    AvlIn { read: true, address: addr, burstcount: bc, ..AvlIn::default() }
}

fn wr(addr: u32, be: u32, bc: u8) -> AvlIn {
    AvlIn { write: true, address: addr, burstcount: bc, byteenable: be, writedata: [0x11; BEAT], ..AvlIn::default() }
}

#[test]
fn the_byteenable_is_the_strobe_and_a_zero_byteenable_is_no_operation() {
    let (mut f, mut be) = front(AvlFault::None);
    for (k, en) in [0x1u32, 0xfffe, 0, ALL_LANES].into_iter().enumerate() {
        f.cycle(&wr(7 + k as u32, en, 1), &mut be);
    }
    f.cycle(&AvlIn::default(), &mut be);
    f.cycle(&AvlIn::default(), &mut be);
    let w: Vec<(u64, u32, [u8; BEAT])> = be.pushed.iter().filter(|o| o.write).map(|o| (o.beat, o.strb, o.data)).collect();
    assert_eq!(w, vec![(7, 0x1, [0x11; BEAT]), (8, 0xfffe, [0x11; BEAT]), (10, ALL_LANES, [0x11; BEAT])]);
}

#[test]
fn a_read_asks_the_backend_for_one_word_per_beat_with_no_strobe_or_data() {
    let (mut f, mut be) = front(AvlFault::None);
    f.cycle(&rd(5, 3), &mut be);
    for _ in 0..4 {
        f.cycle(&AvlIn::default(), &mut be);
    }
    assert_eq!(be.pushed.iter().map(|o| (o.write, o.beat, o.strb, o.data)).collect::<Vec<_>>(), (5..8).map(|w| (false, w, 0, [0u8; BEAT])).collect::<Vec<_>>());
}

#[test]
fn data_flip_flips_bit_0_of_lane_0_of_every_word() {
    let (mut f, mut be) = front(AvlFault::DataFlip);
    let mut got = vec![];
    let mut i = rd(9, 2);
    for _ in 0..6 {
        let o = f.cycle(&i, &mut be);
        if o.readdatavalid {
            got.push(o.readdata);
        }
        i = AvlIn::default();
    }
    assert_eq!(got.len(), 2);
    for (k, g) in got.iter().enumerate() {
        let mut want = [(9 + k) as u8; BEAT];
        want[0] ^= 1;
        assert_eq!(*g, want);
    }
}

fn valid_calls(f: &mut AvlFront, be: &mut Rec, first: AvlIn, calls: usize) -> Vec<(usize, AvlOut)> {
    let mut v = vec![];
    let mut i = first;
    for n in 0..calls {
        let o = f.cycle(&i, be);
        if o.readdatavalid {
            v.push((n, o));
        }
        i = AvlIn::default();
    }
    v
}

#[test]
fn extra_valid_is_one_pulse_three_clocks_after_the_port_goes_idle_and_only_after_a_read() {
    let (mut f, mut be) = front(AvlFault::ExtraValid);
    assert!(valid_calls(&mut f, &mut be, AvlIn::default(), 40).is_empty(), "no read yet: no spurious pulse");
    let v = valid_calls(&mut f, &mut be, rd(5, 1), 40);
    assert_eq!(v.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0, 3]);
    assert_eq!(v[0].1.readdata, [5; BEAT]);
    assert_eq!(v[1].1.readdata, [0xa5; BEAT]);
}

#[test]
fn extra_valid_waits_for_every_queue_to_be_empty() {
    // a long read burst keeps the port busy for many clocks: no spurious pulse inside it
    let (mut f, mut be) = front(AvlFault::ExtraValid);
    let v = valid_calls(&mut f, &mut be, rd(5, 20), 80);
    let spurious: Vec<_> = v.iter().filter(|x| x.1.readdata == [0xa5; BEAT]).collect();
    assert_eq!(v.len(), 21);
    assert_eq!(spurious.len(), 1);
    assert!(spurious[0].0 > 20);
}

#[test]
fn ord_swap_holds_a_lone_burst_for_exactly_600_clocks_each_time() {
    let (mut f, mut be) = front(AvlFault::OrdSwap);
    let mut at = 0usize;
    let mut accepts = vec![];
    // read 1 at call 0; read 2 in the call after the first answer; read 3 after ten idle calls following the second answer
    let mut next = Some(rd(5, 1));
    let mut idle_left = 0;
    for n in 0..2500usize {
        let i = next.take().unwrap_or_default();
        if i.read {
            accepts.push(n);
        }
        let o = f.cycle(&i, &mut be);
        if o.readdatavalid {
            at += 1;
            match at {
                1 => next = Some(rd(6, 1)),
                2 => idle_left = 10,
                _ => {}
            }
            assert_eq!(n, *accepts.last().unwrap() + 599, "burst {at}");
            if at == 3 {
                break;
            }
        }
        if idle_left > 0 {
            idle_left -= 1;
            if idle_left == 0 {
                next = Some(rd(7, 1));
            }
        }
    }
    assert_eq!(at, 3);
}

#[test]
fn ord_swap_swaps_two_bursts_then_two_more_and_never_a_burst_with_the_next_pair() {
    // four bursts of equal length queued behind each other: the pairs (1,2) and (3,4) swap
    let mut s = vec![AOp::Wr(AWr::new(0x400, 16, 1))];
    s.push(AOp::Rd((0..4).map(|k| ARd { addr: 0x400 + 4 * k, len: 3 }).collect()));
    let h = Harness::new(AvlCfg { dm: true, fault: AvlFault::OrdSwap }, s, 1, false);
    let r = run_mem_h(h, 20, 20_000);
    assert!(r.done);
    assert_eq!(r.h.mon.rules_hit(), vec![AvlRule::Ord]);
    assert_eq!(r.h.mon.violations.len(), 4 * 3, "{:?}", r.h.mon.violations.iter().map(|v| v.t_ps).collect::<Vec<_>>());
}

#[test]
fn ready_drops_after_49_accepted_beats_when_the_backend_is_blocked() {
    // the threshold is 48 queued operations, plus the two commands that were already in flight when the ready was decided one call ahead
    // a write is accepted in a call exactly when the ready of the previous call was high
    let (mut f, mut be) = front(AvlFault::None);
    be.can = false;
    let mut ready = f.cycle(&AvlIn::default(), &mut be).ready;
    let mut n = 0;
    for _ in 0..200 {
        if ready {
            n += 1;
        }
        ready = f.cycle(&wr(3, ALL_LANES, 1), &mut be).ready;
    }
    assert_eq!(n, 49);
    assert!(!ready);
}

#[test]
fn idle_is_false_while_anything_is_queued_pending_or_mid_burst() {
    // an operation waits for the backend
    let (mut f, mut be) = front(AvlFault::None);
    be.can = false;
    assert!(f.idle());
    f.cycle(&wr(3, ALL_LANES, 1), &mut be);
    assert!(!f.idle(), "ops");
    be.can = true;
    f.cycle(&AvlIn::default(), &mut be);
    assert!(f.idle());
    // a read waits for its data in the backend
    let (mut f, mut be) = front(AvlFault::None);
    be.answer = false;
    f.cycle(&rd(3, 1), &mut be);
    f.cycle(&AvlIn::default(), &mut be);
    assert!(!f.idle(), "pend");
    be.out.extend(be.held.drain(..));
    f.cycle(&AvlIn::default(), &mut be);
    f.cycle(&AvlIn::default(), &mut be);
    assert!(f.idle());
    // a read burst whose words all come back at once queues them for delivery, one per clock
    let (mut f, mut be) = front(AvlFault::None);
    be.answer = false;
    for k in 0..8 {
        f.cycle(&if k == 0 { rd(3, 6) } else { AvlIn::default() }, &mut be);
    }
    be.out.extend(be.held.drain(..));
    let mut busy = 0;
    for _ in 0..10 {
        let o = f.cycle(&AvlIn::default(), &mut be);
        if o.readdatavalid {
            busy += 1;
            if busy < 6 {
                assert!(!f.idle(), "rq after {busy} words");
            }
        }
    }
    assert_eq!(busy, 6);
    assert!(f.idle());
    // a write burst between two beats
    let (mut f, mut be) = front(AvlFault::None);
    f.cycle(&wr(3, ALL_LANES, 3), &mut be);
    for _ in 0..3 {
        f.cycle(&AvlIn::default(), &mut be);
    }
    assert!(!f.idle(), "wcur");
    f.cycle(&wr(0, ALL_LANES, 1), &mut be);
    f.cycle(&wr(0, ALL_LANES, 1), &mut be);
    f.cycle(&AvlIn::default(), &mut be);
    assert!(f.idle());
}

/// Two read bursts of two words are accepted and their four operations are in the backend; the backend then answers one word per call from call 4 on.
/// Returns the calls (counted from the first read) in which a readdatavalid was seen, and the data.
fn drip(fault: AvlFault, answers: usize, calls: usize) -> Vec<(usize, [u8; BEAT])> {
    let (mut f, mut be) = front(fault);
    be.answer = false;
    let mut v = vec![];
    let mut given = 0;
    for n in 0..calls {
        let i = match n {
            0 => rd(10, 2),
            1 => rd(20, 2),
            _ => AvlIn::default(),
        };
        if n >= 4 && given < answers {
            let h = be.held.pop_front().unwrap();
            be.out.push_back(h);
            given += 1;
        }
        let o = f.cycle(&i, &mut be);
        if o.readdatavalid {
            v.push((n, o.readdata));
        }
    }
    v
}

#[test]
fn ord_swap_needs_both_bursts_whole_before_it_swaps() {
    // words arrive in calls 4, 5, 6, 7: the second burst is whole in call 7, and then the pair comes out swapped, in that call
    let v = drip(AvlFault::OrdSwap, 4, 30);
    assert_eq!(v.iter().map(|x| x.0).collect::<Vec<_>>(), vec![7, 8, 9, 10]);
    assert_eq!(v.iter().map(|x| x.1[0]).collect::<Vec<_>>(), vec![20, 21, 10, 11]);
    // without the fault the first burst comes out as soon as it is whole
    let v = drip(AvlFault::None, 4, 30);
    assert_eq!(v.iter().map(|x| (x.0, x.1[0])).collect::<Vec<_>>(), vec![(4, 10), (5, 11), (6, 20), (7, 21)]);
}

#[test]
fn ord_swap_counts_its_hold_from_the_clock_the_first_burst_is_whole() {
    // the second burst never gets its data: the first is released 600 clocks after it became whole (call 5)
    let v = drip(AvlFault::OrdSwap, 2, 700);
    assert_eq!(v.iter().map(|x| (x.0, x.1[0])).collect::<Vec<_>>(), vec![(5 + 599, 10), (5 + 600, 11)]);
}
