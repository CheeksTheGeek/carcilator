// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_compliance.c/.h. Port: group A5 (PORTING.md).
//!
//! Gen6-style behavioural compliance verdict of a configured lane: folded eye height, COM, voltage margin and timing margin
//! against a documented limit set (behavioural, not PCI-SIG numbers). The margin sweeps use the process-global
//! [`MarginShared`] parameters, passed explicitly.

use super::codec_si::{si_eye_reset, si_get_eye, si_process_symbol_tx, SiNodeState};
use super::com::si_com_compute;
use super::eq::si_eq_optimize;
use super::margin::{si_margin_scan_time, si_margin_scan_voltage, MarginShared};

/// C `SiComplianceLimits_t`: the pass limits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiComplianceLimits {
    /// Minimum folded eye opening, volts.
    pub min_eye_height_v: f64,
    /// Minimum Channel Operating Margin, dB.
    pub min_com_db: f64,
    /// Minimum voltage margin, volts.
    pub min_volt_margin_v: f64,
    /// Minimum timing margin, UI.
    pub min_time_margin_ui: f64,
}

/// C `SiComplianceResult_t`: the measured values and per-check verdicts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiComplianceResult {
    /// Measured folded eye height (V).
    pub eye_height_v: f64,
    /// Measured COM (dB).
    pub com_db: f64,
    /// Measured voltage margin (V).
    pub volt_margin_v: f64,
    /// Measured timing margin (UI).
    pub time_margin_ui: f64,
    /// Eye check passed.
    pub eye_pass: bool,
    /// COM check passed.
    pub com_pass: bool,
    /// Voltage-margin check passed.
    pub volt_pass: bool,
    /// Timing-margin check passed.
    pub time_pass: bool,
    /// Logical AND of the four.
    pub pass: bool,
}

// C: si_compliance.c:SiComplianceDefaultLimits
/// The documented Gen6-style limit set.
pub fn si_compliance_default_limits() -> SiComplianceLimits {
    SiComplianceLimits {
        min_eye_height_v: 0.05,   // eye must be open by >= 50 mV
        min_com_db: 0.0,          // COM must be positive
        min_volt_margin_v: 0.10,  // >= 100 mV voltage margin at BER target
        min_time_margin_ui: 0.15, // >= 0.15 UI timing margin
    }
}

// C: si_compliance.c:measure_eye
/// Warm up the per-lane SI state with a PRBS burst, then fold a clean eye so `si_get_eye` reflects steady state for this
/// channel/EQ configuration.
fn measure_eye(sn: &mut SiNodeState, lane: usize) -> f64 {
    let mut st: u32 = 0xC0DEu32 ^ ((sn.node * 16 + lane) as u32);
    for _ in 0..400 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_eye_reset(sn, lane);
    for _ in 0..2000 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    let (h, _w) = si_get_eye(sn, lane);
    h
}

// C: si_compliance.c:SiComplianceCheck
/// Run the compliance checks of a lane (`apply_eq` converges and installs the equalizer first) against `limits` (`None`
/// means the default limits), fill `out`, and return the overall verdict.
pub fn si_compliance_check(
    msh: &MarginShared,
    sn: &mut SiNodeState,
    lane: usize,
    apply_eq: bool,
    limits: Option<&SiComplianceLimits>,
    out: &mut SiComplianceResult,
) -> bool {
    let deflim = si_compliance_default_limits();
    let limits = limits.unwrap_or(&deflim);

    if apply_eq {
        let _ = si_eq_optimize(sn, lane); // install eye-maximizing EQ
    }

    out.eye_height_v = measure_eye(sn, lane);
    out.com_db = si_com_compute(sn, lane, apply_eq);
    out.volt_margin_v = si_margin_scan_voltage(msh, sn, lane, 1.0, 21, None, None);
    out.time_margin_ui = si_margin_scan_time(msh, sn, lane, 0.5, 21, None, None);

    out.eye_pass = out.eye_height_v >= limits.min_eye_height_v;
    out.com_pass = out.com_db >= limits.min_com_db;
    out.volt_pass = out.volt_margin_v >= limits.min_volt_margin_v;
    out.time_pass = out.time_margin_ui >= limits.min_time_margin_ui;
    out.pass = out.eye_pass && out.com_pass && out.volt_pass && out.time_pass;

    out.pass
}
