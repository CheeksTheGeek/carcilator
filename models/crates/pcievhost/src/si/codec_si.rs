// SPDX-License-Identifier: GPL-3.0-or-later
//! C: codec_si.c/.h. Port: group A4 (PORTING.md).
//!
//! Phase A..F sampled-waveform substrate: a per-lane sublayer between the digital codec and the wire. A DATA symbol goes
//! symbol -> bits (LSB first) -> NRZ (or PAM4) levels -> oversample -> [TX-FFE] -> channel -> [CTLE] -> [DFE] -> [noise]
//! -> eye fold + per-UI slicer (with jitter and margining offsets) -> recovered symbol. Control/framing symbols (value
//! above a data byte) pass through unchanged. Every stage is bypassed when inert, so with the identity channel the
//! round-trip is bit-exact.
//!
//! State: `SiNodeState` gathers every per-node SI array of `codec_si.c`, `si_channel.c` and `si_eq.c` (C `SiState[dir][node]
//! [lane]` becomes `state[dir][lane]`, `SiNodeParams`, `SiNodeInited`, `SiChan`, `Eq`). The C functions' `node` argument is
//! the `&mut SiNodeState`; the node's index survives only as `SiNodeState::node` because it seeds the lane RNGs. Group A5
//! adds its per-node arrays as further fields.
//!
//! CONTRACT: `SiNodeState::new(node)` takes the node index (`Default` is node 0); the engine must construct each node's
//! state with its own index so the per-lane seeds match the C `node * SI_MAX_LANES + lane + 1`.

#![allow(clippy::needless_range_loop, clippy::neg_cmp_op_on_partial_ord)]

use crate::libm;

use super::channel::{
    si_channel_active, si_channel_apply, si_channel_delay_samples, si_channel_init, si_channel_reset_lane, SiChan,
};
use super::eq::{
    si_ctle_active, si_ctle_apply, si_dfe_active, si_dfe_apply, si_eq_init, si_eq_reset_lane, si_tx_ffe_active,
    si_tx_ffe_apply, SiEqBank, SiEqLane,
};
use super::noise::si_noise_gaussian;

/// Maximum lanes supported by the SI core.
pub const SI_MAX_LANES: usize = 16;
/// Maximum nodes supported by the SI core (the last one is the scratch node of `si_eq_converge`).
pub const SI_MAX_NODES: usize = 64;

/// Transmit direction selector of the per-lane state banks.
pub const SI_DIR_TX: usize = 0;
/// Receive direction selector of the per-lane state banks.
pub const SI_DIR_RX: usize = 1;
/// Number of directions.
pub const SI_NUM_DIRS: usize = 2;

/// Default oversample factor (samples per Unit Interval).
pub const SI_DEFAULT_SAMPLES_PER_UI: i32 = 32;
/// Default signalling levels (2 = NRZ).
pub const SI_DEFAULT_LEVELS: i32 = 2;

/// Bit-lanes serialised per symbol through the waveform (covers 8b/10b codes, Gen3 raw bytes and the K-code marker bit).
pub const SI_SYMBOL_BITS: usize = 16;

/// Maximum oversampled waveform buffer length (one symbol's worth).
pub const SI_MAX_SAMPLES: usize = SI_SYMBOL_BITS * SI_DEFAULT_SAMPLES_PER_UI as usize;

/// Length of the TX-FFE history ring.
pub const SI_FIR_TAPS: usize = 3;
/// Length of the DFE history ring / maximum DFE taps.
pub const SI_DFE_TAPS: usize = 4;

/// K-code / control marker bit (mirrors `KCODEMASK`).
pub const SI_KCODE_MASK: u32 = 0x100;

/// Threshold (fraction of the +/-1 nominal swing) above which the eye is "open" for the horizontal opening.
pub const SI_EYE_OPEN_THRESHOLD: f64 = 0.05;

/// NRZ high level.
const SI_V_HIGH: f64 = 1.0;
/// NRZ low level.
const SI_V_LOW: f64 = -1.0;
/// Slicer threshold, midway.
const SI_SLICE_THRESHOLD: f64 = 0.0;

/// C `SiParams_t`: tunable SI parameters of a node. The defaults give an inert NRZ identity path.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiParams {
    /// Oversample factor (>= 1).
    pub samples_per_ui: i32,
    /// 2 = NRZ, 4 = PAM4.
    pub levels: i32,
    /// Base RNG seed (per-lane seeds derive from it).
    pub rng_seed: u32,
    /// Insertion loss at the signalling Nyquist in dB; 0 => identity channel.
    pub ch_loss_nyquist_db: f64,
    /// RMS of the zero-mean Gaussian voltage noise added before the slicer (normalised volts); 0 => off.
    pub noise_rms_v: f64,
    /// RMS of the random timing jitter at the slicer as a fraction of a UI; 0 => off.
    pub rj_rms_ui: f64,
    /// Peak of the deterministic timing jitter (sign alternating every UI) as a fraction of a UI; 0 => off.
    pub dj_pk_ui: f64,
}

/// C `SiLaneState_t`: one lane/direction of the SI sublayer. TX and RX banks are independent.
#[derive(Clone, Debug)]
pub struct SiLaneState {
    /// Per-lane deterministic RNG state (xorshift32).
    pub rng: u32,
    /// Active oversample factor.
    pub samples_per_ui: i32,
    /// Active modulation levels (2 = NRZ).
    pub levels: i32,
    /// Oversampled TX waveform (one symbol).
    pub waveform: Box<[f64; SI_MAX_SAMPLES]>,
    /// TX-FFE history placeholder.
    pub fir_hist: [f64; SI_FIR_TAPS],
    /// RX-DFE history placeholder.
    pub dfe_hist: [f64; SI_DFE_TAPS],
    /// Folded-eye accumulator: min sample among intended +V bits per UI phase.
    pub eye_hi_min: [f64; SI_DEFAULT_SAMPLES_PER_UI as usize],
    /// Folded-eye accumulator: max sample among intended -V bits per UI phase.
    pub eye_lo_max: [f64; SI_DEFAULT_SAMPLES_PER_UI as usize],
    /// Previous symbol's bit levels (delay alignment).
    pub eye_prev_lvl: [f64; SI_SYMBOL_BITS],
    /// Folded samples accumulated.
    pub eye_count: i64,
    /// BER decisions counted since reset.
    pub ber_bits: i64,
    /// BER decisions that disagreed with the intended bit.
    pub ber_errors: i64,
    /// Running UI index (deterministic-jitter sign toggle).
    pub ui_count: i64,
    /// Lane-margining sampling-phase offset (fraction of a UI).
    pub mg_time_off_ui: f64,
    /// Lane-margining slicer threshold offset (volts).
    pub mg_volt_off_v: f64,
    /// PAM4 per-level decision-sample envelope minimum.
    pub pam4_lvl_min: [f64; 4],
    /// PAM4 per-level decision-sample envelope maximum.
    pub pam4_lvl_max: [f64; 4],
}

/// A zeroed waveform buffer on the heap (keeps `SiNodeState` small enough for a test thread's stack).
fn zero_waveform() -> Box<[f64; SI_MAX_SAMPLES]> {
    vec![0.0f64; SI_MAX_SAMPLES].into_boxed_slice().try_into().expect("waveform length")
}

impl Default for SiLaneState {
    /// All zero, as the C static before `SiInit`.
    fn default() -> Self {
        SiLaneState {
            rng: 0,
            samples_per_ui: 0,
            levels: 0,
            waveform: zero_waveform(),
            fir_hist: [0.0; SI_FIR_TAPS],
            dfe_hist: [0.0; SI_DFE_TAPS],
            eye_hi_min: [0.0; SI_DEFAULT_SAMPLES_PER_UI as usize],
            eye_lo_max: [0.0; SI_DEFAULT_SAMPLES_PER_UI as usize],
            eye_prev_lvl: [0.0; SI_SYMBOL_BITS],
            eye_count: 0,
            ber_bits: 0,
            ber_errors: 0,
            ui_count: 0,
            mg_time_off_ui: 0.0,
            mg_volt_off_v: 0.0,
            pam4_lvl_min: [0.0; 4],
            pam4_lvl_max: [0.0; 4],
        }
    }
}

/// Every per-node SI array of `codec_si.c`, `si_channel.c` and `si_eq.c` (group A5 adds its own as new fields).
#[derive(Clone, Debug)]
pub struct SiNodeState {
    /// The node's index (seeds the lane RNGs; the C functions' `node` argument).
    pub node: usize,
    /// C `SiState[dir][node][lane]` as `[dir][lane]`.
    pub state: [[SiLaneState; SI_MAX_LANES]; SI_NUM_DIRS],
    /// C `SiNodeParams[node]`.
    pub params: SiParams,
    /// C `SiNodeInited[node]`.
    pub inited: bool,
    /// C `SiChan[node]` (si_channel.c).
    pub chan: SiChan,
    /// C `Eq[node][lane]` (si_eq.c).
    pub eq: SiEqBank,
    /// C `g_mstate[node][lane]` (si_margin.c, group A5).
    pub margin: super::margin::MarginNodeState,
    /// C `SiP4[node][lane]` and `SiP4Node[node]` (si_pam4.c, group A5).
    pub pam4: super::pam4::Pam4NodeState,
}

impl SiNodeState {
    /// The all-zero C static state of node index `node`.
    pub fn new(node: usize) -> Self {
        SiNodeState {
            node,
            state: std::array::from_fn(|_| std::array::from_fn(|_| SiLaneState::default())),
            params: SiParams::default(),
            inited: false,
            chan: SiChan::default(),
            eq: std::array::from_fn(|_| SiEqLane::default()),
            margin: Default::default(),
            pam4: Default::default(),
        }
    }
}

impl Default for SiNodeState {
    /// Node 0.
    fn default() -> Self {
        SiNodeState::new(0)
    }
}

// C: codec_si.c:si_lane_seed
/// Deterministic per-lane seed: `node * SI_MAX_LANES + lane` (+1 so never zero), offset by the node's base seed.
fn si_lane_seed(sn: &SiNodeState, lane: usize) -> u32 {
    let base = sn.params.rng_seed;
    base.wrapping_add((sn.node * SI_MAX_LANES + lane) as u32).wrapping_add(1)
}

// C: codec_si.c:SiLaneSeedValue
/// The per-lane seed of `lane`.
pub fn si_lane_seed_value(sn: &SiNodeState, lane: usize) -> u32 {
    si_lane_seed(sn, lane)
}

// C: codec_si.c:si_reset_lane_signal
/// SIGNAL state only: RNG, waveform/FIR/DFE history, delay-alignment level history, channel ISI and EQ history. Does not
/// touch the measurement accumulators (eye/PAM4 envelope/BER) or installed margining offsets, which are observers /
/// installed config.
fn reset_lane_signal_inner(sn: &mut SiNodeState, lane: usize, dir: usize) {
    let seed = si_lane_seed(sn, lane);
    let (spui, levels) = (sn.params.samples_per_ui, sn.params.levels);
    let s = &mut sn.state[dir][lane];

    s.rng = seed;
    s.samples_per_ui = spui;
    s.levels = levels;

    s.waveform.fill(0.0);
    s.fir_hist = [0.0; SI_FIR_TAPS];
    s.dfe_hist = [0.0; SI_DFE_TAPS];

    // Delay-alignment level history (assume idle -V before the first symbol).
    for b in 0..SI_SYMBOL_BITS {
        s.eye_prev_lvl[b] = SI_V_LOW;
    }

    // Reset this lane's channel ISI history so adjacent symbols across a framing-token reset do not interfere.
    si_channel_reset_lane(&mut sn.chan, lane);

    // Reset this lane's Phase-C equalizer history; EQ coefficients are preserved.
    si_eq_reset_lane(&mut sn.eq, lane);
}

// C: codec_si.c:si_reset_lane_internal
/// FULL reset: signal state plus measurement accumulators and margining offsets.
fn si_reset_lane_internal(sn: &mut SiNodeState, lane: usize, dir: usize) {
    reset_lane_signal_inner(sn, lane, dir);

    let s = &mut sn.state[dir][lane];

    // Clear the folded-eye accumulator (sentinels = no sample yet).
    for p in 0..SI_DEFAULT_SAMPLES_PER_UI as usize {
        s.eye_hi_min[p] = 1.0e30;
        s.eye_lo_max[p] = -1.0e30;
    }
    for i in 0..4 {
        s.pam4_lvl_min[i] = 1.0e30;
        s.pam4_lvl_max[i] = -1.0e30;
    }
    s.eye_count = 0;

    // Phase-E BER accumulator + jitter UI index.
    s.ber_bits = 0;
    s.ber_errors = 0;
    s.ui_count = 0;

    // Phase-F margining measurement offsets: off (byte-identical) until a caller installs one via si_set_margin_offsets.
    s.mg_time_off_ui = 0.0;
    s.mg_volt_off_v = 0.0;
}

// C: codec_si.c:SiResetLaneState
/// Full reset of one lane/direction (signal state, eye/PAM4/BER accumulators and margining offsets). Initialises the node
/// first if it was never configured.
pub fn si_reset_lane_state(sn: &mut SiNodeState, lane: usize, dir: usize) {
    if lane >= SI_MAX_LANES {
        return;
    }
    if dir != SI_DIR_TX && dir != SI_DIR_RX {
        return;
    }
    if !sn.inited {
        si_init(sn); // ensure params are sane before a stand-alone reset
    }
    si_reset_lane_internal(sn, lane, dir);
}

// C: codec_si.c:SiResetLaneSignal
/// Per-packet framing-token reset: signal state only, so TX/RX stay lock-step WITHOUT wiping the accumulated eye/BER
/// measurements or installed margining offsets.
pub fn si_reset_lane_signal(sn: &mut SiNodeState, lane: usize, dir: usize) {
    if lane >= SI_MAX_LANES {
        return;
    }
    if dir != SI_DIR_TX && dir != SI_DIR_RX {
        return;
    }
    if !sn.inited {
        si_init(sn); // ensure params are sane before a stand-alone reset
    }
    reset_lane_signal_inner(sn, lane, dir);
}

// C: codec_si.c:SiConfigure
/// Apply tunable parameters to the node (`None` => defaults), sanitise them, rebuild the channel, reset every lane's
/// equalizer to identity and re-seed all lanes.
pub fn si_configure(sn: &mut SiNodeState, params: Option<&SiParams>) {
    if let Some(p) = params {
        sn.params = *p;
    } else {
        sn.params.samples_per_ui = SI_DEFAULT_SAMPLES_PER_UI;
        sn.params.levels = SI_DEFAULT_LEVELS;
        sn.params.rng_seed = 0;
        sn.params.ch_loss_nyquist_db = 0.0; // identity channel by default
        sn.params.noise_rms_v = 0.0; // Phase E: noise off by default
        sn.params.rj_rms_ui = 0.0; // Phase E: random jitter off
        sn.params.dj_pk_ui = 0.0; // Phase E: deterministic jitter off
    }

    // Sanitise: keep the pipeline well-defined whatever the caller passed.
    if sn.params.samples_per_ui < 1 || sn.params.samples_per_ui > SI_DEFAULT_SAMPLES_PER_UI {
        sn.params.samples_per_ui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    if sn.params.levels != 2 && sn.params.levels != 4 {
        sn.params.levels = SI_DEFAULT_LEVELS; // NRZ (2) or PAM4 (4)
    }
    if !(sn.params.ch_loss_nyquist_db >= 0.0) {
        // NaN / negative => off
        sn.params.ch_loss_nyquist_db = 0.0;
    }
    // Phase-E impairments: NaN / negative => off (0).
    if !(sn.params.noise_rms_v >= 0.0) {
        sn.params.noise_rms_v = 0.0;
    }
    if !(sn.params.rj_rms_ui >= 0.0) {
        sn.params.rj_rms_ui = 0.0;
    }
    if !(sn.params.dj_pk_ui >= 0.0) {
        sn.params.dj_pk_ui = 0.0;
    }

    // Build the Phase-B channel impulse response from the loss knob (loss 0 => identity). This also clears all per-lane
    // channel ISI history for the node.
    si_channel_init(&mut sn.chan, sn.params.ch_loss_nyquist_db, sn.params.samples_per_ui);

    // Reset all per-lane equalizers to the inert identity (flat FFE, 0 dB CTLE, no DFE taps). A caller installs real EQ
    // coefficients with the si_eq setters AFTER configuring.
    si_eq_init(&mut sn.eq);

    for dir in 0..SI_NUM_DIRS {
        for lane in 0..SI_MAX_LANES {
            si_reset_lane_internal(sn, lane, dir);
        }
    }

    sn.inited = true;
}

// C: codec_si.c:SiInit
/// Initialise all lanes (both directions) with default parameters and deterministic per-lane RNG seeds.
pub fn si_init(sn: &mut SiNodeState) {
    si_configure(sn, None); // default params + deterministic seeds
}

// C: codec_si.c:si_ensure_inited
/// Lazily initialise the node before first use at the live seam.
fn si_ensure_inited(sn: &mut SiNodeState) {
    if !sn.inited {
        si_init(sn);
    }
}

// C: codec_si.c:si_pam4_level
/// Gray-coded 2-bit symbol -> normalised amplitude `{-1, -1/3, +1/3, +1}`.
fn si_pam4_level(sym2: i32) -> f64 {
    const LV: [f64; 4] = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0];
    const GRAY: [usize; 4] = [0, 1, 3, 2]; // 2-bit sym -> level index
    LV[GRAY[(sym2 & 3) as usize]]
}

// C: codec_si.c:si_pam4_slice
/// Exact inverse of `si_pam4_level` (3 thresholds at -2/3, 0, +2/3).
fn si_pam4_slice(v: f64) -> i32 {
    let idx = if v < -2.0 / 3.0 {
        0
    } else if v < 0.0 {
        1
    } else if v < 2.0 / 3.0 {
        2
    } else {
        3
    };
    const UNGRAY: [i32; 4] = [0, 1, 3, 2]; // level index -> 2-bit sym
    UNGRAY[idx]
}

// C: codec_si.c:si_waveform_roundtrip_pam4
/// PAM4 waveform round-trip: `SI_SYMBOL_BITS` bits -> 8 PAM4 UIs of 2 bits at one of 4 levels, driven through the shared
/// channel and sliced back with 3 thresholds, with Phase-E noise/jitter and Phase-F margining offsets (time offset shifts
/// the decision index, voltage offset shifts all three thresholds), tracking the per-level envelope and the BER.
fn si_waveform_roundtrip_pam4(sn: &mut SiNodeState, dir: usize, lane: usize, symbol: u32) -> u32 {
    let SiNodeState { state, params, chan, .. } = sn;
    let s = &mut state[dir][lane];

    let mut spui = s.samples_per_ui;
    let nsym = SI_SYMBOL_BITS / 2; // 8 PAM4 symbols
    if spui < 1 || (nsym as i32 * spui) as usize > SI_MAX_SAMPLES {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    let nsamp = nsym * spui as usize;
    let spu = spui as usize;

    // Map each 2-bit pair to a PAM4 level and oversample (rectangular pulse), recording the intended symbol per UI.
    let mut intsym = [0i32; SI_SYMBOL_BITS / 2];
    for u in 0..nsym {
        let sym2 = ((symbol >> (2 * u)) & 3) as i32;
        let level = si_pam4_level(sym2);
        intsym[u] = sym2;
        for k in 0..spu {
            s.waveform[u * spu + k] = level;
        }
    }

    // Channel (identity when loss 0 -> bit-exact; lossy line closes the 3 eyes).
    let mut rx_wave = [0.0f64; SI_MAX_SAMPLES];
    let rx: &[f64] = if si_channel_active(chan) {
        si_channel_apply(chan, &s.waveform[..], nsamp, &mut rx_wave, lane);
        &rx_wave
    } else {
        &s.waveform[..]
    };

    // Phase-E impairments on the PAM4 wire (gated: all 0 => byte-identical to the ideal 4-level round-trip).
    let noise_rms = params.noise_rms_v;
    let rj_rms = params.rj_rms_ui;
    let dj_pk = params.dj_pk_ui;
    let noise_active = noise_rms > 0.0;
    let jitter_active = rj_rms > 0.0 || dj_pk > 0.0;

    // Phase-F margining MEASUREMENT offsets, exactly as the NRZ path: the TIME offset shifts the decision-sample index by a
    // fraction of a UI, and the VOLTAGE offset shifts all three PAM4 slicer thresholds toward the top rail (implemented as
    // slicing v - mgVoltOff). Gated: both 0 => byte-identical datapath.
    let mg_time_off = s.mg_time_off_ui;
    let mg_volt_off = s.mg_volt_off_v;
    let margin_active = mg_time_off != 0.0 || mg_volt_off != 0.0;

    // Slice each PAM4 UI (3 thresholds), tracking the per-level eye envelope and counting bit errors.
    let centre = spu / 2;
    let mut recovered = 0u32;
    // intended 2-bit symbol -> amplitude-order level index (0=lowest..3=highest)
    const AMP_ORDER: [usize; 4] = [0, 1, 3, 2];
    for u in 0..nsym {
        let mut didx = (u * spu + centre) as i32;
        if jitter_active {
            let dj_sign: i32 = if s.ui_count & 1 != 0 { 1 } else { -1 };
            let jit_ui = dj_sign as f64 * dj_pk + if rj_rms > 0.0 { rj_rms * si_noise_gaussian(&mut s.rng) } else { 0.0 };
            didx = didx.wrapping_add(libm::lround(jit_ui * spui as f64) as i32);
            if didx < 0 {
                didx = 0;
            }
            if didx >= nsamp as i32 {
                didx = nsamp as i32 - 1;
            }
        }

        // Phase-F margining TIME offset (on top of the impairment jitter).
        if margin_active {
            didx = didx.wrapping_add(libm::lround(mg_time_off * spui as f64) as i32);
            if didx < 0 {
                didx = 0;
            }
            if didx >= nsamp as i32 {
                didx = nsamp as i32 - 1;
            }
        }

        let mut v = rx[didx as usize];
        if noise_active {
            v += noise_rms * si_noise_gaussian(&mut s.rng);
        }

        // Bin the decision sample into its intended level's envelope.
        let li = AMP_ORDER[(intsym[u] & 3) as usize];
        if v < s.pam4_lvl_min[li] {
            s.pam4_lvl_min[li] = v;
        }
        if v > s.pam4_lvl_max[li] {
            s.pam4_lvl_max[li] = v;
        }

        // Phase-F margining VOLTAGE offset: shift all three thresholds by +mgVoltOff (slice v - mgVoltOff).
        let sym2 = si_pam4_slice(if margin_active { v - mg_volt_off } else { v });
        recovered |= ((sym2 & 3) as u32) << (2 * u);

        // BER: Gray-symbol Hamming distance between intended and sliced 2 bits.
        let diff = (sym2 ^ intsym[u]) & 3;
        s.ber_bits += 2;
        s.ber_errors += ((diff & 1) + ((diff >> 1) & 1)) as i64;
        s.ui_count += 1;
    }
    s.eye_count += nsamp as i64;
    recovered
}

// C: codec_si.c:si_waveform_roundtrip
/// The waveform pipeline for one DATA symbol on lane bank `dir`. Returns the recovered `SI_SYMBOL_BITS`-wide value
/// (bit-exact under the identity channel).
fn si_waveform_roundtrip(sn: &mut SiNodeState, dir: usize, lane: usize, symbol: u32) -> u32 {
    // PAM4 PHY (Gen6+): 4-level signalling on the live wire (gated on levels==4; the NRZ path below is byte-identical).
    if sn.state[dir][lane].levels == 4 {
        return si_waveform_roundtrip_pam4(sn, dir, lane, symbol);
    }

    let SiNodeState { state, params, chan, eq, .. } = sn;
    let s = &mut state[dir][lane];

    let mut spui = s.samples_per_ui;
    if spui < 1 || (SI_SYMBOL_BITS as i32 * spui) as usize > SI_MAX_SAMPLES {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }
    let nsamp = SI_SYMBOL_BITS * spui as usize;
    let spu = spui as usize;

    // 1) Deserialise to bits, NRZ-map, and oversample into the waveform buffer (rectangular pulse).
    for b in 0..SI_SYMBOL_BITS {
        let bit = (symbol >> b) & 1;
        let level = if bit != 0 { SI_V_HIGH } else { SI_V_LOW };
        for k in 0..spu {
            s.waveform[b * spu + k] = level;
        }
    }

    // 1b) TX-FFE (Phase C). Pre-distort the TX waveform with the per-lane 3-tap FFE BEFORE the channel. Inactive (flat
    //     0,1,0) => true bypass.
    let mut ffe_wave = [0.0f64; SI_MAX_SAMPLES];
    let chan_in: &[f64] = if si_tx_ffe_active(eq, lane) {
        si_tx_ffe_apply(eq, &s.waveform[..], nsamp, &mut ffe_wave, lane, spui);
        &ffe_wave
    } else {
        &s.waveform[..]
    };

    // 2) Channel. With loss == 0 the channel is the identity (rx == tx); with loss > 0 the lossy line convolves the
    //    waveform with its impulse response (carrying per-lane ISI history) so adjacent symbols interfere.
    let mut rx_wave = [0.0f64; SI_MAX_SAMPLES];
    let mut rx: &[f64] = if si_channel_active(chan) {
        si_channel_apply(chan, chan_in, nsamp, &mut rx_wave, lane);
        &rx_wave
    } else {
        chan_in // identity channel: pass the (FFE'd) TX waveform through
    };

    // 2a) RX equalizers (Phase C): CTLE then DFE on the post-channel waveform; each bypassed when inactive.
    let mut ctle_wave = [0.0f64; SI_MAX_SAMPLES];
    let mut dfe_wave = [0.0f64; SI_MAX_SAMPLES];
    if si_ctle_active(eq, lane) {
        si_ctle_apply(eq, rx, nsamp, &mut ctle_wave, lane);
        rx = &ctle_wave;
    }
    if si_dfe_active(eq, lane) {
        si_dfe_apply(eq, rx, nsamp, &mut dfe_wave, lane, spui);
        rx = &dfe_wave;
    }

    // 2aa) Phase-E Gaussian VOLTAGE noise: add N(0, noiseRmsV^2) to every post-channel/post-EQ sample BEFORE the slicer.
    //      Gated: noiseRmsV == 0 => rx untouched. The slicer's single-sided Q is then 1/noiseRmsV, so the open-eye BER
    //      tracks the ideal NRZ 0.5*erfc(Q/sqrt(2)).
    let noise_rms = params.noise_rms_v;
    let rj_rms = params.rj_rms_ui;
    let dj_pk = params.dj_pk_ui;
    let noise_active = noise_rms > 0.0;
    let jitter_active = rj_rms > 0.0 || dj_pk > 0.0;

    // Phase-F margining MEASUREMENT offsets (slicer only). Both 0 => byte-identical decision.
    let mg_time_off = s.mg_time_off_ui;
    let mg_volt_off = s.mg_volt_off_v;
    let margin_active = mg_time_off != 0.0 || mg_volt_off != 0.0;

    let mut noisy = [0.0f64; SI_MAX_SAMPLES];
    if noise_active {
        for i in 0..nsamp {
            noisy[i] = rx[i] + noise_rms * si_noise_gaussian(&mut s.rng);
        }
        rx = &noisy;
    }

    // 2b) Fold the post-channel waveform modulo-UI into the eye accumulator AND make the per-UI slicer decision (recovered
    //     symbol + BER count). Every sample is labelled by its source bit and binned into the +V or -V rail envelope; the
    //     channel's bulk delay D (in UI) is removed so each output UI is paired with the input bit that produced it.
    let delay_samp = if si_channel_active(chan) { si_channel_delay_samples(chan) } else { 0 };
    let mut dd = delay_samp / spui; // integer-UI bulk delay
    if dd < 0 {
        dd = 0;
    }
    if dd > SI_SYMBOL_BITS as i32 {
        dd = SI_SYMBOL_BITS as i32;
    }
    let dd = dd as usize;

    let mut level = [0.0f64; SI_SYMBOL_BITS];
    for b in 0..SI_SYMBOL_BITS {
        level[b] = if (symbol >> b) & 1 != 0 { SI_V_HIGH } else { SI_V_LOW };
    }

    let centre = spu / 2;
    let mut recovered = 0u32;

    for p in 0..SI_SYMBOL_BITS {
        // Source bit (intended level) for output UI p after removing delay D.
        let src = if p < dd { s.eye_prev_lvl[SI_SYMBOL_BITS - dd + p] } else { level[p - dd] };

        // Eye envelope: bin every sample of this output UI by its source rail.
        for k in 0..spu {
            let v = rx[p * spu + k];
            if src > 0.0 {
                if v < s.eye_hi_min[k] {
                    s.eye_hi_min[k] = v;
                }
            } else if v > s.eye_lo_max[k] {
                s.eye_lo_max[k] = v;
            }
        }

        // 3) Decision sample for this UI. Phase-E timing JITTER offsets the sample point by a fraction of a UI: random
        //    (Gaussian) jitter rjRmsUi plus deterministic jitter djPkUi whose sign alternates every UI. Gated: with both 0
        //    the decision sample is exactly the UI centre.
        let mut didx = (p * spu + centre) as i32;
        if jitter_active {
            let dj_sign: i32 = if s.ui_count & 1 != 0 { 1 } else { -1 };
            let jit_ui = dj_sign as f64 * dj_pk + if rj_rms > 0.0 { rj_rms * si_noise_gaussian(&mut s.rng) } else { 0.0 };
            didx = didx.wrapping_add(libm::lround(jit_ui * spui as f64) as i32);
            if didx < 0 {
                didx = 0;
            }
            if didx >= nsamp as i32 {
                didx = nsamp as i32 - 1;
            }
        }

        // 3b) Phase-F margining TIME offset: shift the decision sample by a measurement phase offset (fraction of a UI).
        if margin_active {
            didx = didx.wrapping_add(libm::lround(mg_time_off * spui as f64) as i32);
            if didx < 0 {
                didx = 0;
            }
            if didx >= nsamp as i32 {
                didx = nsamp as i32 - 1;
            }
        }

        // 4) Slice the (noisy, jittered) decision sample. The Phase-F margining VOLTAGE offset shifts the slicer threshold;
        //    with margining off the threshold is exactly SI_SLICE_THRESHOLD.
        let thresh = SI_SLICE_THRESHOLD + if margin_active { mg_volt_off } else { 0.0 };
        let decided = rx[didx as usize] > thresh;

        // Recovered symbol: legacy output-UI-p -> bit-p mapping (bit-exact under the loss-0 identity channel).
        if decided {
            recovered |= 1u32 << p;
        }

        // BER: compare the decision against the delay-aligned intended bit.
        let intended = src > 0.0;
        s.ber_bits += 1;
        if decided != intended {
            s.ber_errors += 1;
        }
        s.ui_count += 1;
    }

    // Remember this symbol's levels for the next call's delay alignment.
    s.eye_prev_lvl = level;
    s.eye_count += nsamp as i64;

    recovered
}

// C: codec_si.c:si_is_control
/// A symbol is CONTROL/FRAMING (passes through unchanged, never touching the waveform) when it exceeds a data byte: the
/// K-code marker (0x100) and the Gen3 framing tokens (COM/STP/SDP/END/EDB/SKP/PAD) are all above 0xff.
fn si_is_control(symbol: u32) -> bool {
    symbol > 0xff
}

// C: codec_si.c:SiProcessSymbolTx
/// TX shim: drive an encoded symbol through the sampled-waveform pipeline and return the recovered symbol. DATA symbols
/// (<= 0xff) go through the waveform; control/framing symbols pass through unchanged.
pub fn si_process_symbol_tx(sn: &mut SiNodeState, symbol: u32, lane: usize) -> u32 {
    if lane >= SI_MAX_LANES {
        return symbol;
    }
    si_ensure_inited(sn);

    if si_is_control(symbol) {
        return symbol; // framing/control: untouched
    }

    si_waveform_roundtrip(sn, SI_DIR_TX, lane, symbol)
}

// C: codec_si.c:SiProcessSymbolRx
/// RX shim: Phase-A identity passthrough (the CTLE/DFE live in the TX waveform pipeline).
pub fn si_process_symbol_rx(sn: &mut SiNodeState, symbol: u32, lane: usize) -> u32 {
    if lane >= SI_MAX_LANES {
        return symbol;
    }
    si_ensure_inited(sn);

    // The C reads the RX bank's address only to keep the seam live; nothing else happens.
    symbol
}

// C: codec_si.c:SiGetParams
/// The node's active (sanitised) SI parameters; the node is initialised first if needed.
pub fn si_get_params(sn: &mut SiNodeState) -> SiParams {
    si_ensure_inited(sn);
    sn.params
}

// C: codec_si.c:SiGetRngState
/// The live RNG state of a lane/direction (0 when out of range).
pub fn si_get_rng_state(sn: &SiNodeState, lane: usize, dir: usize) -> u32 {
    if lane >= SI_MAX_LANES {
        return 0;
    }
    if dir != SI_DIR_TX && dir != SI_DIR_RX {
        return 0;
    }
    sn.state[dir][lane].rng
}

// C: codec_si.c:SiEyeReset
/// Clear the folded-eye accumulator of one lane (TX bank). The channel ISI history is deliberately not cleared: the eye must
/// be folded from steady-state samples, so callers warm up, reset the eye, then measure.
pub fn si_eye_reset(sn: &mut SiNodeState, lane: usize) {
    if lane >= SI_MAX_LANES {
        return;
    }
    si_ensure_inited(sn);

    let s = &mut sn.state[SI_DIR_TX][lane];
    for p in 0..SI_DEFAULT_SAMPLES_PER_UI as usize {
        s.eye_hi_min[p] = 1.0e30;
        s.eye_lo_max[p] = -1.0e30;
    }
    s.eye_count = 0;
}

// C: codec_si.c:SiBerReset
/// Clear one lane's BER accumulator (TX bank); `ui_count` (the jitter sign phase) keeps running.
pub fn si_ber_reset(sn: &mut SiNodeState, lane: usize) {
    if lane >= SI_MAX_LANES {
        return;
    }
    si_ensure_inited(sn);

    let s = &mut sn.state[SI_DIR_TX][lane];
    s.ber_bits = 0;
    s.ber_errors = 0;
}

// C: codec_si.c:SiGetBer
/// The lane's measured `(ber, bits, errors)` (TX bank): `ber = errors / bits`, 0 if no bits accumulated.
pub fn si_get_ber(sn: &SiNodeState, lane: usize) -> (f64, i64, i64) {
    if lane >= SI_MAX_LANES {
        return (0.0, 0, 0);
    }

    let s = &sn.state[SI_DIR_TX][lane];
    let b = s.ber_bits;
    let e = s.ber_errors;

    (if b > 0 { e as f64 / b as f64 } else { 0.0 }, b, e)
}

// C: codec_si.c:SiSetMarginOffsets
/// Install the lane-margining measurement offsets (TX bank): sampling-phase offset in UI and slicer threshold offset in
/// volts. Both 0 keeps the datapath byte-identical.
pub fn si_set_margin_offsets(sn: &mut SiNodeState, lane: usize, time_off_ui: f64, volt_off_v: f64) {
    if lane >= SI_MAX_LANES {
        return;
    }
    si_ensure_inited(sn);

    let s = &mut sn.state[SI_DIR_TX][lane];
    s.mg_time_off_ui = time_off_ui;
    s.mg_volt_off_v = volt_off_v;
}

// C: codec_si.c:SiGetMarginOffsets
/// The lane's installed margining offsets `(time_off_ui, volt_off_v)` (TX bank).
pub fn si_get_margin_offsets(sn: &SiNodeState, lane: usize) -> (f64, f64) {
    if lane >= SI_MAX_LANES {
        return (0.0, 0.0);
    }

    let s = &sn.state[SI_DIR_TX][lane];
    (s.mg_time_off_ui, s.mg_volt_off_v)
}

// C: codec_si.c:SiGetPam4Eye
/// PAM4 worst-of-three-eyes opening in volts (>0 open): the smallest gap between adjacent levels' decision-sample
/// envelopes; 0 if any level has no samples.
pub fn si_get_pam4_eye(sn: &SiNodeState, lane: usize) -> f64 {
    if lane >= SI_MAX_LANES {
        return 0.0;
    }
    let s = &sn.state[SI_DIR_TX][lane];
    let mut worst = 1.0e30f64;
    for k in 0..3 {
        if s.pam4_lvl_min[k + 1] > 1.0e29 || s.pam4_lvl_max[k] < -1.0e29 {
            return 0.0; // insufficient samples at some level
        }
        let eye = s.pam4_lvl_min[k + 1] - s.pam4_lvl_max[k];
        if eye < worst {
            worst = eye;
        }
    }
    if worst > 1.0e29 { 0.0 } else { worst }
}

// C: codec_si.c:SiGetEye
/// The lane's folded-eye opening `(height, width)` (TX bank). Height is the vertical opening in volts at the ideal sampling
/// instant (worst margin over a +/-spui/8 band of UI phases; negative once ISI closes the eye), width the fraction of UI
/// phases whose signed opening exceeds `SI_EYE_OPEN_THRESHOLD`. Both 0 with no accumulated samples.
pub fn si_get_eye(sn: &SiNodeState, lane: usize) -> (f64, f64) {
    if lane >= SI_MAX_LANES {
        return (0.0, 0.0);
    }

    let s = &sn.state[SI_DIR_TX][lane];
    if s.eye_count <= 0 {
        return (0.0, 0.0);
    }

    let mut spui = s.samples_per_ui;
    if !(1..=SI_DEFAULT_SAMPLES_PER_UI).contains(&spui) {
        spui = SI_DEFAULT_SAMPLES_PER_UI;
    }

    let centre = spui / 2;

    // Per-phase signed single-sided opening: margin(p) = min(hiMin(p), -loMax(p)): +1 for a fully open eye, shrinking and
    // going NEGATIVE as ISI closes the eye, so it stays strictly monotonic in loss even past closure.

    // Vertical opening: the worst-case margin over a central band of UI phases around the ideal sampling instant (+/- spui/8,
    // at least +/-1 phase).
    let mut r = spui / 8;
    if r < 1 {
        r = 1;
    }

    let mut height = 1.0e30f64;
    for p in (centre - r)..=(centre + r) {
        if p < 0 || p >= spui {
            continue;
        }
        let m = s.eye_hi_min[p as usize]; // +V rail margin
        let n = -s.eye_lo_max[p as usize]; // -V rail margin
        let margin = if m < n { m } else { n };
        if margin < height {
            height = margin;
        }
    }
    if height > 1.0e29 {
        // no samples landed in band (shouldn't happen)
        height = 0.0;
    }

    // Horizontal opening: fraction of UI phases whose signed opening clears the open-eye threshold.
    let mut open = 0;
    for p in 0..spui as usize {
        let m = s.eye_hi_min[p];
        let n = -s.eye_lo_max[p];
        let margin = if m < n { m } else { n };
        if margin > SI_EYE_OPEN_THRESHOLD {
            open += 1;
        }
    }

    (height, open as f64 / spui as f64)
}

// C: codec_si.c:SiPrintEye
/// Format the measured eye as one log line (`SI eye (node N lane L, loss X dB@Nyq): height = H V, width = W UI`).
pub fn si_print_eye(sn: &SiNodeState, lane: usize) {
    let (h, w) = si_get_eye(sn, lane);
    crate::vprint!(
        "SI eye (node {} lane {}, loss {:.1} dB@Nyq): height = {:.4} V, width = {:.3} UI\n",
        sn.node,
        lane,
        sn.params.ch_loss_nyquist_db,
        h,
        w
    );
}
