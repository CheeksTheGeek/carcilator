// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_pam4.c/.h. Port: group A5 (PORTING.md).
//!
//! Movement III PAM4 PHY. The PAM4 datapath reuses the NRZ DSP chain (TX-FFE, channel, CTLE, Gaussian noise of
//! `si::{eq, channel, noise}`):
//!
//! ```text
//! syms --(Gray map: 2 bits -> {-1,-1/3,+1/3,+1})--> oversample --[TX-FFE]--> [channel] --> [CTLE]
//!      --[+Gaussian noise]--> [local PAM4 DFE] --> fold + slice
//! ```
//!
//! Only the 4-level map, the 3-threshold slicer and the 3-eye/RLM/BER measurement are new. The per-node arrays `SiP4` and
//! `SiP4Node` are [`Pam4NodeState`], held by `SiNodeState::pam4`; the shared channel/EQ banks are `SiNodeState::{chan, eq}`.
//!
//! CONTRACT: the C `node` guard `node < SI_MAX_NODES` becomes `sn.node < SI_MAX_NODES`; a null `syms` of the C API cannot be
//! expressed (`syms` is a slice of at least [`SI_PAM4_BLK_UI`] symbols).

#![allow(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::manual_range_contains,
    clippy::manual_memcpy,
    clippy::manual_clamp,
    clippy::collapsible_if,
    clippy::too_many_arguments
)]

use super::channel::{
    si_channel_active, si_channel_apply, si_channel_delay_samples, si_channel_init, si_channel_reset_lane,
};
use super::codec_si::{SiNodeState, SI_DEFAULT_SAMPLES_PER_UI, SI_MAX_LANES, SI_MAX_NODES, SI_MAX_SAMPLES};
use super::eq::{
    si_ctle_active, si_ctle_apply, si_eq_init, si_eq_reset_lane, si_tx_ffe_active, si_tx_ffe_apply,
};
use super::noise::si_noise_gaussian;

/// Number of PAM4 levels.
pub const SI_PAM4_LEVELS: usize = 4;
/// Number of PAM4 eyes.
pub const SI_PAM4_EYES: usize = 3;
/// Symbols (UI) per PAM4 processing block.
pub const SI_PAM4_BLK_UI: usize = 16;

/// Phase K: the Gray code (ascending-voltage order).
///
/// ```text
/// level index :   0      1      2      3
/// voltage     :  -1    -1/3   +1/3    +1
/// Gray symbol :  00     01     11     10   (decimal 0, 1, 3, 2)
/// ```
///
/// Adjacent voltage levels => adjacent Gray codes => 1-bit difference.
const SI_PAM4_VOLT: [f64; SI_PAM4_LEVELS] = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0];

/// Gray symbol at each ascending-voltage level index.
const SI_PAM4_SYM_AT: [i32; SI_PAM4_LEVELS] = [0, 1, 3, 2];

/// Inverse: ascending-voltage level index for each Gray symbol 0..3.
const SI_PAM4_IDX_OF: [i32; SI_PAM4_LEVELS] = [0, 1, 3, 2];

/// Slicer thresholds (midway between adjacent levels): -2/3, 0, +2/3.
const SI_PAM4_TH_LO: f64 = -2.0 / 3.0;
const SI_PAM4_TH_MID: f64 = 0.0;
const SI_PAM4_TH_HI: f64 = 2.0 / 3.0;

/// C `SiPam4Lane_t`: per-lane PAM4 measurement state.
#[derive(Clone, Copy, Debug, Default)]
pub struct SiPam4Lane {
    /// Per-lane Gaussian-noise PRNG.
    pub rng: u32,
    /// 3-eye fold: per voltage-level envelope across the UI sampling phases (lowest sample of that level).
    pub lev_min: [[f64; SI_DEFAULT_SAMPLES_PER_UI as usize]; SI_PAM4_LEVELS],
    /// Highest sample of that level, per sampling phase.
    pub lev_max: [[f64; SI_DEFAULT_SAMPLES_PER_UI as usize]; SI_PAM4_LEVELS],
    /// Level centroids (RLM): sum of the decision-instant samples per level.
    pub lev_sum: [f64; SI_PAM4_LEVELS],
    /// Number of decision-instant samples per level.
    pub lev_cnt: [i64; SI_PAM4_LEVELS],
    /// Folded samples accumulated.
    pub eye_count: i64,
    /// Delay alignment: previous block's transmitted Gray symbols.
    pub prev_sym: [i32; SI_PAM4_BLK_UI],
    /// Symbols counted.
    pub sym_total: i64,
    /// Symbol errors.
    pub sym_err: i64,
    /// Gray-bit errors.
    pub bit_err: i64,
    /// Local PAM4 DFE: one post-cursor tap.
    pub dfe_tap: f64,
    /// Last decided level voltage.
    pub dfe_prev_level: f64,
}

/// C `SiPam4Node_t`: per-node PAM4 parameters.
#[derive(Clone, Copy, Debug, Default)]
pub struct SiPam4Node {
    /// Oversample factor.
    pub samples_per_ui: i32,
    /// Gaussian voltage-noise RMS.
    pub noise_rms_v: f64,
    /// True once configured.
    pub inited: bool,
}

/// C `SiP4[node][]` and `SiP4Node[node]`: every per-node static of `si_pam4.c`.
#[derive(Clone, Debug, Default)]
pub struct Pam4NodeState {
    /// C `SiP4[node][lane]`.
    pub lanes: [SiPam4Lane; SI_MAX_LANES],
    /// C `SiP4Node[node]`.
    pub node: SiPam4Node,
}

// C: si_pam4.c:SiPam4Map
/// PAM4 voltage of a Gray symbol (low 2 bits).
pub fn si_pam4_map(sym: i32) -> f64 {
    SI_PAM4_VOLT[SI_PAM4_IDX_OF[(sym & 0x3) as usize] as usize]
}

// C: si_pam4.c:SiPam4Slice
/// Three-threshold slicer: a voltage to the Gray symbol of the nearest level.
pub fn si_pam4_slice(v: f64) -> i32 {
    let idx = if v < SI_PAM4_TH_LO {
        0
    } else if v < SI_PAM4_TH_MID {
        1
    } else if v < SI_PAM4_TH_HI {
        2
    } else {
        3
    };
    SI_PAM4_SYM_AT[idx]
}

// C: si_pam4.c:SiPam4LevelIndex
/// Ascending-voltage level index of a Gray symbol.
pub fn si_pam4_level_index(sym: i32) -> i32 {
    SI_PAM4_IDX_OF[(sym & 0x3) as usize]
}

// C: si_pam4.c:SiPam4SymAtLevel
/// Gray symbol at an ascending-voltage level index (clamped to 0..3).
pub fn si_pam4_sym_at_level(idx: i32) -> i32 {
    let mut idx = idx;
    if idx < 0 {
        idx = 0;
    }
    if idx > 3 {
        idx = 3;
    }
    SI_PAM4_SYM_AT[idx as usize]
}

// C: si_pam4.c:si_pam4_node_ok
fn si_pam4_node_ok(sn: &SiNodeState) -> bool {
    sn.node < SI_MAX_NODES
}

// C: si_pam4.c:si_pam4_lane_ok
fn si_pam4_lane_ok(lane: usize) -> bool {
    lane < SI_MAX_LANES
}

// C: si_pam4.c:si_pam4_seed
fn si_pam4_seed(sn: &SiNodeState, lane: usize) -> u32 {
    ((sn.node * SI_MAX_LANES + lane) as u32).wrapping_add(1)
}

// C: si_pam4.c:si_pam4_reset_lane_internal
fn si_pam4_reset_lane_internal(sn: &mut SiNodeState, lane: usize) {
    let seed = si_pam4_seed(sn, lane);
    let s = &mut sn.pam4.lanes[lane];

    s.rng = seed;

    for l in 0..SI_PAM4_LEVELS {
        for k in 0..SI_DEFAULT_SAMPLES_PER_UI as usize {
            s.lev_min[l][k] = 1.0e30;
            s.lev_max[l][k] = -1.0e30;
        }
        s.lev_sum[l] = 0.0;
        s.lev_cnt[l] = 0;
    }
    s.eye_count = 0;

    // Assume an idle most-negative level before the first symbol (sym 00).
    for u in 0..SI_PAM4_BLK_UI {
        s.prev_sym[u] = 0;
    }

    s.sym_total = 0;
    s.sym_err = 0;
    s.bit_err = 0;

    s.dfe_prev_level = SI_PAM4_VOLT[0]; // idle level
    // dfe_tap preserved across an eye/BER reset; cleared on Configure.
}

// C: si_pam4.c:SiPam4Configure
/// Configure the node's PAM4 path: sanitise the parameters, build the shared channel and reset the shared EQ banks, then
/// clear every lane (DFE tap included).
pub fn si_pam4_configure(sn: &mut SiNodeState, loss_nyquist_db: f64, samples_per_ui: i32, noise_rms_v: f64) {
    if !si_pam4_node_ok(sn) {
        return;
    }

    let mut samples_per_ui = samples_per_ui;
    let mut loss_nyquist_db = loss_nyquist_db;
    let mut noise_rms_v = noise_rms_v;
    if !(1..=SI_DEFAULT_SAMPLES_PER_UI).contains(&samples_per_ui) {
        samples_per_ui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    if !(loss_nyquist_db >= 0.0) {
        loss_nyquist_db = 0.0; // NaN/neg => identity
    }
    if !(noise_rms_v >= 0.0) {
        noise_rms_v = 0.0;
    }

    sn.pam4.node.samples_per_ui = samples_per_ui;
    sn.pam4.node.noise_rms_v = noise_rms_v;
    sn.pam4.node.inited = true;

    // Build the SHARED channel + reset the SHARED EQ banks (reuse the NRZ DSP).
    si_channel_init(&mut sn.chan, loss_nyquist_db, samples_per_ui);
    si_eq_init(&mut sn.eq);

    for lane in 0..SI_MAX_LANES {
        sn.pam4.lanes[lane].dfe_tap = 0.0;
        si_pam4_reset_lane_internal(sn, lane);
    }
}

// C: si_pam4.c:si_pam4_ensure
fn si_pam4_ensure(sn: &mut SiNodeState) {
    if si_pam4_node_ok(sn) && !sn.pam4.node.inited {
        si_pam4_configure(sn, 0.0, SI_DEFAULT_SAMPLES_PER_UI, 0.0);
    }
}

// C: si_pam4.c:SiPam4ResetLane
/// Reset one lane's PAM4 measurement state plus the shared channel and EQ history of the lane.
pub fn si_pam4_reset_lane(sn: &mut SiNodeState, lane: usize) {
    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return;
    }
    si_pam4_ensure(sn);
    si_pam4_reset_lane_internal(sn, lane);
    si_channel_reset_lane(&mut sn.chan, lane);
    si_eq_reset_lane(&mut sn.eq, lane);
}

// C: si_pam4.c:SiPam4SetDfe
/// Set the lane's local PAM4 DFE post-cursor tap (0 = off).
pub fn si_pam4_set_dfe(sn: &mut SiNodeState, lane: usize, tap: f64) {
    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return;
    }
    si_pam4_ensure(sn);
    sn.pam4.lanes[lane].dfe_tap = tap;
}

// C: si_pam4.c:SiPam4EyeReset
/// Clear the lane's folded eye and level centroids.
pub fn si_pam4_eye_reset(sn: &mut SiNodeState, lane: usize) {
    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return;
    }
    si_pam4_ensure(sn);
    let s = &mut sn.pam4.lanes[lane];
    for l in 0..SI_PAM4_LEVELS {
        for k in 0..SI_DEFAULT_SAMPLES_PER_UI as usize {
            s.lev_min[l][k] = 1.0e30;
            s.lev_max[l][k] = -1.0e30;
        }
        s.lev_sum[l] = 0.0;
        s.lev_cnt[l] = 0;
    }
    s.eye_count = 0;
}

// C: si_pam4.c:SiPam4BerReset
/// Clear the lane's symbol/bit error counters.
pub fn si_pam4_ber_reset(sn: &mut SiNodeState, lane: usize) {
    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return;
    }
    si_pam4_ensure(sn);
    let s = &mut sn.pam4.lanes[lane];
    s.sym_total = 0;
    s.sym_err = 0;
    s.bit_err = 0;
}

// C: si_pam4.c:SiPam4ProcessBlock
/// The PAM4 waveform pipeline for one block of [`SI_PAM4_BLK_UI`] Gray symbols (`syms[..16]`): map, oversample, TX-FFE,
/// channel, CTLE, noise, DFE, eye fold, slice and BER count. The decided symbols go to `recovered[..16]` when given.
pub fn si_pam4_process_block(sn: &mut SiNodeState, syms: &[i32], recovered: Option<&mut [i32]>, lane: usize) {
    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return;
    }
    si_pam4_ensure(sn);

    let mut spui = sn.pam4.node.samples_per_ui;
    if spui < 1 || (SI_PAM4_BLK_UI as i32 * spui) > SI_MAX_SAMPLES as i32 {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    let nsamp = SI_PAM4_BLK_UI * spui as usize;
    let spui_u = spui as usize;
    let centre = spui_u / 2;

    // 1) Gray-map + oversample (rectangular pulse).
    let mut wave = [0.0f64; SI_MAX_SAMPLES];
    for u in 0..SI_PAM4_BLK_UI {
        let level = si_pam4_map(syms[u]);
        for k in 0..spui_u {
            wave[u * spui_u + k] = level;
        }
    }

    // 1b) TX-FFE (linear -- level agnostic; reused from si_eq).
    let mut ffe_wave = [0.0f64; SI_MAX_SAMPLES];
    let ffe_on = si_tx_ffe_active(&sn.eq, lane);
    if ffe_on {
        si_tx_ffe_apply(&mut sn.eq, &wave, nsamp, &mut ffe_wave, lane, spui);
    }
    let chan_in: &[f64] = if ffe_on { &ffe_wave } else { &wave };

    // 2) Channel (carries per-lane ISI history across blocks).
    let mut rx_wave = [0.0f64; SI_MAX_SAMPLES];
    let chan_on = si_channel_active(&sn.chan);
    if chan_on {
        si_channel_apply(&mut sn.chan, chan_in, nsamp, &mut rx_wave, lane);
    }
    let rx: &[f64] = if chan_on { &rx_wave } else { chan_in };

    // 2a) RX-CTLE (linear -- reused from si_eq).
    let mut ctle_wave = [0.0f64; SI_MAX_SAMPLES];
    let ctle_on = si_ctle_active(&sn.eq, lane);
    if ctle_on {
        si_ctle_apply(&mut sn.eq, rx, nsamp, &mut ctle_wave, lane);
    }
    let rx: &[f64] = if ctle_on { &ctle_wave } else { rx };

    // 2b) Gaussian voltage noise (reused from si_noise). Add to a working copy so the DFE / slicer / eye see the noisy
    //     waveform.
    let mut work = [0.0f64; SI_MAX_SAMPLES];
    let noise_rms = sn.pam4.node.noise_rms_v;
    if noise_rms > 0.0 {
        let s = &mut sn.pam4.lanes[lane];
        for i in 0..nsamp {
            work[i] = rx[i] + noise_rms * si_noise_gaussian(&mut s.rng);
        }
    } else {
        work[..nsamp].copy_from_slice(&rx[..nsamp]);
    }

    // 3) Channel bulk delay (whole UI) so output UI p pairs with the symbol that produced it -- same alignment the NRZ
    //    eye-fold uses.
    let delay_samp = if chan_on { si_channel_delay_samples(&sn.chan) } else { 0 };
    let mut d = delay_samp / spui;
    if d < 0 {
        d = 0;
    }
    if d > SI_PAM4_BLK_UI as i32 {
        d = SI_PAM4_BLK_UI as i32;
    }
    let d = d as usize;

    let s = &mut sn.pam4.lanes[lane];
    let dfe_tap = s.dfe_tap;
    let dfe_on = dfe_tap != 0.0;
    let mut recovered = recovered;

    // 4) Per output UI: PAM4 DFE correction, eye fold, slice + BER.
    for p in 0..SI_PAM4_BLK_UI {
        // Intended (delay-aligned) transmitted symbol for this output UI.
        let src_sym = if p < d { s.prev_sym[SI_PAM4_BLK_UI - d + p] } else { syms[p - d] };
        let src_idx = si_pam4_level_index(src_sym) as usize;

        // DFE: subtract tap * previous decided level from this UI's samples.
        let corr = if dfe_on { dfe_tap * s.dfe_prev_level } else { 0.0 };

        // Eye fold + level centroid for this UI's intended level.
        for k in 0..spui_u {
            let v = work[p * spui_u + k] - corr;
            if v < s.lev_min[src_idx][k] {
                s.lev_min[src_idx][k] = v;
            }
            if v > s.lev_max[src_idx][k] {
                s.lev_max[src_idx][k] = v;
            }
        }
        let vc = work[p * spui_u + centre] - corr;
        s.lev_sum[src_idx] += vc;
        s.lev_cnt[src_idx] += 1;

        // Slice the (corrected) decision sample to a PAM4 symbol.
        let dec_sym = si_pam4_slice(vc);
        if let Some(r) = recovered.as_deref_mut() {
            r[p] = dec_sym;
        }

        // BER: symbol error + Gray-bit (Hamming) error count.
        s.sym_total += 1;
        if dec_sym != src_sym {
            s.sym_err += 1;
            let diff = (dec_sym ^ src_sym) & 0x3;
            s.bit_err += ((diff & 1) + ((diff >> 1) & 1)) as i64;
        }

        // Feed the decision back into the DFE for the next UI.
        s.dfe_prev_level = si_pam4_map(dec_sym);
    }

    // Remember this block's transmitted symbols for the next call's alignment.
    for u in 0..SI_PAM4_BLK_UI {
        s.prev_sym[u] = syms[u];
    }
    s.eye_count += nsamp as i64;
}

// C: si_pam4.c:SiPam4Eyes
/// Phase L: the three eye openings (volts, worst case over a central band of UI phases) and the RLM (Ratio of Level
/// Mismatch). Both 0 with no accumulated samples; RLM stays 0 until all four levels have samples.
pub fn si_pam4_eyes(sn: &SiNodeState, lane: usize) -> ([f64; SI_PAM4_EYES], f64) {
    let mut eyes = [0.0f64; SI_PAM4_EYES];
    let mut rlm = 0.0f64;

    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return (eyes, rlm);
    }

    let s = &sn.pam4.lanes[lane];
    if s.eye_count <= 0 {
        return (eyes, rlm);
    }

    let mut spui = sn.pam4.node.samples_per_ui;
    if spui < 1 || spui > SI_DEFAULT_SAMPLES_PER_UI {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    let centre = spui / 2;
    let mut r = spui / 8;
    if r < 1 {
        r = 1;
    }

    // Each eye = worst-case (min over a central band) opening between the inner edges of two adjacent levels:
    // min(level_{e+1}) - max(level_e).
    for e in 0..SI_PAM4_EYES {
        let mut open = 1.0e30f64;
        for p in (centre - r)..=(centre + r) {
            if p < 0 || p >= spui {
                continue;
            }
            let gap = s.lev_min[e + 1][p as usize] - s.lev_max[e][p as usize];
            if gap < open {
                open = gap;
            }
        }
        eyes[e] = if open > 1.0e29 { 0.0 } else { open };
    }

    // RLM (Ratio of Level Mismatch), per IEEE 802.3 / PCIe Gen6. With the four measured level centroids V0<V1<V2<V3 and
    // Vmid = (V0+V3)/2:
    //   ES1 = (V1 - Vmid)/(V0 - Vmid),  ES2 = (V2 - Vmid)/(V3 - Vmid)
    //   RLM = min(3*ES1, 3*ES2, 2 - 3*ES1, 2 - 3*ES2)
    // Evenly-spaced levels => ES1 = ES2 = 1/3 => RLM = 1.0.
    let mut v = [0.0f64; SI_PAM4_LEVELS];
    let mut have_all = true;
    for l in 0..SI_PAM4_LEVELS {
        if s.lev_cnt[l] <= 0 {
            have_all = false;
            break;
        }
        v[l] = s.lev_sum[l] / s.lev_cnt[l] as f64;
    }
    if have_all {
        let vmid = 0.5 * (v[0] + v[3]);
        let d0 = v[0] - vmid;
        let d3 = v[3] - vmid;
        if d0 != 0.0 && d3 != 0.0 {
            let es1 = (v[1] - vmid) / d0;
            let es2 = (v[2] - vmid) / d3;
            let c = [3.0 * es1, 3.0 * es2, 2.0 - 3.0 * es1, 2.0 - 3.0 * es2];
            let mut m = c[0];
            for i in 1..4 {
                if c[i] < m {
                    m = c[i];
                }
            }
            rlm = m;
        }
    }

    (eyes, rlm)
}

// C: si_pam4.c:SiPam4Levels
/// The four measured level centroids (mean decision-instant sample per level; 0 for a level without samples).
pub fn si_pam4_levels(sn: &SiNodeState, lane: usize) -> [f64; SI_PAM4_LEVELS] {
    let mut lev = [0.0f64; SI_PAM4_LEVELS];
    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return lev;
    }

    let s = &sn.pam4.lanes[lane];
    for l in 0..SI_PAM4_LEVELS {
        lev[l] = if s.lev_cnt[l] > 0 { s.lev_sum[l] / s.lev_cnt[l] as f64 } else { 0.0 };
    }
    lev
}

// C: si_pam4.c:SiPam4GetBer
/// The lane's `(symbol error rate, bit error rate, symbols, symbol errors, bit errors)`; the BER is per Gray bit (2 per
/// symbol).
pub fn si_pam4_get_ber(sn: &SiNodeState, lane: usize) -> (f64, f64, i64, i64, i64) {
    if !si_pam4_node_ok(sn) || !si_pam4_lane_ok(lane) {
        return (0.0, 0.0, 0, 0, 0);
    }

    let s = &sn.pam4.lanes[lane];
    let n = s.sym_total;
    let ser = if n > 0 { s.sym_err as f64 / n as f64 } else { 0.0 };
    let ber = if n > 0 { s.bit_err as f64 / (2 * n) as f64 } else { 0.0 };
    (ser, ber, n, s.sym_err, s.bit_err)
}

// C: si_pam4.c:SiPam4Precode
/// Phase M: Gen6 mod-4 precoder for 64.0 GT/s and higher data rates.
///
/// PCIe 6.0 section 4.2.3.1.4 (Tables 4-7/4-8, p.345): precoding operates on 2-bit aligned PAM4 symbols (values 0..3) with
/// modulo-4 arithmetic, NOT the binary 1/(1+D) recursion used at 16/32 GT/s.
///
/// ```text
/// Transmit (Table 4-7): Tn = (Pn - Tn-1) mod 4,  T-1 = 00b
/// Receive  (Table 4-8): Pn = (Rn + Rn-1) mod 4,  R-1 = 00b
/// ```
///
/// Verified against the spec's worked example (Table 4-9, p.346): Pn = 3,2,3,2,0,1,0,1 -> Tn = 3,3,0,2,2,3,1,0. A single
/// received-symbol error decodes to exactly two symbol errors (UI n and n+1) -- the DFE burst-bounding property of the
/// Implementation Note on p.346. Reference implementation only: not wired into the live wire datapath.
pub fn si_pam4_precode(input: &[i32], n: i32, out: &mut [i32]) {
    if n <= 0 {
        return;
    }
    let mut prev = 0i32; // Tn-1, initialised to 00b (spec)
    for i in 0..n as usize {
        let t = input[i].wrapping_sub(prev) & 3; // Tn = (Pn - Tn-1) mod 4
        out[i] = t;
        prev = t;
    }
}

// C: si_pam4.c:SiPam4Decode
/// Receive-side mod-4 decode: `Pn = (Rn + Rn-1) mod 4`, `R-1 = 00b`.
pub fn si_pam4_decode(input: &[i32], n: i32, out: &mut [i32]) {
    if n <= 0 {
        return;
    }
    let mut prev = 0i32; // Rn-1, initialised to 00b (spec)
    for i in 0..n as usize {
        out[i] = input[i].wrapping_add(prev) & 3; // Pn = (Rn + Rn-1) mod 4
        prev = input[i] & 3;
    }
}
