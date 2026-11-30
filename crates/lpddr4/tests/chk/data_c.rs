// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write strobe and data rules, clock pulse rules, and tRC (implied by tRAS + tRP).

use crate::common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;

fn data() -> Vec<(u16, u8)> {
    (0..16).map(|i| (0x0100 + i, 0)).collect()
}

/// One write with the waveform knobs `o` and the first DQS edge `skew` ps from nominal; returns the rules after the burst.
fn one_write(skew: i64, o: &WOpts, mr3: Option<u32>) -> Vec<Rule> {
    let mut b = ready();
    if let Some(v) = mr3 {
        b.mrw_wait(0, 3, v);
    }
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let w = b.cmd_at(0, &wr(0, 0, false, false), a + t);
    let lat = b.latencies(0);
    let first = (b.edge(w) + (lat.wl as u64 + 1) * b.tck) as i64 + skew;
    b.drive_write_o(0, first, &data(), o);
    b.finish(80)
}

fn tck() -> i64 {
    exact_tck().unwrap_or(625)
}

/// ps value of `micro`/1e6 tCK rounded up (the model's rounding of tCK based rows).
fn frac_ps(micro: i64) -> i64 {
    (micro * tck() + 999_999) / 1_000_000
}

fn t_dqss_min(bad: bool) -> Vec<Rule> {
    one_write(frac_ps(750_000) - tck() - bad as i64, &WOpts::default(), None)
}

fn t_dqss_max(bad: bool) -> Vec<Rule> {
    one_write(frac_ps(1_250_000) - tck() + bad as i64, &WOpts::default(), None)
}

fn t_wpre(bad: bool) -> Vec<Rule> {
    one_write(0, &WOpts { pre: Some(frac_ps(1_800_000) - bad as i64), ..WOpts::default() }, None)
}

/// Two writes WR2 `gap_ck` clocks after WR1; the second burst's first edge is `skew2` from its nominal edge.
fn two_writes(gap_ck: u64, skew2: i64, mr3: Option<u32>) -> Vec<Rule> {
    let mut b = ready();
    if let Some(v) = mr3 {
        b.mrw_wait(0, 3, v);
    }
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let w1 = b.cmd_at(0, &wr(0, 0, false, false), a + t);
    let lat = b.latencies(0);
    let first1 = (b.edge(w1) + (lat.wl as u64 + 1) * b.tck) as i64;
    b.drive_write_o(0, first1, &data(), &WOpts { release: false, ..WOpts::default() });
    let w2 = b.cmd_at(0, &wr(0, 16, false, false), w1 + gap_ck);
    let first2 = (b.edge(w2) + (lat.wl as u64 + 1) * b.tck) as i64 + skew2;
    // the preamble of the second burst is the postamble of the first: no new static low period
    b.drive_write_o(0, first2, &data(), &WOpts { pre: Some(0), ..WOpts::default() });
    b.finish(80)
}

fn t_wpst(bad: bool) -> Vec<Rule> {
    let min = frac_ps(400_000);
    // nominal gap between the bursts is about half a clock; shift the second burst to leave `min` (good) or one ps less
    let nominal = 8 * tck() - (15 * tck()) / 2;
    two_writes(8, min - nominal - bad as i64, None)
}

fn t_wpste(bad: bool) -> Vec<Rule> {
    // extended write postamble (MR3 OP1): 1.4 tCK, WR2 nine clocks after WR1 leaves 945 ps nominally
    let min = frac_ps(1_400_000);
    let nominal = 9 * tck() - (15 * tck()) / 2;
    two_writes(9, min - nominal - bad as i64, Some(0x33))
}

fn t_dqsh(bad: bool) -> Vec<Rule> {
    let half = tck() / 2;
    one_write(0, &WOpts { shift_one: Some((1, frac_ps(400_000) - half - bad as i64)), ..WOpts::default() }, None)
}

fn t_dqsl(bad: bool) -> Vec<Rule> {
    let half = tck() / 2;
    // beat 2 (rising) earlier: the low pulse between edges 1 and 2 shrinks
    one_write(0, &WOpts { shift_one: Some((2, frac_ps(400_000) - (tck() - half) - bad as i64)), ..WOpts::default() }, None)
}

fn t_dss(bad: bool) -> Vec<Rule> {
    let half = tck() / 2;
    // every falling edge ends `lim` before the next CK_t rising edge
    let lim = frac_ps(200_000);
    one_write(0, &WOpts { shift_from: Some((1, tck() - half - lim + bad as i64)), ..WOpts::default() }, None)
}

fn t_dsh(bad: bool) -> Vec<Rule> {
    let half = tck() / 2;
    let lim = frac_ps(200_000);
    // the falling edges follow the CK_t rising edge by `lim`; the first high pulse shrinks below tDQSH as a consequence
    one_write(0, &WOpts { shift_from: Some((1, lim - half - bad as i64)), ..WOpts::default() }, None)
}

fn f_wr_strobe(bad: bool) -> Vec<Rule> {
    one_write(0, &WOpts { n_beats: Some(if bad { 15 } else { 16 }), ..WOpts::default() }, None)
}

fn f_wr_strobe_extra(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let w = b.cmd_at(0, &wr(0, 0, false, false), a + t);
    let lat = b.latencies(0);
    let first = (b.edge(w) + (lat.wl as u64 + 1) * b.tck) as i64;
    let mut d = data();
    d.push((0, 0));
    let n = if bad { 17 } else { 16 };
    b.drive_write_o(0, first, &d, &WOpts { n_beats: Some(n), ..WOpts::default() });
    b.finish(80)
}

fn f_tdivw(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let w = b.lim_max("TdIVW_total") / 2;
    let delay = tck() / 4 - w;
    let d = if bad { delay + 1 } else { delay };
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let wcmd = b.cmd_at(0, &wr(0, 0, false, false), a + t);
    let lat = b.latencies(0);
    let first = (b.edge(wcmd) + (lat.wl as u64 + 1) * b.tck) as i64;
    b.drive_write_o(0, first, &data(), &WOpts { dq_delay: Some((5, d)), ..WOpts::default() });
    b.finish(80)
}

fn f_dqs_diff(bad: bool) -> Vec<Rule> {
    one_write(0, &WOpts { dqsc_skip: if bad { Some(3) } else { None }, ..WOpts::default() }, None)
}

// ---------------------------------------------------------------- clock
fn clock_hi(hi: u64) -> Vec<Rule> {
    let mut b = ready();
    b.hi_ps = Some(hi);
    b.idle(20);
    b.hi_ps = None;
    b.finish(5)
}

fn t_ch_min(bad: bool) -> Vec<Rule> {
    clock_hi(frac_ps(430_000) as u64 - bad as u64)
}

fn t_cl_min(bad: bool) -> Vec<Rule> {
    // low pulse = tCK - high pulse
    clock_hi(tck() as u64 - frac_ps(430_000) as u64 + bad as u64)
}

fn t_ch_max(bad: bool) -> Vec<Rule> {
    clock_hi(frac_ps(570_000) as u64 + bad as u64)
}

fn t_cl_max(bad: bool) -> Vec<Rule> {
    clock_hi(tck() as u64 - frac_ps(570_000) as u64 - bad as u64)
}

fn t_ck_abs(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let lim = (b.dev.timings().min_ps("tCK(avg)", 625) - b.dev.timings().max_ps("tJIT(per)", 625)) as u64;
    b.idle(5);
    b.set_tck(lim - bad as u64);
    b.idle(10);
    b.finish(5)
}

fn t_cc_jitter(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let cc = b.dev.timings().max_ps("tJIT(cc)", 625) as u64;
    b.idle(5);
    b.set_tck(625 + cc + bad as u64);
    b.idle(1);
    b.set_tck(625);
    b.idle(10);
    b.finish(5)
}

// ---------------------------------------------------------------- tRC
fn t_rc(bad: bool) -> Vec<Rule> {
    // tRC = tRAS + tRP is implied by the two: it can only be violated together with one of them
    let mut b = ready();
    let a = b.open(0, 1);
    let ras = b.lim_ck("tRAS");
    let rp = b.lim_ck("tRPpb");
    let off = if bad { 8 } else { 0 };
    let p = b.cmd_at(0, &pre(0), a + ras - off);
    b.cmd_at(0, &act(0, 2), p + rp);
    b.finish(60)
}

pub fn cases() -> Vec<Case> {
    vec![
        case(tDQSS, "first DQS edge early", &["tDQSS"], &[tDQSS], t_dqss_min),
        case(tDQSS, "first DQS edge late", &[], &[tDQSS], t_dqss_max),
        case(tWPRE, "write preamble", &["tWPRE"], &[tWPRE], t_wpre),
        case(tWPST, "write postamble before a chained burst", &["tWPST"], &[tWPST], t_wpst),
        case(tWPST, "extended write postamble", &["tWPSTE"], &[tWPST], t_wpste),
        case(tDQSH, "DQS_t high pulse", &["tDQSH"], &[tDQSH], t_dqsh),
        case(tDQSL, "DQS_t low pulse", &["tDQSL"], &[tDQSL], t_dqsl),
        case(tDSS, "DQS_t falling edge before CK_t rising", &["tDSS"], &[tDSS], t_dss),
        case_b(tDSH, "DQS_t falling edge after CK_t rising (the first high pulse and the DQ eye break too)", &["tDSH"], &[tDQSH, TdIVW], &[tDQSH, tDSH, TdIVW], t_dsh),
        case(dqs_diff, "DQS_c does not follow a DQS_t edge", &[], &[dqs_diff], f_dqs_diff),
        case(wr_strobe, "missing DQS edge", &[], &[wr_strobe], f_wr_strobe),
        case(wr_strobe, "extra DQS edge", &[], &[wr_strobe], f_wr_strobe_extra),
        case(TdIVW, "DQ transition inside the data valid window", &["TdIVW_total"], &[TdIVW], f_tdivw),
        case(tCH_abs, "CK_t high pulse", &["tCH(abs)"], &[tCH_abs], t_ch_min),
        case(tCL_abs, "CK_t low pulse", &["tCL(abs)"], &[tCL_abs], t_cl_min),
        case_b(tCH_abs, "CK_t high pulse maximum (the low pulse is then below tCL(abs) minimum)", &[], &[tCL_abs], &[tCH_abs, tCL_abs], t_ch_max),
        case_b(tCL_abs, "CK_t low pulse maximum (the high pulse is then below tCH(abs) minimum)", &[], &[tCH_abs], &[tCH_abs, tCL_abs], t_cl_max),
        case(tCK_abs, "clock period", &["tCK(avg)", "tJIT(per)"], &[tCK_abs], t_ck_abs),
        case(tCK_abs, "cycle to cycle jitter", &["tJIT(cc)"], &[tCK_abs], t_cc_jitter),
        case(tRC, "ACT to ACT of one bank (tRC is implied by tRAS + tRP: tRAS fires with it)", &[], &[tRC, tRAS], t_rc),
    ]
}
