// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JTAG (IEEE 1149.1): the TAP controller state machine, a TAP model with IR / DR scan, BYPASS, IDCODE, EXTEST, SAMPLE/PRELOAD and a
//! user data register, a scan driver (IR / DR shifts, IDCODE read, BYPASS chain measurement, multi-device chains) and a checker of
//! TCK / TMS / TDI / TDO timing relative to the TCK edges.
//!
//! IEEE 1149.1 itself is not public. The rules come from public material, cited per rule: the TI "IEEE Std 1149.1 (JTAG)
//! Testability Primer", SSYA002C (`/mnt/ssd/carc-models-specs/periph/TI-ssya002c.pdf`, "TI primer" below, page numbers are its
//! chapter 3 pages 3-5 to 3-14): the 16-state controller and its TMS transitions, TMS / TDI sampled on the rising edge of TCK and
//! TDO changing on the falling edge, five TCKs with TMS high reach Test-Logic-Reset, the first action of a scan is a capture, the two
//! least significant bits of the instruction register capture 01, BYPASS = all ones, EXTEST = all zeros, SAMPLE/PRELOAD vendor code,
//! the 32-bit device identification register (version 31:28, part 27:12, manufacturer 11:1, fixed 1 in bit 0), IDCODE selected after
//! reset when present. What the primer does not state (numeric timing, update on the falling edge, TDO high-Z outside the shift
//! states, behaviour for unimplemented instruction codes) is "defined here" and says so.

pub mod bench;
pub mod checker;
pub mod driver;
pub mod tap;

pub use bench::Rig;
pub use checker::{Checker, CheckerCfg, Rule};
pub use driver::{Driver, DriverCfg, Scan};
pub use tap::{Tap, TapCfg, TapExt};

/// The 16 TAP controller states (TI primer Figure 3-3, p. 3-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    TestLogicReset,
    RunTestIdle,
    SelectDr,
    CaptureDr,
    ShiftDr,
    Exit1Dr,
    PauseDr,
    Exit2Dr,
    UpdateDr,
    SelectIr,
    CaptureIr,
    ShiftIr,
    Exit1Ir,
    PauseIr,
    Exit2Ir,
    UpdateIr,
}

impl State {
    pub const ALL: [State; 16] = [
        State::TestLogicReset,
        State::RunTestIdle,
        State::SelectDr,
        State::CaptureDr,
        State::ShiftDr,
        State::Exit1Dr,
        State::PauseDr,
        State::Exit2Dr,
        State::UpdateDr,
        State::SelectIr,
        State::CaptureIr,
        State::ShiftIr,
        State::Exit1Ir,
        State::PauseIr,
        State::Exit2Ir,
        State::UpdateIr,
    ];

    /// The next state for TMS sampled at a rising TCK edge (Figure 3-3).
    pub fn next(self, tms: bool) -> State {
        use State::*;
        match (self, tms) {
            (TestLogicReset, true) => TestLogicReset,
            (TestLogicReset, false) => RunTestIdle,
            (RunTestIdle, true) => SelectDr,
            (RunTestIdle, false) => RunTestIdle,
            (SelectDr, true) => SelectIr,
            (SelectDr, false) => CaptureDr,
            (CaptureDr, true) => Exit1Dr,
            (CaptureDr, false) => ShiftDr,
            (ShiftDr, true) => Exit1Dr,
            (ShiftDr, false) => ShiftDr,
            (Exit1Dr, true) => UpdateDr,
            (Exit1Dr, false) => PauseDr,
            (PauseDr, true) => Exit2Dr,
            (PauseDr, false) => PauseDr,
            (Exit2Dr, true) => UpdateDr,
            (Exit2Dr, false) => ShiftDr,
            (UpdateDr, true) => SelectDr,
            (UpdateDr, false) => RunTestIdle,
            (SelectIr, true) => TestLogicReset,
            (SelectIr, false) => CaptureIr,
            (CaptureIr, true) => Exit1Ir,
            (CaptureIr, false) => ShiftIr,
            (ShiftIr, true) => Exit1Ir,
            (ShiftIr, false) => ShiftIr,
            (Exit1Ir, true) => UpdateIr,
            (Exit1Ir, false) => PauseIr,
            (PauseIr, true) => Exit2Ir,
            (PauseIr, false) => PauseIr,
            (Exit2Ir, true) => UpdateIr,
            (Exit2Ir, false) => ShiftIr,
            (UpdateIr, true) => SelectDr,
            (UpdateIr, false) => RunTestIdle,
        }
    }

    pub fn is_shift(self) -> bool {
        matches!(self, State::ShiftDr | State::ShiftIr)
    }
}

/// The TAP input pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pins {
    pub tck: bool,
    pub tms: bool,
    pub tdi: bool,
    /// The optional asynchronous reset, active LOW.
    pub trst_n: bool,
}

impl Default for Pins {
    fn default() -> Pins {
        Pins { tck: false, tms: true, tdi: false, trst_n: true }
    }
}

/// TDO and its output enable (TDO is high impedance outside the shift states: defined here, widely documented).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tdo {
    pub tdo: bool,
    pub oe: bool,
}
