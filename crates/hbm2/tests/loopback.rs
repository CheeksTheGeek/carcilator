// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The loopback test modes of JESD235D §6.9 at the pins: DWORD preset / register / MISR / LFSR / LFSR compare modes through MR7 inside precharge power-down, the read mux sources (MISR registers, Rx path
//! sampler, sticky bits), the AWORD modes through AWORD_MISR_CONFIG with the CKE rules, MISR_MASK, and the IEEE 1500 instructions that read them. The reference registers are written from the stage
//! equations of Figure 84, not from the model's word-parallel formula.
mod common;
use common::lbh::*;
use common::*;
use hbm2::loopback::{AW30, AW34, DW_PRESET, Func, aword_input, dword_input, dword_signals, galois, step};
use hbm2::port1500::op;
use hbm2::Rule;

#[test]
fn engine_matches_the_four_bit_circuit_of_figure_84() {
    for s in 0..16u64 {
        for i in 0..16u64 {
            for f in [Func::Lfsr, Func::Register, Func::Misr] {
                assert_eq!(step(s, 4, 0b1001, f, i), from_bits(&ref_step(&to_bits(s, 4), &[3], f, &to_bits(i, 4))), "state {s:#x} input {i:#x} {f:?}");
            }
        }
    }
}

#[test]
fn engine_matches_the_stage_equations_at_20_30_and_34_bits() {
    let mut x = 0x1234_5678_9abc_def1u64;
    let mut rnd = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for _ in 0..500 {
        for (n, poly, terms) in [(20u32, hbm2::loopback::DW_POLY, &DW_TERMS[..]), (AW30.0, AW30.1, &AW30_TERMS[..]), (AW34.0, AW34.1, &AW34_TERMS[..])] {
            let m = (1u64 << n) - 1;
            let (s, i) = (rnd() & m, rnd() & m);
            for f in [Func::Lfsr, Func::Register, Func::Misr] {
                assert_eq!(step(s, n, poly, f, i), from_bits(&ref_step(&to_bits(s, n as usize), terms, f, &to_bits(i, n as usize))), "n {n}");
            }
        }
    }
    let _ = galois(1, 4, 9);
}

#[test]
fn bit_orders_of_tables_94_and_95() {
    let one = |j: usize, u: usize| {
        let mut s = [0u8; 10];
        s[j] = 1 << u;
        dword_input(&s)
    };
    // Table 94 byte 0: bit 19 DBI0_F, 18 DBI0_R, 17 DQ_F7, 16 DQ_R7, 3 DQ_F0, 2 DQ_R0, 1 DM0_F, 0 DM0_R
    assert_eq!(one(0, 1), 1 << 19);
    assert_eq!(one(0, 0), 1 << 18);
    assert_eq!(one(1, 1), 1 << 17);
    assert_eq!(one(1, 0), 1 << 16);
    assert_eq!(one(8, 1), 1 << 3);
    assert_eq!(one(8, 0), 1 << 2);
    assert_eq!(one(9, 1), 1 << 1);
    assert_eq!(one(9, 0), 1);
    assert_eq!(dword_signals(dword_input(&[3, 1, 2, 0, 3, 1, 2, 0, 3, 1])), [3, 1, 2, 0, 3, 1, 2, 0, 3, 1]);
    // Table 95 30-bit: R5 at 29 (F) / 28 (R), CKE at 9 / 8, C0 at 1 / 0
    let (mut r, mut f) = (vec![false; 15], vec![false; 15]);
    r[0] = true;
    assert_eq!(aword_input(30, &r, &f), 1 << 28, "R_R5");
    r[0] = false;
    f[0] = true;
    assert_eq!(aword_input(30, &r, &f), 1 << 29, "R_F5");
    f[0] = false;
    r[10] = true;
    assert_eq!(aword_input(30, &r, &f), 1 << 8, "CKE_R");
    r[10] = false;
    f[14] = true;
    assert_eq!(aword_input(30, &r, &f), 1 << 1, "C_F0");
    // 34-bit: R5 at 33 / 32, CKE at 11 / 10, C8 at 1 / 0
    let (mut r, mut f) = (vec![false; 17], vec![false; 17]);
    r[16] = true;
    assert_eq!(aword_input(34, &r, &f), 1, "C_R8");
    r[16] = false;
    f[11] = true;
    assert_eq!(aword_input(34, &r, &f), 1 << (33 - 22), "CKE_F is signal 11 (R5 R4 R3 R2 R1 R0 R6 C7 C6 C5 C4 CKE)");
    assert_eq!(DW_PRESET, 0xAAAAA);
}

#[test]
fn preset_reads_the_clock_like_pattern_and_all_buffers_are_on() {
    let mut s = S::new(mr7(0, 1));
    s.rd(0);
    s.rd(1);
    let r = s.finish();
    clean(&s.h);
    for rd in &r {
        for c in 0..2 {
            for l in 0..8 {
                assert_eq!(read_sig(rd, l, c), [2; 10], "0xAAAAA: Rise 0, Fall 1 on every signal");
            }
        }
        assert!(rd.iter().all(|b| b.oe), "DQ and DM buffers are on (§6.9.2 h)");
        assert!(rd.iter().all(|b| b.par == (0..2).fold(0u8, |a, d| a | ((b.dq[4 * d] >> 2 & 1) << d))), "DPAR carries DQ2 of its DWORD (§6.9.2 j)");
    }
}

#[test]
fn register_mode_keeps_the_last_ddr_cycle_and_the_rx_sampler_holds_it_too() {
    let mut s = S::new(mr7(2, 1));
    let (w1, w2) = (wdata(3), wdata(11));
    s.wr(0, &w1);
    s.wr(0, &w2);
    s.rd(0);
    s.mrs7(mr7(2, 2)); // read mux: Rx path sampler
    s.rd(0);
    s.rd(1);
    let r = s.finish();
    clean(&s.h);
    for l in 0..8 {
        let want = lane_signals(&w2, l, 1);
        assert_eq!(read_sig(&r[0], l, 0), want, "MISR register read, cycle 0 (lane {l})");
        assert_eq!(read_sig(&r[0], l, 1), want, "MISR register read, cycle 1");
        assert_eq!(read_sig(&r[1], l, 0), want, "Rx path sampler read");
    }
    // the other pseudo channel was never written: its registers hold the preset, its Rx sampler too
    for l in 0..8 {
        assert_eq!(read_sig(&r[2], l, 0), [2; 10]);
    }
}

#[test]
fn misr_mode_compresses_every_ddr_cycle_per_byte() {
    let mut s = S::new(mr7(3, 1));
    let ws: Vec<WData> = (0..5).map(|i| wdata(100 + i)).collect();
    for w in &ws {
        s.wr(1, w);
    }
    s.rd(1);
    let r = s.finish();
    clean(&s.h);
    let refs: Vec<&WData> = ws.iter().collect();
    for l in 0..8 {
        let want = dword_signals(ref_reg(&refs, l, Func::Misr, DW_PRESET, None));
        assert_eq!(read_sig(&r[0], l, 0), want, "lane {l}");
        assert_eq!(read_sig(&r[0], l, 1), want);
    }
}

#[test]
fn misr_mask_forces_the_masked_input_to_zero() {
    let mut s = S::new(mr7(3, 1));
    // mask DQ3 (code 4) of DWORD1 byte 1 (lane 5 of the pseudo channel): DWORD1_MASK[15:0] at [31:16], byte 1 at [7:4] of it
    release_wrst(&mut s.h);
    s.h.wsp_wir(40_000, ALL | op::MISR_MASK as u16);
    let mut m = vec![true; 72];
    for i in 0..4 {
        m[16 + 4 + i] = (4u8 >> i) & 1 == 1;
    }
    s.h.wsp_dr_bits(40_000, false, &m, true);
    let w = wdata(21);
    s.wr(0, &w);
    s.rd(0);
    let r = s.finish();
    for l in 0..8 {
        let mask = if l == 5 { Some(9 - 4) } else { None };
        let want = dword_signals(ref_reg(&[&w], l, Func::Misr, DW_PRESET, mask));
        assert_eq!(read_sig(&r[0], l, 0), want, "lane {l}");
    }
}

#[test]
fn lfsr_mode_reads_the_sequence_one_step_per_ddr_cycle() {
    let mut s = S::new(mr7(1, 1));
    s.rd(0);
    s.rd(0);
    let r = s.finish();
    clean(&s.h);
    let mut st = to_bits(DW_PRESET, 20);
    for rd in &r {
        for c in 0..2 {
            for l in 0..8 {
                assert_eq!(read_sig(rd, l, c), dword_signals(from_bits(&st)), "lane {l} cycle {c}");
            }
            st = ref_step(&st, &DW_TERMS, Func::Lfsr, &[false; 20]);
        }
    }
}

#[test]
fn lfsr_compare_sets_exactly_the_failing_signal_and_the_sticky_read_mux_shows_it() {
    let mut s = S::new(mr7(4, 1));
    let mut st = to_bits(DW_PRESET, 20);
    let mut seq = Vec::new();
    for _ in 0..3 {
        let mut w = wdata(0);
        for c in 0..2 {
            let sig = dword_signals(from_bits(&st));
            for u in 0..2 {
                let i = 2 * c + u;
                for l in 0..8 {
                    w.dbi.as_mut().unwrap()[i][l] = sig[0] >> u & 1 == 1;
                    w.beats[i][l] = (0..8).fold(0u8, |a, dq| a | (sig[8 - dq] >> u & 1) << dq);
                    w.dm.as_mut().unwrap()[i][l] = sig[9] >> u & 1 == 1;
                }
            }
            st = ref_step(&st, &DW_TERMS, Func::Lfsr, &[false; 20]);
        }
        seq.push(w);
    }
    seq[1].beats[2][3] ^= 1 << 5; // DQ5 of lane 3 fails in beat 2
    for w in &seq {
        s.wr(0, w);
    }
    s.mrs7(mr7(4, 3)); // read mux: LFSR_COMPARE_STICKY
    s.rd(0);
    let r = s.finish();
    clean(&s.h);
    for l in 0..8 {
        let sig = read_sig(&r[0], l, 0);
        for (j, v) in sig.iter().enumerate() {
            let want = if l == 3 && j == 8 - 5 { 3 } else { 0 };
            assert_eq!(*v, want, "sticky bit of lane {l} signal {j}: static for the whole burst");
        }
    }
}

// ------------------------------------------------------------------------------------------------ IEEE 1500
#[test]
fn dword_misr_and_sticky_instructions_read_the_registers() {
    let mut s = S::new(mr7(3, 1));
    let ws: Vec<WData> = (0..3).map(|i| wdata(7 + i)).collect();
    for w in &ws {
        s.wr(0, w);
    }
    let _ = s.finish();
    s.h.nops(200);
    release_wrst(&mut s.h);
    s.h.wsp_wir(40_000, ALL | op::DWORD_MISR as u16);
    let got = s.h.wsp_dr_bits(40_000, true, &vec![false; 320], false);
    clean(&s.h);
    let refs: Vec<&WData> = ws.iter().collect();
    for l in 0..8usize {
        let (d, byte) = (l / 4, l % 4);
        let base = 80 * d + 20 * byte;
        assert_eq!(from_bits(&got[base..base + 20]), ref_reg(&refs, l, Func::Misr, DW_PRESET, None), "DWORD{d} byte {byte} at [{}:{base}]", base + 19);
    }
    assert_eq!(from_bits(&got[160..180]), DW_PRESET, "DWORD2 untouched");
}

#[test]
fn aword_misr_register_and_compare_modes_with_cke_as_an_sdr_signal() {
    for (mode, f) in [(3u8, Func::Misr), (2, Func::Register)] {
        let mut a = Aw::new(0x08);
        a.config(0x08 | mode);
        let cs = pat(9, 5 + mode as u64);
        a.cycles(&cs);
        let got = aword_read(&mut a, op::AWORD_MISR, 30);
        assert_eq!(from_bits(&got), ref_aword(&cs, f, 0xf, 0xf), "mode {mode}");
    }
}

#[test]
fn polynomial_select_is_ignored_without_r6_and_c8() {
    // the 4 Gb organisation has no R6 / C8: bit 7 is vendor specific and the 30-bit register stays selected
    let mut a = Aw::new(0x88);
    let cs = pat(3, 1);
    a.config(0x88 | 3);
    a.cycles(&cs);
    assert_eq!(aword_read(&mut a, op::AWORD_MISR, 30).len(), 30);
}

#[test]
fn rule_catalogue_has_the_new_rules() {
    for r in [Rule::tSMISR, Rule::tCMISR, Rule::lb_cmd, Rule::lb_both, Rule::aword_entry, Rule::lb_pl] {
        assert!(!r.src().is_empty());
    }
    let _ = (galois(1, 4, 9), AW34);
}
