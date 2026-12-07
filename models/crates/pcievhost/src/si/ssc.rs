// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_ssc.c/.h. Port: group A5 (PORTING.md).
//!
//! Spread-spectrum clocking (SSC) and SRIS jitter budget model on top of the CDR jitter-transfer functions of
//! `si::stateye`: the SSC modulation is a phase excursion at the modulation frequency, partly tracked by the CDR loop; the
//! untracked fraction `|E(fm)|` is the residual jitter.

use crate::libm;

use super::stateye::{si_cdr_jitter_error, si_cdr_residual_ui, SiCdrParams};

/// Typical peak down-spread depth (%).
pub const SI_SSC_DEPTH_PCT: f64 = 0.5;
/// Typical SSC modulation frequency (Hz).
pub const SI_SSC_MOD_FREQ_HZ: f64 = 31500.0;

// C: si_ssc.c:SiSscFreqDeviation
/// Fractional frequency deviation of a triangular down-spread SSC profile at time `t` (seconds): `0 .. -depth`.
pub fn si_ssc_freq_deviation(depth_pct: f64, mod_freq_hz: f64, t: f64) -> f64 {
    let d = depth_pct / 100.0;
    let mut ph = libm::fmod(t * mod_freq_hz, 1.0);
    if ph < 0.0 {
        ph += 1.0;
    }
    // triangular ramp 0 -> 1 -> 0 across the period
    let tri = if ph < 0.5 { 2.0 * ph } else { 2.0 * (1.0 - ph) };
    -d * tri // down-spread: 0 .. -d
}

// C: si_ssc.c:SiSscPhaseAmplitudeUi
/// Peak SSC phase excursion in UI at `baud_hz`.
pub fn si_ssc_phase_amplitude_ui(depth_pct: f64, mod_freq_hz: f64, baud_hz: f64) -> f64 {
    let d = depth_pct / 100.0;
    d * baud_hz / (4.0 * mod_freq_hz)
}

// C: si_ssc.c:SiSscUntrackedFraction
/// Fraction of the SSC phase the CDR does not track: `|E(fm)| = |1 - H(fm)|`.
pub fn si_ssc_untracked_fraction(cdr: &SiCdrParams, mod_freq_hz: f64) -> f64 {
    si_cdr_jitter_error(cdr, mod_freq_hz)
}

// C: si_ssc.c:SiSscResidualUi
/// Residual SSC jitter (UI) after the CDR.
pub fn si_ssc_residual_ui(cdr: &SiCdrParams, depth_pct: f64, mod_freq_hz: f64, baud_hz: f64) -> f64 {
    let amp = si_ssc_phase_amplitude_ui(depth_pct, mod_freq_hz, baud_hz);
    si_cdr_residual_ui(cdr, mod_freq_hz, amp)
}

// C: si_ssc.c:SiSrisStaticResidualUi
/// Residual phase error of a static ppm offset (SRIS). A static ppm offset is a DC frequency error; for a type-2 (2nd-order)
/// loop `|E(f)| -> 0` as `f -> 0`, so the steady-state phase error vanishes. Evaluated very near DC (1 Hz) with a 1 UI
/// notional excitation.
pub fn si_sris_static_residual_ui(cdr: &SiCdrParams) -> f64 {
    si_cdr_residual_ui(cdr, 1.0, 1.0)
}
