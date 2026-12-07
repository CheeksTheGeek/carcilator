// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_com.c/.h. Port: group A5 (PORTING.md).
//!
//! Phase G Channel Operating Margin (COM), self-consistent (not the spec's reference-receiver COM).
//!
//! 1. PULSE RESPONSE. An isolated single-bit pulse is pushed through the existing channel (optionally pre-filtered by the
//!    converged TX-FFE and post-filtered by the RX-CTLE) and sampled once per UI at the phase that maximises the main
//!    cursor, giving the per-UI cursors `p[k]`.
//! 2. SIGNAL. `A_s = p[cursor]`, `cursor = argmax_k |p[k]|`.
//! 3. EQUALIZER (`apply_eq`). The converged RX-DFE cancels the dominant 1st post-cursor: `p[cursor+1] -= sign(A_s) * dfe_tap`.
//! 4. INTERFERENCE. Treating the data in the non-cursor UIs as independent +/-1, `sigma_isi = sqrt(sum_{k!=cursor} p[k]^2)`,
//!    combined in quadrature with the Gaussian noise floor and a crosstalk allowance (0 here).
//! 5. COM. `COM(dB) = 20*log10(|A_s| / (Q_target * sigma_n))`, `Q_target = 7.0345` for BER 1e-12; an interference-free
//!    channel returns the `SI_COM_IDEAL_DB` cap.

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

/// UI of post-cursor tail captured beyond the channel span.
pub const SI_COM_EXTRA_UI: usize = 4;
/// Maximum cursors captured per UI.
pub const SI_COM_MAX_CURSORS: usize = SI_CH_DEFAULT_SPAN_UI + SI_COM_EXTRA_UI;
/// Maximum oversampled pulse-response length.
pub const SI_COM_MAX_SAMPLES: usize = SI_COM_MAX_CURSORS * SI_DEFAULT_SAMPLES_PER_UI as usize;
/// PCIe target BER.
pub const SI_COM_TARGET_BER: f64 = 1.0e-12;
/// Q (in sigmas) for the target BER of 1e-12.
pub const SI_COM_Q_TARGET: f64 = 7.0345;
/// COM reported for an interference-free channel (and, negated, for a bad lane/node).
pub const SI_COM_IDEAL_DB: f64 = 120.0;

/// C `SiComResult_t`: the COM breakdown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiComResult {
    /// True if the converged EQ was applied.
    pub apply_eq: bool,
    /// Oversample factor used.
    pub spui: i32,
    /// Per-UI cursors captured.
    pub ncursors: i32,
    /// Index of the main cursor in `p`.
    pub cursor_idx: i32,
    /// Per-UI pulse-response cursors (volts).
    pub p: [f64; SI_COM_MAX_CURSORS],
    /// `A_s`: main-cursor amplitude (volts).
    pub a_signal: f64,
    /// Residual-ISI RMS (volts).
    pub sigma_isi: f64,
    /// Gaussian noise RMS (volts) = `noise_rms_v`.
    pub sigma_noise: f64,
    /// Crosstalk allowance (volts, 0).
    pub sigma_xtalk: f64,
    /// `sqrt(isi^2 + noise^2 + xtalk^2)`.
    pub sigma_total: f64,
    /// Q for the target BER.
    pub q_target: f64,
    /// COM result (dB).
    pub com_db: f64,
    /// Converged TX-FFE pre-cursor tap.
    pub eq_cm1: f64,
    /// Converged 1st post-cursor DFE tap.
    pub eq_dfe: f64,
}

// C: si_com.c:com_idx_ok
/// Lane/node index guard.
fn com_idx_ok(sn: &SiNodeState, lane: usize) -> bool {
    sn.node < SI_MAX_NODES && lane < SI_MAX_LANES
}

// C: si_com.c:extract_pulse
/// Extract the per-UI pulse-response cursors of the configured channel, with whatever TX-FFE / CTLE are installed on the
/// lane. Returns `(main-cursor index (argmax|p|), cursor count)` and fills `cursors`. The DFE (non-linear) is not applied
/// here; the caller cancels the dominant post-cursor explicitly from the converged tap.
fn extract_pulse(sn: &mut SiNodeState, lane: usize, spui: i32, cursors: &mut [f64; SI_COM_MAX_CURSORS]) -> (usize, usize) {
    let span_ui = SI_CH_DEFAULT_SPAN_UI;
    let mut total_ui = span_ui + SI_COM_EXTRA_UI;
    let lead_ui = 1usize; // 1 UI of baseline before the pulse
    if total_ui > SI_COM_MAX_CURSORS {
        total_ui = SI_COM_MAX_CURSORS;
    }
    let spui = spui as usize;
    let mut nsamp = total_ui * spui;
    if nsamp > SI_COM_MAX_SAMPLES {
        nsamp = SI_COM_MAX_SAMPLES;
    }

    let mut inp = [0.0f64; SI_COM_MAX_SAMPLES];
    let mut ffe = [0.0f64; SI_COM_MAX_SAMPLES];
    let mut rxw = [0.0f64; SI_COM_MAX_SAMPLES];
    let mut ctle = [0.0f64; SI_COM_MAX_SAMPLES];

    for k in 0..spui {
        inp[lead_ui * spui + k] = 1.0; // isolated +1 single-bit pulse
    }

    // Clean histories so the pulse response is independent of any prior traffic.
    si_channel_reset_lane(&mut sn.chan, lane);
    si_eq_reset_lane(&mut sn.eq, lane);

    // 1) TX-FFE (pre-channel), if installed.
    let ffe_on = si_tx_ffe_active(&sn.eq, lane);
    if ffe_on {
        si_tx_ffe_apply(&mut sn.eq, &inp, nsamp, &mut ffe, lane, spui as i32);
    }
    let src: &[f64] = if ffe_on { &ffe } else { &inp };

    // 2) Channel (the existing lossy line). Identity channel => straight copy.
    if si_channel_active(&sn.chan) {
        si_channel_apply(&mut sn.chan, src, nsamp, &mut rxw, lane);
    } else {
        rxw[..nsamp].copy_from_slice(&src[..nsamp]);
    }

    // 3) RX-CTLE (post-channel linear), if installed.
    let ctle_on = si_ctle_active(&sn.eq, lane);
    if ctle_on {
        si_ctle_apply(&mut sn.eq, &rxw, nsamp, &mut ctle, lane);
    }
    let p: &[f64] = if ctle_on { &ctle } else { &rxw };

    // 4) Sampling-phase selection: the phase whose strongest per-UI sample (the main cursor) is largest in magnitude.
    let mut best_phase = spui / 2;
    let mut best_main = -1.0f64;
    for phase in 0..spui {
        let mut mx = 0.0f64;
        for u in 0..total_ui {
            let v = p[u * spui + phase].abs();
            if v > mx {
                mx = v;
            }
        }
        if mx > best_main {
            best_main = mx;
            best_phase = phase;
        }
    }

    // 5) Collect the per-UI cursors at the chosen phase; find the main cursor.
    let mut cursor_idx = 0usize;
    let mut cmax = -1.0f64;
    for u in 0..total_ui {
        let v = p[u * spui + best_phase];
        cursors[u] = v;
        if v.abs() > cmax {
            cmax = v.abs();
            cursor_idx = u;
        }
    }

    // Tidy: leave the lane histories clean after the measurement.
    si_channel_reset_lane(&mut sn.chan, lane);
    si_eq_reset_lane(&mut sn.eq, lane);

    (cursor_idx, total_ui)
}

// C: si_com.c:SiComComputeEx
/// Full COM (dB) with breakdown in `out`. `apply_eq` converges and installs the equalizer first (Phase D); otherwise every
/// equalizer block is forced to the identity. A bad lane/node returns `-SI_COM_IDEAL_DB`.
pub fn si_com_compute_ex(sn: &mut SiNodeState, lane: usize, apply_eq: bool, out: Option<&mut SiComResult>) -> f64 {
    let mut out = out;
    if let Some(o) = out.as_deref_mut() {
        *o = SiComResult::default();
    }
    if !com_idx_ok(sn, lane) {
        return -SI_COM_IDEAL_DB;
    }

    let prm = si_get_params(sn);
    let mut spui = prm.samples_per_ui;
    if !(1..=SI_DEFAULT_SAMPLES_PER_UI).contains(&spui) {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }

    // --- Equalizer state for this measurement ---
    let mut eq_cm1 = 0.0f64;
    let mut eq_dfe = 0.0f64;
    if apply_eq {
        // Converge the equalizer to maximise the measured eye (Phase D), which also INSTALLS the winning TX-FFE + DFE on the
        // lane.
        let (_, c, d) = si_eq_optimize(sn, lane);
        eq_cm1 = c;
        eq_dfe = d;
    } else {
        // Raw channel: force every equalizer block to the identity.
        let zero = 0.0f64;
        si_tx_ffe_set_coeffs(&mut sn.eq, lane, 0.0, 1.0, 0.0);
        si_ctle_set_peaking(&mut sn.eq, lane, 0.0);
        si_dfe_set_taps(&mut sn.eq, lane, 0, Some(&[zero]));
    }

    // --- Pulse response (TX-FFE + CTLE baked in; DFE applied below) ---
    let mut cursors = [0.0f64; SI_COM_MAX_CURSORS];
    let (cursor_idx, ncur) = extract_pulse(sn, lane, spui, &mut cursors);

    let a_signal = cursors[cursor_idx];

    // DFE cancels the dominant (1st) post-cursor: subtract the converged tap, signed by the main-cursor polarity (the
    // silicon DFE subtracts the sliced decision d=+/-1 weighted by the tap).
    if apply_eq && eq_dfe > 0.0 && (cursor_idx + 1) < ncur {
        let sgn = if a_signal >= 0.0 { 1.0 } else { -1.0 };
        cursors[cursor_idx + 1] -= sgn * eq_dfe;
    }

    // --- Interference (residual ISI variance + noise floor + crosstalk) ---
    let mut isi_var = 0.0f64;
    for u in 0..ncur {
        if u == cursor_idx {
            continue;
        }
        isi_var += cursors[u] * cursors[u];
    }
    let sigma_isi = isi_var.sqrt();
    let sigma_noise = if prm.noise_rms_v > 0.0 { prm.noise_rms_v } else { 0.0 };
    let sigma_xtalk = 0.0f64; // crosstalk allowance: none modelled
    let sigma_tot = (sigma_isi * sigma_isi + sigma_noise * sigma_noise + sigma_xtalk * sigma_xtalk).sqrt();

    // --- COM (dB) ---
    let com_db;
    if sigma_tot <= 1.0e-15 {
        com_db = SI_COM_IDEAL_DB; // interference-free: ratio infinite
    } else {
        let mut ratio = a_signal.abs() / (SI_COM_Q_TARGET * sigma_tot);
        if ratio < 1.0e-12 {
            ratio = 1.0e-12;
        }
        com_db = 20.0 * libm::log10(ratio);
    }

    if let Some(o) = out {
        o.apply_eq = apply_eq;
        o.spui = spui;
        o.ncursors = ncur as i32;
        o.cursor_idx = cursor_idx as i32;
        for u in 0..ncur.min(SI_COM_MAX_CURSORS) {
            o.p[u] = cursors[u];
        }
        o.a_signal = a_signal;
        o.sigma_isi = sigma_isi;
        o.sigma_noise = sigma_noise;
        o.sigma_xtalk = sigma_xtalk;
        o.sigma_total = sigma_tot;
        o.q_target = SI_COM_Q_TARGET;
        o.com_db = com_db;
        o.eq_cm1 = eq_cm1;
        o.eq_dfe = eq_dfe;
    }

    com_db
}

// C: si_com.c:SiComCompute
/// COM (dB) without the breakdown.
pub fn si_com_compute(sn: &mut SiNodeState, lane: usize, apply_eq: bool) -> f64 {
    si_com_compute_ex(sn, lane, apply_eq, None)
}
