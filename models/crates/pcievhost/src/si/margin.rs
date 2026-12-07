// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_margin.c/.h. Port: group A5 (PORTING.md).
//!
//! Phase F lane-margining sweep engine + command/response protocol. A margin measurement resets a lane, installs a
//! (timing, voltage) offset at the slicer, drives a fixed PRBS byte stream and reads the BER; sweeps of that measurement
//! give the BER-vs-offset profile and the symmetric margin; the command/response protocol mirrors the PCIe margining
//! registers.
//!
//! Process-global state: the C globals `g_ber_target`, `g_nsym`, `g_warmup` are [`MarginShared`] (PORTING.md section 3):
//! one value shared by every node, passed explicitly (`&mut` to set, `&` to measure). The per-node C array `g_mstate` is
//! [`MarginNodeState`], held by `SiNodeState::margin`.
//!
//! CONTRACT: the C `node < 0 || node >= SI_MAX_NODES || lane < 0 || lane >= SI_MAX_LANES` guard becomes
//! `sn.node >= SI_MAX_NODES || lane >= SI_MAX_LANES` (the Rust indices are unsigned); a negative lane/node of the C API
//! cannot be expressed.

#![allow(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::manual_range_contains,
    clippy::manual_memcpy,
    clippy::manual_clamp,
    clippy::collapsible_if,
    clippy::too_many_arguments
)]

use super::codec_si::{
    si_ber_reset, si_get_ber, si_process_symbol_tx, si_reset_lane_state, si_set_margin_offsets, SiNodeState, SI_DIR_TX,
    SI_MAX_LANES, SI_MAX_NODES,
};

/// Max |timing step| each side of default.
pub const SI_MARGIN_NUM_TIMING_STEPS: i32 = 16;
/// Max |voltage step| each side of default.
pub const SI_MARGIN_NUM_VOLTAGE_STEPS: i32 = 32;
/// Offset (UI) at the max timing step.
pub const SI_MARGIN_MAX_TIMING_UI: f64 = 0.50;
/// Offset (volts) at the max voltage step.
pub const SI_MARGIN_MAX_VOLTAGE_V: f64 = 0.90;
/// BER at/under which an offset "passes".
pub const SI_MARGIN_DEFAULT_BER_TARGET: f64 = 1.0e-3;

/// `SiMarginCmd_t`: go to normal settings (clear both offsets).
pub const SI_MARGIN_NO_COMMAND: i32 = 0;
/// `SiMarginCmd_t`: report margining capabilities (grid/limits).
pub const SI_MARGIN_REPORT_CAPS: i32 = 1;
/// `SiMarginCmd_t`: payload = error-count limit at a step.
pub const SI_MARGIN_SET_ERROR_LIMIT: i32 = 2;
/// `SiMarginCmd_t`: clear accumulated error count / status.
pub const SI_MARGIN_CLEAR_ERROR_LOG: i32 = 3;
/// `SiMarginCmd_t`: payload = signed timing step index.
pub const SI_MARGIN_STEP_TIMING: i32 = 4;
/// `SiMarginCmd_t`: payload = signed voltage step index.
pub const SI_MARGIN_STEP_VOLTAGE: i32 = 5;
/// `SiMarginCmd_t`: report error count at the current step.
pub const SI_MARGIN_REPORT_STATUS: i32 = 6;

/// C `SiMarginResp_t`: the response of one margining command.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiMarginResp {
    /// 1 if the command was recognized + executed.
    pub valid: i32,
    /// Echoed command.
    pub cmd: i32,
    /// Current timing step index (signed).
    pub timing_step: i32,
    /// Current voltage step index (signed).
    pub voltage_step: i32,
    /// Applied timing offset (UI).
    pub time_offset_ui: f64,
    /// Applied voltage offset (volts).
    pub volt_offset_v: f64,
    /// Errors measured at the current step.
    pub error_count: i64,
    /// Bits measured at the current step.
    pub bit_count: i64,
    /// `error_count / bit_count` at the current step.
    pub ber: f64,
    /// 1 if `error_count` exceeds the configured error limit.
    pub error_limit_exceeded: i32,
    /// Max |timing step| each side of default.
    pub num_timing_steps: i32,
    /// Max |voltage step| each side of default.
    pub num_voltage_steps: i32,
    /// Offset at the max timing step.
    pub max_timing_offset_ui: f64,
    /// Offset at the max voltage step.
    pub max_voltage_offset_v: f64,
    /// UI per timing step.
    pub step_timing_ui: f64,
    /// Volts per voltage step.
    pub step_voltage_v: f64,
}

/// The process-global measurement parameters of `si_margin.c` (`g_ber_target`, `g_nsym`, `g_warmup`), shared by all nodes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarginShared {
    /// BER at/under which an offset passes.
    pub ber_target: f64,
    /// Data symbols per offset (x16 UI = bits).
    pub nsym: i64,
    /// Symbols to reach channel/EQ steady state.
    pub warmup: i32,
}

impl Default for MarginShared {
    /// The C static initial values.
    fn default() -> Self {
        MarginShared { ber_target: SI_MARGIN_DEFAULT_BER_TARGET, nsym: 4000, warmup: 256 }
    }
}

/// C `SiMarginLane_t`: the per-lane command-protocol state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarginLane {
    /// Set once the lane's state has been initialised by the first command.
    pub inited: bool,
    /// Current timing step.
    pub timing_step: i32,
    /// Current voltage step.
    pub voltage_step: i32,
    /// Error-count limit.
    pub error_limit: i64,
    /// Errors measured at the last step.
    pub error_count: i64,
    /// Bits measured at the last step.
    pub bit_count: i64,
}

/// C `g_mstate[node][]`: the per-node, per-lane margining command state.
#[derive(Clone, Debug, Default)]
pub struct MarginNodeState {
    /// One entry per lane.
    pub lanes: [MarginLane; SI_MAX_LANES],
}

// C: si_margin.c:SiMarginSetParams
/// Tune the sweep engine: a non-positive argument leaves that parameter unchanged.
pub fn si_margin_set_params(sh: &mut MarginShared, ber_target: f64, nsym: i64, warmup: i32) {
    if ber_target > 0.0 {
        sh.ber_target = ber_target;
    }
    if nsym > 0 {
        sh.nsym = nsym;
    }
    if warmup > 0 {
        sh.warmup = warmup;
    }
}

// C: si_margin.c:SiMarginTimingStepToUi
/// Timing offset (UI) of a signed timing step.
pub fn si_margin_timing_step_to_ui(step: i32) -> f64 {
    step as f64 * (SI_MARGIN_MAX_TIMING_UI / SI_MARGIN_NUM_TIMING_STEPS as f64)
}

// C: si_margin.c:SiMarginVoltageStepToV
/// Voltage offset (volts) of a signed voltage step.
pub fn si_margin_voltage_step_to_v(step: i32) -> f64 {
    step as f64 * (SI_MARGIN_MAX_VOLTAGE_V / SI_MARGIN_NUM_VOLTAGE_STEPS as f64)
}

// C: si_margin.c:margin_byte_next
/// Deterministic PRBS byte source (xorshift32). DATA bytes (<= 0xff) so every symbol traverses the waveform; the high
/// symbol bits are 0 (the -V rail), so both rails are exercised exactly as in the Phase-E BER KAT.
fn margin_byte_next(st: &mut u32) -> u32 {
    let mut x = *st;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *st = x;
    x & 0xff
}

// C: si_margin.c:SiMarginMeasureAt
/// Low-level measurement at a fixed (time, voltage) offset. Deterministic: the lane is reset (clean, re-seeded start) and a
/// fixed PRBS stream is driven, so the BER depends only on (lane, node, offsets) + the configured channel/EQ/noise.
/// Returns `(ber, bits, errors)`; `(0.0, 0, 0)` for an out-of-range lane/node.
pub fn si_margin_measure_at(
    sh: &MarginShared,
    sn: &mut SiNodeState,
    lane: usize,
    time_off_ui: f64,
    volt_off_v: f64,
) -> (f64, i64, i64) {
    if sn.node >= SI_MAX_NODES || lane >= SI_MAX_LANES {
        return (0.0, 0, 0);
    }

    // Deterministic clean start: resets the lane RNG (noise/jitter), channel ISI history, EQ history, and clears any prior
    // margining offset.
    si_reset_lane_state(sn, lane, SI_DIR_TX);

    // Install the measurement offsets at the slicer.
    si_set_margin_offsets(sn, lane, time_off_ui, volt_off_v);

    let mut st: u32 = 0x9E37_79B9u32 ^ (((sn.node * SI_MAX_LANES + lane) as i32 as u32).wrapping_mul(2654435761u32));
    if st == 0 {
        st = 0x1234_5678;
    }

    // Warm up the channel/EQ to steady state (history is a deterministic function of this fixed warm-up sequence once it
    // exceeds the channel memory).
    for _ in 0..sh.warmup {
        let b = margin_byte_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }

    // Measure.
    si_ber_reset(sn, lane);
    for _ in 0..sh.nsym {
        let b = margin_byte_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }

    si_get_ber(sn, lane)
}

// C: si_margin.c:margin_from_profile
/// Margin from a symmetric BER-vs-offset profile: the largest |offset| reachable contiguously from the centre (offset 0) with
/// BER <= target. Returns min(posReach, negReach) -- the symmetric (guaranteed) half-opening. 0 if the eye centre itself
/// fails the target.
fn margin_from_profile(offsets: &[f64], ber: &[f64], steps: i32, target: f64) -> f64 {
    if steps <= 0 {
        return 0.0;
    }
    let steps = steps as usize;

    // Locate the centre index (offset closest to 0).
    let mut c = 0usize;
    let mut best = 1.0e30f64;
    for i in 0..steps {
        let a = if offsets[i] < 0.0 { -offsets[i] } else { offsets[i] };
        if a < best {
            best = a;
            c = i;
        }
    }

    // Centre must pass for the eye to be open at all.
    if !(ber[c] <= target) {
        return 0.0;
    }

    // Walk up (positive side) while contiguous BER stays <= target.
    let mut pos_reach = if offsets[c] >= 0.0 { offsets[c] } else { 0.0 };
    for i in (c + 1)..steps {
        if ber[i] <= target {
            pos_reach = offsets[i];
        } else {
            break;
        }
    }

    // Walk down (negative side).
    let mut neg_reach = if offsets[c] <= 0.0 { -offsets[c] } else { 0.0 };
    for i in (0..c).rev() {
        if ber[i] <= target {
            neg_reach = -offsets[i];
        } else {
            break;
        }
    }

    if pos_reach < neg_reach { pos_reach } else { neg_reach }
}

// C: si_margin.c:scan
/// Timing / voltage sweep. C keeps 1024-entry local scratch used when the caller passes no (or only one) array and the sweep
/// fits; with more steps and a missing array there is no scratch and the sweep returns 0 after measuring (ported as is).
fn scan(
    sh: &MarginShared,
    sn: &mut SiNodeState,
    lane: usize,
    max_offset: f64,
    steps: i32,
    offsets: Option<&mut [f64]>,
    ber_out: Option<&mut [f64]>,
    is_voltage: bool,
) -> f64 {
    if steps <= 0 || sn.node >= SI_MAX_NODES || lane >= SI_MAX_LANES {
        return 0.0;
    }
    let n = steps as usize;

    // C: `off = (offsets && ber_out) ? offsets : (use_local ? loff : offsets)`, `ber = ber_out ? ber_out : (use_local ?
    // lber : ber_out)`. Values are computed in local vectors and copied to the caller's slice where C writes it.
    let use_local = n <= 1024;
    let off_to_caller = offsets.is_some() && (ber_out.is_some() || !use_local);
    let off_exists = off_to_caller || use_local;
    let ber_to_caller = ber_out.is_some();
    let ber_exists = ber_to_caller || use_local;

    let mut off_v = vec![0.0f64; n];
    let mut ber_v = vec![0.0f64; n];

    for i in 0..n {
        let frac = if steps == 1 { 0.0 } else { i as f64 / (steps - 1) as f64 };
        let offset = -max_offset + 2.0 * max_offset * frac; // -max .. +max

        let t = if is_voltage { 0.0 } else { offset };
        let v = if is_voltage { offset } else { 0.0 };
        let (b, _, _) = si_margin_measure_at(sh, sn, lane, t, v);

        off_v[i] = offset;
        ber_v[i] = b;
    }

    // Restore the slicer to normal settings (offset 0) after the sweep.
    si_set_margin_offsets(sn, lane, 0.0, 0.0);

    if off_to_caller {
        if let Some(o) = offsets {
            let m = o.len().min(n);
            o[..m].copy_from_slice(&off_v[..m]);
        }
    }
    if let Some(b) = ber_out {
        let m = b.len().min(n);
        b[..m].copy_from_slice(&ber_v[..m]);
    }

    if !off_exists || !ber_exists {
        return 0.0; // caller wanted no data and we had no scratch
    }
    margin_from_profile(&off_v, &ber_v, steps, sh.ber_target)
}

// C: si_margin.c:SiMarginScanTime
/// Sweep the sampling-phase offset over `-max_offset_ui ..= +max_offset_ui` in `steps` points; returns the symmetric margin
/// (UI). `offsets` / `ber_out` receive the profile when given.
pub fn si_margin_scan_time(
    sh: &MarginShared,
    sn: &mut SiNodeState,
    lane: usize,
    max_offset_ui: f64,
    steps: i32,
    offsets: Option<&mut [f64]>,
    ber_out: Option<&mut [f64]>,
) -> f64 {
    scan(sh, sn, lane, max_offset_ui, steps, offsets, ber_out, false)
}

// C: si_margin.c:SiMarginScanVoltage
/// Sweep the slicer threshold offset over `-max_offset_v ..= +max_offset_v` in `steps` points; returns the symmetric margin
/// (volts). `offsets` / `ber_out` receive the profile when given.
pub fn si_margin_scan_voltage(
    sh: &MarginShared,
    sn: &mut SiNodeState,
    lane: usize,
    max_offset_v: f64,
    steps: i32,
    offsets: Option<&mut [f64]>,
    ber_out: Option<&mut [f64]>,
) -> f64 {
    scan(sh, sn, lane, max_offset_v, steps, offsets, ber_out, true)
}

// C: si_margin.c:margin_lane_ensure
/// Lazily initialise a lane's command state.
fn margin_lane_ensure(m: &mut MarginLane) {
    if !m.inited {
        m.timing_step = 0;
        m.voltage_step = 0;
        m.error_limit = 0;
        m.error_count = 0;
        m.bit_count = 0;
        m.inited = true;
    }
}

// C: si_margin.c:clampi
/// Clamp `v` into `lo..=hi`.
fn clampi(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        return lo;
    }
    if v > hi {
        return hi;
    }
    v
}

// C: si_margin.c:SiMarginCommand
/// Execute one margining command (`SI_MARGIN_*`; any other value gives `valid == 0`) on a lane and return the response
/// reflecting the lane's margining state.
pub fn si_margin_command(sh: &MarginShared, sn: &mut SiNodeState, lane: usize, cmd: i32, payload: i32) -> SiMarginResp {
    let mut r = SiMarginResp { cmd, ..Default::default() };

    // Capability fields are always meaningful.
    r.num_timing_steps = SI_MARGIN_NUM_TIMING_STEPS;
    r.num_voltage_steps = SI_MARGIN_NUM_VOLTAGE_STEPS;
    r.max_timing_offset_ui = SI_MARGIN_MAX_TIMING_UI;
    r.max_voltage_offset_v = SI_MARGIN_MAX_VOLTAGE_V;
    r.step_timing_ui = si_margin_timing_step_to_ui(1);
    r.step_voltage_v = si_margin_voltage_step_to_v(1);

    if sn.node >= SI_MAX_NODES || lane >= SI_MAX_LANES {
        r.valid = 0;
        return r;
    }

    margin_lane_ensure(&mut sn.margin.lanes[lane]);

    match cmd {
        SI_MARGIN_NO_COMMAND => {
            // Go to normal settings: clear both offsets at the slicer.
            let m = &mut sn.margin.lanes[lane];
            m.timing_step = 0;
            m.voltage_step = 0;
            si_set_margin_offsets(sn, lane, 0.0, 0.0);
            r.valid = 1;
        }
        SI_MARGIN_REPORT_CAPS => {
            r.valid = 1;
        }
        SI_MARGIN_SET_ERROR_LIMIT => {
            sn.margin.lanes[lane].error_limit = if payload < 0 { 0 } else { payload as i64 };
            r.valid = 1;
        }
        SI_MARGIN_CLEAR_ERROR_LOG => {
            let m = &mut sn.margin.lanes[lane];
            m.error_count = 0;
            m.bit_count = 0;
            r.valid = 1;
        }
        SI_MARGIN_STEP_TIMING => {
            let m = &mut sn.margin.lanes[lane];
            m.timing_step = clampi(payload, -SI_MARGIN_NUM_TIMING_STEPS, SI_MARGIN_NUM_TIMING_STEPS);
            let t = si_margin_timing_step_to_ui(m.timing_step);
            let v = si_margin_voltage_step_to_v(m.voltage_step);
            let (_, bits, errs) = si_margin_measure_at(sh, sn, lane, t, v);
            let m = &mut sn.margin.lanes[lane];
            m.error_count = errs;
            m.bit_count = bits;
            r.valid = 1;
        }
        SI_MARGIN_STEP_VOLTAGE => {
            let m = &mut sn.margin.lanes[lane];
            m.voltage_step = clampi(payload, -SI_MARGIN_NUM_VOLTAGE_STEPS, SI_MARGIN_NUM_VOLTAGE_STEPS);
            let t = si_margin_timing_step_to_ui(m.timing_step);
            let v = si_margin_voltage_step_to_v(m.voltage_step);
            let (_, bits, errs) = si_margin_measure_at(sh, sn, lane, t, v);
            let m = &mut sn.margin.lanes[lane];
            m.error_count = errs;
            m.bit_count = bits;
            r.valid = 1;
        }
        SI_MARGIN_REPORT_STATUS => {
            r.valid = 1;
        }
        _ => {
            r.valid = 0;
        }
    }

    // Common response fields reflecting the current margining state.
    let m = &sn.margin.lanes[lane];
    r.timing_step = m.timing_step;
    r.voltage_step = m.voltage_step;
    r.time_offset_ui = si_margin_timing_step_to_ui(m.timing_step);
    r.volt_offset_v = si_margin_voltage_step_to_v(m.voltage_step);
    r.error_count = m.error_count;
    r.bit_count = m.bit_count;
    r.ber = if m.bit_count > 0 { m.error_count as f64 / m.bit_count as f64 } else { 0.0 };
    r.error_limit_exceeded = if m.error_limit > 0 && m.error_count > m.error_limit { 1 } else { 0 };

    r
}
