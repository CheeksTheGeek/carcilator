// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_channel.c/.h. Port: group A4 (PORTING.md).
//!
//! Phase B lossy-line channel of the SI substrate. Insertion loss in dB is
//! `IL(f) = L * (w_s*sqrt(f/fN) + w_d*(f/fN))` (skin + dielectric, `w_s + w_d = 1`), the magnitude is
//! `|H(f)| = 10^(-IL/20)`, and a zero-phase linear FIR is synthesised by inverse DFT centred at `N/2` (an integer-UI bulk
//! delay), normalised to unity DC gain. Loss 0 is the identity (one unit tap). Convolution carries per-lane history so ISI
//! spans symbol boundaries. The per-node state is `SiChan` (one impulse response shared by the lanes, one history per
//! lane), held by `codec_si::SiNodeState::chan`.

#![allow(clippy::needless_range_loop, clippy::neg_cmp_op_on_partial_ord)]

use crate::libm;

use super::codec_si::{SI_DEFAULT_SAMPLES_PER_UI, SI_MAX_LANES};

/// Default span (in UI) of the synthesized FIR impulse response.
pub const SI_CH_DEFAULT_SPAN_UI: usize = 8;
/// Maximum FIR length = max span (UI) * max oversample factor.
pub const SI_CH_MAX_TAPS: usize = SI_CH_DEFAULT_SPAN_UI * SI_DEFAULT_SAMPLES_PER_UI as usize;
/// Skin weight of the insertion loss (PCB channels are skin-dominant).
pub const SI_CH_SKIN_WEIGHT: f64 = 0.60;
/// Dielectric weight of the insertion loss (`SI_CH_SKIN_WEIGHT + SI_CH_DIEL_WEIGHT == 1`).
pub const SI_CH_DIEL_WEIGHT: f64 = 0.40;

const M_PI: f64 = std::f64::consts::PI;

/// C `SiChannel_t`: per-node channel (impulse response shared by all lanes, per-lane convolution history ring).
#[derive(Clone, Debug)]
pub struct SiChan {
    /// Active FIR length (1 => identity).
    pub taps: usize,
    /// Impulse response.
    pub h: [f64; SI_CH_MAX_TAPS],
    /// sum(h) before the final normalise (~1).
    pub dc_gain: f64,
    /// Per-lane input history, `hist[lane][0]` the most recent past sample.
    pub hist: [[f64; SI_CH_MAX_TAPS]; SI_MAX_LANES],
    /// Samples of memory, `taps - 1`.
    pub hist_len: usize,
}

impl Default for SiChan {
    /// All zero, as the C static before `SiChannelInit` (`taps == 0`, so the channel reads as inactive).
    fn default() -> Self {
        SiChan { taps: 0, h: [0.0; SI_CH_MAX_TAPS], dc_gain: 0.0, hist: [[0.0; SI_CH_MAX_TAPS]; SI_MAX_LANES], hist_len: 0 }
    }
}

// C: si_channel.c:SiChannelInit
/// Build the channel impulse response from the loss knob and the oversample factor and clear all per-lane history.
/// `loss_at_nyquist_db <= 0` gives the identity channel (single unit tap, no ISI).
pub fn si_channel_init(c: &mut SiChan, loss_at_nyquist_db: f64, samples_per_ui: i32) {
    let mut spui = samples_per_ui;
    if !(1..=SI_DEFAULT_SAMPLES_PER_UI).contains(&spui) {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }

    // Identity channel (no loss): a single unit tap, no delay, no ISI.
    if loss_at_nyquist_db <= 0.0 {
        c.taps = 1;
        c.hist_len = 0;
        c.dc_gain = 1.0;
        c.h[0] = 1.0;
        c.hist = [[0.0; SI_CH_MAX_TAPS]; SI_MAX_LANES];
        return;
    }

    let span_ui = SI_CH_DEFAULT_SPAN_UI;
    let mut n = span_ui * spui as usize;
    if n > SI_CH_MAX_TAPS {
        n = SI_CH_MAX_TAPS;
    }
    // Force N even so N/2 is an integer (centred main cursor).
    if n & 1 != 0 {
        n -= 1;
    }

    // Magnitude response on the half-spectrum k = 0..N/2. f_k (cycles/UI) = k / spanUi; signalling Nyquist fN = 0.5
    // cycles/UI, so the normalised frequency f_k / fN = 2*k/spanUi.
    let mut mag = [0.0f64; SI_CH_MAX_TAPS / 2 + 1];
    for (k, m) in mag.iter_mut().enumerate().take(n / 2 + 1) {
        let fnorm = (2.0 * k as f64) / span_ui as f64; // f_k / fN
        let il_db = loss_at_nyquist_db * (SI_CH_SKIN_WEIGHT * fnorm.sqrt() + SI_CH_DIEL_WEIGHT * fnorm);
        *m = libm::pow(10.0, -il_db / 20.0);
    }

    // Inverse DFT of the (Hermitian) magnitude, zero phase, centred at N/2. Real because the spectrum is symmetric.
    let mut sum = 0.0f64;
    for i in 0..n {
        let m = i as i64 - (n / 2) as i64;
        let mut acc = 0.0f64;
        for k in 0..n {
            let mk = if k <= n / 2 { mag[k] } else { mag[n - k] }; // mirror
            acc += mk * libm::cos((2.0 * M_PI * k as f64 * m as f64) / n as f64);
        }
        c.h[i] = acc / n as f64;
        sum += c.h[i];
    }

    // Record the raw DC gain (diagnostic), then normalise sum(h) = 1.
    c.dc_gain = sum;
    if sum.abs() > 1e-12 {
        for i in 0..n {
            c.h[i] /= sum;
        }
    }

    c.taps = n;
    c.hist_len = n - 1;
    c.hist = [[0.0; SI_CH_MAX_TAPS]; SI_MAX_LANES];
}

// C: si_channel.c:SiChannelApply
/// Convolve one symbol's oversampled waveform `tx_wave[..nsamples]` with `h[n]` into `rx_wave`, carrying per-lane history
/// so ISI spans symbol boundaries: `rx[i] = sum_{j<taps} h[j] * x[i-j]`, with `x[<0]` the previous symbol's tail. Afterwards
/// the lane history holds the newest `taps-1` input samples (index 0 the most recent).
pub fn si_channel_apply(c: &mut SiChan, tx_wave: &[f64], nsamples: usize, rx_wave: &mut [f64], lane: usize) {
    if lane >= SI_MAX_LANES || nsamples == 0 {
        return;
    }

    // Identity fast-path.
    if c.taps <= 1 {
        rx_wave[..nsamples].copy_from_slice(&tx_wave[..nsamples]);
        return;
    }

    let taps = c.taps;
    let hl = c.hist_len; // = taps - 1
    let h = &c.h;
    let hist = &mut c.hist[lane];

    // ext = [hist[H-1], ..., hist[0], tx[0], ..., tx[n-1]]: input sample idx (C: idx = i - j, negative = carried history
    // hist[(-idx)-1]) lives at ext[H + idx], which removes the C's per-term branch without changing any term.
    let h = &h[..taps];
    let mut ext = vec![0.0f64; hl + nsamples];
    {
        for m in 0..hl {
            ext[m] = hist[hl - 1 - m];
        }
        ext[hl..].copy_from_slice(&tx_wave[..nsamples]);
        let ext = &ext[..];

        // Each output is the C's sum, j ascending, one term at a time (bit-exact: no reassociation, no fused multiply-add);
        // BLOCK outputs are computed side by side so their independent add chains overlap (the C, built -O2, gets the same
        // effect from gcc vectorising across i). rx[i] = sum_j h[j] * ext[H + i - j].
        const BLOCK: usize = 16;
        let mut i = 0;
        while i + BLOCK <= nsamples {
            let mut acc = [0.0f64; BLOCK];
            for (j, &hj) in h.iter().enumerate() {
                let base = hl + i - j; // ext index of output i's term j
                let xs = &ext[base..base + BLOCK];
                for k in 0..BLOCK {
                    acc[k] += hj * xs[k];
                }
            }
            rx_wave[i..i + BLOCK].copy_from_slice(&acc);
            i += BLOCK;
        }
        while i < nsamples {
            let mut acc = 0.0f64;
            for (j, &hj) in h.iter().enumerate() {
                acc += hj * ext[hl + i - j];
            }
            rx_wave[i] = acc;
            i += 1;
        }
    }

    // Update history: the newest (taps-1) input samples, hist[0] = most recent. In place and in C's order (a short symbol
    // pulls from the already updated older entries).
    for k in 0..hl {
        let idx = nsamples as i64 - 1 - k as i64;
        hist[k] = if idx >= 0 { tx_wave[idx as usize] } else { hist[((-idx) - 1) as usize] };
    }
}

// C: si_channel.c:SiChannelResetLane
/// Reset one lane's convolution history (framing-token lane reset).
pub fn si_channel_reset_lane(c: &mut SiChan, lane: usize) {
    if lane >= SI_MAX_LANES {
        return;
    }
    c.hist[lane] = [0.0; SI_CH_MAX_TAPS];
}

// C: si_channel.c:SiChannelActive
/// True if the node has a real (lossy) channel configured (loss > 0).
pub fn si_channel_active(c: &SiChan) -> bool {
    c.taps > 1
}

// C: si_channel.c:SiChannelDelaySamples
/// Bulk (group) delay of the channel in whole samples: the linear-phase FIR's main cursor sits at `taps/2`; identity is 0.
pub fn si_channel_delay_samples(c: &SiChan) -> i32 {
    if c.taps > 1 { (c.taps / 2) as i32 } else { 0 }
}

// C: si_channel.c:SiChannelTaps
/// Number of FIR taps (1 for the identity channel, 0 before init).
pub fn si_channel_taps(c: &SiChan) -> i32 {
    c.taps as i32
}

// C: si_channel.c:SiChannelTap
/// One impulse-response tap, 0.0 out of range.
pub fn si_channel_tap(c: &SiChan, idx: i32) -> f64 {
    if idx < 0 || idx as usize >= c.taps {
        return 0.0;
    }
    c.h[idx as usize]
}

// C: si_channel.c:SiChannelDcGain
/// The realised DC gain: the sum of the taps (~1.0 after normalisation).
pub fn si_channel_dc_gain(c: &SiChan) -> f64 {
    let mut s = 0.0f64;
    for i in 0..c.taps {
        s += c.h[i];
    }
    s
}
