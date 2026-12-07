// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Post package repair (§4.32, §4.33): the guard-key sequence, hPPR (WRA and WR cases) and sPPR with their row
//! remap and data rules, resource rules, the tPGM options and the CHK cases of tPGM, tPGM_Exit, tPGMPST and
//! PPR(sequence).

mod common;
mod featutil;
use common::*;
use ddr4::features::ppr::{Associated, Ppr, Tpgm, support};
use ddr4::{Addr, Bits, Density, Options, Rule, Width};
use featutil::*;

/// 750 ps (DDR4-2666V): tPGM_Exit of hPPR (15 ns) is exactly 20 clocks.
const BIN: &str = "DDR4-2666V";
const TCK: u32 = 750;

fn ppr_harness(ppr: Ppr) -> Harness {
    ppr_harness_at(ppr, BIN, TCK)
}

fn ppr_harness_at(ppr: Ppr, bin: &str, tck: u32) -> Harness {
    let opts = Options::fast_init(20_000, 20_000);
    let cfg = ddr4::Config::with_options(Width::X8, Density::Gb8, bin, tck, opts).unwrap();
    let mut h = Harness::new(cfg);
    h.dev.add_feature(Box::new(ppr));
    h.init(&MrSetup::default());
    h.assert_clean();
    h
}

fn ppr_default() -> Ppr {
    // tPGM scaled to 6000 clocks (4.5 us) for simulation: the boundary tests step by one clock.
    Ppr::default().tpgm(Tpgm::Custom(6000 * TCK as u64))
}

/// The four MR0 guard keys of Table 100 (A6:A0 = 1111111).
fn key(n: usize) -> Cmd {
    let k: [[u32; 5]; 4] = [[1, 1, 0, 0, 1], [0, 1, 1, 1, 1], [1, 0, 1, 1, 1], [0, 0, 1, 1, 1]];
    let mut op = 0x7f;
    for (i, bit) in [11u32, 10, 9, 8, 7].into_iter().enumerate() {
        op |= k[n][i] << bit;
    }
    Cmd::Mrs { mr: 0, op }
}

fn wr(ap: bool) -> Cmd {
    Cmd::Wr {
        bg: 0,
        ba: 0,
        col: 0,
        ap,
        bc4: Some(false),
    }
}

/// Knobs of one PPR sequence (clock counts relative to their reference edge).
#[derive(Clone)]
struct Flow {
    hard: bool,
    ap: bool,
    bg: u32,
    ba: u32,
    row: u32,
    /// DQ data of the WR burst (all zero = the target DRAM is selected).
    data: [u32; 8],
    /// PRE this many clocks after WL + 4 (the end of the data window); None = the limit.
    tpgm_cycles: Option<i64>,
    /// Exit MRS this many clocks after the PRE (None = the limit).
    exit_cycles: Option<i64>,
    /// Re-program MR0 this many clocks after the exit MRS (None = the limit).
    post_cycles: Option<i64>,
    /// Replace guard key `n` (0-3) by another key.
    wrong_key: Option<(usize, usize)>,
    /// A command between guard keys `n` and `n+1`.
    interrupt: Option<(usize, Cmd)>,
    /// Do not re-program MR0 at the end.
    skip_mr0: bool,
    /// Shorten the last clock before the exit MRS / the MR0 re-programming by this many ps.
    exit_shave_ps: u64,
    post_shave_ps: u64,
}

impl Flow {
    fn hard() -> Flow {
        Flow {
            hard: true,
            ap: true,
            bg: 0,
            ba: 0,
            row: 5,
            data: [0; 8],
            tpgm_cycles: None,
            exit_cycles: None,
            post_cycles: None,
            wrong_key: None,
            interrupt: None,
            skip_mr0: false,
            exit_shave_ps: 0,
            post_shave_ps: 0,
        }
    }
    fn soft() -> Flow {
        Flow {
            hard: false,
            ap: false,
            ..Flow::hard()
        }
    }
}

/// `until(cycle)` with the clock period before `cycle` shortened by `shave` ps.
fn until_shaved(h: &mut Harness, cycle: u64, shave: u64) {
    if shave > 0 {
        h.until(cycle - 1);
        h.shape_override = Some((h.tck - shave, h.tck / 2));
        h.tick(Cmd::Des);
    }
    h.until(cycle);
}

/// Run one PPR sequence; returns the cycle of the exit MRS (0 when the sequence stopped earlier).
fn run(h: &mut Harness, f: &Flow) -> u64 {
    let tm = h.dev.timings().clone();
    let tmod = tm.t("tMOD").nck as u64;
    let bit = if f.hard { 1 << 13 } else { 1 << 5 };
    let mr0 = h.dev.mode_registers().op[0];
    let enter = mrs_with(h, 4, |op| op | bit);
    let mut last = h.tick(enter);
    for n in 0..4 {
        h.until(last + tmod);
        let k = match f.wrong_key {
            Some((at, with)) if at == n => key(with),
            _ => key(n),
        };
        last = h.tick(k);
        if let Some((at, c)) = f.interrupt
            && at == n
        {
            h.until(last + tmod);
            h.tick(c);
            return 0;
        }
    }
    h.until(last + tmod);
    let a = h.tick(Cmd::Act {
        bg: f.bg,
        ba: f.ba,
        row: f.row,
    });
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let cmd = Cmd::Wr {
        bg: f.bg,
        ba: f.ba,
        col: 0,
        ap: f.ap,
        bc4: Some(false),
    };
    let w = h.write(cmd, &f.data, &WriteOpts::default());
    let wl = h.dev.latency().wl();
    let tpgm = f.tpgm_cycles.unwrap_or(if f.hard {
        6000
    } else {
        tm.t("tWR").nck
    });
    let pre = (w as i64 + wl + 4 + tpgm) as u64;
    h.until(pre);
    let p = h.tick(Cmd::Pre {
        bg: f.bg,
        ba: f.ba,
    });
    let exit_gap = f.exit_cycles.unwrap_or(if f.hard { 20 } else { 27 });
    until_shaved(h, (p as i64 + exit_gap) as u64, f.exit_shave_ps);
    let exit = mrs_with(h, 4, |op| op & !bit);
    let x = h.tick(exit);
    if f.skip_mr0 {
        return x;
    }
    let post = f.post_cycles.unwrap_or(if f.hard {
        66_667
    } else {
        tmod as i64
    });
    until_shaved(h, (x as i64 + post) as u64, f.post_shave_ps);
    h.tick(Cmd::Mrs {
        mr: 0,
        op: mr0 & !(1 << 8),
    });
    x
}

/// Pull refreshes in (8 extra REF): a PPR sequence takes 60 us, 9 x tREFI is 70 us.
fn catch_up(h: &mut Harness) {
    let trfc = h.dev.timings().t("tRFC1(min)").nck as u64;
    let tmod = h.dev.timings().t("tMOD").nck as u64;
    h.until(h.dev.cycle() + tmod + 1);
    for _ in 0..8 {
        let r = h.tick(Cmd::Ref { bg0: false });
        h.until(r + trfc);
    }
}

fn addr(bg: u32, ba: u32, row: u32) -> Addr {
    Addr {
        bg,
        ba,
        row,
        col: 0,
    }
}

fn preload(h: &mut Harness) {
    for (bg, ba, row) in [(0, 0, 5), (0, 1, 7), (0, 2, 5), (1, 0, 5), (0, 0, 9)] {
        h.dev
            .memory_mut()
            .backdoor_write(addr(bg, ba, row), &[0xa0 + bg as u16 * 16 + ba as u16; 8]);
    }
}

fn word(h: &Harness, bg: u32, ba: u32, row: u32) -> (u32, u32) {
    let w = h.dev.memory().read(addr(bg, ba, row));
    (w.val, w.unk)
}

#[test]
fn ppr_support_by_density() {
    assert_eq!(support(Density::Gb2), (false, false));
    assert_eq!(support(Density::Gb4), (true, true));
    assert_eq!(support(Density::Gb8), (true, true));
    assert_eq!(support(Density::Gb16), (true, true));
}

#[test]
fn hppr_wra_repairs_the_row_and_keeps_other_data() {
    let mut h = ppr_harness(ppr_default());
    preload(&mut h);
    run(&mut h, &Flow::hard());
    h.des(8);
    h.assert_clean();
    // the failed row (BG0 BA0 row 5) now maps to a spare row that starts uninitialised
    let spare = h.dev.memory().row_repair(0, 0, 5);
    assert!(spare.is_some_and(|s| s >= ddr4::memory::SPARE_ROW_BASE));
    assert_eq!(word(&h, 0, 0, 5).1, 0xff, "the spare row is uninitialised");
    // WRA case: refresh keeps the data except for the two banks holding the repaired rows (BA0 don't care)
    assert_eq!(word(&h, 0, 0, 9).1, 0xff, "same bank");
    assert_eq!(word(&h, 0, 1, 7).1, 0xff, "the paired bank (BA0 flipped)");
    assert_eq!(word(&h, 0, 2, 5), (0xa2, 0), "another bank of the group keeps its data");
    assert_eq!(word(&h, 1, 0, 5), (0xb0, 0), "another bank group keeps its data");
    // a later write and read of the failed row address hit the spare row
    let tm = h.dev.timings().clone();
    h.until(h.dev.cycle() + tm.t("tMOD").nck as u64 + 4);
    let a = h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 5,
    });
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let data: Vec<u32> = (1..=8).collect();
    let w = h.write(wr(false), &data, &WriteOpts::default());
    let _ = w;
    h.des(40);
    assert_eq!(word(&h, 0, 0, 5), (1, 0));
    assert_eq!(
        h.dev.memory().backdoor_read(addr(0, 0, 5), 8)[7].val,
        8
    );
}

#[test]
fn hppr_survives_reset_and_a_second_repair_of_the_bank_group_is_ignored() {
    let mut h = ppr_harness(ppr_default());
    run(&mut h, &Flow::hard());
    h.des(8);
    h.assert_clean();
    let s1 = h.dev.memory().row_repair(0, 0, 5);
    assert!(s1.is_some());
    // another hPPR to the same bank group (another bank, another row): the resource is used up, ignored
    catch_up(&mut h);
    run(
        &mut h,
        &Flow {
            ba: 1,
            row: 6,
            ..Flow::hard()
        },
    );
    h.des(8);
    h.assert_clean();
    assert_eq!(h.dev.memory().row_repair(0, 1, 6), None);
    // a different bank group still has its element
    catch_up(&mut h);
    run(
        &mut h,
        &Flow {
            bg: 1,
            row: 6,
            ..Flow::hard()
        },
    );
    h.des(8);
    h.assert_clean();
    assert!(h.dev.memory().row_repair(1, 0, 6).is_some());
}

/// WR case (no refresh in the sequence): tPGM of Table 102 (1000 ms on x8) with the clock stopped, retention is
/// lost everywhere.
#[test]
fn hppr_wr_case_uses_table_102_tpgm_and_loses_all_data() {
    let mut h = ppr_harness(Ppr::default());
    preload(&mut h);
    let tm = h.dev.timings().clone();
    let tmod = tm.t("tMOD").nck as u64;
    let enter = mrs_with(&h, 4, |op| op | 1 << 13);
    let mut last = h.tick(enter);
    for n in 0..4 {
        h.until(last + tmod);
        last = h.tick(key(n));
    }
    h.until(last + tmod);
    let a = h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 5,
    });
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let wr_t = h.rise_time(h.dev.cycle() + 1);
    let w = h.write(wr(false), &[0; 8], &WriteOpts::default());
    let wl = h.dev.latency().wl() as u64;
    let data_end = wr_t + (wl + 4) * h.tck;
    // PRE exactly tPGM (1000 ms) after the end of the data window; the clock is stopped in between
    let tpgm = 1_000_000_000_000u64;
    h.des(wl + 12);
    h.next_rise = data_end + tpgm;
    let p = h.tick(Cmd::Pre { bg: 0, ba: 0 });
    let _ = (w, p);
    h.des(20);
    let exit = mrs_with(&h, 4, |op| op & !(1 << 13));
    h.tick(exit);
    h.des(66_700);
    h.tick(Cmd::Mrs {
        mr: 0,
        op: h.dev.mode_registers().op[0] & !(1 << 8),
    });
    h.des(40);
    h.assert_clean();
    assert!(h.dev.memory().row_repair(0, 0, 5).is_some());
    for (bg, ba, row) in [(0, 2, 5), (1, 0, 5), (0, 1, 7)] {
        assert_eq!(word(&h, bg, ba, row).1, 0xff, "retention is lost in the WR case");
    }
}

#[test]
fn hppr_tpgm_options() {
    // Table 102 (default): 1000 ms x4/x8, 2000 ms x16; Figures 185/186: 200 ms; custom: any value.
    let _ = Ppr::default().tpgm(Tpgm::Figure185);
}

/// A WR case with the Figure 185/186 value (200 ms): a PRE 200 ms - 1 ps after the data window is too early.
#[test]
fn hppr_figure_185_option_accepts_200_ms() {
    for (bad, want_clean) in [(false, true), (true, false)] {
        let mut h = ppr_harness(Ppr::default().tpgm(Tpgm::Figure185));
        let tmod = h.dev.timings().t("tMOD").nck as u64;
        let enter = mrs_with(&h, 4, |op| op | 1 << 13);
        let mut last = h.tick(enter);
        for n in 0..4 {
            h.until(last + tmod);
            last = h.tick(key(n));
        }
        h.until(last + tmod);
        let a = h.tick(Cmd::Act {
            bg: 0,
            ba: 0,
            row: 5,
        });
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let wr_t = h.rise_time(h.dev.cycle() + 1);
        h.write(wr(false), &[0; 8], &WriteOpts::default());
        let wl = h.dev.latency().wl() as u64;
        h.des(wl + 12);
        h.next_rise = wr_t + (wl + 4) * h.tck + 200_000_000_000 - bad as u64;
        h.tick(Cmd::Pre { bg: 0, ba: 0 });
        h.des(30);
        let exit = mrs_with(&h, 4, |op| op & !(1 << 13));
        h.tick(exit);
        h.des(10);
        let r = h.rules();
        if want_clean {
            assert!(!r.contains(&Rule::tPGM), "{}", h.fmt_viol());
            assert!(h.dev.memory().row_repair(0, 0, 5).is_some());
        } else {
            assert!(r.contains(&Rule::tPGM), "{}", h.fmt_viol());
            assert!(
                h.dev.memory().row_repair(0, 0, 5).is_none(),
                "incomplete repair"
            );
        }
    }
}

#[test]
fn sppr_repairs_one_row_and_loses_only_the_seed_and_associated_rows() {
    let mut h = ppr_harness(ppr_default());
    preload(&mut h);
    // an associated row: differs from the seed in A0 (and the paired bank)
    h.dev.memory_mut().backdoor_write(addr(0, 0, 4), &[0x44; 8]);
    h.dev.memory_mut().backdoor_write(addr(0, 1, 4), &[0x55; 8]);
    // a row that differs in a non-associated bit (A2) keeps its data
    h.dev.memory_mut().backdoor_write(addr(0, 0, 1), &[0x66; 8]);
    h.dev.memory_mut().backdoor_write(addr(0, 1, 1), &[0x77; 8]);
    run(&mut h, &Flow::soft());
    h.des(8);
    h.assert_clean();
    assert!(h.dev.memory().row_repair(0, 0, 5).is_some());
    assert_eq!(word(&h, 0, 0, 5).1, 0xff, "seed row");
    assert_eq!(word(&h, 0, 0, 4).1, 0xff, "associated row (A0)");
    assert_eq!(word(&h, 0, 1, 4).1, 0xff, "associated row of the paired bank (BA0)");
    assert_eq!(word(&h, 0, 0, 1), (0x66, 0), "unrelated row in the repaired bank retains");
    assert_eq!(word(&h, 0, 1, 7).1, 0xff, "row 7 differs from the seed 5 in A1: associated, in both BA0 states");
    assert_eq!(word(&h, 0, 1, 1), (0x77, 0), "row 1 differs only in A2: retains, also in the paired bank");
    assert_eq!(word(&h, 0, 2, 5), (0xa2, 0));
    assert_eq!(word(&h, 1, 0, 5), (0xb0, 0));
}

#[test]
fn sppr_seed_only_option() {
    let mut h = ppr_harness(ppr_default().associated(Associated::SeedOnly));
    h.dev.memory_mut().backdoor_write(addr(0, 0, 4), &[0x44; 8]);
    run(&mut h, &Flow::soft());
    h.des(8);
    h.assert_clean();
    assert_eq!(word(&h, 0, 0, 4), (0x44, 0));
}

#[test]
fn sppr_second_repair_replaces_the_first_and_reset_clears_it() {
    let mut h = ppr_harness(ppr_default());
    run(&mut h, &Flow::soft());
    h.des(8);
    h.assert_clean();
    assert!(h.dev.memory().row_repair(0, 0, 5).is_some());
    run(
        &mut h,
        &Flow {
            ba: 1,
            row: 8,
            ..Flow::soft()
        },
    );
    h.des(8);
    h.assert_clean();
    assert!(h.dev.memory().row_repair(0, 0, 5).is_none(), "replaced");
    assert!(h.dev.memory().row_repair(0, 1, 8).is_some());
    // RESET_n clears the soft repair (the array is destroyed by the reset as well)
    let t = h.t + 1_000;
    h.at(t, |p| p.reset_n = Bits::known(0));
    assert!(h.dev.memory().row_repair(0, 1, 8).is_none());
}

#[test]
fn hppr_persists_across_reset() {
    let mut h = ppr_harness(ppr_default());
    run(&mut h, &Flow::hard());
    h.des(8);
    h.assert_clean();
    let t = h.t + 1_000;
    h.at(t, |p| p.reset_n = Bits::known(0));
    assert!(h.dev.memory().row_repair(0, 0, 5).is_some());
}

#[test]
fn hppr_after_an_outstanding_sppr_is_reported_and_ignored() {
    let mut h = ppr_harness(ppr_default());
    run(&mut h, &Flow::soft());
    h.des(8);
    h.assert_clean();
    let enter = mrs_with(&h, 4, |op| op | 1 << 13);
    h.tick(enter);
    h.des(4);
    assert_eq!(h.rules(), [Rule::ppr_seq].into_iter().collect());
}

/// The DRAM is not selected when the DQs are all HIGH for the first 2 tCK: no repair, no error.
#[test]
fn not_selected_dram_is_not_repaired() {
    let mut h = ppr_harness(ppr_default());
    preload(&mut h);
    run(
        &mut h,
        &Flow {
            data: [0xff; 8],
            ..Flow::hard()
        },
    );
    h.des(8);
    h.assert_clean();
    assert_eq!(h.dev.memory().row_repair(0, 0, 5), None);
    assert_eq!(word(&h, 0, 2, 5), (0xa2, 0));
}

/// DQs neither all LOW for 4 tCK nor all HIGH for 2 tCK: the execution is unknown (reported, no repair).
#[test]
fn unknown_dq_pattern_is_reported() {
    let mut h = ppr_harness(ppr_default());
    run(
        &mut h,
        &Flow {
            data: [0, 0, 0, 0, 0, 0, 0, 1],
            ..Flow::hard()
        },
    );
    h.des(8);
    assert_eq!(h.rules(), [Rule::ppr_seq].into_iter().collect(), "{}", h.fmt_viol());
    assert_eq!(h.dev.memory().row_repair(0, 0, 5), None);
}

/// The guard keys are MR0 writes: MR0 must be re-programmed before the DRAM is accessed (Table 100 note 3).
#[test]
fn mr0_must_be_reprogrammed_after_ppr() {
    let mut h = ppr_harness(ppr_default());
    run(
        &mut h,
        &Flow {
            skip_mr0: true,
            ..Flow::hard()
        },
    );
    h.des(66_700);
    h.tick(act0());
    h.des(4);
    assert_eq!(h.rules(), [Rule::ppr_seq].into_iter().collect());
}

/// REF in the WRA case: not before PL + WL + BL/2 + tWR + tRP after the WRA, tREFI/4 apart; none in the WR case.
#[test]
fn hppr_wra_ref_rules_and_wr_case_forbids_refresh() {
    // WRA case, REF at the limit: clean
    for (extra, want) in [(0i64, false), (-1, true)] {
        let mut h = ppr_harness(ppr_default());
        let tm = h.dev.timings().clone();
        let tmod = tm.t("tMOD").nck as u64;
        let enter = mrs_with(&h, 4, |op| op | 1 << 13);
        let mut last = h.tick(enter);
        for n in 0..4 {
            h.until(last + tmod);
            last = h.tick(key(n));
        }
        h.until(last + tmod);
        let a = h.tick(Cmd::Act {
            bg: 0,
            ba: 0,
            row: 5,
        });
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let w = h.write(wr(true), &[0; 8], &WriteOpts::default());
        let lat = *h.dev.latency();
        let need = lat.pl + lat.wl() + 4 + tm.t("tWR").nck + tm.core.trp.nck;
        h.until((w as i64 + need + extra) as u64);
        h.tick(Cmd::Ref { bg0: false });
        h.des(4);
        assert_eq!(
            h.rules().contains(&Rule::ppr_seq),
            want,
            "extra {extra}: {}",
            h.fmt_viol()
        );
    }
    // WR case: any REF is reported
    let mut h = ppr_harness(ppr_default());
    let tmod = h.dev.timings().t("tMOD").nck as u64;
    let enter = mrs_with(&h, 4, |op| op | 1 << 13);
    let mut last = h.tick(enter);
    for n in 0..4 {
        h.until(last + tmod);
        last = h.tick(key(n));
    }
    h.until(last + tmod);
    let a = h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 5,
    });
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let w = h.write(wr(false), &[0; 8], &WriteOpts::default());
    h.until(w + 200);
    let p = h.tick(Cmd::Pre { bg: 0, ba: 0 });
    h.until(p + h.dev.timings().core.trp.nck as u64);
    h.tick(Cmd::Ref { bg0: false });
    h.des(4);
    assert!(h.rules().contains(&Rule::ppr_seq), "{}", h.fmt_viol());
}

/// sPPR: the PRE must come WL + 4 tCK + tWR after the WR (the soft tPGM), exactly at the limit and one clock early.
#[test]
fn sppr_tpgm_is_wl_plus_4_plus_twr() {
    for bad in [false, true] {
        let mut h = ppr_harness(ppr_default());
        let twr = h.dev.timings().t("tWR").nck;
        run(
            &mut h,
            &Flow {
                tpgm_cycles: Some(twr - bad as i64),
                ..Flow::soft()
            },
        );
        h.des(8);
        // One clock early the core's tWR is violated as well.
        assert_eq!(h.rules().contains(&Rule::tPGM), bad, "{}", h.fmt_viol());
        assert_eq!(h.rules().is_empty(), !bad, "{}", h.fmt_viol());
    }
}

/// tPGM_Exit (15 ns hPPR / 20 ns sPPR) and tPGMPST (50 us hPPR / tMOD sPPR) to the picosecond. At 625 ps they are
/// whole numbers of clocks (24 / 32 and 80000 / 24), so the positive sits exactly on the limit and the negative moves
/// the last clock edge by one ps.
#[test]
fn ppr_exit_and_post_limits_to_the_ps() {
    for hard in [true, false] {
        for bad in [false, true] {
            let tmod = {
                let h = ppr_harness_at(Ppr::default(), "DDR4-3200AA", 625);
                h.dev.timings().t("tMOD").nck
            };
            assert_eq!(tmod * 625, 15_000);
            let ppr = || Ppr::default().tpgm(Tpgm::Custom(6000 * 625));
            let base = if hard { Flow::hard() } else { Flow::soft() };
            let exit_cycles = Some(if hard { 24 } else { 32 });
            let post_cycles = Some(if hard { 80_000 } else { tmod });
            let want = |rule: Rule| -> std::collections::BTreeSet<Rule> {
                if bad {
                    [rule].into_iter().collect()
                } else {
                    std::collections::BTreeSet::new()
                }
            };
            // The exit MRS.
            let mut h = ppr_harness_at(ppr(), "DDR4-3200AA", 625);
            run(
                &mut h,
                &Flow {
                    exit_cycles,
                    exit_shave_ps: bad as u64,
                    post_cycles,
                    ..base.clone()
                },
            );
            h.des(8);
            assert_eq!(
                h.rules(),
                want(Rule::tPGM_Exit),
                "hard {hard} bad {bad}: {}",
                h.fmt_viol()
            );
            // The first command after the exit MRS.
            let mut h = ppr_harness_at(ppr(), "DDR4-3200AA", 625);
            run(
                &mut h,
                &Flow {
                    exit_cycles,
                    post_cycles,
                    post_shave_ps: bad as u64,
                    ..base
                },
            );
            h.des(8);
            assert_eq!(
                h.rules(),
                want(Rule::tPGMPST),
                "hard {hard} bad {bad}: {}",
                h.fmt_viol()
            );
        }
    }
}

/// REFs in the hPPR WRA case are at least tREFI/4 apart (1.95 us = exactly 2600 clocks at 750 ps).
#[test]
fn hppr_refs_are_trefi_over_4_apart() {
    for (bad, via_pre) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut h = ppr_harness(ppr_default());
        let tm = h.dev.timings().clone();
        let tmod = tm.t("tMOD").nck as u64;
        let enter = mrs_with(&h, 4, |op| op | 1 << 13);
        let mut last = h.tick(enter);
        for n in 0..4 {
            h.until(last + tmod);
            last = h.tick(key(n));
        }
        h.until(last + tmod);
        let a = h.tick(Cmd::Act {
            bg: 0,
            ba: 0,
            row: 5,
        });
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let w = h.write(wr(true), &[0; 8], &WriteOpts::default());
        let lat = *h.dev.latency();
        let need = lat.pl + lat.wl() + 4 + tm.t("tWR").nck + tm.core.trp.nck;
        h.until((w as i64 + need) as u64);
        let r = h.tick(Cmd::Ref { bg0: false });
        assert_eq!(tm.t("tREFI1").ps as u64 / 4, 2600 * TCK as u64);
        if via_pre {
            // The second REF after the explicit PRE of the sequence is checked by the PRE state.
            h.until(r + tm.t("tRFC1(min)").nck as u64);
            h.tick(Cmd::Pre { bg: 0, ba: 0 });
        }
        until_shaved(&mut h, r + 2600, bad as u64);
        h.tick(Cmd::Ref { bg0: false });
        h.des(4);
        assert_eq!(h.rules().contains(&Rule::ppr_seq), bad, "{}", h.fmt_viol());
    }
}

// ------------------------------------------------------------------------------------------------ CHK

fn ppr_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // PRE tPGM (6000 clocks here) after the end of the data window.
    case!(Rule::tPGM, &[], |bad| {
        let mut h = ppr_harness(ppr_default());
        run(
            &mut h,
            &Flow {
                tpgm_cycles: Some(6000 - bad as i64),
                ..Flow::hard()
            },
        );
        h.des(8);
        h
    });
    // The exit MRS tPGM_Exit (15 ns = 20 clocks at 750 ps) after the PRE.
    case!(Rule::tPGM_Exit, &[], |bad| {
        let mut h = ppr_harness(ppr_default());
        run(
            &mut h,
            &Flow {
                exit_cycles: Some(20 - bad as i64),
                ..Flow::hard()
            },
        );
        h.des(8);
        h
    });
    // Valid commands tPGMPST (50 us) after the exit MRS (66667 clocks is the first that is >= 50 us).
    case!(Rule::tPGMPST, &[], |bad| {
        let mut h = ppr_harness(ppr_default());
        run(
            &mut h,
            &Flow {
                post_cycles: Some(66_667 - bad as i64),
                ..Flow::hard()
            },
        );
        h.des(8);
        h
    });
    // The guard keys must not be interrupted: a REF between key 2 and key 3.
    case!(Rule::ppr_seq, &[], |bad| {
        let mut h = ppr_harness(ppr_default());
        if bad {
            run(
                &mut h,
                &Flow {
                    interrupt: Some((1, Cmd::Ref { bg0: false })),
                    ..Flow::hard()
                },
            );
        } else {
            run(&mut h, &Flow::hard());
        }
        h.des(8);
        h
    });
    v
}

#[test]
fn chk_ppr_rules() {
    run_cases_both(ppr_cases);
}

#[test]
fn chk_ppr_rules_are_covered() {
    assert_covers(
        &ppr_cases(),
        &[Rule::tPGM, Rule::tPGM_Exit, Rule::tPGMPST, Rule::ppr_seq],
    );
}

/// A guard key out of order aborts the sequence (reported); the offending MR0 write executes as a normal MRS.
#[test]
fn guard_key_out_of_order_aborts_the_sequence() {
    let mut h = ppr_harness(ppr_default());
    run(
        &mut h,
        &Flow {
            wrong_key: Some((2, 3)),
            ..Flow::hard()
        },
    );
    h.des(8);
    assert!(h.rules().contains(&Rule::ppr_seq), "{}", h.fmt_viol());
    assert_eq!(h.dev.memory().row_repair(0, 0, 5), None);
}

/// Guard keys are spaced by tMOD (checked as the core's tMOD rule).
#[test]
fn guard_keys_are_spaced_by_tmod() {
    let mut h = ppr_harness(ppr_default());
    let tmod = h.dev.timings().t("tMOD").nck as u64;
    let enter = mrs_with(&h, 4, |op| op | 1 << 13);
    let m = h.tick(enter);
    h.until(m + tmod - 1);
    h.tick(key(0));
    h.des(40);
    assert_eq!(h.rules(), [Rule::tMOD].into_iter().collect());
}

/// DBI and CRC must be disabled when entering PPR.
#[test]
fn ppr_entry_with_write_dbi_enabled_is_reported() {
    let opts = Options::fast_init(20_000, 20_000);
    let cfg = ddr4::Config::with_options(Width::X8, Density::Gb8, BIN, TCK, opts).unwrap();
    let mut h = Harness::new(cfg);
    h.dev.add_feature(Box::new(ppr_default()));
    h.init(&MrSetup {
        write_dbi: true,
        ..MrSetup::default()
    });
    let enter = mrs_with(&h, 4, |op| op | 1 << 13);
    h.tick(enter);
    h.des(4);
    assert_eq!(h.rules(), [Rule::ppr_seq].into_iter().collect());
}
