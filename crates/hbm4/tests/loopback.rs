// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The loopback test modes (JESD270-4A §6.8) at the pins: DWORD preset / register / MISR / LFSR / LFSR compare modes through MR7 inside precharge power-down,
//! the AWORD modes through AWORD_MISR_CONFIG, and the IEEE 1500 instructions that read them. The reference registers are written here from the printed
//! circuit of Figure 72 (stage equations), not from the model's word-parallel formula.
mod common;
use common::lbh::*;
use hbm4::loopback::{AW_PRESET, DW_PRESET, Func, aword_input, dword_input, dword_signals, galois, step};
use hbm4::port1500::op;

#[test]
fn engine_matches_the_four_bit_circuit_of_figure_72() {
    for s in 0..16u64 {
        for i in 0..16u64 {
            for f in [Func::Lfsr, Func::Register, Func::Misr] {
                let want = from_bits(&ref_step(&to_bits(s, 4), &[3], f, &to_bits(i, 4)));
                assert_eq!(step(s, 4, 0b1001, f, i), want, "state {s:#x} input {i:#x} {f:?}");
            }
        }
    }
    let mut s = 1u64;
    for n in 1..=15 {
        s = galois(s, 4, 0b1001);
        assert_eq!(s == 1, n == 15, "period at step {n}");
    }
}

#[test]
fn engine_matches_the_stage_equations_at_40_and_38_bits() {
    let mut x = 0x1234_5678_9abc_def1u64;
    let mut rnd = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for _ in 0..500 {
        let (s, i) = (rnd() & ((1 << 40) - 1), rnd() & ((1 << 40) - 1));
        for f in [Func::Lfsr, Func::Register, Func::Misr] {
            assert_eq!(step(s, 40, hbm4::loopback::DW_POLY, f, i), from_bits(&ref_step(&to_bits(s, 40), &DW_TERMS, f, &to_bits(i, 40))));
        }
        let (s, i) = (rnd() & ((1 << 38) - 1), rnd() & ((1 << 38) - 1));
        for f in [Func::Lfsr, Func::Register, Func::Misr] {
            assert_eq!(step(s, 38, hbm4::loopback::AW_POLY, f, i), from_bits(&ref_step(&to_bits(s, 38), &AW_TERMS, f, &to_bits(i, 38))));
        }
    }
}

#[test]
fn bit_orders_of_tables_128_and_129() {
    let one = |j: usize, q: usize| {
        let mut s = [0u8; 10];
        s[j] = 1 << q;
        dword_input(&s)
    };
    assert_eq!(one(0, 0), 1 << 39);
    assert_eq!(one(0, 3), 1 << 36);
    assert_eq!(one(1, 0), 1 << 35, "DQ7_Q0");
    assert_eq!(one(8, 0), 1 << 7, "DQ0_Q0");
    assert_eq!(one(9, 0), 1 << 3, "ECC0_Q0");
    assert_eq!(one(9, 3), 1, "ECC0_Q3");
    assert_eq!(dword_signals(dword_input(&[0x3, 0x5, 0xa, 0xf, 0, 1, 2, 4, 8, 6])), [0x3, 0x5, 0xa, 0xf, 0, 1, 2, 4, 8, 6]);
    let (mut r, mut f) = ([false; 19], [false; 19]);
    r[0] = true;
    assert_eq!(aword_input(&r, &f), 1 << 37);
    r[0] = false;
    f[18] = true;
    assert_eq!(aword_input(&r, &f), 1, "C0_F");
    assert_eq!(DW_PRESET, 0xAAAAAAAAAA);
    assert_eq!(AW_PRESET, 0x2AAAAAAAAA);
}

fn show(reg: u64) -> [u8; 10] {
    dword_signals(reg)
}

fn port_start(s: &mut S) -> Port {
    let t = s.c.h.now + 3_000_000_000;
    port_start_at(&mut s.c.h, t)
}

#[test]
fn preset_reads_the_clock_like_pattern() {
    let mut s = S::new(mr7(0, false), true);
    s.rd(0);
    s.rd(1);
    let r = s.finish();
    s.clean();
    for rd in &r {
        for byte in 0..4 {
            assert_eq!(read_signals(rd, byte), [[0x5; 10]; 2], "every signal alternates 1 0 1 0 (AAAAAAAAAAh), byte {byte}");
        }
        assert!(rd.iter().all(|u| u.oe && u.dbi_oe && u.ecc_oe && u.sev_oe && u.dpar_oe), "all buffers are on in the loopback (§6.8.2 f)");
        assert!(rd.iter().all(|u| u.dpar == (u.dq >> 2 & 1 == 1)), "DPAR = DQ2");
    }
}

#[test]
fn register_mode_keeps_the_second_half_of_the_last_write() {
    let mut s = S::new(mr7(2, false), true);
    let (w1, w2) = (wdata(3), wdata(11));
    s.wr(0, &w1);
    s.wr(0, &w2);
    s.rd(0);
    s.rd(1);
    let r = s.finish();
    s.clean();
    for byte in 0..4 {
        let want = group_signals(&w2, 1, byte);
        assert_eq!(read_signals(&r[0], byte), [want, want], "UI 4-7 of the last write, UI 0-3 and the repeat");
        assert_eq!(read_signals(&r[1], byte), [[0x5; 10]; 2]);
    }
}

#[test]
fn misr_mode_compresses_every_write_per_byte() {
    let mut s = S::new(mr7(3, false), true);
    let ws: Vec<W> = (0..5).map(|i| wdata(100 + i)).collect();
    for w in &ws {
        s.wr(1, w);
    }
    s.rd(1);
    let r = s.finish();
    s.clean();
    let refs: Vec<&W> = ws.iter().collect();
    for byte in 0..4 {
        let want = show(ref_reg(&refs, byte, Func::Misr, DW_PRESET));
        assert_eq!(read_signals(&r[0], byte), [want, want], "byte {byte}");
    }
}

#[test]
fn lfsr_mode_reads_the_sequence_from_the_preset() {
    let mut s = S::new(mr7(1, false), true);
    s.rd(0);
    s.rd(0);
    s.rd(0);
    let r = s.finish();
    s.clean();
    let mut st = to_bits(DW_PRESET, 40);
    for rd in &r {
        for g in 0..2 {
            let want = show(from_bits(&st));
            for byte in 0..4 {
                assert_eq!(read_signals(rd, byte)[g], want, "read UI group {g}, byte {byte}");
            }
            st = ref_step(&st, &DW_TERMS, Func::Lfsr, &[false; 40]);
        }
    }
}

#[test]
fn lfsr_compare_sets_exactly_the_failing_signal() {
    let mut s = S::new(mr7(4, false), true);
    let mut st = to_bits(DW_PRESET, 40);
    let mut seq = Vec::new();
    for _ in 0..3 {
        let mut w = wdata(0);
        for g in 0..2 {
            let sig = show(from_bits(&st));
            for q in 0..4 {
                let k = 4 * g + q;
                let (mut dq, mut ecc, mut sev, mut dbi) = (0u32, 0u8, 0u8, 0u8);
                for byte in 0..4 {
                    dbi |= (sig[0] >> q & 1) << byte;
                    for d in 0..8 {
                        dq |= ((sig[8 - d] >> q & 1) as u32) << (8 * byte + d);
                    }
                    if byte < 2 {
                        ecc |= (sig[9] >> q & 1) << byte;
                    } else {
                        sev |= (sig[9] >> q & 1) << (byte - 2);
                    }
                }
                w.dq[k] = dq;
                w.dbi[k] = dbi;
                w.ecc[k] = ecc;
                w.sev[k] = sev;
            }
            st = ref_step(&st, &DW_TERMS, Func::Lfsr, &[false; 40]);
        }
        seq.push(w);
    }
    seq[1].dq[2] ^= 1 << 13;
    for w in &seq {
        s.wr(0, w);
    }
    s.mrs(mr7(4, true));
    s.rd(0);
    let r = s.finish();
    s.clean();
    for byte in 0..4 {
        let sig = read_signals(&r[0], byte);
        #[allow(clippy::needless_range_loop)]
        for j in 0..10 {
            let want = if byte == 1 && j == 8 - 5 { 0xf } else { 0 };
            assert_eq!([sig[0][j], sig[1][j]], [want, want], "sticky bit of byte {byte} signal {j}: static for the whole burst");
        }
    }
}

#[test]
fn dword_misr_instruction_reads_and_seeds_the_registers() {
    let mut s = S::new(mr7(3, false), true);
    let ws: Vec<W> = (0..3).map(|i| wdata(7 + i)).collect();
    for w in &ws {
        s.wr(0, w);
    }
    s.rd(0);
    let _ = s.finish();
    s.clean();
    let mut port = port_start(&mut s);
    port.t += 2_000_000_000;
    let h = &mut s.c.h;
    port.wir(h, ALL | op::DWORD_MISR as u16);
    let got = port.wdr(h, 320, &[], true, false);
    assert!(h.viol.is_empty(), "{:?}", h.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    let refs: Vec<&W> = ws.iter().collect();
    for byte in 0..4 {
        let want = ref_reg(&refs, byte, Func::Misr, DW_PRESET);
        assert_eq!(from_bits(&got[40 * byte..40 * byte + 40]), want, "DWORD0 byte {byte}");
        assert_eq!(from_bits(&got[160 + 40 * byte..160 + 40 * byte + 40]), DW_PRESET, "DWORD1 byte {byte} untouched");
    }
    let mut v = got.clone();
    for i in 0..40 {
        v[160 + 80 + i] = 0x12_3456_789au64 >> i & 1 == 1;
    }
    port.wdr(h, 320, &v, true, true);
    let again = port.wdr(h, 320, &[], true, false);
    assert_eq!(from_bits(&again[240..280]), 0x12_3456_789a);
    assert_eq!(from_bits(&again[0..40]), from_bits(&got[0..40]));
}

#[test]
fn compare_sticky_instruction_matches_the_reference() {
    let mut s = S::new(mr7(4, false), true);
    let w = wdata(5);
    s.wr(0, &w);
    s.wr(1, &wdata(9));
    let _ = s.finish();
    let mut port = port_start(&mut s);
    port.t += 2_000_000_000;
    let h = &mut s.c.h;
    port.wir(h, ALL | op::READ_LFSR_COMPARE_STICKY as u16);
    let got = port.wdr(h, 99, &[], true, false);
    for d in 0..2usize {
        let w = if d == 0 { wdata(5) } else { wdata(9) };
        for byte in 0..4 {
            let mut st = to_bits(DW_PRESET, 40);
            let mut sticky = 0u16;
            for g in 0..2 {
                let exp = show(from_bits(&st));
                let sig = group_signals(&w, g, byte);
                for j in 0..10 {
                    if exp[j] != sig[j] {
                        sticky |= 1 << (9 - j);
                    }
                }
                st = ref_step(&st, &DW_TERMS, Func::Lfsr, &[false; 40]);
            }
            let base = if d == 0 { 10 * byte } else { 59 + 10 * byte };
            for i in 0..10 {
                assert_eq!(got[base + i], sticky >> i & 1 == 1, "DWORD{d} byte {byte} bit {i}");
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ the AWORD modes
fn run_aword(cfgs: &[u32], beats: &[Beat], instr: u8, len: usize) -> (Vec<bool>, Aw) {
    let mut a = Aw::new(0b100);
    for c in cfgs {
        a.config(*c);
    }
    let t = a.port.t + 500_000_000;
    a.restart_at(t);
    a.cycles(beats);
    a.stop();
    a.port.wir(&mut a.c.h, ALL | instr as u16);
    let h = &mut a.c.h;
    let got = a.port.wdr(h, len, &[], true, false);
    (got, a)
}

#[test]
fn aword_misr_mode_filters_the_first_cycle_and_compresses_the_rest() {
    let beats = pattern_beats(10, 42);
    let (got, a) = run_aword(&[0b111], &beats, op::AWORD_MISR, 38);
    assert_eq!(from_bits(&got), ref_aword(&beats, Func::Misr, true, AW_PRESET));
    a.clean();
}

#[test]
fn aword_register_mode_holds_the_last_cycle() {
    let beats = pattern_beats(6, 7);
    let (got, a) = run_aword(&[0b110], &beats, op::AWORD_MISR, 38);
    assert_eq!(from_bits(&got), ref_aword(&beats, Func::Register, true, AW_PRESET));
    a.clean();
}

#[test]
fn aword_lfsr_compare_flags_the_failing_signal() {
    let mut beats: Vec<Beat> = vec![(0x155, 0x0f, false), (0x2aa, 0xf0, true)];
    let mut st = to_bits(AW_PRESET, 38);
    for i in 0..4 {
        let (r, f) = beats_of(from_bits(&st));
        beats.push(r);
        beats.push(f);
        if i == 2 {
            let n = beats.len();
            beats[n - 1].1 ^= 1 << 3;
        }
        st = ref_step(&st, &AW_TERMS, Func::Lfsr, &[false; 38]);
    }
    let (got, a) = run_aword(&[0b101], &beats, op::READ_LFSR_COMPARE_STICKY, 99);
    for j in 0..19 {
        assert_eq!(got[58 - j], j == 15, "AWORD sticky bit of signal {j}");
    }
    a.clean();
}
