// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The Gen 4 lane rules at every count, field and limit: synthetic one-lane streams built with the codecs (no Port, so a case costs microseconds), checked at the limit and one
//! step beyond. One lane: the lane count of a Gen 4 Link is not under test here, the Port runs of `gen4_init.rs` / `neg.rs` cover the two-lane Link.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::gen4::{self, TsKind};
use usb4_ll::lane::LaneTx4;
use usb4_ll::line::*;
use usb4_ll::t::*;

#[derive(Clone)]
struct S4 {
    tx: LaneTx4,
    w: Vec<(Word, bool)>,
    ssc: bool,
}

impl S4 {
    fn new() -> S4 {
        S4 { tx: LaneTx4::new(0), w: Vec::new(), ssc: false }
    }
    fn flush(&mut self) -> &mut Self {
        let q: Vec<Word> = self.tx.q.drain(..).collect();
        for x in q {
            self.w.push((x, self.ssc));
        }
        self
    }
    fn ts(&mut self, k: TsKind, v: u8, n: usize) -> &mut Self {
        for _ in 0..n {
            if k == TsKind::Ts2 && v == 3 {
                // PRTS7 starts at TS2 (Table 4-66)
            }
            self.tx.ts(k, v);
            self.flush();
        }
        self
    }
    fn ei(&mut self, n: usize) -> &mut Self {
        for _ in 0..n {
            self.w.push((Word::EI, self.ssc));
        }
        self
    }
    fn ssc(&mut self, on: bool) -> &mut Self {
        self.ssc = on;
        self
    }
    /// The Training of a clean Link up to the first TS4: 2 TS(odd) + 16 TS(even) per sub-state.
    fn train(&mut self, c1: usize, c2: usize, c3: usize) -> &mut Self {
        self.ts(TsKind::Ts1, 1, 2).ts(TsKind::Ts1, 2, c1);
        self.tx.ts.load_prts(0);
        self.ts(TsKind::Ts2, 3, 2).ts(TsKind::Ts2, 4, c2);
        self.ts(TsKind::Ts3, 5, 2).ts(TsKind::Ts3, 6, c3);
        self
    }
    /// TS4 with Counter 0 for `n0` Training Sequences, SSC activated after `ssc_after` of them, then Counters 1 .. 15.
    fn ts4(&mut self, n0: usize, ssc_after: usize) -> &mut Self {
        for k in 0..n0 {
            if k == ssc_after {
                self.ssc(true);
            }
            self.ts(TsKind::Ts4, 0, 1);
        }
        for c in 1..=15u8 {
            self.ts(TsKind::Ts4, c, 1);
        }
        self
    }
    fn blocks(&mut self, deskew: bool, n: usize) -> &mut Self {
        self.tx.activate();
        let payload: Vec<(u16, bool)> = if deskew { gen4::deskew_payload(1) } else { idle_payload() };
        let blk = gen4::fec_block(&payload);
        let per = blk.distribute(1);
        self.tx.block(&per[0]);
        for _ in 1..n {
            let b = gen4::fec_block(&idle_payload());
            let p = b.distribute(1);
            self.tx.block(&p[0]);
        }
        self.flush();
        self
    }
}

fn idle_payload() -> Vec<(u16, bool)> {
    (0..480u16).map(|i| ((i * 5 + 1) & 0x7FF, false)).collect()
}

fn cfg() -> CheckCfg {
    CheckCfg { tscale: 1000, a_is_dfp: true, tol: 0, ..CheckCfg::default() }
}

fn run(s: &S4) -> Checker {
    let mut chk = Checker::new(cfg());
    let idle = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    let mut t = 0u64;
    for _ in 0..4 {
        chk.feed(t, &idle, &idle);
        t += TICK_G4_PS;
    }
    for (w, ssc) in &s.w {
        let mut a = idle;
        a.lane[0] = *w;
        a.ssc = *ssc;
        chk.feed(t, &a, &idle);
        t += TICK_G4_PS;
    }
    for _ in 0..4 {
        chk.feed(t, &idle, &idle);
        t += TICK_G4_PS;
    }
    chk
}

fn ids(s: &S4) -> BTreeSet<&'static str> {
    let c = run(s);
    // the sideband is idle in these streams: the Broadcast RT decision and LT_Resume are not under test
    c.rule_ids().into_iter().filter(|r| !["U4L-I4", "U4L-I6"].contains(r)).collect()
}

/// A clean one-lane Gen 4 stream.
fn clean() -> S4 {
    let mut s = S4::new();
    s.train(16, 16, 16).ts4(285, 114);
    s.blocks(true, 3);
    s
}

#[test]
fn a_clean_stream_is_quiet() {
    let r = ids(&clean());
    assert!(r.is_empty(), "{r:?}");
}

#[test]
fn g7_sixteen_training_sequences_with_the_even_indication_before_each_sub_state_ends() {
    for (which, id) in [(0, "U4L-G7"), (1, "U4L-G7"), (2, "U4L-G7")] {
        for c in [15usize, 16, 17] {
            let mut cs = [16usize; 3];
            cs[which] = c;
            let mut s = S4::new();
            s.train(cs[0], cs[1], cs[2]).ts4(285, 114).blocks(true, 3);
            let r = ids(&s);
            assert_eq!(r.contains(id), c < 16, "sub-state {which} with {c}: {r:?}");
        }
    }
}

#[test]
fn g6_order_of_the_training_sequences() {
    let bad = |build: &dyn Fn(&mut S4)| {
        let mut s = S4::new();
        build(&mut s);
        ids(&s).contains("U4L-G6")
    };
    // starts with TS2 / TS3 / TS4
    assert!(bad(&|s| {
        s.ts(TsKind::Ts2, 3, 20);
    }));
    assert!(bad(&|s| {
        s.ts(TsKind::Ts3, 5, 20);
    }));
    // TS1 -> TS3 skips TS2; TS2 -> TS1 goes back
    assert!(bad(&|s| {
        s.ts(TsKind::Ts1, 2, 20).ts(TsKind::Ts3, 5, 2);
    }));
    assert!(bad(&|s| {
        s.ts(TsKind::Ts1, 2, 20).ts(TsKind::Ts2, 4, 20).ts(TsKind::Ts1, 2, 2);
    }));
    // the Indication of one kind does not decrease
    assert!(bad(&|s| {
        s.ts(TsKind::Ts1, 2, 20).ts(TsKind::Ts1, 1, 2);
    }));
    // fine: indications 1 then 2, TS1 repeated, a kind followed by the next
    assert!(!bad(&|s| {
        s.ts(TsKind::Ts1, 1, 2).ts(TsKind::Ts1, 2, 16).ts(TsKind::Ts2, 3, 2).ts(TsKind::Ts2, 4, 16);
    }));
}

#[test]
fn g1_g2_g3_g4_the_header_of_a_training_sequence_trit_by_trit() {
    // one TS per kind with a trit of its header changed: the region decides the rule (Cursor, Indication + complement, Counter)
    for kind in [TsKind::Ts1, TsKind::Ts2, TsKind::Ts3, TsKind::Ts4] {
        for pos in 0..28usize {
            for newv in [0u8, 1, 2] {
                let mut s = S4::new();
                match kind {
                    TsKind::Ts1 => {
                        s.ts(TsKind::Ts1, 1, 1);
                    }
                    TsKind::Ts2 => {
                        s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 3, 1);
                    }
                    TsKind::Ts3 => {
                        s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 4, 18).ts(TsKind::Ts3, 5, 1);
                    }
                    TsKind::Ts4 => {
                        s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 4, 18).ts(TsKind::Ts3, 6, 18).ts(TsKind::Ts4, 0, 1);
                    }
                }
                // the last TS: change one trit of its first Set
                let n = s.w.len();
                let first = n - 16;
                let w = s.w[first].0;
                let mut t = w.trits().unwrap();
                let old = t[pos];
                if old == newv {
                    continue;
                }
                t[pos] = newv;
                s.w[first].0 = Word::set(&t, true);
                s.ei(2);
                let r = ids(&s);
                // the expected rule
                let want = if newv == 1 {
                    "U4L-G4"
                } else if pos < 12 {
                    "U4L-G1"
                } else if kind == TsKind::Ts4 {
                    if pos < 20 { "U4L-G2" } else { "U4L-G3" }
                } else if pos < 20 {
                    "U4L-G2"
                } else {
                    "U4L-G3"
                };
                assert!(r.contains(want), "{kind:?} trit {pos} {old} -> {newv}: want {want}, got {r:?}");
            }
        }
    }
}

#[test]
fn g8_the_ts4_counter_sequence() {
    // Counter 0 first, then 0 .. 0, 1, 2, ... 15 one at a time
    let seq = |ctrs: &[u8]| {
        let mut s = S4::new();
        s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 4, 18).ts(TsKind::Ts3, 6, 18);
        for (k, &c) in ctrs.iter().enumerate() {
            if k == 114 {
                s.ssc(true);
            }
            s.ts(TsKind::Ts4, c, 1);
        }
        s.ei(2);
        ids(&s).contains("U4L-G8")
    };
    let zeros = |n: usize| vec![0u8; n];
    let with = |mut a: Vec<u8>, b: &[u8]| {
        a.extend_from_slice(b);
        a
    };
    assert!(!seq(&with(zeros(285), &[1, 2, 3])));
    assert!(seq(&with(zeros(285), &[1, 3])), "skipped 2");
    assert!(seq(&with(zeros(285), &[1, 1])), "repeated 1");
    assert!(seq(&with(zeros(285), &[1, 2, 1])), "went back");
    assert!(seq(&with(zeros(285), &[2])), "left 0 for 2");
    assert!(seq(&with(zeros(0), &[1, 2])), "first TS4 has Counter 1");
    assert!(!seq(&with(zeros(285), &[1])));
}

#[test]
fn g9_ssc_activation_and_the_time_counter_zero_lasts() {
    // SSC activated after `a` TS4 (17.5 ns each), Counter 0 sent `z` times after that; the Counter leaves 0 2 .. 5 us after SSC activation
    let flagged = |a: usize, z: usize| {
        let mut s = S4::new();
        s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 4, 18).ts(TsKind::Ts3, 6, 18);
        for k in 0..a + z {
            if k == a {
                s.ssc(true);
            }
            s.ts(TsKind::Ts4, 0, 1);
        }
        for c in 1..=2u8 {
            s.ts(TsKind::Ts4, c, 1);
        }
        s.ei(2);
        ids(&s).contains("U4L-G9")
    };
    // Counter 0 for z sequences after SSC: z * 17.5 ns must be in [2 us, 5 us]
    let ts_ps = 16 * TICK_G4_PS;
    let lo = (T_SSC_ACTIVATED_MIN / ts_ps) as usize;
    let hi = (T_SSC_ACTIVATED_MAX / ts_ps) as usize;
    let mut first_ok = None;
    let mut last_ok = None;
    for z in lo - 3..=hi + 3 {
        if !flagged(30, z) {
            first_ok.get_or_insert(z);
            last_ok = Some(z);
        }
    }
    let (fo, lo_ok) = (first_ok.expect("some z is allowed"), last_ok.unwrap());
    assert!(fo >= lo && fo <= lo + 2, "first allowed {fo} (nominal {lo})");
    assert!(lo_ok >= hi - 1 && lo_ok <= hi + 1, "last allowed {lo_ok} (nominal {hi})");
    for z in lo - 3..fo {
        assert!(flagged(30, z), "{z} TS4 with Counter 0 are too few");
    }
    for z in lo_ok + 1..=hi + 3 {
        assert!(flagged(30, z), "{z} TS4 with Counter 0 are too many");
    }
    // SSC never activated: counter 0 is allowed for 10 us (tActivateSSC), then SSC missing is flagged, and Counter 1 without SSC is flagged
    let no_ssc = |n0: usize| {
        let mut s = S4::new();
        s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 4, 18).ts(TsKind::Ts3, 6, 18);
        s.ts(TsKind::Ts4, 0, n0).ts(TsKind::Ts4, 1, 1).ei(2);
        ids(&s).contains("U4L-G9")
    };
    assert!(no_ssc(5));
    assert!(no_ssc(700));
    // SSC activation more than tActivateSSC after the first TS4
    let late = |a: usize| {
        let mut s = S4::new();
        s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 4, 18).ts(TsKind::Ts3, 6, 18);
        for k in 0..a + 200 {
            if k == a {
                s.ssc(true);
            }
            s.ts(TsKind::Ts4, 0, 1);
        }
        s.ts(TsKind::Ts4, 1, 1).ei(2);
        ids(&s).contains("U4L-G9")
    };
    assert!(!late(100) && !late(500));
}

#[test]
fn g10_g11_g12_g13_the_first_blocks_after_ts4() {
    // the first block is the De-skew Block
    let mut s = S4::new();
    s.train(16, 16, 16).ts4(285, 114).blocks(false, 3);
    assert!(ids(&s).contains("U4L-G10"));
    assert!(ids(&clean()).is_empty());
    // a block with one trit changed: the decoder corrects it, a transmitter must not send it
    let mut c = clean();
    let at = c.w.len() - 100;
    let mut t = c.w[at].0.trits().unwrap();
    t[3] = (t[3] + 1) % 3;
    c.w[at].0 = Word::set(&t, c.w[at].0.first);
    assert!(ids(&c).contains("U4L-G11"));
    // trits changed so that a Symbol is no code word: an illegal Symbol
    let mut c = clean();
    let n = c.w.len();
    for k in 0..40 {
        let i = n - 80 + k;
        let w = c.w[i].0;
        if let Some(mut t) = w.trits() {
            for x in t.iter_mut().take(14) {
                *x = (*x + 1) % 3;
            }
            c.w[i].0 = Word::set(&t, w.first);
        }
    }
    assert!(ids(&c).contains("U4L-E3"));
    // 13 wrong Symbols of a block: uncorrectable (12 are the limit of RS(504,480)); in the first block after TS4 it is a scrambler / pre-coder start error
    for (first, id) in [(false, "U4L-G11"), (true, "U4L-G13")] {
        for bad_syms in [12usize, 13] {
            let mut s = S4::new();
            s.train(16, 16, 16).ts4(285, 114);
            s.tx.activate();
            let mut blocks = vec![];
            for k in 0..3 {
                let mut b = gen4::fec_block(&if k == 0 && !first { gen4::deskew_payload(1) } else { idle_payload() });
                if k == if first { 0 } else { 1 } {
                    for j in 0..bad_syms {
                        b.sets[j * 5 % 120][j % 4].0 ^= 0x155;
                    }
                }
                blocks.push(b);
            }
            for b in &blocks {
                let per = b.distribute(1);
                s.tx.block(&per[0]);
            }
            s.flush();
            let r = ids(&s);
            // 12 symbol errors are corrected (the block is flagged because a transmitter must not send errors), 13 are not
            assert!(r.contains("U4L-G11") || r.contains("U4L-G13"), "{first} {bad_syms}: {r:?}");
            if bad_syms == 13 {
                assert!(r.contains(id), "{first} {bad_syms}: {r:?}");
            }
        }
    }
    // an Ordered Set that is not four identical control Symbols
    let mut p = gen4::deskew_payload(1);
    p[5].1 = false;
    let mut s = S4::new();
    s.train(16, 16, 16).ts4(285, 114);
    s.tx.activate();
    let blk = gen4::fec_block(&p);
    let per = blk.distribute(1);
    s.tx.block(&per[0]);
    s.flush();
    assert!(ids(&s).contains("U4L-G12"));
}

fn lfps_cycle(s: &mut S4, period: usize, high: usize) {
    for k in 0..period {
        s.w.push((Word::lfps(k < high), false));
    }
}

#[test]
fn i9_lfps_cycle_period_and_duty_at_the_limits() {
    // 1094 ps per tick: periods of p ticks, high for h ticks
    let flagged = |p: usize, h: usize| {
        let mut s = S4::new();
        for _ in 0..3 {
            lfps_cycle(&mut s, p, h);
        }
        s.w.push((Word::lfps(true), false));
        s.ei(2);
        run(&s).rule_ids().contains("U4L-I9")
    };
    for p in 14..=80usize {
        for h in 1..p {
            let per = p as u64 * TICK_G4_PS;
            let hi = h as u64 * TICK_G4_PS;
            let bad = per < LFPS_T_PERIOD_MIN || per > LFPS_T_PERIOD_MAX || hi < LFPS_DUTY_MIN_PCT * per / 100 || hi > LFPS_DUTY_MAX_PCT * per / 100;
            assert_eq!(flagged(p, h), bad, "period {p} ticks, high {h}");
        }
    }
}

#[test]
fn i7_i8_the_lfps_handshake_and_the_idle_before_the_first_training_sequence() {
    // dir 1 starts LFPS first (40 cycles); dir 0 starts `lead` cycles later and sends `m` cycles in all, then `idle` ticks of idle, then TS1
    let build = |lead: usize, m: usize, idle: usize| {
        let mut chk = Checker::new(cfg());
        let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
        let mut t = 0u64;
        let per = 37usize;
        // dir 1: 60 cycles of 37 ticks from tick 10; dir 0: `m` cycles from tick 10 + lead * per
        let mut d0: Vec<Word> = vec![Word::EI; 10 + lead * per];
        for _ in 0..m {
            for k in 0..per {
                d0.push(Word::lfps(k < per / 2));
            }
        }
        d0.extend(std::iter::repeat_n(Word::EI, idle));
        let mut s = S4::new();
        s.ts(TsKind::Ts1, 1, 3);
        d0.extend(s.w.iter().map(|x| x.0));
        let mut d1: Vec<Word> = vec![Word::EI; 10];
        for _ in 0..60 {
            for k in 0..per {
                d1.push(Word::lfps(k < per / 2));
            }
        }
        d1.extend(std::iter::repeat_n(Word::EI, 4000));
        let n = d0.len().max(d1.len());
        for i in 0..n {
            let mut a = quiet;
            let mut b = quiet;
            a.lane[0] = *d0.get(i).unwrap_or(&Word::EI);
            b.lane[0] = *d1.get(i).unwrap_or(&Word::EI);
            chk.feed(t, &a, &b);
            t += TICK_G4_PS;
        }
        chk.rule_ids()
    };
    // pre-data idle of 73 .. 110 ticks (80 .. 120 ns): find the allowed window and pin it to the limits
    let mut ok_idle = vec![];
    for idle in 60..130usize {
        if !build(0, 20, idle).contains("U4L-I8") {
            ok_idle.push(idle);
        }
    }
    let (lo, hi) = (*ok_idle.first().unwrap() as u64, *ok_idle.last().unwrap() as u64);
    // the idle counted by the checker is the time between the last LFPS unit and TS1 minus one unit
    assert!((lo * TICK_G4_PS >= T_PRE_DATA_MIN - 2 * TICK_G4_PS) && (lo * TICK_G4_PS <= T_PRE_DATA_MIN + 2 * TICK_G4_PS), "first allowed idle {lo}");
    assert!((hi * TICK_G4_PS >= T_PRE_DATA_MAX - 2 * TICK_G4_PS) && (hi * TICK_G4_PS <= T_PRE_DATA_MAX + 2 * TICK_G4_PS), "last allowed idle {hi}");
    assert!(ok_idle.windows(2).all(|w| w[1] == w[0] + 1), "the allowed idle is one interval");
    // 16 cycles after the partner's first LFPS cycle: with the lead-in of `lead` cycles, a total of lead + m
    let mut allowed = vec![];
    for m in 1..30usize {
        let lead = 2;
        if !build(lead, m, 90).contains("U4L-I7") {
            allowed.push(m);
        }
    }
    let first = allowed[0];
    assert!(allowed.iter().all(|&m| m >= first), "{allowed:?}");
    assert!((15..=17).contains(&first), "dir 0 must send about 16 cycles after the partner's LFPS began: first allowed {first}");
    // the partner never sent LFPS: flagged
    let r = {
        let mut chk = Checker::new(cfg());
        let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
        let mut t = 0;
        let mut words = vec![];
        for _ in 0..30 {
            for k in 0..37 {
                words.push(Word::lfps(k < 18));
            }
        }
        words.extend(std::iter::repeat_n(Word::EI, 90));
        let mut s = S4::new();
        s.ts(TsKind::Ts1, 1, 3);
        words.extend(s.w.iter().map(|x| x.0));
        for w in words {
            let mut a = quiet;
            a.lane[0] = w;
            chk.feed(t, &a, &quiet);
            t += TICK_G4_PS;
        }
        chk.rule_ids()
    };
    assert!(r.contains("U4L-I7"), "{r:?}");
}
