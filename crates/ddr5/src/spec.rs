// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated table (tools/ddr5/gen_timing.py -> generated.rs).

/// One limit cell of an AC table (the `value_forms` of docs/ref/ddr5/timing.toml).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lim {
    /// Cell absent (no limit on that side).
    None,
    Nck(i64),
    Ps(i64),
    /// `Ps` bound printed with a leading `<` (tCK(avg) max).
    PsExcl(i64),
    /// max(a nCK, b ps)
    Max(i64, i64),
    /// thousandths of tCK
    TckMilli(i64),
    /// Symbolic: resolved by the device from mode-register state.
    Expr(&'static str),
    /// Printed TBD.
    Tbd,
}

/// One `[[param]]` of timing.toml.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub name: &'static str,
    pub grade: u32,
    /// Speed bin letter for the core rows, '-' otherwise.
    pub bin: char,
    /// Density (Gb) for the refresh rows, 0 otherwise.
    pub density: u32,
    /// "normal" / "fgr" for tREFI rows, "" otherwise.
    pub mode: &'static str,
    pub min: Lim,
    pub max: Lim,
    pub src: &'static str,
}
