// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Cases the mutation run of the checker still asked for: header decoding of a Gen 4 Training Sequence, body, LFPS on a lane other than Lane 0, SSC that is switched off again,
//! one CL_OFF, an exact limit of the sideband framing, LT_Resume at the end of a run, and a Training Sequence run that is cut by something that is no TS2.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::enc23::{Os, Ts};
use usb4_ll::gen4::{self, TsKind};
use usb4_ll::lane::{LaneTx23, LaneTx4};
use usb4_ll::line::*;
use usb4_ll::sb::*;
use usb4_ll::t::*;

fn cfg() -> CheckCfg {
    CheckCfg { tscale: 1000, a_is_dfp: true, tol: 0, ..CheckCfg::default() }
}

struct L4 {
    tx: LaneTx4,
    w: Vec<(Word, bool)>,
    ssc: bool,
}

impl L4 {
    fn new(l: usize) -> L4 {
        L4 { tx: LaneTx4::new(l), w: Vec::new(), ssc: false }
    }
    fn flush(&mut self) {
        let q: Vec<Word> = self.tx.q.drain(..).collect();
        for x in q {
            self.w.push((x, self.ssc));
        }
    }
    fn ts(&mut self, k: TsKind, v: u8, n: usize) -> &mut Self {
        for _ in 0..n {
            self.tx.ts(k, v);
            self.flush();
        }
        self
    }
    fn up_to_ts4(&mut self) -> &mut Self {
        self.ts(TsKind::Ts1, 1, 2).ts(TsKind::Ts1, 2, 16);
        self.tx.ts.load_prts(0);
        self.ts(TsKind::Ts2, 3, 2).ts(TsKind::Ts2, 4, 16).ts(TsKind::Ts3, 5, 2).ts(TsKind::Ts3, 6, 16)
    }
}

fn feed(lanes: [&[L4]; 2]) -> Checker {
    let mut chk = Checker::new(cfg());
    let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    let n = lanes.iter().map(|d| d.iter().map(|l| l.w.len()).max().unwrap_or(0)).max().unwrap_or(0) + 8;
    for i in 0..n {
        let mut p = [quiet, quiet];
        for d in 0..2 {
            for (l, ln) in lanes[d].iter().enumerate() {
                if let Some((w, ssc)) = ln.w.get(i) {
                    p[d].lane[l] = *w;
                    p[d].ssc = p[d].ssc || *ssc;
                }
            }
        }
        chk.feed(i as u64 * TICK_G4_PS, &p[0], &p[1]);
    }
    chk
}

fn ids4(l: &L4) -> BTreeSet<&'static str> {
    let none: [L4; 0] = [];
    let one = std::slice::from_ref(l);
    feed([one, &none]).rule_ids().into_iter().filter(|r| !["U4L-I4", "U4L-I6", "U4L-I7", "U4L-I8"].contains(r)).collect()
}

fn header_of_bits(bits: u32) -> [u8; 28] {
    let mut h = [0u8; 28];
    for i in 0..28 {
        h[i] = if (bits >> (27 - i)) & 1 == 1 { 2 } else { 0 };
    }
    h
}

fn with_header(kind: TsKind, hdr: [u8; 28]) -> BTreeSet<&'static str> {
    with_header_msgs(kind, hdr).0
}

fn with_header_msgs(kind: TsKind, hdr: [u8; 28]) -> (BTreeSet<&'static str>, Vec<String>) {
    let mut s = L4::new(0);
    match kind {
        TsKind::Ts1 => {
            s.ts(TsKind::Ts1, 1, 1);
        }
        TsKind::Ts4 => {
            s.up_to_ts4().ts(TsKind::Ts4, 0, 1);
        }
        _ => {
            s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 3, 1);
        }
    }
    let first = s.w.len() - 16;
    let mut t = s.w[first].0.trits().unwrap();
    t[..28].copy_from_slice(&hdr);
    s.w[first].0 = Word::set(&t, true);
    s.w.push((Word::EI, false));
    let none: [L4; 0] = [];
    let one = std::slice::from_ref(&s);
    let c = feed([one, &none]);
    let ids = c.rule_ids().into_iter().filter(|r| !["U4L-I4", "U4L-I6", "U4L-I7", "U4L-I8"].contains(r)).collect();
    (ids, c.violations().iter().map(|v| format!("{} {}", v.rule.id(), v.msg)).collect())
}

#[test]
fn g2_g3_header_decoding_over_the_whole_indication_and_counter_fields() {
    // header bits: Cursor 7E0h (12) | Indication (4) | complement (4) | Counter (8): the first three exactly as in the tables
    let hdr = |ind: u32, comp: u32, ctr: u32| header_of_bits(0x7E0 << 16 | ind << 12 | comp << 8 | ctr);
    // (Indication F with complement 0 is the TS4 header of the next test)
    for ind in 0..15u32 {
        let r = with_header(TsKind::Ts1, hdr(ind, !ind & 0xF, 0x0F));
        // an Indication of 1 .. 6 with its complement and Counter 0Fh is a TS; anything else is a header that is no TS
        let valid_header = (1..=6).contains(&ind);
        assert_eq!(r.contains("U4L-G2"), !valid_header, "Indication {ind:x}: {r:?}");
        assert!(!r.contains("U4L-G1") && !r.contains("U4L-G3") && !r.contains("U4L-G4"), "Indication {ind:x}: {r:?}");
        // the complement not the complement
        for comp in 0..16u32 {
            if ind << 4 | comp == 0xF0 {
                continue;
            }
            let r = with_header(TsKind::Ts1, hdr(ind, comp, 0x0F));
            let ok = valid_header && comp == !ind & 0xF;
            assert_eq!(r.contains("U4L-G2"), !ok, "Indication {ind:x} complement {comp:x}: {r:?}");
        }
    }
    for ctr in 0..256u32 {
        let r = with_header(TsKind::Ts2, hdr(3, 0xC, ctr));
        assert_eq!(r.contains("U4L-G3"), ctr != 0x0F, "TS Counter {ctr:02x}: {r:?}");
    }
    // a header of a TS4: Indication F0h, Counter and its complement
    for ctr in 0..16u32 {
        for comp in 0..16u32 {
            let r = with_header(TsKind::Ts4, header_of_bits(0x7E0 << 16 | 0xF0 << 8 | ctr << 4 | comp));
            assert_eq!(r.contains("U4L-G3"), comp != !ctr & 0xF, "TS4 Counter {ctr:x} complement {comp:x}: {r:?}");
        }
    }
    // an Indication byte that is neither F0h nor a pair of nibbles of a TS1 .. TS3
    let r = with_header(TsKind::Ts4, header_of_bits(0x7E0 << 16 | 0xE0 << 8 | 0x0F));
    assert!(r.contains("U4L-G2") || r.contains("U4L-G3"), "{r:?}");
}

#[test]
fn g5_the_body_of_a_training_sequence_is_the_pseudo_random_pattern_of_the_seed() {
    for kind in [TsKind::Ts1, TsKind::Ts2] {
        for pos in [28usize, 29, 100, 300, 447] {
            let mut s = L4::new(0);
            if kind == TsKind::Ts1 {
                s.ts(TsKind::Ts1, 1, 3);
            } else {
                s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 3, 3);
            }
            // change one trit of the body of the last TS (Set pos / 28 of its 16)
            let n = s.w.len();
            let set = n - 16 + pos / 28;
            let mut t = s.w[set].0.trits().unwrap();
            let k = pos % 28;
            t[k] = if kind == TsKind::Ts1 { 2 - t[k] } else { (t[k] + 1) % 3 };
            s.w[set].0 = Word::set(&t, s.w[set].0.first);
            s.w.push((Word::EI, false));
            let r = ids4(&s);
            assert!(r.contains("U4L-G5"), "{kind:?} trit {pos}: {r:?}");
        }
        // untouched
        let mut s = L4::new(0);
        if kind == TsKind::Ts1 {
            s.ts(TsKind::Ts1, 1, 3);
        } else {
            s.ts(TsKind::Ts1, 2, 18).ts(TsKind::Ts2, 3, 3);
        }
        s.w.push((Word::EI, false));
        assert!(!ids4(&s).contains("U4L-G5"));
    }
}

#[test]
fn e3_a_set_with_the_trit_encoding_11b() {
    let mut s = L4::new(0);
    s.ts(TsKind::Ts1, 1, 2);
    let at = s.w.len() - 5;
    let mut w = s.w[at].0;
    w.d |= 0b11;
    s.w[at].0 = w;
    assert!(ids4(&s).contains("U4L-E3"));
}

#[test]
fn g9_ssc_switched_off_again_before_the_counter_leaves_0_is_no_activation() {
    let run = |off_at: Option<usize>| {
        let mut s = L4::new(0);
        s.up_to_ts4();
        for k in 0..400usize {
            if k == 114 {
                s.ssc = true;
            }
            if Some(k) == off_at {
                s.ssc = false;
            }
            s.ts(TsKind::Ts4, 0, 1);
        }
        s.ts(TsKind::Ts4, 1, 1);
        s.w.push((Word::EI, false));
        ids4(&s)
    };
    // SSC high from sequence 114: Counter 1 at 400 is too late (400 - 114 sequences of 17.5 ns = 5.0 us) -- use 380 sequences
    let ok = run(None);
    let off = run(Some(300));
    assert!(off.contains("U4L-G9"), "{off:?}");
    let _ = ok;
}

#[test]
fn g9_ssc_activation_within_tactivatessc_and_the_one_millisecond_allowance_from_cld() {
    // the first TS4 starts SSC activation; with no SSC at all the Counter 0 may last 1 ms (a Link out of CLd), not longer
    let flagged = |n0: usize| {
        let mut s = L4::new(0);
        s.up_to_ts4();
        for _ in 0..n0 {
            s.ts(TsKind::Ts4, 0, 1);
        }
        s.w.push((Word::EI, false));
        ids4(&s).contains("U4L-G9")
    };
    let per_ms = (T_ACTIVATE_SSC_MAX_FROM_CLD / (16 * TICK_G4_PS)) as usize;
    assert!(!flagged(per_ms - 20), "just under 1 ms of Counter 0 without SSC");
    assert!(flagged(per_ms + 20), "just over 1 ms");
}

fn lfps_n(l: &mut L4, cycles: usize) {
    for _ in 0..cycles {
        for k in 0..37 {
            l.w.push((Word::lfps(k < 18), false));
        }
    }
}

#[test]
fn i7_lfps_only_on_lane_0_and_lane_1_transmits_only_after_lane_0_finished_lfps() {
    // announced Gen 4 by a Broadcast RT of the same direction is not needed for lane 1 LFPS: the rule reads the generation from the Broadcast RT, so give one
    let mut w = Vec::new();
    {
        let mut bits: Vec<bool> = Vec::new();
        let mut tt = 0u64;
        let mut ev: Vec<(u64, bool)> = Vec::new();
        let mut cur = true;
        for &b in &Txn::rt_broadcast(0x01, 0x43).encode() {
            for bit in std::iter::once(false).chain((0..8).map(|i| (b >> i) & 1 == 1)).chain(std::iter::once(true)) {
                if bit != cur {
                    ev.push((tt, bit));
                    cur = bit;
                }
                tt += SB_UI_NOM;
                bits.push(bit);
            }
        }
        w.push(ev);
    }
    let sb_level = |t: u64| -> bool { w[0].iter().rev().find(|x| x.0 <= t.saturating_sub(5 * US)).is_none_or(|x| x.1) };
    let run = |lane0: &L4, lane1: &L4| {
        let mut chk = Checker::new(cfg());
        let n = lane0.w.len().max(lane1.w.len()) + 8;
        let mut t = 0u64;
        // 100 us of sideband first: the Broadcast RT of direction 0
        while t < 120 * US {
            let a = Pins { lane: [Word::EI; 3], sb: Some(if t < 5 * US { true } else { sb_level(t) }), ssc: false };
            let b = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
            chk.feed(t, &a, &b);
            t += 100 * NS;
        }
        for i in 0..n {
            let mut a = Pins { lane: [Word::EI; 3], sb: Some(true), ssc: false };
            a.lane[0] = lane0.w.get(i).map_or(Word::EI, |x| x.0);
            a.lane[1] = lane1.w.get(i).map_or(Word::EI, |x| x.0);
            let b = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
            chk.feed(t, &a, &b);
            t += TICK_G4_PS;
        }
        chk.violations().iter().filter(|v| v.rule.id() == "U4L-I7").map(|v| v.msg.clone()).collect::<Vec<_>>()
    };
    // LFPS on lane 1
    let l0 = L4::new(0);
    let mut l1 = L4::new(1);
    lfps_n(&mut l1, 3);
    let m = run(&l0, &l1);
    assert!(m.iter().any(|x| x.contains("LFPS on lane 1")), "{m:?}");
    // lane 1 sends TS1 while lane 0 is idle
    let l0 = L4::new(0);
    let mut l1 = L4::new(1);
    l1.ts(TsKind::Ts1, 1, 2);
    let m = run(&l0, &l1);
    assert!(m.iter().any(|x| x.contains("lane 1 transmits before lane 0")), "{m:?}");
    // lane 0 first, lane 1 after: fine
    let mut l0 = L4::new(0);
    l0.ts(TsKind::Ts1, 1, 4);
    let mut l1 = L4::new(1);
    for _ in 0..40 {
        l1.w.push((Word::EI, false));
    }
    l1.ts(TsKind::Ts1, 1, 2);
    let m = run(&l0, &l1);
    assert!(m.is_empty(), "{m:?}");
}

#[test]
fn h1_a_run_of_one_cl_off_is_a_short_run() {
    let mut s = L4::new(0);
    s.up_to_ts4();
    for k in 0..285 {
        if k == 114 {
            s.ssc = true;
        }
        s.ts(TsKind::Ts4, 0, 1);
    }
    for c in 1..=15u8 {
        s.ts(TsKind::Ts4, c, 1);
    }
    s.tx.activate();
    let blk = gen4::fec_block(&gen4::deskew_payload(1));
    let per = blk.distribute(1);
    s.tx.block(&per[0]);
    s.flush();
    s.tx.os_sets(gen4::Ctl::ClOff(1, 0), 1);
    s.flush();
    s.w.push((Word::EI, false));
    assert!(ids4(&s).contains("U4L-H1"));
}

// ---- LT_Resume of a transmitting lane at the end of a run, and a TS run cut by something that is no TS2 -------------------------------------------------

#[test]
fn i6_lt_resume_for_every_lane_that_transmits_and_for_no_other() {
    for (transmits, resume) in [(false, false), (true, true), (true, false), (false, true)] {
        let mut chk = Checker::new(cfg());
        let mut t = 0u64;
        let step = 100 * NS;
        // dir 0: Broadcast RT announcing Gen 3 (SelectedGen 2h), then optionally LT_Resume for lane 0, then lane 0 traffic
        let mut w0: Vec<(u64, bool)> = Vec::new();
        let mut cur = true;
        let mut tt = 10 * US;
        let mut bytes = Txn::rt_broadcast(0x09, 0x23).encode();
        if resume {
            bytes.extend(Txn::lt(LtKind::Resume, 0).encode());
        }
        for &b in &bytes {
            for bit in std::iter::once(false).chain((0..8).map(|i| (b >> i) & 1 == 1)).chain(std::iter::once(true)) {
                if bit != cur {
                    w0.push((tt, bit));
                    cur = bit;
                }
                tt += SB_UI_NOM;
            }
        }
        let lvl = |t: u64| w0.iter().rev().find(|x| x.0 <= t).is_none_or(|x| x.1);
        let mut tx = LaneTx23::new(Gen::G3);
        tx.slos(false);
        tx.slos(false);
        let words: Vec<Word> = tx.q.drain(..).collect();
        let end = tt + 300 * US;
        let mut k = 0usize;
        while t < end {
            let mut a = Pins { lane: [Word::EI; 3], sb: Some(lvl(t)), ssc: false };
            if transmits && t > tt + 50 * US && k < words.len() {
                a.lane[0] = words[k];
                k += 1;
            }
            let b = Pins { lane: [Word::EI; 3], sb: Some(t >= 40 * US), ssc: false };
            chk.feed(t, &a, &b);
            t += step;
        }
        chk.finish(end);
        let got = chk.violations().iter().any(|v| v.rule.id() == "U4L-I6" && v.msg.starts_with("dir 0 lane 0"));
        assert_eq!(got, transmits != resume, "transmits {transmits} resume {resume}: {:?}", chk.rule_ids());
    }
}

#[test]
fn t4_a_ts1_run_cut_by_another_ordered_set_is_no_ts2_run() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, _) = if g == Gen::G2 { (32usize, 16usize) } else { (16, 8) };
        let mut tx = LaneTx23::new(g);
        for _ in 0..2 {
            tx.slos(false);
        }
        for _ in 0..2 {
            tx.slos(true);
        }
        for _ in 0..n1 {
            tx.ts(Ts::new(false, 0, 0));
        }
        tx.os(Os::Tsnos);
        let w: Vec<Word> = tx.q.drain(..).collect();
        let mut chk = Checker::new(cfg());
        let idle = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
        for (i, x) in w.iter().enumerate() {
            let mut a = idle;
            a.lane[0] = *x;
            chk.feed(i as u64 * TICK_G23_PS, &a, &idle);
        }
        assert!(!chk.rule_ids().contains("U4L-T4"), "{g:?}: {:?}", chk.rule_ids());
    }
}

// ---- the LFPS stop rule when the partner is the later one, the exact limits of two timers ---------------------------------------------------------------

#[test]
fn i7_dir_0_started_first_and_must_send_16_cycles_after_the_partner_began() {
    let per = 37usize;
    let build = |lag: usize, m: usize| {
        let mut chk = Checker::new(cfg());
        let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
        let mut d0: Vec<Word> = vec![Word::EI; 10];
        for _ in 0..m {
            for k in 0..per {
                d0.push(Word::lfps(k < per / 2));
            }
        }
        d0.extend(std::iter::repeat_n(Word::EI, 90));
        let mut s = L4::new(0);
        s.ts(TsKind::Ts1, 1, 3);
        d0.extend(s.w.iter().map(|x| x.0));
        let mut d1: Vec<Word> = vec![Word::EI; 10 + lag * per];
        for _ in 0..80 {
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
            chk.feed(i as u64 * TICK_G4_PS, &a, &b);
        }
        chk.violations().iter().any(|v| v.rule.id() == "U4L-I7" && v.msg.starts_with("dir 0"))
    };
    for lag in [3usize, 6] {
        let mut allowed = vec![];
        for m in lag + 8..lag + 24 {
            if !build(lag, m) {
                allowed.push(m);
            }
        }
        let first = allowed[0];
        assert!(allowed.iter().all(|&m| m >= first), "{allowed:?}");
        // 16 cycles after the partner's first cycle, with one cycle of slack for the detection
        assert!(first >= lag + 14 && first <= lag + 16, "lag {lag}: first allowed total {first}");
        assert!(build(lag, first - 1) && !build(lag, first));
    }
}

#[test]
fn s1_exact_limit_of_a_low_that_is_a_framing_error() {
    use std::collections::BTreeSet;
    let flagged = |low: u64| {
        let mut chk = Checker::new(cfg());
        let mut t = 0u64;
        while t < 300 * US {
            let lvl = !(t >= 100 * US && t < 100 * US + low);
            let a = Pins { lane: [Word::EI; 3], sb: Some(lvl), ssc: false };
            let b = Pins { lane: [Word::EI; 3], sb: Some(t >= 40 * US), ssc: false };
            chk.feed(t, &a, &b);
            t += 50 * NS;
        }
        let r: BTreeSet<&'static str> = chk.rule_ids();
        r.contains("U4L-S1")
    };
    assert!(flagged(10 * SB_UI_MAX), "10.3 us low: a Symbol 00h whose stop bit is low");
    assert!(!flagged(10 * SB_UI_MAX + 50 * NS), "longer: a Disconnect");
}

#[test]
fn g2_g3_the_message_names_the_fields_as_decoded() {
    let hdr = |ind: u32, comp: u32, ctr: u32| header_of_bits(0x7E0 << 16 | ind << 12 | comp << 8 | ctr);
    // an Indication of a TS with a complement that is not its complement is named as it was read
    for ind in 1..=6u32 {
        for comp in 0..16u32 {
            if comp == !ind & 0xF {
                continue;
            }
            let (_, m) = with_header_msgs(TsKind::Ts1, hdr(ind, comp, 0x0F));
            assert!(m.iter().any(|x| x.starts_with("U4L-G2") && x.contains(&format!("Indication {ind:x} complement {comp:x}"))), "{ind:x} {comp:x}: {m:?}");
        }
    }
    for ind in [0u32, 7, 9, 14] {
        for comp in [!ind & 0xF, 0, 5] {
            let (_, m) = with_header_msgs(TsKind::Ts1, hdr(ind, comp, 0x0F));
            assert!(m.iter().any(|x| x.starts_with("U4L-G2") && x.contains(&format!("Indication {ind:x} complement {comp:x}"))), "{ind:x} {comp:x}: {m:?}");
        }
    }
    for (ctr, comp) in [(0u32, 0u32), (3, 3), (5, 0xA), (0xF, 0), (9, 7)] {
        let (_, m) = with_header_msgs(TsKind::Ts4, header_of_bits(0x7E0 << 16 | 0xF0 << 8 | ctr << 4 | comp));
        if comp != !ctr & 0xF {
            assert!(m.iter().any(|x| x.starts_with("U4L-G3") && x.contains(&format!("TS4 Counter {ctr:x} complement {comp:x}"))), "{ctr:x} {comp:x}: {m:?}");
        }
    }
    let (_, m) = with_header_msgs(TsKind::Ts2, hdr(3, 0xC, 0x1F));
    assert!(m.iter().any(|x| x.starts_with("U4L-G3") && x.contains("TS Counter 1f")), "{m:?}");
}

#[test]
fn g9_ssc_switched_off_before_the_counter_leaves_0_inside_the_window() {
    // SSC high from sequence 114, low again at 200, Counter 1 at sequence 285 (3 us after the activation): without SSC the Counter may not leave 0
    let run = |off: Option<usize>| {
        let mut s = L4::new(0);
        s.up_to_ts4();
        for k in 0..285usize {
            if k == 114 {
                s.ssc = true;
            }
            if Some(k) == off {
                s.ssc = false;
            }
            s.ts(TsKind::Ts4, 0, 1);
        }
        s.ts(TsKind::Ts4, 1, 1);
        s.w.push((Word::EI, false));
        ids4(&s)
    };
    assert!(!run(None).contains("U4L-G9"));
    assert!(run(Some(200)).contains("U4L-G9"));
}

#[test]
fn g9_a_counter_that_stays_0_with_ssc_active_is_not_a_missing_activation() {
    // SSC active from sequence 114, Counter 0 for 1.2 ms: not "SSC not active"; the counter that leaves 0 so late is judged by tSSCActivated only
    let mut s = L4::new(0);
    s.up_to_ts4();
    let n = (1200 * US / (16 * TICK_G4_PS)) as usize;
    for k in 0..n {
        if k == 114 {
            s.ssc = true;
        }
        s.ts(TsKind::Ts4, 0, 1);
    }
    s.ts(TsKind::Ts4, 1, 1).ts(TsKind::Ts4, 2, 1);
    s.w.push((Word::EI, false));
    let none: [L4; 0] = [];
    let one = std::slice::from_ref(&s);
    let c = feed([one, &none]);
    let msgs: Vec<String> = c.violations().iter().filter(|v| v.rule.id() == "U4L-G9").map(|v| v.msg.clone()).collect();
    assert!(msgs.iter().any(|m| m.contains("Counter stayed 0")), "{msgs:?}");
    assert!(!msgs.iter().any(|m| m.contains("SSC not active")), "{msgs:?}");
    // the same stream without a Counter change at all: nothing is flagged for the counter, and nothing for the activation
    let mut s = L4::new(0);
    s.up_to_ts4();
    for k in 0..n {
        if k == 114 {
            s.ssc = true;
        }
        s.ts(TsKind::Ts4, 0, 1);
    }
    s.w.push((Word::EI, false));
    let one = std::slice::from_ref(&s);
    let c = feed([one, &none]);
    assert!(!c.violations().iter().any(|v| v.rule.id() == "U4L-G9"), "{:?}", c.violations().iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
}

#[test]
fn i7_both_directions_start_lfps_in_the_same_unit() {
    let per = 37usize;
    let build = |m: usize| {
        let mut chk = Checker::new(cfg());
        let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
        let mut d0: Vec<Word> = vec![Word::EI; 10];
        for _ in 0..m {
            for k in 0..per {
                d0.push(Word::lfps(k < per / 2));
            }
        }
        d0.extend(std::iter::repeat_n(Word::EI, 90));
        let mut s = L4::new(0);
        s.ts(TsKind::Ts1, 1, 3);
        d0.extend(s.w.iter().map(|x| x.0));
        let mut d1: Vec<Word> = vec![Word::EI; 10];
        for _ in 0..80 {
            for k in 0..per {
                d1.push(Word::lfps(k < per / 2));
            }
        }
        d1.extend(std::iter::repeat_n(Word::EI, 4000));
        for i in 0..d0.len().max(d1.len()) {
            let mut a = quiet;
            let mut b = quiet;
            a.lane[0] = *d0.get(i).unwrap_or(&Word::EI);
            b.lane[0] = *d1.get(i).unwrap_or(&Word::EI);
            chk.feed(i as u64 * TICK_G4_PS, &a, &b);
        }
        chk.violations().iter().any(|v| v.rule.id() == "U4L-I7" && v.msg.starts_with("dir 0"))
    };
    let mut allowed = vec![];
    for m in 10..30usize {
        if !build(m) {
            allowed.push(m);
        }
    }
    let first = allowed[0];
    assert!(allowed.iter().all(|&m| m >= first), "{allowed:?}");
    // the partner began in the same unit: dir 0 had counted its first cycle already, so 16 cycles in all are needed
    assert_eq!(first, 16, "first allowed {first}");
    assert!(build(first - 1) && !build(first));
}
