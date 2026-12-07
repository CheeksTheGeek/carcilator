// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary tests of the literal (picosecond) limits of the checker: power-up waits, power-down exit pulse widths and CK-validity windows. Every test
//! sweeps the stimulus in steps of one UI (< 1 ns) across the limit and asserts the rule is reported exactly when the measured value is below it, so
//! a limit that is off by one nanosecond or one clock is caught (tools/lpddr6/mutate.sh).
#![allow(clippy::needless_range_loop)]
mod common;
use common::*;
use lpddr6::{Cmd, Rule};

fn up(x: u64, u: u64) -> u64 {
    x.div_ceil(u) * u
}

#[test]
fn t_init1_and_pw_reset_boundaries() {
    for (tck, band) in RATES {
        let ui = tck as u64 / 4;
        // tINIT1 (defined here: 10 ns under fast_init)
        for neg in [true, false] {
            let pos = up(10_000, ui);
            let w = if neg { pos - ui } else { pos };
            let mut t = Tb::raw(tck, 16, Tb::opt());
            t.clear_reset();
            t.reset_at(0, false);
            t.reset_at(w, true);
            t.run_to(w / tck as u64 + 20);
            assert_eq!(t.rules().contains(&Rule::tINIT1), neg, "tINIT1 {tck} w={w}: {:?}", t.viol);
        }
        // tPW_RESET: 100 ns
        for neg in [true, false] {
            let pos = up(100_000, ui);
            let w = if neg { pos - ui } else { pos };
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let at = (t.cur + 10) * t.tck;
            t.reset_at(at, false);
            t.reset_at(at + w, true);
            t.run_to(t.cur + 10 + w / tck as u64 + 20);
            assert_eq!(t.rules().contains(&Rule::tPW_RESET), neg, "tPW_RESET {tck} w={w}: {:?}", t.viol);
        }
    }
}

#[test]
fn t_init2_boundary() {
    for (tck, _) in RATES {
        let ui = tck as u64 / 4;
        for neg in [true, false] {
            let r = (20_000 / ui + 1) * ui; // the bench's RESET_n rising time
            let pos = up(10_000, ui);
            let low = if neg { pos - ui } else { pos };
            let mut t = Tb::raw(tck, 16, Tb::opt());
            t.force_cs(3_000, r - low, true);
            t.run_to(r / tck as u64 + 20);
            assert_eq!(t.rules().contains(&Rule::tINIT2), neg, "tINIT2 {tck} low={low}: {:?}", t.viol);
        }
    }
}

#[test]
fn t_init3_and_init4_boundaries() {
    for (tck, _) in RATES {
        let ui = tck as u64 / 4;
        // tINIT3: first CS edge after RESET_n high, sweep RESET_n high over one clock period in UI steps
        for step in 0..4u64 {
            let r = (20_000 / tck as u64) * tck as u64 + step * ui + ui; // RESET_n high time
            let n_pos = (r + 10_000).div_ceil(tck as u64);
            for (n, neg) in [(n_pos, false), (n_pos - 1, true)] {
                if n * tck as u64 <= r {
                    continue;
                }
                let mut t = Tb::raw(tck, 16, Tb::opt());
                t.clear_reset();
                t.reset_at(0, false);
                t.reset_at(r, true);
                t.cmd(n & !1, Cmd::Nop);
                // the NOP must start on the intended edge: use its parity-free R1 edge n
                let mut t = if n & 1 == 1 {
                    let mut t2 = Tb::raw(tck, 16, Tb::opt());
                    t2.clear_reset();
                    t2.reset_at(0, false);
                    t2.reset_at(r, true);
                    t2.cmd(n, Cmd::Nop);
                    t2
                } else {
                    t
                };
                t.run_to(n + 20);
                let el = n * tck as u64 - r;
                assert_eq!(t.rules().contains(&Rule::tINIT3), el < 10_000, "tINIT3 {tck} r={r} n={n} el={el} neg={neg}: {:?}", t.viol);
            }
        }
        // tINIT4: first CS 5 tCK after the CK start (cycle 5), not at cycle 4
        for (n, flagged) in [(4u64, true), (5, true), (6, true), (7, false), (8, false)] {
            let mut t = Tb::raw(tck, 16, Tb::opt());
            t.clear_reset();
            t.reset_at(0, false);
            t.reset_at(ui, true);
            t.cmd(n, Cmd::Nop);
            t.run_to(n + 20);
            assert_eq!(t.rules().contains(&Rule::tINIT4), flagged, "tINIT4 {tck} n={n}: {:?}", t.viol);
        }
    }
}

/// PDE at `b`; CS rises `k` cycles after PDE's R2 minus `lead` ps, stays high `width` ps; the NOP is on the first CK edge at or after the rise.
fn pd_pulse(tck: u32, band: u8, k: u64, lead: u64, width: u64, restart: Option<u64>) -> Tb {
    pd_pulse_act(tck, band, k, lead, width, restart, None)
}

/// As `pd_pulse`, with an ACT at cycle `act_at` (absolute) after the exit.
fn pd_pulse_act(tck: u32, band: u8, k: u64, lead: u64, width: u64, restart: Option<u64>, act_at: Option<u64>) -> Tb {
    let mut t = Tb::boot(tck, band, 16, Tb::opt());
    let b = (t.cur + 4) & !1;
    t.cmd(b, Cmd::Pde);
    let n = b + 1 + k;
    let rise = n * t.tck - lead;
    if let Some(rs_cycles) = restart {
        t.stop_ck((b + 6) * t.tck, (b + rs_cycles) * t.tck);
    }
    t.force_cs(rise, rise + width, true);
    t.cmd(n, Cmd::Nop);
    if let Some(c) = act_at {
        t.act(c, 0, 1);
    }
    t.run_to(act_at.unwrap_or(n) + 80);
    t
}

#[test]
fn power_down_exit_literal_boundaries() {
    for (tck, band) in RATES {
        let ui = tck as u64 / 4;
        let tk = tck as u64;
        // tCSPD: 10 ns + tCK after the R2 of PDE; the sweep covers every UI offset around the limit
        let lim = 10_000 + tk;
        let k = lim.div_ceil(tk);
        for (k, lead) in (ui..tk).step_by(ui as usize).flat_map(|l| [(k, l), (k + 1, l)]) {
            let since = k * tk - lead;
            let t = pd_pulse(tck, band, k, lead, 3_500, None);
            assert_eq!(t.rules().contains(&Rule::tCSPD), since < lim, "tCSPD {tck} since {since}: {:?}", t.viol);
        }
        // tCSL: CS low for 4 ns before it rises (CS fell 2 UI after the R2 edge of PDE)
        for k in 1..=8u64 {
            for lead in (ui..tk).step_by(ui as usize) {
                let low = (k * tk) as i64 - lead as i64 - 2 * ui as i64;
                if !(2_000..=6_000).contains(&low) {
                    continue;
                }
                let t = pd_pulse(tck, band, k, lead, 3_500, None);
                assert_eq!(t.rules().contains(&Rule::tCSL), low < 4_000_i64, "tCSL {tck} k {k} low {low}: {:?}", t.viol);
            }
        }
        // tCSH: CS high pulse of 3 ns (the pulse still covers the NOP edge)
        let k = (12_000 + tk).div_ceil(tk) + 1;
        let mut w = up(2_000, ui);
        while w <= 4_000 {
            let t = pd_pulse(tck, band, k, ui, w, None);
            assert_eq!(t.rules().contains(&Rule::tCSH), w < 3_000, "tCSH {tck} width {w}: {:?}", t.viol);
            w += ui;
        }
    }
}

#[test]
fn ck_restart_literal_boundaries() {
    for (tck, band) in RATES {
        let ui = tck as u64 / 4;
        let tk = tck as u64;
        let need = 1_750u64.div_ceil(tk).max(4) * tk; // tCKCSH: max(1.75 ns, 4 nCK)
        let sncpre = 7_000u64.div_ceil(tk).max(4) * tk;
        // tCKCSH: CS rises `lead` after the CK restart (the pulse is long enough for the NOP at the next edge)
        let mut lead = need.saturating_sub(2_000);
        while lead <= need + 2_000 {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            let rs = (b + 30) * t.tck;
            t.cmd(b, Cmd::Pde);
            t.stop_ck((b + 6) * t.tck, rs);
            let rise = rs + lead;
            let n = rise / t.tck + 1;
            t.force_cs(rise, (n * t.tck + ui).max(rise + 3_100), true);
            t.cmd(n, Cmd::Nop);
            t.run_to(n + 60);
            assert_eq!(t.rules().contains(&Rule::tCKCSH), lead < need, "tCKCSH {tck} lead {lead}: {:?}", t.viol);
            lead += ui;
        }
        // tCKSNCPRE: the sync NOP `m` clocks after the CK restart (exactly at the limit and one clock below)
        let m_pos = sncpre / tk;
        assert_eq!(m_pos * tk, sncpre, "limit is a whole number of clocks");
        for (m, neg) in [(m_pos, false), (m_pos - 1, true)] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            t.cmd(b, Cmd::Mpc { op: 0x90 });
            let rs = (b + 30) * t.tck;
            t.stop_ck((b + 6) * t.tck, rs);
            t.cmd(b + 30 + m, Cmd::Nop);
            t.run_to(b + 30 + m + 20);
            assert_eq!(t.rules().contains(&Rule::tCKSNCPRE), neg, "tCKSNCPRE {tck} m {m}: {:?}", t.viol);
        }
    }
}

#[test]
fn t_xp_exact_boundary() {
    for (tck, band) in RATES {
        let tk = tck as u64;
        let ui = tk / 4;
        let lim = (7_000u64.div_ceil(tk)).max(4); // nCK
        let tcksnc = 1 + ((3_000u64.div_ceil(tk) + 1) & !1);
        let k = (12_000 + tk).div_ceil(tk) + 2;
        for m in [lim, lim - 1] {
            // first command m clocks after the CS rise (rise is one UI before the NOP edge n): spacing from the rise is m * tCK + UI
            let b = {
                let t = Tb::boot(tck, band, 16, Tb::opt());
                (t.cur + 4) & !1
            };
            let n = b + 1 + k;
            let c = n + m;
            let c = if (c - n) & 1 == 1 { c + 1 } else { c };
            if c - n < tcksnc + 1 {
                continue; // the sync NOP window already exceeds tXP at this rate
            }
            let el = (c - n) * tk + ui;
            let t = pd_pulse_act(tck, band, k, ui, 3_500, None, Some(c));
            assert_eq!(t.rules().contains(&Rule::tXP), el < lim * tk, "tXP {tck} el {el}: {:?}", t.viol);
        }
    }
}

#[test]
fn t_abo_act_boundary() {
    // the activation window after an alert ends 180 ns after the R2 of the ACT that reached the threshold; ACT-1 and ACT-2 are judged at their F2 edges (the last one decides). The cycle
    // spacings below put that edge within 1 ns below / above the window end (rates where the clock period allows it)
    for (tck, d_in, d_out) in [(628u32, 284u64, 286u64), (1252, 140, 142)] {
        for (d, flagged) in [(d_in, false), (d_out, true)] {
            let opt = lpddr6::Options { prac_threshold: 3, ..Tb::opt() };
            let band = if tck == 628 { 9 } else { 4 };
            let mut t = Tb::boot(tck, band, 16, opt);
            let b = (t.cur + 4) & !1;
            let m = t.tm();
            let step = ((m.tras + m.trppb + 8) as u64) & !1;
            for i in 0..3 {
                t.act(b + i * step, 0, 7);
                t.pre(b + i * step + 2 + m.tras as u64, 0, false);
            }
            let a2 = b + 2 * step + 2; // R1 cycle of the ACT-2 that crossed the threshold
            t.act(a2 + d, 1, 3);
            t.run_to(a2 + d + 100);
            let w = (d + 2) * tck as u64 + tck as u64 / 2;
            assert_eq!(t.rules().contains(&Rule::tABO_ACT), flagged, "{tck} d {d} edge-window {}: {:?}", w as i64 - 180_000, t.viol);
        }
    }
}
