// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains, clippy::too_many_arguments)]
//! The observers of the Re-timer exit flows (U4L-X6 .. X10) at the limit and one step either side, on synthetic streams (no Port): a timeline of what enters and what leaves a
//! Re-timer, built from LFPS bursts and Training Sequences, is fed to `LaneRtChk`. A clean exit is the base; each test moves one instant or one count.
use usb4_ll::gen4::{self, TsKind};
use usb4_ll::lane::LaneTx4;
use usb4_ll::lane_rt::{LaneRt, LaneRtChk};
use usb4_ll::line::*;
use usb4_ll::t::*;

const TICK: u64 = 1094;
const PER: u64 = 36; // an LFPS cycle in line units (18 high, 18 low: 39.4 ns)

struct Tl {
    io: [[Vec<[Word; 3]>; 2]; 2], // [in / out][direction][tick]
}

impl Tl {
    fn new(ticks: usize) -> Tl {
        Tl { io: [[vec![[Word::EI; 3]; ticks], vec![[Word::EI; 3]; ticks]], [vec![[Word::EI; 3]; ticks], vec![[Word::EI; 3]; ticks]]] }
    }
    fn tk(ps: u64) -> usize {
        (ps / TICK) as usize
    }
    fn lfps(&mut self, out: usize, d: usize, lane: usize, start_ps: u64, cycles: u64) {
        let s = Tl::tk(start_ps);
        for i in 0..(cycles * PER) as usize {
            self.io[out][d][s + i][lane] = Word::lfps((i as u64 % PER) < PER / 2);
        }
    }
    /// `cycles` whole LFPS cycles and then a high half cycle (a burst that ends in the middle of a cycle).
    fn lfps_partial(&mut self, out: usize, d: usize, lane: usize, start_ps: u64, cycles: u64) {
        self.lfps(out, d, lane, start_ps, cycles);
        let s = Tl::tk(start_ps) + (cycles * PER) as usize;
        for i in 0..(PER / 2) as usize {
            self.io[out][d][s + i][lane] = Word::lfps(true);
        }
    }
    /// `count` Training Sequences on `lanes` lanes starting at `start_ps`; returns the end time.
    fn ts(&mut self, out: usize, d: usize, lanes: usize, start_ps: u64, tx: &mut [LaneTx4], kind: TsKind, value: u8, count: usize) -> u64 {
        let s = Tl::tk(start_ps);
        let mut n = 0;
        for _ in 0..count {
            for l in 0..lanes {
                tx[l].ts(kind, value);
            }
            for _ in 0..16 {
                for l in 0..lanes {
                    self.io[out][d][s + n][l] = tx[l].q.pop_front().unwrap();
                }
                n += 1;
            }
        }
        (s + n) as u64 * TICK
    }
    fn clksw(&mut self, out: usize, d: usize, lanes: usize, start_ps: u64, dur_ps: u64) {
        let s = Tl::tk(start_ps);
        for i in 0..Tl::tk(dur_ps) {
            for l in 0..lanes {
                self.io[out][d][s + i][l] = Word::set(&gen4::TS2_CLKSW, false);
            }
        }
    }
    /// The output of direction `d` follows its input `lat` units later from `from_ps` on.
    fn fwd(&mut self, d: usize, from_ps: u64, lat: usize, n: usize) {
        let s = Tl::tk(from_ps);
        for i in 0..n {
            self.io[1][d][s + i] = self.io[0][d][s + i - lat];
        }
    }
    fn run(&self, chk: &mut LaneRtChk, ticks: usize) {
        for k in 0..ticks {
            let t = k as u64 * TICK;
            for d in 0..2 {
                let mut i = Pins::IDLE;
                let mut o = Pins::IDLE;
                i.lane = self.io[0][d][k];
                o.lane = self.io[1][d][k];
                chk.feed(t, d, &i, &o);
            }
        }
    }
}

fn ids(chk: &LaneRtChk) -> Vec<&'static str> {
    chk.rule_ids().into_iter().collect()
}

fn fresh(cl: u8, t_off: u64) -> LaneRtChk {
    let rt = LaneRt::new(Gen::G4, 1, 1, 2, 0);
    let mut c = LaneRtChk::new(Gen::G4, &rt, 2);
    c.assume_off(t_off, cl);
    c
}

fn txs() -> Vec<LaneTx4> {
    vec![LaneTx4::new(0), LaneTx4::new(1)]
}

/// The knobs of the CL1 / CL2 exit script. Everything is in ps from the first LFPS cycle at Port A (T0).
#[derive(Clone)]
struct P {
    cl: u8,
    /// Port A's transmitter answers after this; Port B's transmitter forwards after this (from T0); Router B answers after `wake_b`.
    ans: u64,
    fwd: u64,
    wake_b: u64,
    /// LFPS cycles of the answer on Port A, the idle before TS1, the number of TS1 with Indication 2h, the number of TS2 with 4h, the delay of TS2.clksw after the conditions, its length,
    /// the time after TS3 at which forwarding starts at the latest.
    cyc_a: u64,
    predata: u64,
    n_ts1_2: usize,
    n_ts2_4: usize,
    sw_delay: u64,
    sw_len: u64,
    /// Time since the transmitter of Port A went off at T0 (tEnterLFPS3).
    off_ago: u64,
    /// The first Training Sequence of Port A's transmitter: TS1 with this Indication.
    first_ind: u8,
    /// TS2 with 4h before any TS2 reached the receiver.
    eq_early: bool,
    /// The receiver has no TS3 before the clock switch.
    no_ts3: bool,
    /// Port A's transmitter sends a TS3 of its own after the TS2.
    own_ts3: bool,
    /// Fewer TS2 with 4h on Port B than 16.
    n_ts2_4_b: usize,
    /// The Routers send TS2 with this Indication (4h normally).
    rx_ts2_val: u8,
    /// Port A's receiver sees no LFPS at all; Port A's transmitter sends no answer LFPS.
    no_rx_a: bool,
    no_ans_a: bool,
    /// Router B never answers: Port B's receiver sees no LFPS while its transmitter forwards Router A's.
    no_rx_b: bool,
}

fn base(cl: u8) -> P {
    P { cl, ans: 500 * NS, fwd: 1 * US, wake_b: 10 * US, cyc_a: 16, predata: 100 * NS, n_ts1_2: 16, n_ts2_4: 16, sw_delay: 1 * US, sw_len: 2500 * NS, off_ago: 25 * US, first_ind: 1, eq_early: false, no_ts3: false, own_ts3: false, n_ts2_4_b: 16, rx_ts2_val: 4, no_rx_a: false, no_ans_a: false, no_rx_b: false }
}

fn exit_chk(p: &P) -> LaneRtChk {
    let t0: u64 = 40 * US;
    let ticks = Tl::tk(t0 + 400 * US);
    let mut tl = Tl::new(ticks);
    let rb = t0 + p.wake_b; // Router B's first LFPS
    // receivers: Router A and B send LFPS, then TS1 (1h, 2h), TS2 (4h), TS3 (5h) with their own generators
    let mut c = fresh(p.cl, t0.saturating_sub(p.off_ago));
    // Port A: the Router's LFPS lasts until the Re-timer's answer stops
    if !p.no_ans_a {
        tl.lfps(1, 1, 0, t0 + p.ans, p.cyc_a);
    }
    let a_end = t0 + p.ans + p.cyc_a * PER * TICK;
    if !p.no_rx_a {
        tl.lfps(0, 0, 0, t0, (a_end - t0) / (PER * TICK) + 1);
    }
    // Port B
    let fwd_cycles = (rb - (t0 + p.fwd)) / (PER * TICK) + 1 + 16;
    tl.lfps(1, 0, 0, t0 + p.fwd, fwd_cycles);
    let b_end = t0 + p.fwd + fwd_cycles * PER * TICK;
    if !p.no_rx_b {
        tl.lfps(0, 1, 0, rb, (b_end - rb) / (PER * TICK) + 1);
    }
    // the Routers' Training Sequences: TS1 (1h, 2h), TS2 (4h), TS3 (5h)
    let mut rx_ts3 = [0u64; 2];
    for (port, lfps_end) in [(0usize, a_end), (1usize, b_end)] {
        let mut rx = txs();
        let mut s = lfps_end + 100 * NS;
        s = tl.ts(0, port, 2, s, &mut rx, TsKind::Ts1, 1, 4);
        s = tl.ts(0, port, 2, s, &mut rx, TsKind::Ts1, 2, 8);
        for l in 0..2 {
            rx[l].ts.load_prts(l);
        }
        if p.eq_early && port == 0 {
            s += 2 * US; // the first TS2 reaches the receiver late
        }
        s = tl.ts(0, port, 2, s, &mut rx, TsKind::Ts2, p.rx_ts2_val, 20);
        rx_ts3[port] = s + 16 * TICK;
        if !p.no_ts3 {
            tl.ts(0, port, 2, s, &mut rx, TsKind::Ts3, 5, 40);
        }
    }
    // the Re-timer's transmitters
    let mut end4 = [0u64; 2];
    let mut after = [0u64; 2];
    for (port, lfps_end) in [(0usize, a_end), (1usize, b_end)] {
        let out_d = 1 - port;
        let mut tx = txs();
        let mut s = lfps_end + p.predata;
        let first = if port == 0 { p.first_ind } else { 1 };
        if first == 1 {
            s = tl.ts(1, out_d, 2, s, &mut tx, TsKind::Ts1, 1, 4);
        } else {
            s = tl.ts(1, out_d, 2, s, &mut tx, TsKind::Ts1, 2, 1);
        }
        s = tl.ts(1, out_d, 2, s, &mut tx, TsKind::Ts1, 2, if port == 0 { p.n_ts1_2 } else { 20 });
        for l in 0..2 {
            tx[l].ts.load_prts(l);
        }
        if !p.eq_early {
            s = tl.ts(1, out_d, 2, s, &mut tx, TsKind::Ts2, 3, 2);
        }
        s = tl.ts(1, out_d, 2, s, &mut tx, TsKind::Ts2, 4, if port == 0 { p.n_ts2_4 } else { p.n_ts2_4_b });
        end4[port] = s;
        if p.own_ts3 && port == 0 {
            s = tl.ts(1, out_d, 2, s, &mut tx, TsKind::Ts3, 5, 1);
        }
        after[port] = s;
    }
    // the clock switch of the channel that ends in each transmitter: when TS3 reached the other Port's receiver and both transmitters sent their 16 TS2 with 4h
    for q in 0..2usize {
        let out_d = 1 - q;
        let pr = 1 - q;
        let cond = end4[q].max(end4[pr]).max(rx_ts3[pr]);
        let sw = cond.max(after[q]) + p.sw_delay;
        tl.clksw(1, out_d, 2, sw, p.sw_len);
        // the receiver of the channel keeps sending TS3: forward it with the latency of the model
        tl.fwd(out_d, sw + p.sw_len, 28, 400);
    }
    tl.run(&mut c, ticks);
    c
}

fn exit(p: &P) -> Vec<&'static str> {
    ids(&exit_chk(p))
}

#[test]
fn a_clean_cl1_and_cl2_exit_has_no_violation() {
    for cl in [1u8, 2] {
        let c = exit_chk(&base(cl));
        assert!(c.hits().is_empty(), "CL{cl}: {:?}", c.hits());
    }
}

fn with(cl: u8, f: impl Fn(&mut P)) -> Vec<&'static str> {
    let mut p = base(cl);
    p.wake_b = 40 * US;
    f(&mut p);
    exit(&p)
}

// ---- U4L-X6: the answer and the forward --------------------------------------------------------------------------------------------------------------

#[test]
fn x6_the_forward_is_due_within_tobclxforwardlfps() {
    for (cl, lim) in [(1u8, 10 * US), (2, 20 * US)] {
        assert!(with(cl, |p| p.fwd = lim).is_empty(), "CL{cl} at the limit");
        assert_eq!(with(cl, |p| p.fwd = lim + 3 * TICK), ["U4L-X6"], "CL{cl} beyond it");
    }
}

#[test]
fn x6_the_answer_is_due_within_twarmupclx() {
    for (cl, lim) in [(1u8, 21 * US), (2, 250 * US)] {
        let r = with(cl, |p| {
            p.ans = lim;
            p.wake_b = lim + 100 * US;
        });
        assert!(r.is_empty(), "CL{cl} at the limit {r:?}");
        let r = with(cl, |p| {
            p.ans = lim + 3 * TICK;
            p.wake_b = lim + 100 * US;
        });
        assert_eq!(r, ["U4L-X6"], "CL{cl} beyond it");
    }
}

// ---- U4L-X7: the LFPS of a Port -----------------------------------------------------------------------------------------------------------------------

#[test]
fn x7_the_lfps_lasts_16_cycles_after_it_arrived() {
    assert_eq!(with(1, |p| p.cyc_a = 14), ["U4L-X7"]);
    assert!(with(1, |p| p.cyc_a = 15).is_empty(), "one cycle of tolerance for the order the two directions are observed in");
    assert!(with(1, |p| p.cyc_a = 16).is_empty());
}

#[test]
fn x7_the_lfps_lasts_until_tenterlfps3_after_the_transmitter_went_off() {
    assert_eq!(with(1, |p| p.off_ago = 16_800_000), ["U4L-X7"]);
    assert!(with(1, |p| p.off_ago = 16_950_000).is_empty());
    assert!(with(1, |p| p.off_ago = 25 * US).is_empty());
}

#[test]
fn x7_the_lfps_stops_within_tstoplfps2() {
    assert!(with(1, |p| p.cyc_a = 16 + 50).is_empty());
    assert_eq!(with(1, |p| p.cyc_a = 16 + 54), ["U4L-X7"]);
}

#[test]
fn x7_tpredata_is_80_to_120_ns() {
    assert_eq!(with(1, |p| p.predata = 60 * NS), ["U4L-X7"]);
    assert!(with(1, |p| p.predata = 90 * NS).is_empty());
    assert!(with(1, |p| p.predata = 118 * NS).is_empty());
    assert_eq!(with(1, |p| p.predata = 135 * NS), ["U4L-X7"]);
}

// ---- U4L-X8: the Training Sequences ------------------------------------------------------------------------------------------------------------------

#[test]
fn x8_the_first_ts_is_ts1_with_indication_1h() {
    assert_eq!(with(1, |p| p.first_ind = 2), ["U4L-X8"]);
}

#[test]
fn x8_ts2_follows_16_ts1_with_indication_2h() {
    assert_eq!(with(1, |p| p.n_ts1_2 = 15), ["U4L-X8"]);
    assert!(with(1, |p| p.n_ts1_2 = 16).is_empty());
}

#[test]
fn x8_ts2_with_4h_needs_a_ts2_on_every_lane() {
    assert_eq!(with(1, |p| p.eq_early = true), ["U4L-X8"]);
}

#[test]
fn x8_the_clock_switch_needs_ts3_and_16_ts2_with_4h_on_both_ports() {
    assert_eq!(with(1, |p| p.no_ts3 = true), ["U4L-X8"]);
    assert_eq!(with(1, |p| p.n_ts2_4_b = 15), ["U4L-X8"]);
}

#[test]
fn x8_the_re_timer_sends_no_ts3_of_its_own() {
    assert_eq!(with(1, |p| p.own_ts3 = true), ["U4L-X8"]);
}

// ---- U4L-X9: the clock switch -----------------------------------------------------------------------------------------------------------------------

#[test]
fn x9_the_switch_starts_within_ttsdetect_of_the_conditions() {
    assert!(with(1, |p| p.sw_delay = 1900 * NS).is_empty());
    assert_eq!(with(1, |p| p.sw_delay = 2200 * NS), ["U4L-X9"]);
}

#[test]
fn x9_ts2_clksw_lasts_2_to_3_us() {
    assert_eq!(with(1, |p| p.sw_len = 1500 * NS), ["U4L-X9"]);
    assert!(with(1, |p| p.sw_len = 2100 * NS).is_empty());
    assert!(with(1, |p| p.sw_len = 2900 * NS).is_empty());
    assert_eq!(with(1, |p| p.sw_len = 3300 * NS), ["U4L-X9"]);
}

// ---- the one-direction exit: a CL0s exit and the new lane of an asymmetric transition ------------------------------------------------------------------------

/// A scrambled Ordered Set CL0s_EXIT of `phase` as the first Set of a block on lane 0 of direction 1 (the stream of the Port that is not in low power).
fn phase_block(tl: &mut Tl, at_ps: u64, phase: u8, tx: &mut LaneTx4) {
    tx.raw_set(gen4::os_set(gen4::Ctl::Cl0sExit(phase)), true);
    tl.io[0][1][Tl::tk(at_ps)][0] = tx.q.pop_front().unwrap();
}

#[derive(Clone)]
struct Q {
    asym: bool,
    /// LFPS forward after the first LFPS cycle; cycles of the forwarded LFPS; the CL0s_EXIT of Phase 00t arrives at all (it ends the LFPS together with 16 cycles).
    fwd: u64,
    cycles: u64,
    ph0: bool,
    predata: u64,
    first_ind: u8,
    /// TS2 starts before Phase 01t arrived; TS2 with 4h before the receiver's TS2 with 4h.
    ts2_early: bool,
    eq_early: bool,
    sw_delay: u64,
    sw_len: u64,
    no_ts3: bool,
    own_ts3: bool,
    /// Asymmetric: the LT_SwitchAck went by this long before the first LFPS; the transmitter sends LFPS before the receiver detected any.
    ack_ago: u64,
    lfps_first: bool,
    /// The forwarded LFPS ends in the middle of a cycle; no LFPS is forwarded at all.
    partial: bool,
    no_lfps: bool,
}

fn baseq(asym: bool) -> Q {
    Q { asym, fwd: 1 * US, cycles: 24, ph0: true, predata: 100 * NS, first_ind: 1, ts2_early: false, eq_early: false, sw_delay: 1 * US, sw_len: 2500 * NS, no_ts3: false, own_ts3: false, ack_ago: 100 * US, lfps_first: false, partial: false, no_lfps: false }
}

fn one(q: &Q) -> LaneRtChk {
    let lanes = if q.asym { 3 } else { 2 };
    let ll = if q.asym { 2 } else { 0 };
    let mask: Vec<usize> = if q.asym { vec![2] } else { vec![0, 1] };
    let t0: u64 = 200 * US;
    let ticks = Tl::tk(t0 + 100 * US);
    let mut tl = Tl::new(ticks);
    let rt = LaneRt::new(Gen::G4, 1, 1, lanes, 0);
    let mut c = LaneRtChk::new(Gen::G4, &rt, lanes);
    c.set_tscale(20);
    // the initiator is Port 0 (its receiver sees the LFPS), the other Port's transmitter is out[0]
    if q.asym {
        c.assume_asym(1, 1, t0 - q.ack_ago);
    } else {
        c.assume_cl0s(0, t0 - 30 * US);
    }
    // Router I's LFPS and the forward
    let lfps_end = t0 + q.fwd + q.cycles * PER * TICK;
    tl.lfps(0, 0, ll, t0, (lfps_end - t0) / (PER * TICK) + 1);
    let fstart = if q.lfps_first { t0 - 3 * US } else { t0 + q.fwd };
    if q.partial {
        tl.lfps_partial(1, 0, ll, fstart, q.cycles);
    } else if !q.no_lfps {
        tl.lfps(1, 0, ll, fstart, q.cycles + if q.lfps_first { 80 } else { 0 });
    }
    // the stream of the other direction carries the CL0s_EXIT Ordered Sets (scrambled, after a TS4 with Counter Fh)
    let mut r = LaneTx4::new(0);
    r.ts(TsKind::Ts4, 15);
    for i in 0..16 {
        tl.io[0][1][Tl::tk(t0 - 20 * US) + i][0] = r.q.pop_front().unwrap();
    }
    r.activate();
    if q.ph0 {
        phase_block(&mut tl, t0 + q.fwd + 300 * NS, 0, &mut r);
    }
    // Router I's Training Sequences
    let mut rx = txs();
    let mut s = lfps_end + 100 * NS;
    let m = mask.len();
    let put = |tl: &mut Tl, s: u64, tx: &mut Vec<LaneTx4>, kind: TsKind, v: u8, n: usize| -> u64 {
        // a Router's lanes: lane index of the exit
        let lanes_here = lanes;
        let start = Tl::tk(s);
        let mut k = 0;
        for _ in 0..n {
            for l in &mask {
                tx[*l].ts(kind, v);
            }
            for _ in 0..16 {
                for l in &mask {
                    tl.io[0][0][start + k][*l] = tx[*l].q.pop_front().unwrap();
                }
                k += 1;
            }
        }
        let _ = (lanes_here, m);
        s + k as u64 * TICK
    };
    let mut rxl: Vec<LaneTx4> = (0..lanes).map(LaneTx4::new).collect();
    let _ = &mut rx;
    s = put(&mut tl, s, &mut rxl, TsKind::Ts1, 2, 8);
    for l in &mask {
        rxl[*l].ts.load_prts(*l);
    }
    let ts2_4_start = if q.eq_early { s + 3 * US } else { s };
    s = put(&mut tl, ts2_4_start, &mut rxl, TsKind::Ts2, 4, 30);
    let ts3_at = s;
    if !q.no_ts3 {
        put(&mut tl, ts3_at, &mut rxl, TsKind::Ts3, 5, 40);
    }
    let rx_ts2_4 = s;
    // Phase 01t after the Re-timer's TS1(2h) was received: shortly after the Router's TS1(2h)
    let ph1 = lfps_end + 400 * NS + if q.ts2_early { 20 * US } else { 0 };
    phase_block(&mut tl, ph1, 1, &mut r);
    // the Re-timer's transmitter
    let mut tx: Vec<LaneTx4> = (0..lanes).map(LaneTx4::new).collect();
    let mut a = lfps_end + q.predata;
    let put_o = |tl: &mut Tl, s: u64, tx: &mut Vec<LaneTx4>, kind: TsKind, v: u8, n: usize| -> u64 {
        let start = Tl::tk(s);
        let mut k = 0;
        for _ in 0..n {
            for l in &mask {
                tx[*l].ts(kind, v);
            }
            for _ in 0..16 {
                for l in &mask {
                    tl.io[1][0][start + k][*l] = tx[*l].q.pop_front().unwrap();
                }
                k += 1;
            }
        }
        s + k as u64 * TICK
    };
    if q.first_ind == 1 {
        a = put_o(&mut tl, a, &mut tx, TsKind::Ts1, 1, 4);
    }
    a = put_o(&mut tl, a, &mut tx, TsKind::Ts1, 2, 10);
    // TS2 begins once Phase 01t arrived
    let ts2_start = if q.ts2_early { a } else { a.max(ph1 + 100 * NS) };
    let _ = rx_ts2_4;
    for l in &mask {
        tx[*l].ts.load_prts(*l);
    }
    a = put_o(&mut tl, ts2_start, &mut tx, TsKind::Ts2, 3, 2);
    if !q.eq_early {
        // the receiver's TS2 with 4h arrived before this
    }
    a = put_o(&mut tl, a, &mut tx, TsKind::Ts2, 4, 5);
    if q.own_ts3 {
        a = put_o(&mut tl, a, &mut tx, TsKind::Ts3, 5, 1);
    }
    // the clock switch: after TS3 on every lane of the exit
    let t3 = ts3_at + 16 * TICK;
    let sw = a.max(t3) + q.sw_delay;
    for i in 0..Tl::tk(q.sw_len) {
        for l in &mask {
            tl.io[1][0][Tl::tk(sw) + i][*l] = Word::set(&gen4::TS2_CLKSW, false);
        }
    }
    tl.fwd(0, sw + q.sw_len, 28, 300);
    // the opposite direction is forwarded untouched
    tl.fwd(1, 28 * TICK, 28, ticks - 40);
    tl.run(&mut c, ticks);
    c
}

fn one_ids(f: impl Fn(&mut Q), asym: bool) -> Vec<&'static str> {
    let mut q = baseq(asym);
    f(&mut q);
    ids(&one(&q))
}

#[test]
fn a_clean_cl0s_exit_and_a_clean_new_lane_have_no_violation() {
    for asym in [false, true] {
        let c = one(&baseq(asym));
        assert!(c.hits().is_empty(), "asym {asym}: {:?}", c.hits());
    }
}

#[test]
fn x6_the_one_direction_forward_is_due_within_tobcl1forwardlfps() {
    for asym in [false, true] {
        let mut q = baseq(asym);
        q.fwd = 10 * US;
        let c = one(&q);
        assert!(c.hits().is_empty(), "asym {asym} at the limit {:?}", c.hits());
        assert_eq!(one_ids(|q| q.fwd = 10 * US + 3 * TICK, asym), ["U4L-X6"], "asym {asym} beyond it");
    }
}

#[test]
fn x7_the_one_direction_lfps_needs_16_cycles_and_phase_00t() {
    for asym in [false, true] {
        assert_eq!(one_ids(|q| q.cycles = 14, asym), ["U4L-X7"], "asym {asym}: 14 cycles");
        assert!(one_ids(|q| q.cycles = 15, asym).is_empty(), "asym {asym}: 15 cycles (one of tolerance)");
        assert_eq!(one_ids(|q| q.ph0 = false, asym), ["U4L-X7"], "asym {asym}: no Phase 00t");
    }
}

#[test]
fn x7_the_one_direction_tpredata_is_80_to_120_ns() {
    for asym in [false, true] {
        assert_eq!(one_ids(|q| q.predata = 60 * NS, asym), ["U4L-X7"]);
        assert!(one_ids(|q| q.predata = 90 * NS, asym).is_empty());
        assert!(one_ids(|q| q.predata = 118 * NS, asym).is_empty());
        assert_eq!(one_ids(|q| q.predata = 135 * NS, asym), ["U4L-X7"]);
    }
}

#[test]
fn x8_the_one_direction_ts_order() {
    for asym in [false, true] {
        assert_eq!(one_ids(|q| q.first_ind = 2, asym), ["U4L-X8"], "first TS1 2h");
        assert_eq!(one_ids(|q| q.ts2_early = true, asym), ["U4L-X8"], "TS2 before Phase 01t");
        assert_eq!(one_ids(|q| q.no_ts3 = true, asym), ["U4L-X8"], "clock switch without TS3");
        assert_eq!(one_ids(|q| q.own_ts3 = true, asym), ["U4L-X8"], "TS3 of its own");
    }
}

#[test]
fn x9_the_one_direction_clock_switch_times() {
    for asym in [false, true] {
        assert!(one_ids(|q| q.sw_delay = 1900 * NS, asym).is_empty());
        assert_eq!(one_ids(|q| q.sw_delay = 2200 * NS, asym), ["U4L-X9"]);
        assert_eq!(one_ids(|q| q.sw_len = 1500 * NS, asym), ["U4L-X9"]);
        assert!(one_ids(|q| q.sw_len = 2100 * NS, asym).is_empty());
        assert!(one_ids(|q| q.sw_len = 2900 * NS, asym).is_empty());
        assert_eq!(one_ids(|q| q.sw_len = 3300 * NS, asym), ["U4L-X9"]);
    }
}

#[test]
fn x10_the_new_transmitter_waits_for_tactivatenewtx_and_for_lfps_on_the_new_receiver() {
    // the LT_SwitchAck went by 50 us / 20 (tActivateNewTx at time scale 20) before the first LFPS cycle at the receiver, plus the 1 us forward: at 49 us ago the LFPS is 1 us early
    assert!(one_ids(|q| q.ack_ago = 51 * US, true).is_empty(), "the forward is after tActivateNewTx");
    assert!(one_ids(|q| q.ack_ago = 49 * US, true).is_empty(), "within the 1 us the forward takes anyway");
    assert_eq!(one_ids(|q| q.ack_ago = 45 * US, true), ["U4L-X10"], "the LFPS is 4 us before tActivateNewTx elapsed");
    assert!(one_ids(|q| q.lfps_first = true, true).contains(&"U4L-X10"), "LFPS before the receiver detected LFPS");
}

// ---- inputs that no earlier script reaches: each pins one condition of the observers ----------------------------------------------------------------------

fn x8_hits(c: &LaneRtChk) -> usize {
    c.hits().iter().filter(|h| h.0 == usb4_ll::rules::Rule::RtExitTrain).count()
}

#[test]
fn x7_an_answer_without_any_lfps_on_the_receiver_is_flagged() {
    // Router B never answers the forwarded LFPS: Port B's transmitter ends its LFPS with 0 cycles received
    let mut p = base(1);
    p.no_rx_b = true;
    let c = exit_chk(&p);
    assert!(c.hits().iter().any(|h| h.0 == usb4_ll::rules::Rule::RtExitLfpsStop && h.2.contains("(0 cycles received")), "{:?}", c.hits());
}

#[test]
fn x7_tpredata_is_not_checked_on_a_transmitter_that_sent_no_lfps() {
    let mut p = base(1);
    p.wake_b = 40 * US;
    p.no_ans_a = true;
    let c = exit_chk(&p);
    assert!(!ids(&c).contains(&"U4L-X7"), "{:?}", c.hits());
    assert!(ids(&c).contains(&"U4L-X6"), "{:?}", c.hits());
    let mut q = baseq(false);
    q.no_lfps = true;
    let c = one(&q);
    assert!(!ids(&c).contains(&"U4L-X7"), "{:?}", c.hits());
}

#[test]
fn x8_a_ts3_stands_in_for_the_ts2_with_4h_of_the_receiver_in_the_clock_switch_conditions() {
    let mut p = base(1);
    p.wake_b = 40 * US;
    p.rx_ts2_val = 3;
    let c = exit_chk(&p);
    assert!(c.hits().is_empty(), "{:?}", c.hits());
}

#[test]
fn x8_both_ports_need_16_ts2_with_4h_for_each_of_the_two_clock_switches() {
    let mut p = base(1);
    p.wake_b = 40 * US;
    p.n_ts2_4_b = 15;
    assert_eq!(x8_hits(&exit_chk(&p)), 2, "one clock switch per direction, each needs both counts");
}

#[test]
fn x10_a_late_new_receiver_lfps_does_not_make_the_forward_late_and_the_x10_branch_is_asymmetric_only() {
    // the LFPS comes at tActivateNewTx after the LT_SwitchAck, later than 10 us after the first LFPS cycle: not a late forward
    let mut q = baseq(true);
    q.ack_ago = 20 * US;
    q.fwd = 30 * US;
    let c = one(&q);
    assert!(c.hits().is_empty(), "{:?}", c.hits());
    // but 10 us after that instant it is
    let mut q = baseq(true);
    q.ack_ago = 20 * US;
    q.fwd = 40 * US + 3 * TICK;
    assert!(ids(&one(&q)).contains(&"U4L-X6"));
    // an LFPS before the receiver detected one is X10 on an asymmetric transition and no X10 elsewhere
    let mut q = baseq(false);
    q.lfps_first = true;
    assert!(!ids(&one(&q)).contains(&"U4L-X10"));
}

#[test]
fn x7_the_one_direction_lfps_cycle_count_counts_a_cycle_that_ends_high() {
    // 14 whole cycles and the high half of a 15th: 15 cycles started (one of tolerance), no violation of the count
    for asym in [false, true] {
        let mut q = baseq(asym);
        q.partial = true;
        q.cycles = 14;
        let c = one(&q);
        assert!(!c.hits().iter().any(|h| h.2.contains("LFPS stopped after")), "asym {asym}: {:?}", c.hits());
    }
}

#[test]
fn x7_the_one_direction_lfps_count_is_flagged_when_the_lfps_ends_not_when_forwarding_resumes() {
    for asym in [false, true] {
        let mut q = baseq(asym);
        q.cycles = 14;
        let c = one(&q);
        let t0: u64 = 200 * US;
        let lfps_end = t0 + q.fwd + q.cycles * PER * TICK;
        let h = c.hits().iter().find(|h| h.0 == usb4_ll::rules::Rule::RtExitLfpsStop).expect("flagged");
        assert!(h.1 <= lfps_end + 2 * TICK, "asym {asym}: flagged at {} ps, the LFPS ended at {} ps", h.1, lfps_end);
    }
}

#[test]
fn x7_the_lfps_stops_within_tstoplfps2_of_the_end_of_the_16th_cycle_to_the_cycle() {
    // the conditions to stop held at the end of the 16th cycle after detection; tStopLFPS2 (2 us = 50.8 cycles of 39.4 ns) plus one unit of tolerance later the LFPS must be over
    assert!(with(1, |p| p.cyc_a = 16 + 50).is_empty(), "16 + 50 cycles");
    assert_eq!(with(1, |p| p.cyc_a = 16 + 51), ["U4L-X7"], "16 + 51 cycles");
}
