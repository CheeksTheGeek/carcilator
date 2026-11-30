// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A player for the Jam programming and test language (Altera "Jam Programming & Test Language Specification", version 0.9, and the
//! "Jam Player User Guide" entry points), driving a JTAG chain through the `periph` JTAG driver.
//!
//! * [`execute`] runs a program (`jam_execute`): initialisation list, EXIT code, error and error line, PRINT messages, EXPORTs.
//! * [`check_crc`] and [`get_notes`] do `jam_check_crc` and `jam_get_note` without executing.
//! * [`JamJtag`] is the hardware callback (`jam_jtag_io` / `jam_delay`); [`RigJtag`] implements it over `periph::jtag::Rig`, the Carcilator
//!   host in `crates/stapl-carc` over a simulated pin interface.
//!
//! Not supported (not documented in the files available): the byte-code `.jbc` format, `VECTOR` / `VMAP` (the Altera player does not
//! support them either), and the STAPL (JESD71) language of newer Quartus `.jam` files (`ACTION` / `PROCEDURE`). See `docs/ref/stapl/README.md`.

pub mod data;
pub mod lex;
pub mod parse;
mod rig;
pub mod vm;

pub use rig::RigJtag;
pub use vm::Config;

/// Why a program stopped: the codes are defined here (the Altera header `jamexprt.h` is not available).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JamError {
    Syntax = 1,
    Undeclared,
    Redeclared,
    Type,
    Range,
    Index,
    Size,
    ReadOnly,
    Label,
    Stack,
    DivZero,
    State,
    NoExit,
    CrcStatement,
    StepLimit,
}

impl JamError {
    pub fn code(self) -> i32 {
        self as i32
    }
}

impl std::fmt::Display for JamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

/// The hardware interface (`jam_jtag_io`, `jam_delay`).
pub trait JamJtag {
    /// One TCK clock per `(tms, tdi)` pair; the result has one entry per clock: the TDO level at the rising edge of that clock (before the
    /// clock's effect, the convention of `periph::jtag::Driver`).
    fn clocks(&mut self, seq: &[(bool, bool)]) -> Vec<bool>;
    /// Do not return before `us` microseconds of (simulated) time have passed.
    fn delay_us(&mut self, us: u64);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The EXIT code when the program terminated by EXIT.
    pub exit_code: Option<i32>,
    pub error: Option<JamError>,
    /// 1-based line of the statement that failed.
    pub error_line: usize,
    pub messages: Vec<String>,
    pub exports: Vec<(String, i64)>,
    pub clocks: u64,
    pub delay_us: u64,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.exit_code == Some(0)
    }
}

/// `jam_execute`: run `src`; `init` is the initialisation list (`name=value`).
pub fn execute<J: JamJtag>(src: &str, init: &[(&str, i64)], jtag: &mut J) -> Outcome {
    execute_with(src, init, jtag, Config::default())
}

pub fn execute_with<J: JamJtag>(src: &str, init: &[(&str, i64)], jtag: &mut J, cfg: Config) -> Outcome {
    match vm::Vm::new(src, init, jtag, cfg) {
        Ok(v) => v.run(),
        Err((e, line)) => Outcome { error: Some(e), error_line: line, ..Outcome::default() },
    }
}

/// `jam_check_crc`: `Ok((expected, actual))`; the expected value is `None` when the program has no CRC statement.
pub fn check_crc(src: &str) -> Result<(Option<u16>, u16), JamError> {
    vm::crc(src).map_err(|e| e.0)
}

/// `jam_get_note`: all NOTE statements, or the value of one key (case-insensitive).
pub fn get_notes(src: &str) -> Result<Vec<(String, String)>, JamError> {
    vm::notes(src).map_err(|e| e.0)
}

pub fn get_note(src: &str, key: &str) -> Option<String> {
    get_notes(src).ok()?.into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
}
