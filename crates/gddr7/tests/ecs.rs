// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Auto ECS (JESD239F §7.2.6, Tables 111-113, IRA 16 / 18-24): scrub, CE / UE logging with the two ECS_LOG_RULES settings, the UE count,
//! flag handling, ECS reset, background operation in self refresh and self refresh sleep, and the Info Read read-out.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::mgmt::{COLS, Ecs, EcsHit, Feat};
use gddr7::*;

fn up(feat: Feat, extra: &[(u8, u16)]) -> (Bench, Lats) {
    let mut cfg = Config::new(250, Density::Gb16).unwrap();
    cfg.options.feat = feat;
    let mut b = Bench::new(cfg);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, extra);
    b.take_violations();
    (b, l)
}

fn full() -> Feat {
    Feat { ecs_ue_count: true, ecs_ue_col: true, ..Feat::default() }
}

const ECS_ON: u16 = 1 << 11;
const ECS_OVERWRITE: u16 = 1 << 8;

/// REFab with TR as given, then enough idle for tRFCab.
fn refab(b: &mut Bench, tr: bool) {
    let c = b.cyc + 3;
    b.row(c, RowCmd::Refab { tr });
    let trfc = b.dev.timings().trfcab;
    b.idle_to(c + trfc + 4);
}

fn ird(b: &mut Bench, l: &Lats, ira: u8) -> u8 {
    let c = b.cyc + 3;
    b.col(c, ColCmd::Ird { ira });
    b.idle_to(c + (l.rl + l.dqerl) as i64 + 8);
    let ui = b.read_ui(c + l.rl as i64, 16, l.dqerl as i64);
    let mut byte = 0u8;
    for p in 0..8 {
        match ui[0][p] {
            Some(Level::P1) => byte |= 1 << p,
            Some(Level::M1) => {}
            x => panic!("IRA {ira} DQ{p}: {x:?}"),
        }
    }
    b.idle_to(b.cyc + 40);
    byte
}

fn data(seed: u32) -> [u32; 8] {
    std::array::from_fn(|i| seed.wrapping_mul(0x9e37_79b9).wrapping_add(i as u32))
}

#[test]
fn scrub_corrects_a_single_error_only_on_refab_with_tr_low() {
    let (mut b, _) = up(full(), &[(22, ECS_ON)]);
    b.dev.memory_mut().load(3, 7, 0, data(1));
    b.dev.memory_mut().inject(3, 7, 0, 1);
    b.dev.ecs_mut().set_addr(3, 7, 0);
    refab(&mut b, true);
    assert_eq!(b.dev.memory().get(3, 7, 0).flips, 1, "REFab with TR = H does not run an ECS operation");
    assert_eq!(b.dev.ecs().addr(), (3, 7, 0));
    refab(&mut b, false);
    assert_eq!(b.dev.memory().get(3, 7, 0).flips, 0, "the corrected code word was written back");
    assert_eq!(b.dev.memory().get(3, 7, 0).data, data(1));
    assert_eq!(b.dev.ecs().addr(), (3, 7, 1), "the column counter increments after each operation");
    assert!(b.dev.take_events().contains(&Event::EccCorrected));
    assert!(b.take_violations().is_empty());
}

#[test]
fn ecs_does_nothing_while_disabled_and_skips_unwritten_code_words() {
    let (mut b, _) = up(full(), &[]);
    b.dev.memory_mut().load(0, 0, 0, data(2));
    b.dev.memory_mut().inject(0, 0, 0, 1);
    refab(&mut b, false);
    assert_eq!(b.dev.memory().get(0, 0, 0).flips, 1, "ECS_ON = 0: REFab does not scrub");
    assert_eq!(b.dev.ecs().ops, 0);
    // enabled: an unwritten code word has no valid check bits and is left alone (§7.2.6: valid only if written before)
    let (mut b, _) = up(full(), &[(22, ECS_ON)]);
    refab(&mut b, false);
    assert!(!b.dev.memory().has(0, 0, 0));
    assert_eq!(b.dev.ecs().ops, 1);
}

#[test]
fn uncorrectable_code_word_is_not_written_back() {
    let (mut b, _) = up(full(), &[(22, ECS_ON)]);
    b.dev.memory_mut().load(1, 2, 0, data(3));
    b.dev.memory_mut().inject(1, 2, 0, 2);
    b.dev.ecs_mut().set_addr(1, 2, 0);
    refab(&mut b, false);
    assert_eq!(b.dev.memory().get(1, 2, 0).flips, 2, "an uncorrectable error leaves the code word untouched");
    assert!(b.dev.ecs().ue_flag);
    assert_eq!(b.dev.ecs().ue_log, (1, 2, 0));
    assert!(b.dev.take_events().contains(&Event::EccUncorrectable));
}

fn row_with_errors(m: &mut gddr7::memory::Memory, bank: u8, row: u32, n: u8) {
    for c in 0..COLS {
        m.load(bank, row, c, data(row * 100 + c as u32));
        if c < n {
            m.inject(bank, row, c, 1);
        }
    }
}

#[test]
fn ceal_logs_a_row_with_more_than_eight_corrected_errors() {
    let mut mem = gddr7::memory::Memory::default();
    row_with_errors(&mut mem, 5, 10, 8);
    row_with_errors(&mut mem, 5, 11, 9);
    let mut e = Ecs::new(Density::Gb16, &full());
    e.set_addr(5, 10, 0);
    for _ in 0..COLS {
        e.op(&mut mem, false, true);
    }
    assert!(!e.ce_flag, "8 errors in the row do not reach the log threshold (more than 8)");
    for _ in 0..COLS {
        e.op(&mut mem, false, true);
    }
    assert!(e.ce_flag);
    assert_eq!(e.ce_log, (5, 11));
    assert_eq!(e.addr(), (5, 12, 0));
}

#[test]
fn ceal_maintain_needs_more_errors_than_logged_overwrite_does_not() {
    for overwrite in [false, true] {
        let mut mem = gddr7::memory::Memory::default();
        row_with_errors(&mut mem, 0, 1, 12);
        row_with_errors(&mut mem, 0, 2, 9);
        row_with_errors(&mut mem, 0, 3, 13);
        let mut e = Ecs::new(Density::Gb16, &full());
        e.set_addr(0, 1, 0);
        for _ in 0..COLS {
            e.op(&mut mem, overwrite, true);
        }
        assert_eq!(e.ce_log, (0, 1));
        e.clear_flags();
        for _ in 0..COLS {
            e.op(&mut mem, overwrite, true);
        }
        // 9 errors: maintain keeps the 12-error row; overwrite logs any row above 8
        assert_eq!(e.ce_flag, overwrite, "row of 9 after a row of 12 (overwrite = {overwrite})");
        assert_eq!(e.ce_log, if overwrite { (0, 2) } else { (0, 1) });
        e.clear_flags();
        for _ in 0..COLS {
            e.op(&mut mem, overwrite, true);
        }
        assert!(e.ce_flag);
        assert_eq!(e.ce_log, (0, 3), "13 errors beat both");
    }
}

#[test]
fn ueal_maintain_keeps_the_first_address_until_the_flag_is_read() {
    let (mut b, l) = up(full(), &[(22, ECS_ON)]);
    for (i, (bk, r, c)) in [(2u8, 0x1234u32, 17u8), (9, 0x0abc, 40)].into_iter().enumerate() {
        b.dev.memory_mut().load(bk, r, c, data(7 + i as u32));
        b.dev.memory_mut().inject(bk, r, c, 3);
        b.dev.ecs_mut().set_addr(bk, r, c);
        refab(&mut b, false);
    }
    assert_eq!(b.dev.ecs().ue_log, (2, 0x1234, 17), "maintain: the log is not updated while ECS UE FLAG = 1");
    // IRA 16 DQ7 = ECS error flag, IRA 18 .. 24 the logs; the IRA 24 read-out clears the three flags
    assert_eq!(ird(&mut b, &l, 16) & 0x80, 0x80);
    assert_eq!(ird(&mut b, &l, 18) & 0xf, 2);
    assert_eq!(ird(&mut b, &l, 21), 0x12);
    assert_eq!(ird(&mut b, &l, 22), 0x34);
    assert_eq!(ird(&mut b, &l, 23), 0x80 | 17);
    assert_eq!(ird(&mut b, &l, 24) & 0xe0, 0x40, "ECS UE FLAG");
    assert_eq!(ird(&mut b, &l, 24) & 0xe0, 0, "cleared by the read-out");
    assert_eq!(ird(&mut b, &l, 16) & 0x80, 0);
    assert_eq!(ird(&mut b, &l, 22), 0x34, "the logs stay after the read-out");
    // a new error is logged once the flag is clear
    b.dev.ecs_mut().set_addr(9, 0x0abc, 40);
    refab(&mut b, false);
    assert_eq!(b.dev.ecs().ue_log, (9, 0x0abc, 40));
    assert!(b.take_violations().is_empty());
}

#[test]
fn ueal_overwrite_logs_every_error() {
    let (mut b, _) = up(full(), &[(22, ECS_ON | ECS_OVERWRITE)]);
    for (i, (bk, r, c)) in [(2u8, 5u32, 1u8), (9, 6, 2)].into_iter().enumerate() {
        b.dev.memory_mut().load(bk, r, c, data(i as u32));
        b.dev.memory_mut().inject(bk, r, c, 2);
        b.dev.ecs_mut().set_addr(bk, r, c);
        refab(&mut b, false);
    }
    assert_eq!(b.dev.ecs().ue_log, (9, 6, 2));
}

#[test]
fn unsupported_logging_reads_the_defaults() {
    let (mut b, l) = up(Feat::default(), &[(22, ECS_ON)]);
    b.dev.memory_mut().load(0, 0, 0, data(1));
    b.dev.memory_mut().inject(0, 0, 0, 2);
    refab(&mut b, false);
    assert_eq!(ird(&mut b, &l, 23), 0xff, "UE column address not supported: 11111111B");
    assert_eq!(ird(&mut b, &l, 24) & 0x1f, 0x1f, "UE count not supported: 1111B, RFU 1");
    assert_eq!(ird(&mut b, &l, 1) & 0x18, 0x18, "IRA 1 DQ4 / DQ3 = 1B: UE count and column logging not supported");
}

#[test]
fn uecl_counts_rows_with_an_uncorrected_error_per_period_up_to_15() {
    let mut mem = gddr7::memory::Memory::default();
    let f = Feat { ecs_scan_banks: 1, ecs_scan_rows: 20, ..full() };
    for r in 0..20u32 {
        mem.load(0, r, 3, data(r));
        if r < 17 {
            mem.inject(0, r, 3, 2);
            mem.inject(0, r, 9, 0);
        }
    }
    let mut e = Ecs::new(Density::Gb16, &f);
    let mut hits = 0;
    for _ in 0..(20 * COLS as u32 - 1) {
        if e.op(&mut mem, true, true) == EcsHit::Uncorrected {
            hits += 1;
        }
    }
    assert_eq!(hits, 17);
    assert!(!e.uecnt_flag, "the count is published at the end of the tECS period");
    e.op(&mut mem, true, true);
    assert!(e.uecnt_flag);
    assert_eq!(e.ue_count, 15, "17 rows count as 15 (maximum)");
    assert_eq!(e.periods, 1);
    assert_eq!(e.addr(), (0, 0, 0), "the counter wraps to the next period");
    // the running count restarts with the period; the published count stays until the next period ends
    e.clear_flags();
    for _ in 0..(20 * COLS as u32) {
        e.op(&mut mem, true, true);
    }
    assert_eq!(e.ue_count, 15);
}

#[test]
fn ecs_reset_and_flag_reset() {
    let (mut b, _) = up(full(), &[(22, ECS_ON)]);
    b.dev.memory_mut().load(4, 4, 4, data(9));
    b.dev.memory_mut().inject(4, 4, 4, 2);
    b.dev.ecs_mut().set_addr(4, 4, 4);
    refab(&mut b, false);
    assert!(b.dev.ecs().ue_flag);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 22, op: ECS_ON | 1 << 9 });
    b.idle_to(c + 40);
    assert!(!b.dev.ecs().ue_flag, "ECS_FLAG_RESET clears the flags");
    assert_eq!(b.dev.ecs().ue_log, (4, 4, 4), "... and keeps the logs");
    assert_eq!(b.dev.mode_regs().r[22] & (1 << 9), 0, "self clearing");
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 22, op: ECS_ON | 1 << 10 });
    b.idle_to(c + 40);
    assert_eq!(b.dev.ecs().addr(), (0, 0, 0), "ECS_RESET restarts the address counter");
    assert_eq!(b.dev.ecs().ops, 0);
    assert_eq!(b.dev.mode_regs().r[22] & (1 << 10), 0, "self clearing");
    assert!(b.take_violations().is_empty());
}

#[test]
fn self_refresh_and_self_refresh_sleep_run_ecs_in_the_background() {
    let (mut b, _) = up(full(), &[(22, ECS_ON)]);
    let tecs = b.dev.timings().tecsint_ps;
    for c in 0..5 {
        b.dev.memory_mut().load(0, 0, c, data(c as u32));
        b.dev.memory_mut().inject(0, 0, c, 1);
    }
    // self refresh with TR = L: one operation per tECSint of the period
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: false });
    b.nop_frames(16);
    b.advance((3 * tecs + 7 * tecs / 10) as u64);
    let t1 = b.cyc + 4;
    b.row(t1, RowCmd::PdxSrx);
    b.nop_frames(4);
    assert_eq!(b.dev.ecs().ops, 3, "3 full tECSint periods in self refresh");
    for c in 0..3 {
        assert_eq!(b.dev.memory().get(0, 0, c).flips, 0);
    }
    assert_eq!(b.dev.memory().get(0, 0, 3).flips, 1);
    // TR = H: no ECS operation in self refresh
    b.idle_to(b.cyc + b.dev.timings().trfcab + 40);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: true });
    b.nop_frames(16);
    b.advance((2 * tecs) as u64);
    let t1 = b.cyc + 4;
    b.row(t1, RowCmd::PdxSrx);
    b.nop_frames(4);
    assert_eq!(b.dev.ecs().ops, 3, "self refresh with TR = H performs no ECS operation");
}

#[test]
fn changing_ecs_on_after_the_first_operation_needs_an_ecs_reset() {
    let (mut b, _) = up(full(), &[(22, ECS_ON)]);
    refab(&mut b, false);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 22, op: 0 });
    b.idle_to(c + 40);
    let v: Vec<Rule> = b.take_violations().iter().map(|v| v.rule).collect();
    assert_eq!(v, vec![Rule::ECS_mr]);
    // with the ECS reset in the same write it is legal
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 22, op: 1 << 10 });
    b.idle_to(c + 40);
    assert!(b.take_violations().is_empty());
}

#[test]
fn feat_option_string() {
    let f = Feat::parse("ecs_ue_count=1,ecs_ue_col=1,ecs_scan=2x8,inject=1:2:3:1+4:5:6:2").unwrap();
    assert!(f.ecs_ue_count && f.ecs_ue_col);
    assert_eq!((f.ecs_scan_banks, f.ecs_scan_rows), (2, 8));
    assert_eq!(f.inject, vec![(1, 2, 3, 1), (4, 5, 6, 2)]);
    assert!(Feat::parse("bogus=1").is_err());
}
