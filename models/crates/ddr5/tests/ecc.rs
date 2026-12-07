// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ECC-DDR5: on-die ECC (JESD79-5 2020 Jul 4.35: single error correction on reads, no write-back, read-modify-write on writes) and error
//! check and scrub (4.36: manual / automatic ECS, error counters, MR14-MR20) at the pins. The code (H matrix) is "defined here" (src/ecc.rs).
mod common;
use common::*;
use ddr5::bench::Bench;
use ddr5::command::mpc;
use ddr5::ecc::{self, Outcome, COLUMNS};
use ddr5::memory::Memory;
use ddr5::{Config, EccEvent, Fault, Options, Width};

// ---------------------------------------------------------------------------------------------------------------- the code (KAT)
#[test]
fn code_columns_are_distinct_nonzero_and_not_unit() {
    let mut seen = std::collections::BTreeSet::new();
    for &c in COLUMNS.iter() {
        assert!(c != 0 && c.count_ones() >= 2, "column {c:#x}");
        assert!(seen.insert(c), "duplicate column {c:#x}");
    }
    assert_eq!(seen.len(), 128);
    // 56 weight-3, 56 weight-5, 8 weight-7 and 8 weight-2 columns (the construction documented in ecc.rs)
    let w = |k: u32| COLUMNS.iter().filter(|c| c.count_ones() == k).count();
    assert_eq!((w(3), w(5), w(7), w(2)), (56, 56, 8, 8));
}

#[test]
fn check_bits_are_the_parity_of_the_masked_data() {
    // independent evaluation: check bit j = parity of the data bits whose column has bit j
    let data = 0x0123_4567_89ab_cdef_f0e1_d2c3_b4a5_9687u128;
    let mut want = 0u8;
    for j in 0..8 {
        let mut m = 0u128;
        for (i, &c) in COLUMNS.iter().enumerate() {
            if c >> j & 1 == 1 {
                m |= 1 << i;
            }
        }
        want |= (((data & m).count_ones() & 1) as u8) << j;
    }
    assert_eq!(ecc::check_bits(data), want);
    assert_eq!(ecc::check_bits(0), 0);
}

#[test]
fn every_single_bit_error_is_corrected_and_double_errors_are_never_clean() {
    let data = 0xdead_beef_0123_4567_89ab_cdef_f00d_cafeu128;
    let chk = ecc::check_bits(data);
    assert_eq!(ecc::decode(data, chk), Outcome::Clean);
    for i in 0..128 {
        let (mut d, mut c) = (data ^ (1 << i), chk);
        assert_eq!(ecc::correct(&mut d, &mut c), Outcome::DataBit(i));
        assert_eq!((d, c), (data, chk));
    }
    for j in 0..8 {
        let (mut d, mut c) = (data, chk ^ (1 << j));
        assert_eq!(ecc::correct(&mut d, &mut c), Outcome::CheckBit(j));
        assert_eq!((d, c), (data, chk));
    }
    let (mut due, mut mis) = (0, 0);
    for i in 0..128 {
        for k in i + 1..128 {
            match ecc::decode(data ^ (1 << i) ^ (1 << k), chk) {
                Outcome::Clean => panic!("double error {i},{k} has a zero syndrome"),
                Outcome::Due => due += 1,
                _ => mis += 1,
            }
        }
    }
    assert!(due > 0 && mis > 0, "a SEC code detects some double errors (DUE {due}) and miscorrects others ({mis})");
}

#[test]
fn ecs_address_counter_and_row_registers() {
    use ddr5::device::{ecs_address, ecs_row_registers};
    // column first, then row, then the flat bank (bank before bank group), then wraps
    assert_eq!(ecs_address(0, 64, 65536, 32), (0, 0, 0));
    assert_eq!(ecs_address(63, 64, 65536, 32), (63, 0, 0));
    assert_eq!(ecs_address(64, 64, 65536, 32), (0, 1, 0));
    assert_eq!(ecs_address(64 * 65536, 64, 65536, 32), (0, 0, 1));
    assert_eq!(ecs_address(64 * 65536 * 32 + 5, 64, 65536, 32), (5, 0, 0));
    // MR16 row[7:0], MR17 row[15:8], MR18 BG[2:0] | BA[1:0] | row[17:16] (Table 362); flat bank 11 of 4 banks per group = BG2 BA3
    assert_eq!(ecs_row_registers(11, 0x3_1abc, 4), [0xbc, 0x1a, 0x20 | (3 << 2) | 3]);
    assert_eq!(ecs_row_registers(0, 0, 4), [0, 0, 0]);
}

// ---------------------------------------------------------------------------------------------------------------- memory level
fn mem(w: u32) -> Memory {
    Memory::new(if w == 4 { 2048 } else { 1024 }, w)
}

/// Fill the beats of code word group `g` (all lanes) with known data derived from `seed`.
fn fill(m: &mut Memory, bank: u32, row: u32, group: usize, seed: u16) {
    let mask = ((1u32 << (if m.lanes() == 2 { 16 } else { 8 })) - 1) as u16;
    for k in 0..m.beats_per_cw() {
        let col = (group * m.beats_per_cw() + k) as u32;
        m.write(bank, row, col, seed.wrapping_mul(31).wrapping_add(k as u16 * 7) & mask, 0);
    }
}

#[test]
fn a_complete_code_word_corrects_a_single_flip_and_does_not_write_back() {
    for w in [4u32, 8, 16] {
        let mut m = mem(w);
        fill(&mut m, 3, 9, 1, 0x55);
        let col = m.beats_per_cw() as u32 + 2;
        let want = m.read_raw(3, 9, col).0;
        assert!(m.inject_data_flip(3, 9, col, 1));
        assert_ne!(m.read_raw(3, 9, col).0, want, "x{w}: the array holds the flipped bit");
        let (v, x, ev) = m.read_ecc(3, 9, col);
        assert_eq!((v, x), (want, 0), "x{w}: corrected on the read");
        assert!(matches!(ev, EccEvent::Corrected(Outcome::DataBit(_))), "x{w}: {ev:?}");
        assert_ne!(m.read_raw(3, 9, col).0, want, "x{w}: no write-back by a read (4.35)");
        // a check bit error is corrected silently, the data is untouched
        let mut m = mem(w);
        fill(&mut m, 0, 0, 0, 0x21);
        assert!(m.inject_check_flip(0, 0, 0, 5));
        let (v, _, ev) = m.read_ecc(0, 0, 3);
        assert_eq!(v, m.read_raw(0, 0, 3).0);
        assert_eq!(ev, EccEvent::Corrected(Outcome::CheckBit(5)));
    }
}

#[test]
fn x16_lanes_are_independent_code_words() {
    let mut m = mem(16);
    fill(&mut m, 0, 0, 0, 0x1234);
    let (c3, c20) = (3u32, 20u32 - 16);
    let want = (m.read_raw(0, 0, c3).0, m.read_raw(0, 0, c20).0);
    // one flip in the low byte lane of beat 3 and one in the high byte lane of beat 4 (different code words): both corrected
    assert!(m.inject_data_flip(0, 0, c3, 2));
    assert!(m.inject_data_flip(0, 0, 4, 13));
    assert_eq!(m.read_ecc(0, 0, c3).0, want.0);
    assert_eq!(m.read_ecc(0, 0, c20).0, want.1);
    assert_ne!(m.read_raw(0, 0, 4).0, m.read_ecc(0, 0, 4).0, "the upper lane flip is corrected too");
    // two flips in the SAME lane: a double error (not corrected correctly)
    let mut m = mem(16);
    fill(&mut m, 0, 0, 0, 0x1234);
    assert!(m.inject_data_flip(0, 0, 3, 2));
    assert!(m.inject_data_flip(0, 0, 5, 3));
    let (_, _, ev) = m.read_ecc(0, 0, 3);
    assert!(matches!(ev, EccEvent::Due | EccEvent::Corrected(_)), "{ev:?}");
}

/// A pair of data bits (in different beats of a x8 code word) whose column XOR is neither a column nor a unit vector.
fn due_pair() -> (usize, usize) {
    for (i, &ci) in COLUMNS.iter().enumerate() {
        for (k, &ck) in COLUMNS.iter().enumerate().skip(i + 1) {
            let s = ci ^ ck;
            if s.count_ones() > 1 && !COLUMNS.contains(&s) && i / 8 != k / 8 {
                return (i, k);
            }
        }
    }
    panic!("no detectable pair");
}

#[test]
fn a_double_error_with_a_syndrome_outside_the_columns_is_a_due_and_returns_the_stored_data() {
    let (i, k) = due_pair();
    let mut m = mem(8);
    fill(&mut m, 1, 1, 0, 0x77);
    let (bi, bk) = ((i / 8) as u32, (k / 8) as u32);
    let want_i = m.read_raw(1, 1, bi).0;
    assert!(m.inject_data_flip(1, 1, bi, (i % 8) as u32));
    assert!(m.inject_data_flip(1, 1, bk, (k % 8) as u32));
    let (v, _, ev) = m.read_ecc(1, 1, bi);
    assert_eq!(ev, EccEvent::Due);
    assert_eq!(v, m.read_raw(1, 1, bi).0, "a DUE returns the stored (wrong) data");
    assert_ne!(v, want_i);
}

#[test]
fn a_write_reads_modifies_and_corrects_the_old_error_before_merging() {
    let mut m = mem(8);
    fill(&mut m, 0, 0, 0, 0x40);
    let want6 = m.read_raw(0, 0, 6).0;
    assert!(m.inject_data_flip(0, 0, 6, 4));
    // a write to another beat of the same code word: its internal read corrects the single error, the check bits are recomputed
    m.write(0, 0, 0, 0xa5, 0);
    assert_eq!(m.read_raw(0, 0, 6).0, want6, "the stored error is scrubbed by the read-modify-write");
    assert_eq!(m.read_ecc(0, 0, 6).2, EccEvent::None);
    // an uncorrectable (DUE) word is baked in by the write: the later read sees a clean word with the wrong data
    let (i, k) = due_pair();
    let mut m = mem(8);
    fill(&mut m, 0, 0, 0, 0x40);
    m.inject_data_flip(0, 0, (i / 8) as u32, (i % 8) as u32);
    m.inject_data_flip(0, 0, (k / 8) as u32, (k % 8) as u32);
    assert_eq!(m.read_ecc(0, 0, 0).2, EccEvent::Due);
    let other = if (i / 8 == 1 || k / 8 == 1) && (i / 8 == 2 || k / 8 == 2) { 3 } else { 1 + (i / 8 == 1 || k / 8 == 1) as u32 };
    m.write(0, 0, other, 1, 0);
    assert_eq!(m.read_ecc(0, 0, 0).2, EccEvent::None, "the DUE was merged by the write and re-protected: the wrong data is now clean");
}

#[test]
fn a_code_word_with_unknown_cells_is_unprotected() {
    let mut m = mem(8);
    m.write(0, 0, 0, 0x11, 0); // one beat of a 16-beat code word: the rest is X
    m.write(0, 0, 1, 0x22, 0);
    assert!(m.inject_data_flip(0, 0, 0, 3));
    let (v, x, ev) = m.read_ecc(0, 0, 0);
    assert_eq!((v, x, ev), (0x19, 0, EccEvent::None), "not corrected: the word is not fully written");
    // an unknown cell cannot be flipped
    assert!(!m.inject_data_flip(0, 0, 9, 0));
}

// ---------------------------------------------------------------------------------------------------------------- at the pins
fn x8_8g() -> Config {
    Config::new(Width::X8, 8, 4800, 'B').unwrap()
}

fn bench_ecs(cfg: Config, total: u64, interval_ps: i64) -> Bench {
    ready_opt(cfg, Options { ecs_total_cw: total, ecs_interval_ps: interval_ps, ..Options::default() })
}

fn fill_row(b: &mut Bench, bank: u32, row: u32) {
    let (cpr, bpc) = (b.dev.mem.cws_per_row(), b.dev.mem.beats_per_cw());
    for cw in 0..cpr {
        for k in 0..bpc {
            b.dev.mem.backdoor(bank, row, (cw * bpc + k) as u32, ((cw * 13 + k * 5) & 0xff) as u16, 0);
        }
    }
}

fn manual_ecs(b: &mut Bench, n: u64) {
    let k = b.dev.nck("tECSc");
    for _ in 0..n {
        let c0 = b.cyc;
        b.mpc(mpc::MANUAL_ECS);
        gap(b, c0, k);
    }
}

#[test]
fn a_read_returns_corrected_data_at_the_pins_in_every_width() {
    for w in [Width::X4, Width::X8, Width::X16] {
        let mut b = ready(cfg(w, 4800, 'B'));
        let bk = bank(1, 2);
        let flat = 4 + 2;
        let m = ((1u32 << w.bits()) - 1) as u16;
        b.act(bk, 7);
        b.idle(b.dev.nck("tRCD") + 2);
        let d: Vec<u16> = (0..16).map(|i| (0x31 + 3 * i) as u16 & m).collect();
        b.wr(bk, 0, false, false, false, &d, None);
        b.idle(150);
        if w == Width::X4 {
            // a x4 BL16 is half of a 128-bit code word: write the other half as well
            b.wr(bk, 16, false, false, false, &d, None);
            b.idle(150);
        }
        assert!(b.dev.mem.inject_data_flip(flat, 7, 5, 0), "x{}", w.bits());
        let u = read_uis(&mut b, bk, 0, false, 16);
        assert_eq!(u.iter().map(|x| x.0).collect::<Vec<_>>(), d.iter().map(|&x| x as u32).collect::<Vec<_>>(), "x{}", w.bits());
        assert_eq!(b.dev.ecc_read_counts(), (1, 0), "x{}", w.bits());
        assert_eq!(b.dev.mem.read_raw(flat, 7, 5).0, d[5] ^ 1, "the array keeps the flipped bit");
        let v = b.dev.take_violations();
        assert!(v.is_empty(), "{}", dump(&v));
    }
}

#[test]
fn an_armed_fault_flips_a_cell_after_the_write_and_the_read_corrects_it() {
    let mut b = ready(x8());
    let bk = bank(0, 1);
    b.dev.arm_fault(Fault { bank: 1, row: 3, col: 4, bit: 6 });
    b.act(bk, 3);
    b.idle(b.dev.nck("tRCD") + 2);
    let d: Vec<u16> = (0..16).map(|i| 0x10 + i).collect();
    b.wr(bk, 0, false, false, false, &d, None);
    b.idle(150);
    assert_eq!(b.dev.mem.read_raw(1, 3, 4).0, d[4] ^ 0x40);
    let u = read_uis(&mut b, bk, 0, false, 16);
    assert_eq!(u.iter().map(|x| x.0 as u16).collect::<Vec<_>>(), d);
    assert_eq!(b.dev.ecc_read_counts(), (1, 0));
}

fn read_ecs_regs(b: &mut Bench) -> [u8; 5] {
    b.log.clear();
    [mr_read(b, 16), mr_read(b, 17), mr_read(b, 18), mr_read(b, 19), mr_read(b, 20)]
}

#[test]
fn manual_ecs_scrubs_counts_code_words_and_loads_mr16_to_mr20_at_the_pass_end() {
    // 8 Gb x8: 64 code words per row, ETC = 4 per Gb (MR15 OP[2:0] = 000) -> EC0 needs 4 x 8 = 32 errors; window of 2 rows
    let mut b = bench_ecs(x8_8g(), 128, 0);
    b.mrw(14, 0xa0); // manual ECS, code word mode
    b.idle(60);
    b.mrw(15, 0x00);
    b.idle(60);
    fill_row(&mut b, 0, 0);
    fill_row(&mut b, 0, 1);
    for cw in 0..32 {
        assert!(b.dev.mem.inject_data_flip(0, 1, (cw * 16 + 3) as u32, (cw % 8) as u32));
    }
    manual_ecs(&mut b, 127);
    assert_eq!(b.dev.ecs_index(), 127);
    assert_eq!(read_ecs_regs(&mut b), [0; 5], "nothing is loaded before the bank group counter wraps");
    manual_ecs(&mut b, 1);
    assert_eq!(b.dev.ecs_index(), 0, "the counter wrapped");
    // EC = 32 code words with errors: EC0 (32..63); worst row = row 1 of bank 0 with 32 errors: REC3 (RETC 4 x 2^3 = 32..63)
    assert_eq!(read_ecs_regs(&mut b), [1, 0, 0, 0x08, 0x01]);
    // the scrub wrote the corrected data back
    for cw in 0..32 {
        assert_eq!(b.dev.mem.read_raw(0, 1, (cw * 16 + 3) as u32).0, ((cw * 13 + 3 * 5) & 0xff) as u16);
    }
    // a second pass finds nothing: the counters are reset after the transfer, the registers load the new (zero) result
    manual_ecs(&mut b, 128);
    assert_eq!(read_ecs_regs(&mut b), [0; 5]);
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn ecs_below_the_threshold_leaves_the_registers_zero_and_row_mode_counts_rows() {
    // row mode, window of 2 rows, 31 code words with errors on one row: EC counts ROWS, so EC = 1, far below 32
    let mut b = bench_ecs(x8_8g(), 128, 0);
    b.mrw(14, 0x80);
    b.idle(60);
    b.mrw(15, 0x00);
    b.idle(60);
    fill_row(&mut b, 0, 0);
    fill_row(&mut b, 0, 1);
    for cw in 0..31 {
        b.dev.mem.inject_data_flip(0, 0, (cw * 16) as u32, 0);
    }
    manual_ecs(&mut b, 128);
    assert_eq!(read_ecs_regs(&mut b), [0; 5], "EC = 1 row < 32: not reported (MR15 threshold filter)");
    // 32 rows with one error each in a window of 32 rows reach EC0 in row mode; EpRC = 1 (< RETC) leaves REC clear
    let mut b = bench_ecs(x8_8g(), 64 * 32, 0);
    b.mrw(14, 0x80);
    b.idle(60);
    b.mrw(15, 0x00);
    b.idle(60);
    for row in 0..32 {
        fill_row(&mut b, 0, row);
        assert!(b.dev.mem.inject_data_flip(0, row, 16 * (row % 64), 0));
    }
    manual_ecs(&mut b, 64 * 32);
    assert_eq!(read_ecs_regs(&mut b), [0, 0, 0, 0, 0x01]);
}

#[test]
fn ecs_thresholds_are_exact_in_code_word_mode() {
    // one error short of the threshold (EC = 31 < 32): nothing is reported
    let mut b = bench_ecs(x8_8g(), 128, 0);
    b.mrw(14, 0xa0);
    b.idle(60);
    b.mrw(15, 0x00);
    b.idle(60);
    fill_row(&mut b, 0, 0);
    fill_row(&mut b, 0, 1);
    for cw in 0..31 {
        b.dev.mem.inject_data_flip(0, 1, (cw * 16) as u32, 0);
    }
    manual_ecs(&mut b, 128);
    assert_eq!(read_ecs_regs(&mut b), [0; 5]);
    // two rows with 28 errors each: EC = 56 (EC0 = 32..63) and the worst row has 28 = REC2 (RETC 4 x 2^2 = 16..31), first such row = row 0
    let mut b = bench_ecs(x8_8g(), 128, 0);
    b.mrw(14, 0xa0);
    b.idle(60);
    b.mrw(15, 0x00);
    b.idle(60);
    fill_row(&mut b, 0, 0);
    fill_row(&mut b, 0, 1);
    for row in 0..2 {
        for cw in 0..28 {
            b.dev.mem.inject_data_flip(0, row, (cw * 16) as u32, 0);
        }
    }
    manual_ecs(&mut b, 128);
    assert_eq!(read_ecs_regs(&mut b), [0, 0, 0, 0x04, 0x01]);
    // the whole first row (64 errors) and nothing else: EC = 64 = EC1 (64..127), the worst row has 64 = REC4 (64..127)
    let mut b = bench_ecs(x8_8g(), 128, 0);
    b.mrw(14, 0xa0);
    b.idle(60);
    b.mrw(15, 0x00);
    b.idle(60);
    fill_row(&mut b, 0, 0);
    fill_row(&mut b, 0, 1);
    for cw in 0..64 {
        b.dev.mem.inject_data_flip(0, 0, (cw * 16) as u32, 0);
    }
    manual_ecs(&mut b, 128);
    assert_eq!(read_ecs_regs(&mut b), [0, 0, 0, 0x10, 0x02]);
}

#[test]
fn ecs_registers_are_read_only_and_mr14_op6_resets_the_counters() {
    let mut b = bench_ecs(x8_8g(), 128, 0);
    b.mrw(20, 0xff);
    b.idle(60);
    b.mrw(16, 0xff);
    b.idle(60);
    let v = b.dev.take_violations();
    assert!(v.len() == 2 && v.iter().all(|x| x.rule == ddr5::Rule::mr_reserved), "{}", dump(&v));
    b.mrw(15, 0x06); // reserved ETC code
    b.idle(60);
    b.mrw(15, 0x10); // RFU bit
    b.idle(60);
    let v = b.dev.take_violations();
    assert!(v.len() == 2 && v.iter().all(|x| x.rule == ddr5::Rule::mr_reserved), "{}", dump(&v));
    b.mrw(14, 0x80);
    b.idle(60);
    manual_ecs(&mut b, 10);
    assert_eq!(b.dev.ecs_index(), 10);
    b.mrw(14, 0xc0); // OP[6] = 1
    b.idle(60);
    assert_eq!(b.dev.ecs_index(), 0, "the ECS address counter is reset");
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn automatic_ecs_runs_one_operation_per_interval_at_refab() {
    // MR14 OP[7] = 0 (default): one ECS operation per tECSint, taken at a REFab. Interval 3.8 us (defined here) < tREFI1 3.9 us
    let mut b = bench_ecs(x8_8g(), 64, 3_800_000);
    b.mrw(14, 0x20); // automatic, code word mode
    b.idle(60);
    b.mrw(15, 0x00);
    b.idle(60);
    fill_row(&mut b, 0, 0);
    for cw in 0..32 {
        b.dev.mem.inject_data_flip(0, 0, (cw * 16) as u32, 1);
    }
    for i in 0..64u64 {
        assert_eq!(b.dev.ecs_index(), i, "one operation per REFab");
        let c0 = b.cyc;
        b.cmd1(ddr5::command::enc_refab(false, true));
        let k = b.dev.nck("tRFC1") + 30;
        gap(&mut b, c0, k);
        b.idle(3_900_000 / b.tck - k - 8);
    }
    // after 64 operations the window wrapped and the registers loaded: 32 errors = EC0, row 0 holds 32 = REC3
    assert_eq!(read_ecs_regs(&mut b), [0, 0, 0, 0x08, 0x01]);
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn automatic_ecs_continues_in_self_refresh_with_mr15_op3() {
    let mut b = bench_ecs(x8_8g(), 1000, 1_000_000);
    b.mrw(14, 0x80); // manual mode: nothing automatic outside self refresh
    b.idle(60);
    b.mrw(15, 0x08); // automatic ECS in self refresh
    b.idle(60);
    b.multi(ddr5::command::enc_sre(), b.dev.nck("tCSL"));
    b.idle(10_000_000 / b.tck); // 10 us = 10 intervals
    for _ in 0..3 {
        b.cycle(true, Some(ddr5::command::enc_nop()));
    }
    b.idle(20);
    assert_eq!(b.dev.ecs_index(), 10, "ten automatic operations while in self refresh");
    // control: manual mode without MR15 OP[3] does nothing in self refresh
    let mut b = bench_ecs(x8_8g(), 1000, 1_000_000);
    b.mrw(14, 0x80);
    b.idle(60);
    b.multi(ddr5::command::enc_sre(), b.dev.nck("tCSL"));
    b.idle(10_000_000 / b.tck);
    for _ in 0..3 {
        b.cycle(true, Some(ddr5::command::enc_nop()));
    }
    b.idle(20);
    assert_eq!(b.dev.ecs_index(), 0);
}

#[test]
fn ecs_total_follows_table_358_and_the_interval_table_359() {
    for (d, total, us) in [(8u32, 1u64 << 26, 1287.0), (16, 1 << 27, 644.0), (24, 3 << 26, 483.0), (32, 1 << 28, 322.0), (64, 1 << 29, 161.0)] {
        let b = ready(Config::new(Width::X8, d, 4800, 'B').unwrap());
        assert_eq!(b.dev.ecs_total(), total, "{d} Gb");
        let got = b.dev.ecs_interval_ps() as f64 / 1e6;
        assert!((got - us).abs() < 1.0, "{d} Gb: {got} us vs Table 359 {us} us");
    }
}
