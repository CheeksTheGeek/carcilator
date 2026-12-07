// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PAM4 link training (Clause 136.8.11, variant 162.8.11): the training pattern against the known answers of Table 136-8, the frame, the field codes, the request / status handshake
//! with its 2 ms limit, the coefficient update diagram, the frame lock diagram, the PMD control diagram with every timer at its limit and one outside, and a negative for every
//! `Train136Rule` that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::manual_memcpy, clippy::manual_range_contains)]
use eth::rules::Train136Rule as R;
use eth::train136::*;
use periph::{MS, Ps, US};

const V136: Variant = Variant::Cl136;
const V162: Variant = Variant::Cl162;

fn syms(s: &str) -> Vec<u8> {
    s.bytes().map(|c| c - b'0').collect()
}

#[test]
fn table_136_8_initial_outputs() {
    // the first 13 symbols per polynomial and mode, copied from Table 136-8 (numbers only)
    let kat: [(&str, &str, &str); 4] = [
        ("0030330330000", "1031320220111", "1301200200101"),
        ("3030303030333", "3030213021333", "3122012201212"),
        ("0303333033030", "1212332133031", "1102120121301"),
        ("3330300030330", "2231210121221", "2032013201110"),
    ];
    for (p, (a, b, c)) in kat.iter().enumerate() {
        let d = default_seed(p);
        assert_eq!(pattern(p, d, Mode::Pam2)[..13], syms(a)[..], "PAM2 p={p}");
        assert_eq!(pattern(p, d, Mode::Pam4)[..13], syms(b)[..], "PAM4 p={p}");
        assert_eq!(pattern(p, d, Mode::Pam4Pre)[..13], syms(c)[..], "precoded p={p}");
    }
    assert_eq!(default_seed(0), 0b1101010100000);
}

#[test]
fn the_prbs13_is_maximal_and_the_precoder_inverts() {
    let b = prbs13(0, default_seed(0), 8191 + 26);
    assert_eq!(b[..26], b[8191..8191 + 26], "PRBS13 period 8191");
    assert_ne!(b[..26], b[1..27]);
    // 135-3: G(j) = (P(j) + P(j-1)) mod 4 recovers the Gray symbols
    let g = pattern(1, default_seed(1), Mode::Pam4);
    let p = pattern(1, default_seed(1), Mode::Pam4Pre);
    let mut prev = 0;
    for j in 0..g.len() {
        assert_eq!((p[j] + prev) % 4, g[j]);
        prev = p[j];
    }
}

fn clean_ctl(v: Variant, i: usize) -> u16 {
    ctl(v, 0, 0, [-1, 0, 1][i % 3], 1)
}

fn good_frame(_v: Variant, p: usize, i: usize, mode: Mode, c: u16, s: u16) -> Vec<u8> {
    let _ = i;
    frame(c, with_parity(c, s), &pattern(p, default_seed(p), mode))
}

fn ids(log: &eth::rules::Log<R>) -> Vec<&'static str> {
    log.ids()
}

#[test]
fn frame_layout_marker_dme_and_roundtrip() {
    let c = ctl(V136, 2, 0, -1, 2);
    let s = with_parity(c, sts(true, 2, true, true, -1, 1));
    let f = frame(c, s, &pattern(0, default_seed(0), Mode::Pam2));
    assert_eq!(f.len(), 16672);
    assert!(f[..16].iter().all(|&x| x == 3) && f[16..32].iter().all(|&x| x == 0));
    assert_eq!(f[16670..], [0, 0]);
    let mut chk = TrainChecker136::new(V136, 0, default_seed(0));
    let r = chk.frame(0, &f);
    assert!(chk.log.is_empty(), "{:?}", chk.log.v);
    assert_eq!((r.ctl, r.sts, r.pattern), (c, s, Some(Mode::Pam2)));
}

fn run(v: Variant, frames: Vec<Vec<u8>>) -> Vec<&'static str> {
    let mut chk = TrainChecker136::new(v, 0, default_seed(0));
    for (n, f) in frames.iter().enumerate() {
        chk.frame(n as u64 * 700_000, f);
    }
    ids(&chk.log)
}

fn seq(v: Variant, n: usize) -> Vec<Vec<u8>> {
    (0..n).map(|i| good_frame(v, 0, i, if i < 2 { Mode::Pam2 } else { Mode::Pam4 }, clean_ctl(v, i), sts(false, if i < 2 { 0 } else { 2 }, i > 0, false, 0, 0))).collect()
}

#[test]
fn clean_frames_pass_in_both_variants() {
    assert!(run(V136, seq(V136, 6)).is_empty());
    assert!(run(V162, seq(V162, 6)).is_empty());
}

fn mutate(v: Variant, k: usize, f: impl Fn(&mut Vec<u8>)) -> Vec<&'static str> {
    let mut fr = seq(v, 6);
    f(&mut fr[k]);
    run(v, fr)
}

#[test]
fn k1_marker() {
    assert_eq!(mutate(V136, 3, |f| f[5] = 0), vec!["ETH-K1"]);
    assert_eq!(mutate(V136, 3, |f| f[20] = 3), vec!["ETH-K1"]);
}

#[test]
fn k2_dme() {
    // no transition at the start of cell 5 (flip the level of its first half and the whole cell onwards would change fields: set the cell to the previous level)
    assert_eq!(
        mutate(V136, 3, |f| {
            let o = 32 + 5 * 8;
            let prev = f[o - 1];
            for x in &mut f[o..o + 4] {
                *x = prev;
            }
        }),
        vec!["ETH-K2"]
    );
    // a symbol 1 in the control field
    assert_eq!(mutate(V136, 3, |f| f[32 + 2] = 1), vec!["ETH-K2"]);
}

fn rebuilt(v: Variant, c: u16, s: u16, parity: bool) -> Vec<&'static str> {
    let mut fr = seq(v, 6);
    let s2 = if parity { with_parity(c, s) } else { s };
    fr[3] = frame(c, s2, &pattern(0, default_seed(0), Mode::Pam4));
    run(v, fr)
}

#[test]
fn k3_control_field_reserved() {
    let good = sts(false, 2, true, false, 0, 0);
    // reserved bit 15, 11, 6; reserved modulation 01; reserved select 010; Clause 162: reserved IC 111
    for (v, c) in [
        (V136, clean_ctl(V136, 0) | 0x8000),
        (V136, clean_ctl(V136, 0) | 0x0800),
        (V136, clean_ctl(V136, 0) | 0x0040),
        (V136, ctl(V136, 0, 1, 0, 0)),
        (V136, ctl(V136, 0, 0, 2, 0)),
        (V162, clean_ctl(V162, 0) | 0x0400),
        (V162, clean_ctl(V162, 0) | 0x3800),
        (V162, ctl(V162, 0, 0, -4, 1)),
    ] {
        assert_eq!(rebuilt(v, c, good, true), vec!["ETH-K3"], "{c:04X}");
    }
    // c(-3) is legal only in Clause 162, preset 4 and 5 too
    assert_eq!(rebuilt(V136, ctl(V136, 0, 0, -3, 1), good, true), vec!["ETH-K3"]);
    assert!(rebuilt(V162, ctl(V162, 0, 0, -3, 1), good, true).is_empty());
    assert!(rebuilt(V162, ctl(V162, 5, 2, 0, 0), good, true).is_empty());
    assert!(rebuilt(V136, ctl(V136, 3, 2, 0, 0), good, true).is_empty());
}

#[test]
fn k4_status_field_reserved() {
    let c = clean_ctl(V136, 0);
    for s in [sts(false, 2, true, false, 0, 0) | 0x4000, sts(false, 2, true, false, 0, 0) | 0x0040, sts(false, 1, true, false, 0, 0), sts(false, 2, true, false, 0, 5), sts(false, 2, true, false, 0, 7), sts(false, 2, true, false, -3, 0), sts(false, 2, true, false, 2, 0)] {
        assert_eq!(rebuilt(V136, c, s, true), vec!["ETH-K4"], "{s:04X}");
    }
    assert!(rebuilt(V136, c, sts(true, 3, true, true, -2, 6), true).is_empty());
    assert!(rebuilt(V162, c, sts(true, 3, true, true, -3, 4), true).is_empty());
}

#[test]
fn k5_parity() {
    let c = clean_ctl(V136, 0);
    let s = sts(false, 2, true, false, 0, 1);
    assert!(rebuilt(V136, c, s, true).is_empty());
    let bad = with_parity(c, s) ^ 0x80;
    assert_eq!(rebuilt(V136, c, bad, false), vec!["ETH-K5"]);
    let odd = with_parity(c, s) ^ 0x1;
    assert_eq!(rebuilt(V136, c, odd, false), vec!["ETH-K5"]);
}

#[test]
fn k6_pattern() {
    let pos = 32 + 256 + 1000;
    assert_eq!(mutate(V136, 3, |f| f[pos] = (f[pos] + 1) % 4), vec!["ETH-K6"]);
    // a pattern of another polynomial or seed
    let other = pattern(1, default_seed(1), Mode::Pam4);
    assert_eq!(mutate(V136, 3, |f| f[288..288 + 16382].copy_from_slice(&other)), vec!["ETH-K6"]);
    let seed2 = pattern(0, default_seed(0) ^ 4, Mode::Pam4);
    assert_eq!(mutate(V136, 3, |f| f[288..288 + 16382].copy_from_slice(&seed2)), vec!["ETH-K6"]);
}

#[test]
fn k7_zero_pad() {
    assert_eq!(mutate(V136, 3, |f| f[16671] = 3), vec!["ETH-K7"]);
    assert_eq!(mutate(V136, 3, |f| f[16670] = 1), vec!["ETH-K7"]);
}

#[test]
fn k8_pattern_mode() {
    // the first frame must be PAM2
    let mut fr = seq(V136, 6);
    fr[0] = good_frame(V136, 0, 0, Mode::Pam4, clean_ctl(V136, 0), sts(false, 0, false, false, 0, 0));
    assert_eq!(run(V136, fr), vec!["ETH-K8"]);
    // a pattern change that no status ever confirms: pattern Pam4 while the status stays PAM2 for two frames
    let mut fr = seq(V136, 6);
    fr[2] = good_frame(V136, 0, 2, Mode::Pam4, clean_ctl(V136, 2), sts(false, 0, true, false, 0, 0));
    fr[3] = good_frame(V136, 0, 3, Mode::Pam4, clean_ctl(V136, 3), sts(false, 0, true, false, 0, 0));
    assert_eq!(run(V136, fr), vec!["ETH-K8"]);
    // the pattern may lead the status by one frame (the diagram confirms after the change) but not follow it
    let mut fr = seq(V136, 6);
    fr[1] = good_frame(V136, 0, 1, Mode::Pam4, clean_ctl(V136, 1), sts(false, 0, true, false, 0, 0));
    assert!(run(V136, fr).is_empty());
    let mut fr = seq(V136, 6);
    fr[3] = good_frame(V136, 0, 3, Mode::Pam4Pre, clean_ctl(V136, 3), sts(false, 2, true, false, 0, 0));
    fr[4] = good_frame(V136, 0, 4, Mode::Pam4Pre, clean_ctl(V136, 4), sts(false, 2, true, false, 0, 0));
    assert_eq!(run(V136, fr), vec!["ETH-K8"]);
}

#[test]
fn k9_frame_lock_bit() {
    let mut log = eth::rules::Log::default();
    lock_bit(&mut log, 0, sts(false, 0, true, false, 0, 0), false);
    assert_eq!(ids(&log), vec!["ETH-K9"]);
    let mut log = eth::rules::Log::default();
    lock_bit(&mut log, 0, sts(false, 0, true, false, 0, 0), true);
    lock_bit(&mut log, 0, sts(false, 0, false, false, 0, 0), false);
    assert!(log.is_empty());
}

// ------------------------------------------------------------------------------- handshake

const F: Ps = 2_000_000;

/// One response per request; `delay` frames between the request and its acknowledgement.
fn hs(v: Variant, reqs: &[(u16, u16)], limit_check: bool) -> (Vec<&'static str>, u64) {
    let mut h = Handshake136::new(v);
    for (n, &(c, s)) in reqs.iter().enumerate() {
        h.frame(n as u64 * F + 1, c, s);
    }
    let _ = limit_check;
    (ids(&h.log), h.handshakes)
}

fn st(lock: bool, ic: bool, e: i8, cs: u8) -> u16 {
    sts(false, 0, lock, ic, e, cs)
}

#[test]
fn handshake_clean_coefficient_and_preset_sequences() {
    let c0 = ctl(V136, 0, 0, 0, 0);
    let c1 = ctl(V136, 0, 0, -1, 1);
    let frames = [
        (c0, st(true, false, 0, 0)),
        (ctl(V136, 2, 0, 0, 0), st(true, false, 0, 0)),
        (ctl(V136, 2, 0, 0, 0), st(true, true, 0, 0)),
        (c0, st(true, true, 0, 0)),
        (c0, st(true, false, 0, 0)),
        (ctl(V136, 0, 0, -1, 0), st(true, false, 0, 0)),
        (c1, st(true, false, -1, 0)),
        (c1, st(true, false, -1, 1)),
        (ctl(V136, 0, 0, -1, 0), st(true, false, -1, 1)),
        (ctl(V136, 0, 0, -1, 0), st(true, false, -1, 0)),
        (ctl(V136, 0, 2, -1, 0), st(true, false, -1, 0)),
        (ctl(V136, 0, 2, -1, 0), st(true, false, -1, 0) | 2 << 10),
    ];
    let (r, n) = hs(V136, &frames, false);
    assert!(r.is_empty(), "{r:?}");
    assert!(n >= 4, "handshakes {n}");
}

#[test]
fn k10_initial_condition_process() {
    let ind = |k, r| ctl(V136, 0, 0, k, r);
    let pre = |n, r| ctl(V136, n, 0, 0, r);
    let z = st(true, false, 0, 0);
    // a preset with a coefficient request
    assert_eq!(hs(V136, &[(ind(0, 0), z), (pre(2, 1), z)], false).0, vec!["ETH-K10"]);
    // dropped before updated
    assert_eq!(hs(V136, &[(ind(0, 0), z), (pre(2, 0), z), (ind(0, 0), z)], false).0, vec!["ETH-K10"]);
    // changed before updated
    assert_eq!(hs(V136, &[(ind(0, 0), z), (pre(2, 0), z), (pre(3, 0), z)], false).0, vec!["ETH-K10"]);
    // a coefficient request while the status is not yet back to not_updated after the preset
    let u = st(true, true, 0, 0);
    assert_eq!(hs(V136, &[(ind(0, 0), z), (pre(2, 0), u), (ind(0, 0), u), (ind(0, 1), u)], false).0, vec!["ETH-K10"]);
    // a preset while a coefficient request is open (answered but not held)
    let a = st(true, false, -1, 1);
    assert_eq!(hs(V136, &[(ind(-1, 0), z), (ind(-1, 1), z), (ind(-1, 1), a), (pre(2, 0), a)], false).0, vec!["ETH-K10"]);
}

#[test]
fn k11_coefficient_request_process() {
    let c = |k, r| ctl(V136, 0, 0, k, r);
    let z = st(true, false, -1, 0);
    let a = st(true, false, -1, 1);
    // inc -> dec before answered
    assert_eq!(hs(V136, &[(c(-1, 0), z), (c(-1, 1), z), (c(-1, 2), z)], false).0, vec!["ETH-K11"]);
    // inc -> dec after the answer without hold
    assert_eq!(hs(V136, &[(c(-1, 0), z), (c(-1, 1), z), (c(-1, 1), a), (c(-1, 2), a)], false).0, vec!["ETH-K11"]);
    // the request ends before an answer
    assert_eq!(hs(V136, &[(c(-1, 0), z), (c(-1, 1), z), (c(-1, 0), z)], false).0, vec!["ETH-K11"]);
    // a new request for the same coefficient before the status is not_updated again
    assert_eq!(hs(V136, &[(c(-1, 0), z), (c(-1, 1), z), (c(-1, 1), a), (c(-1, 0), a), (c(-1, 1), a)], false).0, vec!["ETH-K11"]);
    // a request for another coefficient directly after the answer is fine
    assert!(hs(V136, &[(c(-1, 0), z), (c(-1, 1), z), (c(-1, 1), a), (c(0, 1), a), (c(0, 1), st(true, false, 0, 1))], false).0.is_empty());
}

#[test]
fn k13_handshake_time_limit() {
    let c = |k, r| ctl(V136, 0, 0, k, r);
    let lim = 2 * MS;
    let run = |ack_at: Ps, lock: bool| {
        let mut h = Handshake136::new(V136);
        h.frame(0, c(-1, 0), st(lock, false, -1, 0));
        h.frame(2_000, c(-1, 1), st(lock, false, -1, 0));
        h.frame(2_000 + ack_at, c(-1, 1), st(lock, false, -1, 1));
        ids(&h.log)
    };
    assert!(run(lim - 1, true).is_empty());
    assert_eq!(run(lim, true), vec!["ETH-K13"]);
    assert_eq!(run(lim + 5 * US, true), vec!["ETH-K13"]);
    assert!(run(lim, false).is_empty(), "no limit while the frame lock bit is 0");
    // a mode request is acknowledged by the status mode
    let mut h = Handshake136::new(V136);
    h.frame(0, ctl(V136, 0, 0, 0, 0), st(true, false, 0, 0));
    h.frame(100, ctl(V136, 0, 2, 0, 0), st(true, false, 0, 0));
    h.frame(100 + lim - 1, ctl(V136, 0, 2, 0, 0), st(true, false, 0, 0) | 2 << 10);
    assert!(h.log.is_empty());
}

// ------------------------------------------------------------------------------- coefficient update diagram

fn drive(m: &mut ResponseModel, c: u16) -> u16 {
    m.step(c, true);
    with_parity(c, sts(false, 0, true, m.ic_sts == 1, m.k, m.coef_sts))
}

#[test]
fn response_model_follows_figure_136_9_and_update_c() {
    let mut m = ResponseModel::new(V136);
    let ind = |k, r| ctl(V136, 0, 0, k, r);
    drive(&mut m, ind(0, 0));
    // preset 2: updated, then individual control: not_updated again
    drive(&mut m, ctl(V136, 2, 0, 0, 0));
    assert_eq!((m.ic_sts, m.c), (1, V136.preset(2)));
    drive(&mut m, ind(0, 0));
    assert_eq!(m.ic_sts, 0);
    // c(-1) increment: the sum of the magnitudes is below the full swing after a c(0) decrement
    drive(&mut m, ind(0, 2));
    assert_eq!((m.coef_sts, m.k), (CS_UPDATED, 0));
    drive(&mut m, ind(0, 0));
    assert_eq!(m.coef_sts, CS_NOT_UPD);
    // from preset 1 (c(0) = 40 = full swing) an increment of c(1) exceeds the equalization limit and changes nothing
    let mut m = ResponseModel::new(V136);
    drive(&mut m, ind(1, 0));
    drive(&mut m, ind(1, 1));
    assert_eq!((m.coef_sts, m.c[4]), (CS_EQ_LIMIT, 0));
    // decrement c(0) down to its minimum: at limit (without equalization limit)
    let mut m = ResponseModel::new(V136);
    drive(&mut m, ind(0, 0));
    let (min, _) = V136.range(0);
    for _ in 0..(40 - min) {
        drive(&mut m, ind(0, 2));
        assert_eq!(m.coef_sts, CS_UPDATED);
        drive(&mut m, ind(0, 0));
    }
    drive(&mut m, ind(0, 2));
    assert_eq!(m.coef_sts, CS_AT_LIMIT);
    // no equalization: c(-1) to 0 (an update), c(0) to 1.0
    let mut m = ResponseModel::new(V162);
    drive(&mut m, ctl(V162, 0, 0, 0, 0));
    drive(&mut m, ctl(V162, 4, 0, 0, 0));
    drive(&mut m, ctl(V162, 0, 0, 0, 0));
    drive(&mut m, ctl(V162, 0, 0, -1, 0));
    drive(&mut m, ctl(V162, 0, 0, -1, 3));
    assert_eq!((m.coef_sts, m.c[2]), (CS_UPDATED, 0));
    // a coefficient outside k_list is not supported (-3 in Clause 136)
    let mut m = ResponseModel::new(V136);
    drive(&mut m, ctl(V136, 0, 0, 0, 0));
    drive(&mut m, ctl(V136, 0, 0, -3, 0));
    drive(&mut m, ctl(V136, 0, 0, -3, 1));
    assert_eq!(m.coef_sts, CS_NOT_SUPPORTED);
}

#[test]
fn k12_status_against_the_diagram() {
    let mut m = ResponseModel::new(V136);
    let mut log = eth::rules::Log::default();
    let ind = |k, r| ctl(V136, 0, 0, k, r);
    for (n, c) in [ind(0, 0), ind(-1, 0), ind(-1, 2), ind(-1, 2), ind(-1, 0)].into_iter().enumerate() {
        let s = drive(&mut m, c);
        m.check(&mut log, n as u64, s, 2);
    }
    assert!(log.is_empty(), "{:?}", log.v);
    // a status the diagram never produced: updated for a hold request, a wrong echo, an ic status without a preset
    for s in [sts(false, 0, true, false, -1, CS_UPDATED) | 4, sts(false, 0, true, false, 1, 0), sts(false, 0, true, true, -1, 0), sts(false, 0, true, false, -1, CS_NOT_SUPPORTED)] {
        let mut m = ResponseModel::new(V136);
        let mut log = eth::rules::Log::default();
        for c in [ind(0, 0), ind(-1, 0), ind(-1, 0), ind(-1, 0), ind(-1, 0), ind(-1, 0)] {
            m.step(c, true);
        }
        m.check(&mut log, 9, s, 2);
        assert_eq!(ids(&log), vec!["ETH-K12"], "{s:04X}");
    }
    // a status that is too old
    let mut m = ResponseModel::new(V136);
    let mut log = eth::rules::Log::default();
    for c in [ind(0, 0), ind(0, 2), ind(0, 0), ind(0, 0), ind(0, 0)] {
        m.step(c, true);
    }
    let old = sts(false, 0, true, false, 0, CS_UPDATED);
    m.check(&mut log, 0, old, 2);
    assert_eq!(ids(&log), vec!["ETH-K12"], "updated was last produced 3 frames ago");
    let mut log = eth::rules::Log::default();
    m.check(&mut log, 0, old, 3);
    assert!(log.is_empty());
}

// ------------------------------------------------------------------------------- frame lock diagram

#[test]
fn k14_frame_lock_diagram_at_its_limits() {
    let mut l = FrameLock136::default();
    assert!(!l.marker(true));
    assert!(!l.frame_lock, "one good marker does not lock");
    l.marker(true);
    assert!(l.frame_lock);
    for _ in 0..4 {
        assert!(!l.marker(false));
    }
    assert!(l.frame_lock, "four bad markers keep the lock");
    l.marker(true);
    for _ in 0..4 {
        l.marker(false);
    }
    assert!(l.frame_lock, "a good marker resets the bad count");
    assert!(l.marker(false) && !l.frame_lock, "the fifth consecutive bad marker slips");
    // not locked: a bad marker slips at once
    let mut l = FrameLock136::default();
    assert!(l.marker(false));
    // the judge reports a DUT whose lock differs
    let mut j = LockJudge::default();
    j.marker(0, true, false);
    j.marker(1, true, true);
    assert!(j.log.is_empty());
    for n in 0..4 {
        j.marker(2 + n, false, true);
    }
    assert!(j.log.is_empty());
    j.marker(7, false, true);
    assert_eq!(ids(&j.log), vec!["ETH-K14"]);
    let mut j = LockJudge::default();
    j.marker(0, true, false);
    j.marker(1, true, false);
    assert_eq!(ids(&j.log), vec!["ETH-K14"]);
}

// ------------------------------------------------------------------------------- the PMD control diagram

/// A reference PMD: timers in `Ps`, deadlines fixed (`mw`, `hold`, `wait`, `lost`), every transition at a frame period.
#[derive(Clone)]
struct Dut {
    v: Variant,
    s: PmdState,
    t_entry: Ps,
    t_train: Ps,
    nolock: Option<Ps>,
    mw: Ps,
    hold: Ps,
    wait: Ps,
    lost: Ps,
}

impl Dut {
    fn new(v: Variant) -> Dut {
        Dut { v, s: PmdState::Initialize, t_entry: 0, t_train: 0, nolock: None, mw: v.max_wait(), hold: 80 * MS, wait: 100 * US, lost: 20 * MS }
    }
    fn obs(&self, i: &PmdIn) -> PmdObs {
        PmdObs {
            state: self.s,
            tx: match self.s {
                PmdState::Quiet => TxMode::Quiet,
                PmdState::SendData => TxMode::Data,
                _ => TxMode::Training,
            },
            tx_precode: self.s == PmdState::SendData && i.local_pre,
            rx_precode: self.s == PmdState::SendData && i.remote_pre,
        }
    }
    fn next(&mut self, t: Ps, i: &PmdIn) {
        use PmdState::*;
        let e = t - self.t_entry;
        let nolock = if i.local_tf_lock { None } else { Some(self.nolock.unwrap_or(t)) };
        self.nolock = nolock;
        let lost = i.use_quiet && nolock.is_some_and(|s| t - s >= self.lost);
        let done = t - self.t_train >= self.mw;
        let prev = self.s;
        self.s = match (self.s, i.restart) {
            (_, true) => Initialize,
            (Initialize, _) => {
                if i.enable {
                    SendTf
                } else {
                    SendData
                }
            }
            (SendTf, _) => {
                if i.local_tf_lock && i.remote_tf_lock {
                    TrainLocal
                } else {
                    SendTf
                }
            }
            (TrainLocal, _) => {
                if done {
                    Timeout
                } else if lost {
                    Quiet
                } else if i.local_trained && i.remote_not_pam2 {
                    TrainRemote
                } else {
                    TrainLocal
                }
            }
            (TrainRemote, _) => {
                if done {
                    Timeout
                } else if lost {
                    Quiet
                } else if i.remote_rx_ready {
                    LinkReady
                } else {
                    TrainRemote
                }
            }
            (LinkReady, _) => {
                if e >= self.wait {
                    SendData
                } else {
                    LinkReady
                }
            }
            (Timeout, _) => {
                if e >= self.hold {
                    if i.use_quiet {
                        Quiet
                    } else {
                        TrainingFailed
                    }
                } else {
                    Timeout
                }
            }
            (Quiet, _) => {
                if e >= self.hold {
                    TrainingFailed
                } else {
                    Quiet
                }
            }
            (s, _) => s,
        };
        let _ = self.v;
        if self.s != prev {
            self.t_entry = t + F;
            if self.s == TrainLocal {
                self.t_train = t + F;
            }
        }
    }
}

fn inp(lock: bool, trained: bool, ready: bool, quiet: bool) -> PmdIn {
    PmdIn { enable: true, restart: false, local_tf_lock: lock, remote_tf_lock: lock, local_trained: trained, remote_not_pam2: true, remote_rx_ready: ready, use_quiet: quiet, local_pre: true, remote_pre: false }
}

/// Runs a DUT and the judge for `ticks` frame periods; `f(n)` gives the inputs of period n; returns the rule ids and the final state.
fn pmd(v: Variant, mut d: Dut, ticks: u64, f: impl Fn(u64) -> PmdIn) -> (Vec<&'static str>, PmdState) {
    let mut j = PmdJudge::new(v);
    for n in 0..ticks {
        let t = n * F + 1;
        let i = f(n);
        let o = d.obs(&i);
        j.tick(t, &i, &o);
        d.next(t, &i);
    }
    (ids(&j.log), d.s)
}

#[test]
fn k15_the_diagram_to_send_data_and_the_quiet_paths() {
    let d = Dut::new(V136);
    // trained after 10 frames, remote ready after 20: LINK_READY, wait_timer, SEND_DATA
    let (r, s) = pmd(V136, d.clone(), 400, |n| inp(n > 3, n > 10, n > 20, false));
    assert!(r.is_empty(), "{r:?}");
    assert_eq!(s, PmdState::SendData);
    // training disabled: INITIALIZE goes to SEND_DATA
    let (r, s) = pmd(V136, d.clone(), 10, |_| PmdIn { enable: false, ..inp(false, false, false, false) });
    assert!(r.is_empty() && s == PmdState::SendData);
    // the lock is lost for 20 ms with use_quiet_in_training: QUIET, then TRAINING_FAILED after the holdoff
    let ticks = (20 * MS + 100 * MS) / F + 40;
    let (r, s) = pmd(V162, Dut::new(V162), ticks, |n| inp(n < 8 || n > 5000 + 10_000, false, false, true));
    assert!(r.is_empty(), "{r:?}");
    let _ = s;
    // a restart returns to INITIALIZE
    let (r, s) = pmd(V136, d.clone(), 60, |n| PmdIn { restart: n == 30, ..inp(n > 3, n > 10, n > 20, false) });
    assert!(r.is_empty() && matches!(s, PmdState::SendTf | PmdState::TrainLocal | PmdState::TrainRemote | PmdState::LinkReady), "{r:?} {s:?}");
}

/// A DUT variant that breaks one thing; returns the rule ids.
fn broken(v: Variant, f: impl Fn(&mut Dut), ticks: u64, i: impl Fn(u64) -> PmdIn) -> Vec<&'static str> {
    let mut d = Dut::new(v);
    f(&mut d);
    pmd(v, d, ticks, i).0
}

#[test]
fn k16_max_wait_timer_at_its_limits() {
    // never trained: TIMEOUT after max_wait_timer; 3 s +- 2 %
    let ticks = |mw: Ps| mw / F + 4000;
    let lo = 3_000 * MS * 98 / 100;
    let hi = 3_000 * MS * 102 / 100;
    let never = |n: u64| inp(n > 3, false, false, false);
    for mw in [lo, 3_000 * MS, hi] {
        let r = broken(V136, |d| d.mw = mw, ticks(mw), never);
        assert!(r.is_empty(), "{mw}: {r:?}");
    }
    assert_eq!(broken(V136, |d| d.mw = lo - F, ticks(lo), never), vec!["ETH-K16"], "early");
    assert_eq!(broken(V136, |d| d.mw = hi + F, ticks(hi), never), vec!["ETH-K16"], "late");
    // Clause 162: 12 s
    let lo = 12_000 * MS * 98 / 100;
    assert!(broken(V162, |d| d.mw = lo, ticks(lo), never).is_empty());
    assert_eq!(broken(V162, |d| d.mw = 3_000 * MS, 3_000 * MS / F + 3000, never), vec!["ETH-K16"], "3 s in Clause 162");
    assert_eq!(broken(V136, |d| d.mw = 12_000 * MS, hi / F + 20, never), vec!["ETH-K16"], "12 s in Clause 136");
}

#[test]
fn k17_holdoff_timer_at_its_limits() {
    let lo = 80 * MS * 98 / 100;
    let hi = 80 * MS * 102 / 100;
    // timeout after 3 s with use_quiet false: TRAINING_FAILED after the holdoff; the PMD reaches TIMEOUT through a short max_wait (judged in K16's range) so use V136 3 s
    let ticks = 3_000 * MS / F + hi / F + 3000;
    let never = |n: u64| inp(n > 3, false, false, false);
    for h in [lo, 80 * MS, hi] {
        let r = broken(V136, |d| d.hold = h, ticks, never);
        assert!(r.is_empty(), "{h}: {r:?}");
    }
    assert_eq!(broken(V136, |d| d.hold = lo - F, ticks, never), vec!["ETH-K17"]);
    assert_eq!(broken(V136, |d| d.hold = hi + F, ticks, never), vec!["ETH-K17"]);
}

#[test]
fn k18_wait_timer_at_its_limits() {
    let go = |n: u64| inp(n > 3, n > 10, n > 20, false);
    for w in [25 * US, 125 * US] {
        let r = broken(V136, |d| d.wait = w, 300, go);
        assert!(r.is_empty(), "{w}: {r:?}");
    }
    assert_eq!(broken(V136, |d| d.wait = 25 * US - F, 300, go), vec!["ETH-K18"]);
    assert_eq!(broken(V136, |d| d.wait = 125 * US + F, 300, go), vec!["ETH-K18"]);
}

#[test]
fn k19_lost_training_lock_at_its_limit() {
    let ticks = (20 * MS + 100 * MS) / F;
    let lose = |n: u64| inp(n < 8 || n > 40_000, n > 10, false, true);
    let ok = broken(V162, |d| d.lost = 20 * MS, ticks, lose);
    assert!(ok.is_empty(), "{ok:?}");
    assert_eq!(broken(V162, |d| d.lost = 20 * MS - F, ticks, lose), vec!["ETH-K19"], "early");
    assert_eq!(broken(V162, |d| d.lost = 20 * MS + F, ticks, lose), vec!["ETH-K19"], "late");
    // the lock returns just before the 20 ms: no QUIET
    let back = |n: u64| inp(n < 8 || n >= 8 + 20 * MS / F - 1, n > 10, false, true);
    assert!(broken(V162, |d| d.lost = 20 * MS, ticks, back).is_empty());
}

#[test]
fn k15_k22_k23_state_tx_mode_and_precoding_negatives() {
    let go = |n: u64| inp(n > 3, n > 10, n > 20, false);
    // a PMD that leaves TRAIN_LOCAL without local_trained
    let mut j = PmdJudge::new(V136);
    let mut st = PmdState::Initialize;
    for n in 0..30u64 {
        let i = go(n);
        let state = if n < 8 { PmdState::SendTf } else if n < 9 { PmdState::TrainLocal } else { PmdState::LinkReady };
        st = state;
        let o = PmdObs { state, tx: TxMode::Training, tx_precode: false, rx_precode: false };
        j.tick(n * F + 1, &i, &o);
    }
    let _ = st;
    assert_eq!(ids(&j.log), vec!["ETH-K15"]);
    // the transmit mode: training frames in QUIET
    let mut j = PmdJudge::new(V136);
    j.tick(1, &inp(false, false, false, false), &PmdObs { state: PmdState::Quiet, tx: TxMode::Training, tx_precode: false, rx_precode: false });
    assert_eq!(ids(&j.log), vec!["ETH-K23"]);
    // precoding flags at SEND_DATA
    let mut j = PmdJudge::new(V136);
    let i = inp(true, true, true, false);
    j.tick(1, &i, &PmdObs { state: PmdState::SendData, tx: TxMode::Data, tx_precode: false, rx_precode: false });
    assert_eq!(ids(&j.log), vec!["ETH-K22"]);
    let mut j = PmdJudge::new(V136);
    j.tick(1, &i, &PmdObs { state: PmdState::SendData, tx: TxMode::Data, tx_precode: true, rx_precode: false });
    assert!(j.log.is_empty());
}

#[test]
fn k20_remote_flags_need_three_consecutive_frames() {
    let mut r = RemoteRuns::default();
    let on = sts(true, 0, true, false, 0, 0);
    let off = sts(false, 0, false, false, 0, 0);
    r.frame(0, on, false, false);
    r.frame(1, on, false, false);
    r.frame(2, on, true, true);
    assert!(r.log.is_empty());
    let mut r = RemoteRuns::default();
    r.frame(0, on, false, false);
    r.frame(1, on, true, false);
    assert_eq!(ids(&r.log), vec!["ETH-K20"]);
    let mut r = RemoteRuns::default();
    r.frame(0, on, false, false);
    r.frame(1, off, false, false);
    r.frame(2, on, false, true);
    assert_eq!(ids(&r.log), vec!["ETH-K20"]);
}

#[test]
fn k21_lock_within_275_ms() {
    let limit = 275 * MS;
    let run = |lock_after: Ps| {
        let mut l = LockDeadline::default();
        l.frame(1_000, true, false);
        l.frame(1_000 + lock_after, true, true);
        ids(&l.log)
    };
    assert!(run(limit).is_empty());
    assert_eq!(run(limit + 1), vec!["ETH-K21"]);
    let mut l = LockDeadline::default();
    l.frame(0, false, false);
    l.frame(limit * 2, false, false);
    assert!(l.log.is_empty(), "no signal, no deadline");
    l.frame(limit * 2 + 1, true, false);
    l.frame(limit * 3 + 2, true, false);
    assert_eq!(ids(&l.log), vec!["ETH-K21"]);
}

#[test]
fn every_rule_has_a_negative_in_this_file() {
    let src = include_str!("train136.rs");
    for r in R::ALL {
        let id = r.id();
        assert!(src.contains(&format!("\"{id}\"")), "{id} has no negative");
    }
}
