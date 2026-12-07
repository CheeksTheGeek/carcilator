// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_stateye.c/.h. Port: group A5 (PORTING.md).
//!
//! Movement II: StatEye (Phase H), jitter decomposition (Phase I), and CDR / jitter tolerance (Phase J). The module keeps no
//! per-node state of its own; the C file-scope scratch buffers (`static double tmp[]`, `pmf[]`, `hist[]`) are plain locals.
//!
//! CONTRACT: `SiCdrParams` arguments are references (the C `p && ...` null guards of `se_cdr_mag` cannot trigger); the C
//! `node` guard `node < SI_MAX_NODES` becomes `sn.node < SI_MAX_NODES`; `si_jitter_decompose` returns 0 when `n` exceeds
//! the slice (the C reads out of bounds).

#![allow(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::manual_range_contains,
    clippy::manual_memcpy,
    clippy::manual_clamp,
    clippy::collapsible_if,
    clippy::too_many_arguments
)]

use crate::libm;

use super::channel::{si_channel_active, si_channel_apply, si_channel_reset_lane, SI_CH_DEFAULT_SPAN_UI};
use super::codec_si::{si_get_params, SiNodeState, SI_DEFAULT_SAMPLES_PER_UI, SI_MAX_LANES, SI_MAX_NODES};
use super::eq::{
    si_ctle_active, si_ctle_apply, si_ctle_set_peaking, si_dfe_set_taps, si_eq_optimize, si_eq_reset_lane,
    si_tx_ffe_active, si_tx_ffe_apply, si_tx_ffe_set_coeffs,
};
use super::noise::si_noise_gaussian;

const M_SQRT2: f64 = std::f64::consts::SQRT_2;

/// UI of post-cursor tail captured beyond the channel span.
pub const SI_SE_EXTRA_UI: usize = 4;
/// Maximum cursors captured per UI.
pub const SI_SE_MAX_CURSORS: usize = SI_CH_DEFAULT_SPAN_UI + SI_SE_EXTRA_UI;
/// Maximum oversampled pulse-response length.
pub const SI_SE_MAX_SAMPLES: usize = SI_SE_MAX_CURSORS * SI_DEFAULT_SAMPLES_PER_UI as usize;
/// Bins of the ISI probability mass function.
pub const SI_SE_PMF_BINS: usize = 4001;
/// Maximum sub-UI phase positions.
pub const SI_SE_MAX_PHASE: usize = SI_DEFAULT_SAMPLES_PER_UI as usize;
/// Default target BER.
pub const SI_SE_TARGET_BER: f64 = 1.0e-12;
/// Q (in sigmas) for the default target BER.
pub const SI_SE_Q_TARGET: f64 = 7.0345;

/// C `SiStatEyeResult_t`: the statistical-eye result.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiStatEyeResult {
    /// Oversample factor used.
    pub spui: i32,
    /// Sub-UI phase positions (== `spui`).
    pub nphase: i32,
    /// True if the converged EQ was applied.
    pub apply_eq: bool,
    /// BER the height/width/contour are quoted at.
    pub target_ber: f64,
    /// Per-UI cursors captured.
    pub ncursors: i32,
    /// Main-cursor UI index.
    pub cursor_ui: i32,
    /// Phase (0..spui-1) of the most-open eye.
    pub best_phase: i32,
    /// UI-centre phase (`spui/2`), the live slice point.
    pub centre_phase: i32,
    /// Main cursor at `best_phase` (V).
    pub a_signal: f64,
    /// Worst-case ISI `sum|p_k|` at `best_phase` (V).
    pub sum_isi_abs: f64,
    /// Single-sided opening at `target_ber`, `best_phase` (V).
    pub eye_height_ber: f64,
    /// Opening at `target_ber` (UI, 0..1).
    pub eye_width_ber: f64,
    /// Predicted BER at threshold 0, `centre_phase`.
    pub ber_at_centre: f64,
    /// BER(phase) at threshold 0.
    pub bathtub: [f64; SI_SE_MAX_PHASE],
    /// Upper-rail inner-edge V at `target_ber`.
    pub contour_hi: [f64; SI_SE_MAX_PHASE],
    /// Phase position within the UI (0..1).
    pub phase_ui: [f64; SI_SE_MAX_PHASE],
}

/// C `SiJitterResult_t`: the dual-Dirac jitter decomposition.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiJitterResult {
    /// Sample count decomposed.
    pub nsamples: i32,
    /// BER Tj is quoted at.
    pub target_ber: f64,
    /// Q for `target_ber`.
    pub q_target: f64,
    /// Recovered random-jitter RMS (UI).
    pub rj_sigma_ui: f64,
    /// Recovered deterministic-jitter pk-pk (UI).
    pub dj_pk_pk_ui: f64,
    /// Total jitter at `target_ber` (UI).
    pub tj_at_ber_ui: f64,
    /// Left-tail fit sigma (diagnostic).
    pub sigma_left_ui: f64,
    /// Right-tail fit sigma (diagnostic).
    pub sigma_right_ui: f64,
}

/// C `SiCdrParams_t`: second-order CDR loop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiCdrParams {
    /// Loop natural frequency (Hz).
    pub fn_hz: f64,
    /// Damping ratio.
    pub zeta: f64,
}

// C: si_stateye.c:si_erfcinv
/// Inverse complementary error function by bisection (`erfc` is monotonically decreasing, so the bisection on
/// `erfc(y) = p` is robust for any `p` in (0,2); used by both the StatEye contour and the jitter Q-scale).
fn si_erfcinv(p: f64) -> f64 {
    if p <= 0.0 {
        return 10.0; // erfc(10)  ~ 2e-45  (effectively 0)
    }
    if p >= 2.0 {
        return -10.0; // erfc(-10) ~ 2
    }

    let mut lo = -10.0f64;
    let mut hi = 10.0f64;
    for _ in 0..200 {
        let m = 0.5 * (lo + hi);
        if libm::erfc(m) > p {
            lo = m; // erfc(m) too big => m too small
        } else {
            hi = m;
        }
    }
    0.5 * (lo + hi)
}

// C: si_stateye.c:SiQfromBer
/// Shared BER <-> Q math (NRZ: `BER = 0.5*erfc(Q/sqrt(2))`, so `Q = sqrt(2)*erfcinv(2*BER)`).
pub fn si_q_from_ber(ber: f64) -> f64 {
    if ber <= 0.0 {
        return 10.0 * M_SQRT2; // ~14.1 sigma
    }
    if ber >= 0.5 {
        return 0.0;
    }
    M_SQRT2 * si_erfcinv(2.0 * ber)
}

// C: si_stateye.c:se_idx_ok
fn se_idx_ok(sn: &SiNodeState, lane: usize) -> bool {
    sn.node < SI_MAX_NODES && lane < SI_MAX_LANES
}

// C: si_stateye.c:se_capture_pulse
/// Capture the oversampled post-channel single-bit pulse response (with the currently-installed TX-FFE / CTLE baked in).
/// Writes the waveform to `wave` and returns `(nsamp, total_ui)`.
fn se_capture_pulse(sn: &mut SiNodeState, lane: usize, spui: i32, wave: &mut [f64; SI_SE_MAX_SAMPLES]) -> (usize, usize) {
    let span_ui = SI_CH_DEFAULT_SPAN_UI;
    let mut total_ui = span_ui + SI_SE_EXTRA_UI;
    let lead_ui = 1usize; // 1 UI baseline before the pulse
    if total_ui > SI_SE_MAX_CURSORS {
        total_ui = SI_SE_MAX_CURSORS;
    }
    let spui_u = spui as usize;
    let mut nsamp = total_ui * spui_u;
    if nsamp > SI_SE_MAX_SAMPLES {
        nsamp = SI_SE_MAX_SAMPLES;
    }

    let mut inp = [0.0f64; SI_SE_MAX_SAMPLES];
    let mut ffe = [0.0f64; SI_SE_MAX_SAMPLES];
    let mut rxw = [0.0f64; SI_SE_MAX_SAMPLES];
    let mut ctle = [0.0f64; SI_SE_MAX_SAMPLES];

    for k in 0..spui_u {
        inp[lead_ui * spui_u + k] = 1.0; // isolated +1 single-bit pulse
    }

    si_channel_reset_lane(&mut sn.chan, lane);
    si_eq_reset_lane(&mut sn.eq, lane);

    let ffe_on = si_tx_ffe_active(&sn.eq, lane);
    if ffe_on {
        si_tx_ffe_apply(&mut sn.eq, &inp, nsamp, &mut ffe, lane, spui);
    }
    let src: &[f64] = if ffe_on { &ffe } else { &inp };
    if si_channel_active(&sn.chan) {
        si_channel_apply(&mut sn.chan, src, nsamp, &mut rxw, lane);
    } else {
        rxw[..nsamp].copy_from_slice(&src[..nsamp]);
    }
    let ctle_on = si_ctle_active(&sn.eq, lane);
    if ctle_on {
        si_ctle_apply(&mut sn.eq, &rxw, nsamp, &mut ctle, lane);
    }
    let p: &[f64] = if ctle_on { &ctle } else { &rxw };

    wave[..nsamp].copy_from_slice(&p[..nsamp]);

    si_channel_reset_lane(&mut sn.chan, lane);
    si_eq_reset_lane(&mut sn.eq, lane);

    (nsamp, total_ui)
}

// C: si_stateye.c:se_build_isi_pmf
/// Build the discrete ISI PMF (excluding the main cursor) on a fixed voltage grid by convolving each non-main cursor's
/// two-impulse PMF `{0.5@+p, 0.5@-p}`. Returns the active bin range `(lo, hi)`; bin `i` has ISI voltage `(i-centre)*dv`.
fn se_build_isi_pmf(cursors: &[f64], ncur: usize, cursor_idx: usize, dv: f64, bins: usize, pmf: &mut [f64]) -> (usize, usize) {
    let centre = bins / 2;
    pmf[..bins].fill(0.0);
    pmf[centre] = 1.0;
    let mut lo = centre as i32;
    let mut hi = centre as i32;
    let bins_i = bins as i32;

    let mut tmp = [0.0f64; SI_SE_PMF_BINS];
    for u in 0..ncur {
        if u == cursor_idx {
            continue;
        }
        let shift = libm::lround(cursors[u] / dv) as i32;
        if shift == 0 {
            continue; // sub-bin cursor: negligible
        }
        let s = if shift < 0 { shift.wrapping_neg() } else { shift }; // PMF is symmetric in +/-p

        let mut nlo = lo.wrapping_sub(s);
        if nlo < 0 {
            nlo = 0;
        }
        let mut nhi = hi.wrapping_add(s);
        if nhi > bins_i - 1 {
            nhi = bins_i - 1;
        }

        // Out-of-place shift-and-add (read old, write new) over the new span.
        for i in nlo..=nhi {
            tmp[i as usize] = 0.0;
        }
        for i in lo..=hi {
            let w = pmf[i as usize] * 0.5;
            if w == 0.0 {
                continue;
            }
            let mut a = i + s;
            if a > bins_i - 1 {
                a = bins_i - 1;
            }
            let mut b = i - s;
            if b < 0 {
                b = 0;
            }
            tmp[a as usize] += w;
            tmp[b as usize] += w;
        }
        for i in nlo..=nhi {
            pmf[i as usize] = tmp[i as usize];
        }
        lo = nlo;
        hi = nhi;
    }

    (lo as usize, hi as usize)
}

// C: si_stateye.c:se_cdf_at
/// CDF of the received voltage given a +1 was sent, at threshold `v`: `CDF_+(v) = sum_i pmf[i]*0.5*erfc((a + isi_i -
/// v)/(sigma*rt2))`, monotonically increasing in `v`.
fn se_cdf_at(a: f64, v: f64, sigma: f64, pmf: &[f64], lo: usize, hi: usize, centre: usize, dv: f64) -> f64 {
    let s2 = (if sigma > 1.0e-12 { sigma } else { 1.0e-12 }) * M_SQRT2;
    let mut acc = 0.0f64;
    for i in lo..=hi {
        let w = pmf[i];
        if w == 0.0 {
            continue;
        }
        let isi = (i as i64 - centre as i64) as f64 * dv;
        acc += w * 0.5 * libm::erfc((a + isi - v) / s2);
    }
    acc
}

// C: si_stateye.c:SiStatEye
/// Phase H: statistical eye of the configured channel. Returns the signed single-sided eye height (V) at `target_ber`
/// (a `target_ber` outside (0, 0.5) means `SI_SE_TARGET_BER`); `out` receives the bathtub, contour and the summary.
pub fn si_stat_eye(
    sn: &mut SiNodeState,
    lane: usize,
    target_ber: f64,
    apply_eq: bool,
    out: Option<&mut SiStatEyeResult>,
) -> f64 {
    let mut out = out;
    if let Some(o) = out.as_deref_mut() {
        *o = SiStatEyeResult::default();
    }
    if !se_idx_ok(sn, lane) {
        return 0.0;
    }

    let prm = si_get_params(sn);
    let mut spui = prm.samples_per_ui;
    if spui < 1 || spui > SI_DEFAULT_SAMPLES_PER_UI {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    let spui_u = spui as usize;
    let sigma = if prm.noise_rms_v > 0.0 { prm.noise_rms_v } else { 0.0 };
    let mut target_ber = target_ber;
    if target_ber <= 0.0 || target_ber >= 0.5 {
        target_ber = SI_SE_TARGET_BER;
    }

    // --- Equalizer state for this measurement ---
    let mut eq_dfe = 0.0f64;
    if apply_eq {
        let (_, _cm1, d) = si_eq_optimize(sn, lane);
        eq_dfe = d;
    } else {
        let zero = 0.0f64;
        si_tx_ffe_set_coeffs(&mut sn.eq, lane, 0.0, 1.0, 0.0);
        si_ctle_set_peaking(&mut sn.eq, lane, 0.0);
        si_dfe_set_taps(&mut sn.eq, lane, 0, Some(&[zero]));
    }

    // --- Pulse response ---
    let mut wave = [0.0f64; SI_SE_MAX_SAMPLES];
    let (_nsamp, total_ui) = se_capture_pulse(sn, lane, spui, &mut wave);

    // Main-cursor UI = the UI holding the global peak |sample| (fixed across phases so the same UI is "main" at every
    // sampling phase).
    let mut cursor_ui = 0usize;
    let mut gmax = -1.0f64;
    for u in 0..total_ui {
        for ph in 0..spui_u {
            let v = wave[u * spui_u + ph].abs();
            if v > gmax {
                gmax = v;
                cursor_ui = u;
            }
        }
    }

    // Grid: range = max over phases of sum|non-main cursors|.
    let mut max_isi = 0.0f64;
    for ph in 0..spui_u {
        let mut s = 0.0f64;
        for u in 0..total_ui {
            if u == cursor_ui {
                continue;
            }
            s += wave[u * spui_u + ph].abs();
        }
        if s > max_isi {
            max_isi = s;
        }
    }
    let bins = SI_SE_PMF_BINS;
    let centre = bins / 2;
    let range = max_isi * 1.02 + 1.0e-6;
    let dv = range / centre as f64; // half-grid spans [-range,+range]

    let mut pmf = [0.0f64; SI_SE_PMF_BINS];
    let mut cursors = [0.0f64; SI_SE_MAX_CURSORS];

    let centre_phase = spui_u / 2;
    let mut best_phase = centre_phase;
    let mut best_quant = -1.0e30f64;
    let mut best_a = 0.0f64;
    let mut best_sum_isi = 0.0f64;
    let mut ber_centre = 1.0f64;
    let mut open_phases = 0i32;

    for ph in 0..spui_u {
        let a = wave[cursor_ui * spui_u + ph];
        let sgn = if a >= 0.0 { 1.0 } else { -1.0 };

        // Cursors at this phase, sign-normalised so the main rail is +.
        let mut sum_isi = 0.0f64;
        for u in 0..total_ui {
            cursors[u] = sgn * wave[u * spui_u + ph];
            if u != cursor_ui {
                sum_isi += cursors[u].abs();
            }
        }
        let am = cursors[cursor_ui]; // == |a|

        // Behavioural DFE: cancel the dominant (1st) post-cursor.
        if apply_eq && eq_dfe > 0.0 && (cursor_ui + 1) < total_ui {
            cursors[cursor_ui + 1] -= eq_dfe;
        }

        let (lo, hi) = se_build_isi_pmf(&cursors, total_ui, cursor_ui, dv, bins, &mut pmf);

        // Bathtub: BER at threshold 0.
        let mut ber0 = se_cdf_at(am, 0.0, sigma, &pmf, lo, hi, centre, dv);
        if ber0 < 0.0 {
            ber0 = 0.0;
        }
        if ber0 > 1.0 {
            ber0 = 1.0;
        }

        // Contour: inner-edge voltage where CDF_+(v) = targetBer (bisection).
        let w14 = 14.0 * (if sigma > 1e-12 { sigma } else { dv });
        let mut vlo = -(am + sum_isi) - w14 - 0.01;
        let mut vhi = (am + sum_isi) + w14 + 0.01;
        for _ in 0..100 {
            let vm = 0.5 * (vlo + vhi);
            let c = se_cdf_at(am, vm, sigma, &pmf, lo, hi, centre, dv);
            if c < target_ber {
                vlo = vm;
            } else {
                vhi = vm;
            }
        }
        let vquant = 0.5 * (vlo + vhi); // single-sided inner edge

        if let Some(o) = out.as_deref_mut() {
            if ph < SI_SE_MAX_PHASE {
                o.bathtub[ph] = ber0;
                o.contour_hi[ph] = vquant;
                o.phase_ui[ph] = ph as f64 / spui as f64;
            }
        }
        if vquant > 0.0 {
            open_phases += 1;
        }
        if vquant > best_quant {
            best_quant = vquant;
            best_phase = ph;
            best_a = am;
            best_sum_isi = sum_isi;
        }
        if ph == centre_phase {
            ber_centre = ber0;
        }
    }

    let eye_height = best_quant; // signed (may be <0)
    let eye_width = open_phases as f64 / spui as f64;

    if let Some(o) = out {
        o.spui = spui;
        o.nphase = spui;
        o.apply_eq = apply_eq;
        o.target_ber = target_ber;
        o.ncursors = total_ui as i32;
        o.cursor_ui = cursor_ui as i32;
        o.best_phase = best_phase as i32;
        o.centre_phase = centre_phase as i32;
        o.a_signal = best_a;
        o.sum_isi_abs = best_sum_isi;
        o.eye_height_ber = eye_height;
        o.eye_width_ber = eye_width;
        o.ber_at_centre = ber_centre;
    }
    eye_height
}

// C: si_stateye.c:SiJitterGenerate
/// Phase I: generate `n` jitter samples `out[i] = dj_sign * dj_pk + rj` (DJ sign alternates every UI, matching `codec_si`;
/// RJ is a per-UI Gaussian from a xorshift32 stream seeded with `seed`, 1 if zero).
pub fn si_jitter_generate(dj_pk_ui: f64, rj_rms_ui: f64, n: i32, seed: u32, out: &mut [f64]) {
    if n <= 0 {
        return;
    }
    let mut st: u32 = if seed != 0 { seed } else { 1 };
    for i in 0..n as usize {
        // Matches codec_si: DJ sign alternates every UI; RJ is a per-UI Gaussian.
        let dj_sign = if i & 1 != 0 { 1.0 } else { -1.0 };
        let rj = if rj_rms_ui > 0.0 { rj_rms_ui * si_noise_gaussian(&mut st) } else { 0.0 };
        out[i] = dj_sign * dj_pk_ui + rj;
    }
}

// C: si_stateye.c:se_linfit
/// Linear least-squares fit `y = m*x + b` over `k` points; returns `(slope, intercept)`.
fn se_linfit(x: &[f64], y: &[f64], k: usize) -> (f64, f64) {
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for i in 0..k {
        sx += x[i];
        sy += y[i];
        sxx += x[i] * x[i];
        sxy += x[i] * y[i];
    }
    let denom = k as f64 * sxx - sx * sx;
    if denom.abs() < 1e-30 {
        return (0.0, 0.0);
    }
    let slope = (k as f64 * sxy - sx * sy) / denom;
    let intercept = (sy - slope * sx) / k as f64;
    (slope, intercept)
}

// C: si_stateye.c:SiJitterDecompose
/// Phase I: dual-Dirac jitter decomposition of `samples[..n]` (tail-fit of the empirical histogram in the Q-scale); returns
/// the total jitter at `target_ber` (UI) and fills `out`. 0 for `n <= 16`.
pub fn si_jitter_decompose(samples: &[f64], n: i32, target_ber: f64, out: Option<&mut SiJitterResult>) -> f64 {
    const NB: usize = 2048;
    let mut out = out;
    if let Some(o) = out.as_deref_mut() {
        *o = SiJitterResult::default();
    }
    if n <= 16 || n as usize > samples.len() {
        return 0.0;
    }
    let nu = n as usize;
    let mut target_ber = target_ber;
    if target_ber <= 0.0 || target_ber >= 0.5 {
        target_ber = SI_SE_TARGET_BER;
    }

    // Span of the sequence.
    let mut tmin = samples[0];
    let mut tmax = samples[0];
    for i in 1..nu {
        if samples[i] < tmin {
            tmin = samples[i];
        }
        if samples[i] > tmax {
            tmax = samples[i];
        }
    }
    let mut span = tmax - tmin;
    if span <= 0.0 {
        span = 1.0;
    }

    // Histogram -> empirical tail probabilities.
    let mut hist = [0i64; NB];
    let lo = tmin - 0.05 * span;
    let hi_v = tmax + 0.05 * span;
    let binw = (hi_v - lo) / NB as f64;
    for i in 0..nu {
        let mut b = ((samples[i] - lo) / binw) as i32;
        if b < 0 {
            b = 0;
        }
        if b >= NB as i32 {
            b = NB as i32 - 1;
        }
        hist[b as usize] += 1;
    }

    // Tail-fit window (in BER): reliable with finite N, away from the bimodal core. We fit where the tail probability is
    // between these bounds.
    let ber_hi = 0.05; // inner edge of the fit window
    let mut ber_lo = 5.0 / n as f64; // a few counts => statistically meaningful
    if ber_lo < 1e-6 {
        ber_lo = 1e-6;
    }
    if ber_lo >= ber_hi {
        ber_lo = ber_hi * 0.1;
    }

    // Right tail: P(t > edge) = sum of hist above the edge / n. Walk down from the top accumulating, collect (Q, t) points
    // where berLo <= P <= berHi.
    let mut x_r = [0.0f64; NB];
    let mut y_r = [0.0f64; NB];
    let mut k_r = 0usize;
    let mut cum = 0i64;
    for b in (0..NB).rev() {
        let t_edge = lo + (b as f64 + 1.0) * binw; // upper edge of bin b
        let p = cum as f64 / n as f64; // P(t > tEdge)
        if p >= ber_lo && p <= ber_hi && k_r < NB {
            x_r[k_r] = si_q_from_ber(p); // Q = (t-mu)/sigma
            y_r[k_r] = t_edge; // t = mu + sigma*Q
            k_r += 1;
        }
        cum += hist[b];
    }

    // Left tail: P(t < edge), walk up from the bottom.
    let mut x_l = [0.0f64; NB];
    let mut y_l = [0.0f64; NB];
    let mut k_l = 0usize;
    cum = 0;
    for b in 0..NB {
        let t_edge = lo + b as f64 * binw; // lower edge of bin b
        let p = cum as f64 / n as f64; // P(t < tEdge)
        if p >= ber_lo && p <= ber_hi && k_l < NB {
            x_l[k_l] = si_q_from_ber(p); // Q (positive into the tail)
            y_l[k_l] = t_edge; // t = mu - sigma*Q
            k_l += 1;
        }
        cum += hist[b];
    }

    // Right tail: t = mu_R + sigma_R * Q  => slope = sigma_R, intercept = mu_R.
    // Left  tail: t = mu_L - sigma_L * Q  => slope = -sigma_L, intercept = mu_L.
    let (slope_r, mu_r) = se_linfit(&x_r, &y_r, k_r);
    let (slope_l, mu_l) = se_linfit(&x_l, &y_l, k_l);

    let sigma_r = slope_r.abs();
    let sigma_l = slope_l.abs();
    let rj = 0.5 * (sigma_r + sigma_l);
    let mut dj = mu_r - mu_l; // (DJ/2) - (-DJ/2) = DJ pk-pk
    if dj < 0.0 {
        dj = 0.0;
    }

    let q = si_q_from_ber(target_ber);
    let tj = dj + 2.0 * q * rj;

    if let Some(o) = out {
        o.nsamples = n;
        o.target_ber = target_ber;
        o.q_target = q;
        o.rj_sigma_ui = rj;
        o.dj_pk_pk_ui = dj;
        o.tj_at_ber_ui = tj;
        o.sigma_left_ui = sigma_l;
        o.sigma_right_ui = sigma_r;
    }
    tj
}

// C: si_stateye.c:se_cdr_mag
/// Phase J: 2nd-order type-II PLL, `H(jx) = (1 + j*2*zeta*x) / ((1 - x^2) + j*2*zeta*x)`, `x = f/fn`;
/// `E(jx) = 1 - H(jx) = (-x^2) / ((1 - x^2) + j*2*zeta*x)`. Returns `(|H|, |E|)`.
fn se_cdr_mag(p: &SiCdrParams, f_hz: f64) -> (f64, f64) {
    let fnn = if p.fn_hz > 0.0 { p.fn_hz } else { 1.0 };
    let z = if p.zeta > 0.0 { p.zeta } else { 0.707 };
    let x = f_hz / fnn;

    let re_d = 1.0 - x * x; // real(denominator)
    let im_d = 2.0 * z * x; // imag(denominator)
    let mut den = re_d * re_d + im_d * im_d;
    if den < 1e-300 {
        den = 1e-300;
    }

    // |H|^2 = (1 + (2 z x)^2) / den
    let num_h = 1.0 + (2.0 * z * x) * (2.0 * z * x);
    let mag_h = (num_h / den).sqrt();

    // |E| = x^2 / sqrt(den)
    let mag_e = (x * x) / den.sqrt();
    (mag_h, mag_e)
}

// C: si_stateye.c:SiCdrJitterTransfer
/// CDR jitter transfer `|H(f)|`.
pub fn si_cdr_jitter_transfer(p: &SiCdrParams, f_hz: f64) -> f64 {
    se_cdr_mag(p, f_hz).0
}

// C: si_stateye.c:SiCdrJitterError
/// CDR jitter error transfer `|E(f)| = |1 - H(f)|`.
pub fn si_cdr_jitter_error(p: &SiCdrParams, f_hz: f64) -> f64 {
    se_cdr_mag(p, f_hz).1
}

// C: si_stateye.c:SiCdr3dBHz
/// The -3 dB frequency of the jitter transfer (bracketed on a log sweep, then bisected); `fn*1e3` if it never crosses.
pub fn si_cdr_3db_hz(p: &SiCdrParams) -> f64 {
    let fnn = if p.fn_hz > 0.0 { p.fn_hz } else { 1.0 };
    let target = 1.0 / M_SQRT2; // -3 dB
    // |H| starts >= 1 (peaking) at DC and falls monotonically far out; bracket the crossing on a log sweep, then bisect.
    let mut flo = fnn * 1e-3;
    let mut fhi = fnn * 1e3;
    let hhi = si_cdr_jitter_transfer(p, fhi);
    if hhi > target {
        return fhi; // never crosses in range
    }
    for _ in 0..200 {
        let fm = (flo * fhi).sqrt(); // geometric midpoint
        let hm = si_cdr_jitter_transfer(p, fm);
        if hm > target {
            flo = fm;
        } else {
            fhi = fm;
        }
    }
    (flo * fhi).sqrt()
}

// C: si_stateye.c:SiCdrResidualUi
/// Residual (untracked) jitter for an applied sinusoidal jitter amplitude: `applied * |E(f)|`.
pub fn si_cdr_residual_ui(p: &SiCdrParams, f_hz: f64, applied_ui: f64) -> f64 {
    applied_ui * si_cdr_jitter_error(p, f_hz)
}

// C: si_stateye.c:SiCdrJtolUi
/// Jitter tolerance at a frequency: `budget / |E(f)|` (`|E|` floored at 1e-12).
pub fn si_cdr_jtol_ui(p: &SiCdrParams, f_hz: f64, budget_ui: f64) -> f64 {
    let mut e = si_cdr_jitter_error(p, f_hz);
    if e < 1e-12 {
        e = 1e-12;
    }
    budget_ui / e
}

// C: si_stateye.c:SiCdrJtolPass
/// True if the residual jitter for `applied_ui` stays within `budget_ui`.
pub fn si_cdr_jtol_pass(p: &SiCdrParams, f_hz: f64, applied_ui: f64, budget_ui: f64) -> bool {
    si_cdr_residual_ui(p, f_hz, applied_ui) <= budget_ui
}
