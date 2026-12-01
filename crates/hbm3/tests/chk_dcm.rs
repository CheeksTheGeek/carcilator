// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM3 (DCA / DCM): the WDQS duty cycle adjuster (MR11) and monitor (MR8 OP1) of JESD238B.01 §6.11 and their rules (tDCMM, fCKDCA, DCM(mode)), at the picosecond where timed.
#[macro_use]
mod common;
use common::*;
use hbm3::dcm::{DCA_STEP_X10, T_DCMM_PS};
use hbm3::{Bits, Config, Rule};

/// WDQS pulses of both pseudo channels from `t0`: period `per` ps, high `hi[pc]` ps, until `t_end`.
fn pulses(b: &mut Bench, t0: u64, per: u64, hi: [u64; 2], t_end: u64) {
    let mut t = t0;
    while t < t_end {
        for (pc, h) in hi.iter().enumerate() {
            b.wdqs_toggle(pc, t, true);
            b.wdqs_toggle(pc, t + h, false);
        }
        t += per;
    }
}

/// DERR (bit per DWORD) at `t`.
fn derr_at(b: &mut Bench, t: u64) -> u64 {
    b.at(t, |_| {});
    b.eval_at(t);
    b.out_at(t).derr.val
}

/// Enable the monitor with the DCA codes `mr11` at the first free rising edge, drive the pulses, return (DERR 1 ps before tDCMM, DERR at tDCMM).
fn measure(per: u64, hi: [u64; 2], mr11: u8) -> (u64, u64) {
    let mut b = rdy();
    let h = b.cur;
    b.mrs(h, 11, mr11);
    let h2 = h + pick(lim(&b, Rule::tMRD), false, 0);
    b.mrs(h2, 8, 0b10);
    let t_en = b.edge(h2);
    pulses(&mut b, t_en + 200_000, per, hi, t_en + T_DCMM_PS + 50_000);
    b.run_to(h2 + 4);
    let before = derr_at(&mut b, t_en + T_DCMM_PS - 1);
    let at = derr_at(&mut b, t_en + T_DCMM_PS);
    b.flush();
    assert!(b.viol.iter().all(|v| v.rule != Rule::tDCMM), "{:?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    (before, at)
}

#[test]
fn dcm_reports_the_duty_cycle_after_tdcmm_exactly() {
    // 50.0 %: HIGH (Table 65: >= 50 %), 49.9 %: LOW; nothing is shown before tDCMM, the result appears exactly at tDCMM
    assert_eq!(measure(1_000, [500, 500], 0), (0, 0b11));
    assert_eq!(measure(1_000, [499, 499], 0), (0, 0));
    assert_eq!(measure(1_000, [600, 400], 0), (0, 0b01), "PC0 at 60 % is HIGH, PC1 at 40 % LOW");
}

#[test]
fn dca_steps_move_the_measured_duty_by_half_a_percent() {
    assert_eq!(DCA_STEP_X10, 5);
    // +1 step (1001b): 49.5 % + 0.5 % = 50.0 % -> HIGH; 0 steps: LOW
    assert_eq!(measure(1_000, [495, 495], 0b1001_1001).1, 0b11);
    assert_eq!(measure(1_000, [495, 495], 0).1, 0);
    // -1 step (0001b): 50.5 % - 0.5 % = 50.0 % -> HIGH; 50.4 % - 0.5 % = 49.9 % -> LOW
    assert_eq!(measure(1_000, [505, 505], 0b0001_0001).1, 0b11);
    assert_eq!(measure(1_000, [504, 504], 0b0001_0001).1, 0);
    // PC1 +7 steps, PC0 -7 steps from 50 %: PC0 LOW, PC1 HIGH
    assert_eq!(measure(1_000, [500, 500], 0b1111_0111).1, 0b10);
}

#[test]
fn dcm_off_returns_derr_to_low_and_restarts_the_measurement() {
    let mut b = rdy();
    let h = b.cur;
    b.mrs(h, 8, 0b10);
    let t_en = b.edge(h);
    pulses(&mut b, t_en + 200_000, 1_000, [600, 600], t_en + T_DCMM_PS + 50_000);
    let off = pick(2 * T_DCMM_PS / b.half + 4, false, 0);
    b.mrs(h + off, 8, 0);
    let h_end = h + off + 2 * lim(&b, Rule::tMOD) + 8;
    let (t1, t2) = (t_en + T_DCMM_PS + 10_000, b.edge(h + off + 2 * lim(&b, Rule::tMOD)));
    b.at(t1, |_| {});
    b.at(t2, |_| {});
    b.run_to(h_end);
    b.flush();
    assert_eq!(b.out_at(t1).derr.val, 0b11);
    assert_eq!(b.out_at(t2).derr.val, 0, "DERR returns to its default state after tMOD");
    assert!(b.viol.is_empty(), "{:?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
}

// the disabling MRS comes tDCMM after the enabling one (8.0 Gb/s, tCK 500 ps: 4000 half clocks exactly) or one command slot (two half clocks) earlier
chk!(t_dcmm, Rule::tDCMM, [], |bad| {
    let mut b = Bench::new(Config::new(80, 500, 16, 8).unwrap());
    b.mr.wr = 32;
    b.mr.ras = 63;
    let mut b = b.ready();
    let h = b.cur;
    b.mrs(h, 8, 0b10);
    assert_eq!(T_DCMM_PS % b.half, 0);
    let hd = h + T_DCMM_PS / b.half - 2 * bad as u64;
    b.mrs(hd, 8, 0);
    fin(&mut b, hd + 40);
    b
});

// DCA code (MR11) at a clock below fCKDCA = 1200 MHz: tCK 836 ps (1196 MHz) against 832 ps (1202 MHz)
chk!(fckdca_dca, Rule::fCKDCA, [], |bad| {
    let tck = if bad { 836 } else { 832 };
    let mut b = Bench::new(Config::new(52, tck, 16, 8).unwrap()).ready();
    let h = b.cur;
    b.mrs(h, 11, 0b0000_0011);
    fin(&mut b, h + 40);
    b
});

// ... and the DCM enable
chk!(fckdca_dcm, Rule::fCKDCA, [], |bad| {
    let tck = if bad { 836 } else { 832 };
    let mut b = Bench::new(Config::new(52, tck, 16, 8).unwrap()).ready();
    let h = b.cur;
    b.mrs(h, 8, 0b10);
    let hd = h + pick(T_DCMM_PS / b.half + 4, false, 0);
    b.mrs(hd, 8, 0);
    fin(&mut b, hd + 40);
    b
});

// only REFab, REFpb, RFMab, RFMpb, RNOP, CNOP and MRS while the monitor is on: an ACT against a REFab
chk!(dcm_mode, Rule::dcm_mode, [], |bad| {
    let mut b = rdy();
    let h = b.cur;
    b.mrs(h, 8, 0b10);
    let c = h + pick(lim(&b, Rule::tMOD), false, 0);
    if bad {
        b.act(c, bank(0, 0, 1), 7);
    } else {
        b.refab(c, 0);
    }
    let d = c + 2 * lim(&b, Rule::tRFCab) + 8;
    let hd = d + pick(T_DCMM_PS / b.half + 4, false, 0);
    b.mrs(hd, 8, 0);
    fin(&mut b, hd + 40);
    b
});

#[test]
fn dca_reserved_code_is_still_reported_by_the_mode_register_check() {
    let mut b = rdy();
    let h = b.cur;
    b.mrs(h, 11, 0b0000_1000);
    fin(&mut b, h + 40);
    assert!(b.has(Rule::mr_reserved));
    let _ = Bits::known(0);
}
