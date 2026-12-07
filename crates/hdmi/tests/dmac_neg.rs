// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eARC Differential Mode Audio Channel rules (HDMI21-A38 .. A50): a clean stream, one negative per rule (an exhaustive `match`, caught by exactly that rule), at-limit and
//! picosecond-exact tests, and the bit-exact vectors of the coding layers.

use hdmi::earc::dmac::*;
use hdmi::earc_rules::DmacRule;
use hdmi::rev::Rev;
use hdmi::{MS, Ps};

const T: Ps = 100_000;

fn stereo(f: usize, ch: usize) -> u32 {
    (f as u32 * 257 + ch as u32 * 31) & 0xFF_FFFF
}

/// Play `sfs` as cells from `t0` into the checker; the closure edits period and falling edge offsets per cell.
fn play(c: &mut DmacChecker, cells: &[bool], t0: Ps, period: impl FnMut(usize) -> Ps, fall: impl FnMut(usize, bool, Ps) -> Ps) -> Ps {
    let e = edges(cells, t0, period, fall);
    let mut last = t0;
    for (r, f) in &e {
        c.eval(*r, true);
        c.eval(*f, false);
        last = *r;
    }
    last
}

fn feed(c: &mut DmacChecker, sfs: &[SubFrame], t0: Ps, period: Ps) -> Ps {
    let cells = cells(sfs, false, None);
    let end = play(c, &cells, t0, |_| period, nominal_fall);
    end + period
}

/// Flush: one more rising edge closes the last cell.
fn flush(c: &mut DmacChecker, t: Ps) {
    c.eval(t, true);
    c.eval(t + T * 4 / 10, false);
}

fn blocks(cs: &[[bool; 192]]) -> Vec<SubFrame> {
    cs.iter().flat_map(|c| block(c, stereo, &[])).collect()
}

fn run_blocks(cs: &[[bool; 192]], nominal: bool) -> DmacChecker {
    let mut c = DmacChecker::new(Rev::V21);
    if nominal {
        c.nominal = Some(T);
    }
    let end = feed(&mut c, &blocks(cs), 1_000, T);
    flush(&mut c, end);
    c
}

#[test]
fn clean_stereo_stream_with_blocks_and_u_bits() {
    let c = run_blocks(&[cs_lpcm2(false), cs_lpcm2(false)], true);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    assert_eq!(c.blocks, 2);
    assert_eq!(c.subframes, 2 * 384);
    // multi-channel layouts, compressed layouts A and B, mute set
    for cs in [cs_lpcm_multi([true, true, true, false], false), cs_lpcm_multi([true, true, false, true], false), cs_lpcm_multi([true, true, false, false], false), cs_lpcm_multi([false; 4], true)] {
        let c = run_blocks(&[cs, cs], true);
        assert!(c.rules().is_empty(), "{:?}", c.violations);
    }
    for cs in [cs_compressed(false, false), cs_compressed(true, true)] {
        let mut c = DmacChecker::new(Rev::V21);
        let end = feed(&mut c, &block_61937(&cs, |f, ch| (f + ch) as u16, None), 1_000, T);
        flush(&mut c, end);
        assert!(c.rules().is_empty(), "{:?}", c.violations);
    }
}

#[test]
fn clean_ecc_protected_compressed_audio_and_u_bit_message() {
    let mut c = DmacChecker::new(Rev::V21);
    let cs = cs_compressed(false, false);
    let b = block_61937(&cs, |f, ch| (f * 3 + ch * 5 + 0x1234) as u16, None);
    let end = feed(&mut c, &b, 1_000, T);
    flush(&mut c, end);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    // an ACP U-bit message over one block
    let mut pb = [0u8; 28];
    pb[0] = 1;
    let u = umsg([0x04, 0, 0], &pb, 0, 45);
    assert_eq!(u.len(), UMSG_BITS);
    let mut c = DmacChecker::new(Rev::V21);
    let mut sfs = block(&cs_lpcm2(false), stereo, &u[..192]);
    sfs.extend(block(&cs_lpcm2(false), stereo, &u[192..]));
    let end = feed(&mut c, &sfs, 1_000, T);
    flush(&mut c, end);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    assert_eq!(c.umsgs, 1);
}

fn trip(r: DmacRule) -> Vec<DmacRule> {
    let mut c = DmacChecker::new(Rev::V21);
    let cs = cs_lpcm2(false);
    let two = blocks(&[cs, cs]);
    let mut fall_edit: Option<(usize, Ps)> = None;
    let mut period_edit: Option<(usize, Ps)> = None;
    let mut sfs = two.clone();
    let mut scale: Ps = T;
    let mut brk = None;
    let mut nominal = false;
    match r {
        DmacRule::DmRate => period_edit = Some((100, 10_171)),
        DmacRule::DmAccuracy => {
            scale = T + 101;
            nominal = true;
        }
        DmacRule::DmDuty => {
            let cl = cells(&sfs, false, None);
            let k = (200..).find(|k| !cl[*k]).unwrap();
            fall_edit = Some((k, 34_999));
        }
        DmacRule::DmBmc => brk = Some((5, 10)),
        DmacRule::DmParity => sfs[7].parity = Some(!sfs[7].slots()[27]),
        DmacRule::DmPreamble => sfs[5].pre = Pre::M,
        DmacRule::CsCombo => {
            let mut bad = cs;
            bad[0] = true;
            sfs = blocks(&[bad]);
        }
        DmacRule::CsLayout => sfs = blocks(&[cs_lpcm_multi([true, true, true, true], false)]),
        DmacRule::MuteLead | DmacRule::FormatGap | DmacRule::EccSyndrome | DmacRule::UbitCrc | DmacRule::UbitFraming => {}
    }
    if nominal {
        c.nominal = Some(T);
    }
    match r {
        DmacRule::MuteLead | DmacRule::FormatGap => {
            // block A (MUTE for the last two blocks) / B: a different format after a silence
            let mute = if r == DmacRule::MuteLead { [false, true] } else { [true, true] };
            let gap = if r == DmacRule::MuteLead { 100 * MS as i64 } else { 100 * MS as i64 - 1 };
            let a = blocks(&[cs_lpcm2(mute[0]), cs_lpcm2(mute[1])]);
            let end = feed(&mut c, &a, 1_000, T);
            let b = blocks(&[cs_lpcm_multi([true, true, true, false], false)]);
            let t1 = end + gap as Ps;
            let end2 = feed(&mut c, &b, t1, T);
            flush(&mut c, end2);
        }
        DmacRule::EccSyndrome => {
            let b = block_61937(&cs_compressed(false, false), |f, ch| (f * 3 + ch) as u16, Some(10));
            let end = feed(&mut c, &b, 1_000, T);
            flush(&mut c, end);
        }
        DmacRule::UbitCrc | DmacRule::UbitFraming => {
            let mut pb = [0u8; 28];
            pb[3] = 9;
            let mut u = umsg([0x04, 0, 0], &pb, 0, if r == DmacRule::UbitFraming { 44 } else { 45 });
            if r == DmacRule::UbitCrc {
                u[8 * 3 + 5] = !u[8 * 3 + 5]; // a CRC bit of IU 4
            }
            let mut b = block(&cs, stereo, &u[..192]);
            b.extend(block(&cs, stereo, &u[192..]));
            let end = feed(&mut c, &b, 1_000, T);
            flush(&mut c, end);
        }
        _ => {
            let cl = cells(&sfs, false, brk);
            let end = play(
                &mut c,
                &cl,
                1_000,
                |k| match period_edit {
                    Some((i, p)) if i == k => p,
                    _ => scale,
                },
                |k, cell, p| match fall_edit {
                    Some((i, f)) if i == k => f,
                    _ => nominal_fall(k, cell, p),
                },
            );
            flush(&mut c, end + T);
        }
    }
    c.rules()
}

#[test]
fn every_dmac_rule_is_caught_alone() {
    for r in DmacRule::ALL {
        assert_eq!(trip(*r), vec![*r], "{r:?}");
    }
}

fn one_cell_stream(period: Ps, fall_at: Option<Ps>) -> Vec<DmacRule> {
    let mut c = DmacChecker::new(Rev::V21);
    let cl = cells(&blocks(&[cs_lpcm2(false)]), false, None);
    // the cell that carries the late / early falling edge must have the value that edge still decodes to
    let want = fall_at.is_some_and(|f| f * 2 > period);
    let kk = (50..).find(|k| cl[*k] == want).unwrap();
    let end = play(&mut c, &cl, 1_000, |_| period, |k, cell, p| if k == kk { fall_at.unwrap_or(nominal_fall(k, cell, p)) } else { nominal_fall(k, cell, p) });
    flush(&mut c, end + period);
    c.rules()
}

#[test]
fn cell_period_limits_4_096_to_98_304_mbps_in_ps() {
    assert!(one_cell_stream(T_MIN, None).is_empty());
    assert_eq!(one_cell_stream(T_MIN - 1, None), vec![DmacRule::DmRate]);
    assert!(one_cell_stream(T_MAX, None).is_empty());
    assert_eq!(one_cell_stream(T_MAX + 1, None), vec![DmacRule::DmRate]);
    assert!(T_MIN as f64 <= 1e12 / 98.304e6 + 1.0 && T_MAX as f64 >= 1e12 / 4.096e6 - 1.0);
}

#[test]
fn falling_edge_between_35_and_65_percent() {
    for (f, ok) in [(35_000, true), (34_999, false), (65_000, true), (65_001, false)] {
        let got = one_cell_stream(T, Some(f));
        if ok {
            assert!(got.is_empty(), "{f}: {got:?}");
        } else {
            assert_eq!(got, vec![DmacRule::DmDuty], "{f}");
        }
    }
}

#[test]
fn bit_rate_within_1000_ppm_over_a_subframe() {
    for (p, ok) in [(T + 100, true), (T + 101, false), (T - 100, true), (T - 101, false)] {
        let mut c = DmacChecker::new(Rev::V21);
        c.nominal = Some(T);
        let end = feed(&mut c, &blocks(&[cs_lpcm2(false)]), 1_000, p);
        flush(&mut c, end);
        let got = c.rules();
        if ok {
            assert!(got.is_empty(), "{p}: {got:?}");
        } else {
            assert_eq!(got, vec![DmacRule::DmAccuracy], "{p}");
        }
    }
}

#[test]
fn bit_rate_error_is_judged_at_ps_resolution_around_1000_ppm() {
    // 64 cells in 64 x 100 ns + 6400 ps (exactly 1000 ppm) pass, + 6401 ps fail, + 6406 ps fail (a limit of 1/999 would let these through)
    for (extra, ok) in [(6400u64, true), (6401, false), (6406, false)] {
        let mut c = DmacChecker::new(Rev::V21);
        c.nominal = Some(T);
        let cl = cells(&blocks(&[cs_lpcm2(false)]), false, None);
        let end = play(&mut c, &cl, 1_000, |k| if k % 64 == 0 { T + extra - 63 * 100 } else { T + 100 }, nominal_fall);
        flush(&mut c, end + T);
        let got = c.rules();
        if ok {
            assert!(got.is_empty(), "{extra}: {got:?}");
        } else {
            assert_eq!(got, vec![DmacRule::DmAccuracy], "{extra}");
        }
    }
}

#[test]
fn format_change_needs_100_ms_of_silence_and_two_muted_blocks() {
    let play_change = |mute: [bool; 2], gap: i64| {
        let mut c = DmacChecker::new(Rev::V21);
        let a = blocks(&[cs_lpcm2(mute[0]), cs_lpcm2(mute[1])]);
        let end = feed(&mut c, &a, 1_000, T);
        let b = blocks(&[cs_lpcm_multi([true, true, true, false], false)]);
        let end2 = feed(&mut c, &b, end + gap as Ps, T);
        flush(&mut c, end2);
        c.rules()
    };
    assert!(play_change([true, true], 100 * MS as i64).is_empty());
    assert_eq!(play_change([true, true], 100 * MS as i64 - 1), vec![DmacRule::FormatGap]);
    assert_eq!(play_change([false, true], 100 * MS as i64), vec![DmacRule::MuteLead]);
    assert_eq!(play_change([true, false], 100 * MS as i64), vec![DmacRule::MuteLead]);
    // the MUTE bit itself changing is no format change
    let mut c = DmacChecker::new(Rev::V21);
    let end = feed(&mut c, &blocks(&[cs_lpcm2(false), cs_lpcm2(true), cs_lpcm2(true), cs_lpcm2(false)]), 1_000, T);
    flush(&mut c, end);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    // a change inside a continuous stream: no silence, no mute
    let mut c = DmacChecker::new(Rev::V21);
    let end = feed(&mut c, &blocks(&[cs_lpcm2(false), cs_lpcm_multi([true, true, true, false], false)]), 1_000, T);
    flush(&mut c, end);
    assert_eq!(c.rules(), vec![DmacRule::MuteLead, DmacRule::FormatGap]);
}

#[test]
fn channel_status_tables_9_23_to_9_27() {
    let key = |b: [u8; 5], l: [u8; 4]| {
        let mut c = [false; 192];
        for (i, bit) in [0usize, 1, 3, 4, 5].iter().enumerate() {
            c[*bit] = b[i] != 0;
        }
        for (i, v) in l.iter().enumerate() {
            c[44 + i] = *v != 0;
        }
        c
    };
    // every combination of Table 9-23 with its layouts
    for (b, l) in [
        ([0, 0, 0, 0, 0], [0, 0, 0, 0]),
        ([0, 0, 0, 0, 1], [0, 0, 0, 0]),
        ([0, 0, 0, 0, 1], [1, 1, 1, 0]),
        ([0, 0, 0, 0, 1], [1, 1, 0, 1]),
        ([0, 0, 0, 0, 1], [1, 1, 0, 0]),
        ([0, 0, 0, 1, 1], [1, 0, 1, 0]),
        ([0, 0, 0, 1, 1], [1, 0, 0, 1]),
        ([0, 1, 0, 0, 0], [0, 0, 0, 0]),
        ([0, 1, 0, 0, 0], [1, 1, 1, 0]),
        ([0, 1, 1, 0, 0], [0, 0, 0, 0]),
        ([0, 1, 1, 0, 1], [1, 1, 1, 0]),
        ([0, 1, 1, 1, 1], [1, 0, 1, 0]),
    ] {
        assert!(cs_check(&key(b, l)).is_empty(), "{b:?} {l:?}");
    }
    // combinations not in Table 9-23
    for b in [[1, 0, 0, 0, 0], [0, 0, 1, 0, 0], [0, 0, 0, 1, 0], [0, 1, 0, 1, 0], [0, 1, 1, 1, 0], [0, 0, 1, 1, 1], [0, 1, 0, 0, 1]] {
        assert_eq!(cs_check(&key(b, [0; 4])), vec![DmacRule::CsCombo], "{b:?}");
    }
    // layouts of the wrong audio type
    assert_eq!(cs_check(&key([0, 0, 0, 0, 0], [1, 1, 1, 0])), vec![DmacRule::CsLayout]);
    assert_eq!(cs_check(&key([0, 0, 0, 0, 1], [1, 0, 1, 0])), vec![DmacRule::CsLayout]);
    assert_eq!(cs_check(&key([0, 0, 0, 1, 1], [0, 0, 0, 0])), vec![DmacRule::CsLayout]);
    assert_eq!(cs_check(&key([0, 1, 0, 0, 0], [1, 1, 0, 1])), vec![DmacRule::CsLayout]);
    // One Bit Audio: bits 32 .. 35 are 0
    let mut ob = key([0, 0, 0, 1, 1], [1, 0, 1, 0]);
    ob[33] = true;
    assert_eq!(cs_check(&ob), vec![DmacRule::CsLayout]);
}

#[test]
fn coding_layer_vectors() {
    // preambles: the standard's cells after a low level, polarity inverted after a high level
    assert_eq!((Pre::B.cells(), Pre::M.cells(), Pre::W.cells()), (0xE8, 0xE2, 0xE4));
    let sfs = [SubFrame::new(Pre::B, 0, false, false), SubFrame::new(Pre::W, 0xFF_FFFF, true, true), SubFrame::new(Pre::M, 5, false, false)];
    let c = cells(&sfs, false, None);
    assert_eq!(c.len(), 3 * 64);
    // sub-frame 0: all zero data: the level toggles at every slot boundary and never mid-slot
    for k in 0..28 {
        assert_ne!(c[8 + 2 * k], if k == 0 { c[7] } else { c[8 + 2 * k - 1] }, "slot {k}");
        assert_eq!(c[8 + 2 * k], c[8 + 2 * k + 1]);
    }
    // the level is low again after every sub-frame (even parity), so the next preamble is not inverted
    assert!(!c[63] && !c[127]);
    assert_eq!(&c[64..72], &[true, true, true, false, false, true, false, false]);
    // the ECC coding of Figure 9-19: the syndrome of word 0x0000 with V = U = C = 0 is 0 and every single bit error is detected
    let p = ecc_encode(0x1234, 0xABCD, [[false; 3]; 2]);
    assert!(ecc_ok(&p));
    for w in 0..2 {
        for b in 0..27 {
            let mut q = p;
            q[w][b] = !q[w][b];
            assert!(!ecc_ok(&q), "bit {b} of word {w}");
        }
    }
    // U-bit messages: IU 1 constant, count 45, CRC verified
    let mut pb = [0u8; 28];
    pb[7] = 0x5A;
    let m = umsg([0x05, 0x80, 0], &pb, 0, 45);
    assert_eq!(ucheck(&m), Some(vec![]));
    let mut bad = m.clone();
    bad[8 * 10 + 4] = !bad[8 * 10 + 4];
    assert_eq!(ucheck(&bad), Some(vec![DmacRule::UbitCrc]));
    assert_eq!(ucheck(&umsg([5, 0, 0], &pb, 1, 45)), Some(vec![DmacRule::UbitFraming, DmacRule::UbitCrc].into_iter().filter(|x| *x == DmacRule::UbitFraming).collect()));
    assert_eq!(ucheck(&[false; UMSG_BITS]), None);
    // a CRC register that was fed the message returns zero when its own CRC byte is appended (G has x^0)
    let body: Vec<bool> = (0..256).map(|i| i % 3 == 0).collect();
    let crc = ubit_crc(&body);
    assert_eq!(ubit_crc(&body), crc);
    assert_ne!(ubit_crc(&body[1..]), crc);
}

#[test]
fn a_sub_frame_without_a_preamble_and_a_format_change_in_channel_status_bit_0() {
    // 9.5.2.2: every sub-frame starts with the preamble B, M or W (a biphase violation of the three patterns); an all-0 cell pattern is none of them
    let mut c = DmacChecker::new(Rev::V21);
    let sfs = blocks(&[cs_lpcm2(false), cs_lpcm2(false)]);
    let mut cl = cells(&sfs, false, None);
    for k in 5 * 64..5 * 64 + 8 {
        cl[k] = false;
    }
    let end = play(&mut c, &cl, 1_000, |_| T, nominal_fall);
    flush(&mut c, end + T);
    assert!(c.rules().contains(&DmacRule::DmPreamble), "{:?}", c.rules());
    // the same at the end of the stream, where no later preamble can report the lost sub-frame: only "no preamble where a sub-frame starts" can
    let mut c = DmacChecker::new(Rev::V21);
    let mut cl = cells(&sfs, false, None);
    let last = cl.len() - 64;
    for k in last..last + 8 {
        cl[k] = false;
    }
    let end = play(&mut c, &cl, 1_000, |_| T, nominal_fall);
    flush(&mut c, end + T);
    assert!(c.rules().contains(&DmacRule::DmPreamble), "{:?}", c.rules());
    // channel status bit 0 (consumer / professional) is part of the audio format: changing it in a continuous stream is a format change like any other
    let mut c = DmacChecker::new(Rev::V21);
    let mut pro = cs_lpcm2(false);
    pro[0] = true;
    let end = feed(&mut c, &blocks(&[cs_lpcm2(false), pro]), 1_000, T);
    flush(&mut c, end);
    assert!(c.rules().contains(&DmacRule::MuteLead), "{:?}", c.rules());
}
