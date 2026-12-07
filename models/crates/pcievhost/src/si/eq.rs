// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_eq.c/.h. Port: group A4 (PORTING.md).
//!
//! Phase C/D equalizers of the SI substrate: TX-FFE (3-tap FIR, taps one UI apart, peak-normalised), RX-CTLE (2nd-order
//! high-shelf biquad, Audio-EQ-Cookbook form, corner pinned at the signalling Nyquist) and RX-DFE (N-tap post-cursor
//! canceller), plus the Phase D coefficient search (`si_eq_optimize`, `si_eq_converge`). Each block is bypassed when its
//! coefficients are trivial so the no-EQ datapath is byte-identical. The per-node state is `SiEqBank` (one `SiEqLane` per
//! lane), held by `codec_si::SiNodeState::eq`. The coefficient setters and apply blocks take the bank and a lane; the two
//! search functions drive the whole node and take the `SiNodeState`.

#![allow(clippy::needless_range_loop, clippy::neg_cmp_op_on_partial_ord)]

use crate::libm;

use super::channel::si_channel_reset_lane;
use super::codec_si::{
    si_configure, si_eye_reset, si_get_eye, si_get_params, si_process_symbol_tx, SiNodeState, SI_DEFAULT_SAMPLES_PER_UI,
    SI_DFE_TAPS, SI_MAX_LANES, SI_MAX_NODES,
};

const M_PI: f64 = std::f64::consts::PI;

/// C `SiEqLane_t`: one lane's equalizer coefficients and filter history.
#[derive(Clone, Debug)]
pub struct SiEqLane {
    /// TX-FFE pre-cursor coefficient (peak-normalised).
    pub ffe_cm1: f64,
    /// TX-FFE main-cursor coefficient.
    pub ffe_c0: f64,
    /// TX-FFE post-cursor coefficient.
    pub ffe_cp1: f64,
    /// False => flat identity, bypass.
    pub ffe_active: bool,
    /// Previous symbol's last UI of PRE-FFE samples (post-cursor tap).
    pub ffe_hist: [f64; SI_DEFAULT_SAMPLES_PER_UI as usize],
    /// CTLE shelf gain in dB; 0 => identity.
    pub ctle_peak_db: f64,
    /// CTLE active.
    pub ctle_active: bool,
    /// Normalised biquad numerator b0.
    pub cb0: f64,
    /// Normalised biquad numerator b1.
    pub cb1: f64,
    /// Normalised biquad numerator b2.
    pub cb2: f64,
    /// Normalised biquad denominator a1.
    pub ca1: f64,
    /// Normalised biquad denominator a2.
    pub ca2: f64,
    /// Biquad state x[n-1].
    pub cx1: f64,
    /// Biquad state x[n-2].
    pub cx2: f64,
    /// Biquad state y[n-1].
    pub cy1: f64,
    /// Biquad state y[n-2].
    pub cy2: f64,
    /// DFE taps, `dfe_tap[0]` the 1st post-cursor.
    pub dfe_tap: [f64; SI_DFE_TAPS],
    /// Active DFE tap count (0 => bypass).
    pub dfe_ntaps: i32,
    /// DFE active.
    pub dfe_active: bool,
    /// Ring of past decisions (+/-1), `dfe_dec[0]` the most recent.
    pub dfe_dec: [f64; SI_DFE_TAPS],
}

impl Default for SiEqLane {
    /// All zero, as the C static before `SiEqInit` (all three blocks inactive).
    fn default() -> Self {
        SiEqLane {
            ffe_cm1: 0.0,
            ffe_c0: 0.0,
            ffe_cp1: 0.0,
            ffe_active: false,
            ffe_hist: [0.0; SI_DEFAULT_SAMPLES_PER_UI as usize],
            ctle_peak_db: 0.0,
            ctle_active: false,
            cb0: 0.0,
            cb1: 0.0,
            cb2: 0.0,
            ca1: 0.0,
            ca2: 0.0,
            cx1: 0.0,
            cx2: 0.0,
            cy1: 0.0,
            cy2: 0.0,
            dfe_tap: [0.0; SI_DFE_TAPS],
            dfe_ntaps: 0,
            dfe_active: false,
            dfe_dec: [0.0; SI_DFE_TAPS],
        }
    }
}

/// The per-lane equalizer bank of one node (C `Eq[node][lane]` for one node).
pub type SiEqBank = [SiEqLane; SI_MAX_LANES];

// C: si_eq.c:eq_idx_ok (the node half of the check is gone with the per-node state)
fn eq_idx_ok(lane: usize) -> bool {
    lane < SI_MAX_LANES
}

// C: si_eq.c:eq_set_identity
fn eq_set_identity(e: &mut SiEqLane) {
    // FFE flat (true identity).
    e.ffe_cm1 = 0.0;
    e.ffe_c0 = 1.0;
    e.ffe_cp1 = 0.0;
    e.ffe_active = false;
    e.ffe_hist = [0.0; SI_DEFAULT_SAMPLES_PER_UI as usize];

    // CTLE 0 dB (identity).
    e.ctle_peak_db = 0.0;
    e.ctle_active = false;
    e.cb0 = 1.0;
    e.cb1 = 0.0;
    e.cb2 = 0.0;
    e.ca1 = 0.0;
    e.ca2 = 0.0;
    e.cx1 = 0.0;
    e.cx2 = 0.0;
    e.cy1 = 0.0;
    e.cy2 = 0.0;

    // DFE no taps (identity).
    e.dfe_tap = [0.0; SI_DFE_TAPS];
    e.dfe_ntaps = 0;
    e.dfe_active = false;
    e.dfe_dec = [0.0; SI_DFE_TAPS];
}

// C: si_eq.c:SiEqInit
/// Reset all lanes of a node to inert identity EQ (flat FFE, 0 dB CTLE, no DFE taps) and clear all filter history.
pub fn si_eq_init(eq: &mut SiEqBank) {
    for e in eq.iter_mut() {
        eq_set_identity(e);
    }
}

// C: si_eq.c:SiEqResetLane
/// Clear one lane's EQ filter HISTORY (FFE sample memory, CTLE biquad state, DFE decision ring); coefficients are kept.
pub fn si_eq_reset_lane(eq: &mut SiEqBank, lane: usize) {
    if !eq_idx_ok(lane) {
        return;
    }
    let e = &mut eq[lane];
    // Clear HISTORY only; coefficients are preserved across a framing reset.
    e.ffe_hist = [0.0; SI_DEFAULT_SAMPLES_PER_UI as usize];
    e.cx1 = 0.0;
    e.cx2 = 0.0;
    e.cy1 = 0.0;
    e.cy2 = 0.0;
    e.dfe_dec = [0.0; SI_DFE_TAPS];
}

// C: si_eq.c:SiTxFfeSetCoeffs
/// Install the 3 TX-FFE taps for one lane, peak-normalised (divided by `|cm1|+|c0|+|cp1|`) so the swing stays <= 1; the
/// flat (0,1,0) FFE is the exact identity and marks the block inactive.
pub fn si_tx_ffe_set_coeffs(eq: &mut SiEqBank, lane: usize, cm1: f64, c0: f64, cp1: f64) {
    if !eq_idx_ok(lane) {
        return;
    }
    let e = &mut eq[lane];
    let (mut cm1, mut c0, mut cp1) = (cm1, c0, cp1);

    // Peak-normalize: divide by sum of magnitudes so the worst-case instantaneous |output| <= max|input| = 1 (bounded TX
    // swing). A flat (0,1,0) FFE has sum == 1 and is therefore left exactly identity.
    let s = cm1.abs() + c0.abs() + cp1.abs();
    if s > 1e-12 {
        cm1 /= s;
        c0 /= s;
        cp1 /= s;
    } else {
        cm1 = 0.0;
        c0 = 1.0;
        cp1 = 0.0; // degenerate -> identity
    }

    e.ffe_cm1 = cm1;
    e.ffe_c0 = c0;
    e.ffe_cp1 = cp1;
    // Active unless it is the exact flat identity (0,1,0).
    e.ffe_active = !(cm1 == 0.0 && c0 == 1.0 && cp1 == 0.0);
}

// C: si_eq.c:SiTxFfeGetCoeffs
/// The installed TX-FFE taps `(cm1, c0, cp1)`; `(0, 1, 0)` for an out-of-range lane.
pub fn si_tx_ffe_get_coeffs(eq: &SiEqBank, lane: usize) -> (f64, f64, f64) {
    let (mut a, mut b, mut c) = (0.0, 1.0, 0.0);
    if eq_idx_ok(lane) {
        a = eq[lane].ffe_cm1;
        b = eq[lane].ffe_c0;
        c = eq[lane].ffe_cp1;
    }
    (a, b, c)
}

// C: si_eq.c:SiTxFfeActive
/// True if the lane's TX-FFE is active.
pub fn si_tx_ffe_active(eq: &SiEqBank, lane: usize) -> bool {
    eq_idx_ok(lane) && eq[lane].ffe_active
}

// C: si_eq.c:SiCtleSetPeaking
/// Set the CTLE high-shelf peaking gain in dB for one lane (2nd-order high-shelf biquad, Audio-EQ-Cookbook, shelf slope 1,
/// corner at Nyquist `w0 = pi/spui`). 0 dB gives `b == a`, the exact identity (block inactive).
///
/// ```text
/// A = 10^(dB/40)   alpha = sin(w0)/2 * sqrt((A + 1/A)*(1/S - 1) + 2)
/// b0 =    A*((A+1) + (A-1)cos w0 + 2 sqrt(A) alpha)   a0 = (A+1) - (A-1)cos w0 + 2 sqrt(A) alpha
/// b1 = -2*A*((A-1) + (A+1)cos w0)                     a1 = 2*((A-1) - (A+1)cos w0)
/// b2 =    A*((A+1) + (A-1)cos w0 - 2 sqrt(A) alpha)   a2 = (A+1) - (A-1)cos w0 - 2 sqrt(A) alpha
/// ```
pub fn si_ctle_set_peaking(eq: &mut SiEqBank, lane: usize, peak_db: f64) {
    if !eq_idx_ok(lane) {
        return;
    }
    let e = &mut eq[lane];
    e.ctle_peak_db = peak_db;

    if peak_db == 0.0 {
        e.ctle_active = false;
        e.cb0 = 1.0;
        e.cb1 = 0.0;
        e.cb2 = 0.0;
        e.ca1 = 0.0;
        e.ca2 = 0.0;
        return;
    }

    let spui = SI_DEFAULT_SAMPLES_PER_UI;
    let a = libm::pow(10.0, peak_db / 40.0);
    let w0 = M_PI / spui as f64; // shelf corner at Nyquist
    let cw = libm::cos(w0);
    let sw = libm::sin(w0);
    let s = 1.0f64; // shelf slope
    let alpha = (sw / 2.0) * ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).sqrt();
    let ts_a = 2.0 * a.sqrt() * alpha;

    let b0 = a * ((a + 1.0) + (a - 1.0) * cw + ts_a);
    let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cw);
    let b2 = a * ((a + 1.0) + (a - 1.0) * cw - ts_a);
    let a0 = (a + 1.0) - (a - 1.0) * cw + ts_a;
    let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cw);
    let a2 = (a + 1.0) - (a - 1.0) * cw - ts_a;

    e.cb0 = b0 / a0;
    e.cb1 = b1 / a0;
    e.cb2 = b2 / a0;
    e.ca1 = a1 / a0;
    e.ca2 = a2 / a0;
    e.ctle_active = true;
}

// C: si_eq.c:SiCtleActive
/// True if the lane's CTLE is active.
pub fn si_ctle_active(eq: &SiEqBank, lane: usize) -> bool {
    eq_idx_ok(lane) && eq[lane].ctle_active
}

// C: si_eq.c:SiCtleGain
/// `|H(e^jw)|` of the lane's CTLE biquad at `cycles_per_ui` (1.0 for an out-of-range lane).
pub fn si_ctle_gain(eq: &SiEqBank, lane: usize, cycles_per_ui: f64) -> f64 {
    if !eq_idx_ok(lane) {
        return 1.0;
    }
    let e = &eq[lane];
    let spui = SI_DEFAULT_SAMPLES_PER_UI;
    let w = 2.0 * M_PI * cycles_per_ui / spui as f64; // rad/sample
    // Numerator b0 + b1 e^-jw + b2 e^-2jw ; denominator 1 + a1 e^-jw + a2 e^-2jw
    let nr = e.cb0 + e.cb1 * libm::cos(w) + e.cb2 * libm::cos(2.0 * w);
    let ni = -e.cb1 * libm::sin(w) - e.cb2 * libm::sin(2.0 * w);
    let dr = 1.0 + e.ca1 * libm::cos(w) + e.ca2 * libm::cos(2.0 * w);
    let di = -e.ca1 * libm::sin(w) - e.ca2 * libm::sin(2.0 * w);
    let num = (nr * nr + ni * ni).sqrt();
    let den = (dr * dr + di * di).sqrt();
    if den > 1e-18 { num / den } else { 0.0 }
}

// C: si_eq.c:SiDfeSetTaps
/// Install up to `ntaps` post-cursor DFE taps for one lane (`taps[0]` cancels the 1st post-cursor UI); `ntaps` is clamped
/// to `SI_DFE_TAPS`, `None` taps read as 0.0, all-zero taps (or `ntaps <= 0`) leave the block inactive.
pub fn si_dfe_set_taps(eq: &mut SiEqBank, lane: usize, ntaps: i32, taps: Option<&[f64]>) {
    if !eq_idx_ok(lane) {
        return;
    }
    let e = &mut eq[lane];

    let mut ntaps = ntaps;
    if ntaps < 0 {
        ntaps = 0;
    }
    if ntaps > SI_DFE_TAPS as i32 {
        ntaps = SI_DFE_TAPS as i32;
    }

    e.dfe_tap = [0.0; SI_DFE_TAPS];
    let mut nz = false;
    for i in 0..ntaps as usize {
        e.dfe_tap[i] = taps.map_or(0.0, |t| t[i]);
        if e.dfe_tap[i] != 0.0 {
            nz = true;
        }
    }
    e.dfe_ntaps = ntaps;
    e.dfe_active = ntaps > 0 && nz; // all-zero taps => identity bypass
}

// C: si_eq.c:SiDfeActive
/// True if the lane's DFE is active.
pub fn si_dfe_active(eq: &SiEqBank, lane: usize) -> bool {
    eq_idx_ok(lane) && eq[lane].dfe_active
}

// C: si_eq.c:SiTxFfeApply
/// TX-FFE: `y[n] = cm1*x[n+1UI] + c0*x[n] + cp1*x[n-1UI]`. The post-cursor sample across the symbol boundary comes from the
/// lane history (exact); the pre-cursor sample of the final UI edge-holds the symbol's last sample (exact when `cm1 == 0`).
pub fn si_tx_ffe_apply(eq: &mut SiEqBank, input: &[f64], nsamples: usize, out: &mut [f64], lane: usize, spui: i32) {
    if !eq_idx_ok(lane) || nsamples == 0 {
        return;
    }
    let e = &mut eq[lane];

    let mut spui = spui;
    if !(1..=SI_DEFAULT_SAMPLES_PER_UI).contains(&spui) {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    let spui = spui as usize;

    if !e.ffe_active {
        out[..nsamples].copy_from_slice(&input[..nsamples]);
        // Still refresh the post-cursor history so a later-activated FFE has a valid one-UI memory.
        for k in 0..spui {
            let idx = nsamples as i64 - spui as i64 + k as i64;
            e.ffe_hist[k] = if idx >= 0 { input[idx as usize] } else { 0.0 };
        }
        return;
    }

    let (cm1, c0, cp1) = (e.ffe_cm1, e.ffe_c0, e.ffe_cp1);
    for i in 0..nsamples {
        // Post-cursor sample one UI in the past: from this symbol if available, else from the previous symbol's tail held
        // in ffe_hist (exact).
        let xpost = if i >= spui { input[i - spui] } else { e.ffe_hist[i] };
        // Pre-cursor sample one UI in the future: from this symbol if available, else edge-hold the symbol's last sample
        // (the next symbol is not yet known). Exact whenever cm1 == 0; otherwise a 1-of-16-UI boundary term.
        let xpre = if i + spui < nsamples { input[i + spui] } else { input[nsamples - 1] };
        out[i] = cm1 * xpre + c0 * input[i] + cp1 * xpost;
    }

    // Save this symbol's last UI of PRE-FFE samples for the next call's post-cursor tap.
    for k in 0..spui {
        e.ffe_hist[k] = input[nsamples - spui + k];
    }
}

// C: si_eq.c:SiCtleApply
/// RX-CTLE: direct-form-I biquad high-shelf, state carried across calls.
pub fn si_ctle_apply(eq: &mut SiEqBank, input: &[f64], nsamples: usize, out: &mut [f64], lane: usize) {
    if !eq_idx_ok(lane) || nsamples == 0 {
        return;
    }
    let e = &mut eq[lane];

    if !e.ctle_active {
        out[..nsamples].copy_from_slice(&input[..nsamples]);
        return;
    }

    let (mut x1, mut x2, mut y1, mut y2) = (e.cx1, e.cx2, e.cy1, e.cy2);
    let (b0, b1, b2, a1, a2) = (e.cb0, e.cb1, e.cb2, e.ca1, e.ca2);

    for i in 0..nsamples {
        let x = input[i];
        let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        out[i] = y;
        x2 = x1;
        x1 = x;
        y2 = y1;
        y1 = y;
    }

    e.cx1 = x1;
    e.cx2 = x2;
    e.cy1 = y1;
    e.cy2 = y2;
}

// C: si_eq.c:SiDfeApply
/// RX-DFE: per UI subtract `sum_i d[k-i]*tap[i]` from the UI's samples, slice the corrected centre to a new decision and
/// push it into the ring.
pub fn si_dfe_apply(eq: &mut SiEqBank, input: &[f64], nsamples: usize, out: &mut [f64], lane: usize, spui: i32) {
    if !eq_idx_ok(lane) || nsamples == 0 {
        return;
    }
    let e = &mut eq[lane];

    let mut spui = spui;
    if !(1..=SI_DEFAULT_SAMPLES_PER_UI).contains(&spui) {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    let spui = spui as usize;

    if !e.dfe_active {
        out[..nsamples].copy_from_slice(&input[..nsamples]);
        return;
    }

    let n = e.dfe_ntaps as usize;
    let nui = nsamples / spui; // whole UIs in this symbol
    let mut off = 0usize;

    for _u in 0..nui {
        // Post-cursor cancellation from the last n decisions (dec[0] = UI u-1).
        let mut corr = 0.0f64;
        for i in 0..n {
            corr += e.dfe_dec[i] * e.dfe_tap[i];
        }

        for k in 0..spui {
            out[off + k] = input[off + k] - corr;
        }

        // Slice the corrected centre sample to this UI's decision.
        let d = if out[off + spui / 2] > 0.0 { 1.0 } else { -1.0 };

        // Shift the decision ring (newest at [0]).
        for i in (1..SI_DFE_TAPS).rev() {
            e.dfe_dec[i] = e.dfe_dec[i - 1];
        }
        e.dfe_dec[0] = d;
        off += spui;
    }

    // Copy any trailing partial-UI samples through unchanged (nsamples is an exact multiple of spui in this model, so this
    // is normally a no-op).
    out[nui * spui..nsamples].copy_from_slice(&input[nui * spui..nsamples]);
}

// C: si_eq.c:SiEqOptimize
/// Phase D: auto-tune the lane's equalizer against the MEASURED eye. Sweeps a grid of TX-FFE pre-cursor de-emphasis and
/// first RX-DFE post-cursor tap, drives a deterministic PRBS symbol stream through the live SI pipeline for each candidate
/// (channel/EQ history reset, 64-symbol warm-up, eye reset, 256-symbol measurement), installs the eye-maximising set and
/// returns `(eye_height, best_cm1, best_dfe)`. The channel must be configured first.
pub fn si_eq_optimize(sn: &mut SiNodeState, lane: usize) -> (f64, f64, f64) {
    const SI_OPT_WARMUP: i32 = 64;
    const SI_OPT_MEASURE: i32 = 256;

    // PRBS-ish byte source (same xorshift the KAT uses) for repeatable streams.
    const CM1_GRID: [f64; 6] = [0.0, -0.05, -0.10, -0.15, -0.20, -0.25];
    const DFE_GRID: [f64; 8] = [0.0, 0.025, 0.05, 0.075, 0.10, 0.125, 0.15, 0.20];

    let mut best_h = -1e30f64;
    let mut bcm1 = 0.0f64;
    let mut bdfe = 0.0f64;

    for &cm1 in CM1_GRID.iter() {
        for &dfe_tap in DFE_GRID.iter() {
            // Install this candidate's coefficients.
            si_tx_ffe_set_coeffs(&mut sn.eq, lane, cm1, 1.0, 0.0);
            si_dfe_set_taps(&mut sn.eq, lane, if dfe_tap != 0.0 { 1 } else { 0 }, Some(&[dfe_tap]));

            // Clean slate for this measurement: clear channel + EQ history and the folded eye, then warm up to steady state.
            si_channel_reset_lane(&mut sn.chan, lane);
            si_eq_reset_lane(&mut sn.eq, lane);

            let mut st: u32 = 0x1u32.wrapping_add((sn.node * SI_MAX_LANES + lane) as u32);
            for _ in 0..SI_OPT_WARMUP {
                st ^= st << 13;
                st ^= st >> 17;
                st ^= st << 5;
                let _ = si_process_symbol_tx(sn, st & 0xff, lane);
            }

            si_eye_reset(sn, lane);
            for _ in 0..SI_OPT_MEASURE {
                st ^= st << 13;
                st ^= st >> 17;
                st ^= st << 5;
                let _ = si_process_symbol_tx(sn, st & 0xff, lane);
            }

            let (h, _w) = si_get_eye(sn, lane);

            if h > best_h {
                best_h = h;
                bcm1 = cm1;
                bdfe = dfe_tap;
            }
        }
    }

    // Install the winning coefficients and clear transient history so the converged EQ is what subsequent traffic uses.
    si_tx_ffe_set_coeffs(&mut sn.eq, lane, bcm1, 1.0, 0.0);
    si_dfe_set_taps(&mut sn.eq, lane, if bdfe != 0.0 { 1 } else { 0 }, Some(&[bdfe]));
    si_channel_reset_lane(&mut sn.chan, lane);
    si_eq_reset_lane(&mut sn.eq, lane);
    si_eye_reset(sn, lane);

    (best_h, bcm1, bdfe)
}

// C: si_eq.c:SiEqConverge
/// Live-safe EQ convergence for the LTSSM Recovery.Equalization phase: runs `si_eq_optimize` on an ISOLATED scratch node
/// (the C reserved node `SI_MAX_NODES - 1`, configured with the live node's parameters), then installs only the winning
/// TX-FFE and DFE taps onto the live lane. Returns the converged eye height.
pub fn si_eq_converge(live: &mut SiNodeState, live_lane: usize) -> f64 {
    // Mirror the live node's channel onto the scratch node. The scratch node's index (SI_MAX_NODES - 1) is its identity: it
    // seeds the lane RNG and the optimiser's PRBS.
    let p = si_get_params(live);
    let mut scratch = SiNodeState::new(SI_MAX_NODES - 1);
    si_configure(&mut scratch, Some(&p));

    // Optimize on the scratch lane (all PRBS/reset churn hits scratch state).
    let (eye, cm1, dfe) = si_eq_optimize(&mut scratch, live_lane);

    // Install the converged coefficients onto the LIVE lane only.
    si_tx_ffe_set_coeffs(&mut live.eq, live_lane, cm1, 1.0, 0.0);
    si_dfe_set_taps(&mut live.eq, live_lane, if dfe != 0.0 { 1 } else { 0 }, Some(&[dfe]));

    eye
}
