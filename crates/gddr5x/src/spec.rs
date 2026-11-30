// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Types of the generated timing table (`generated.rs`, written by tools/gddr5x/gen_timing.py from docs/ref/gddr5x/timing.toml).

/// Where a number comes from (docs/ref/gddr5x/README.md, "Table 54 has no numbers").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// Printed in JESD232A.01.
    Spec,
    /// Computed by a rule the standard prints (rounding, tREFI / 16, ...).
    Formula,
    /// DEFINED HERE: the standard leaves the value to the vendor datasheet.
    Defined,
}

/// One (grade, density) cell of a parameter. `grade` / `dens` = -1 apply to every grade / density; a specific one overrides.
/// Values: picoseconds for ns / us / ms / ps rows, millionths of a clock for tCK rows.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub grade: i8,
    pub dens: i8,
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// A maximum given as an expression of another parameter ("9*tREFI").
    pub max_expr: Option<&'static str>,
}

/// A named timing parameter.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    /// The unit printed in the standard: ns, us, ms, ps, tCK, MHz.
    pub unit: &'static str,
    pub src: Src,
    /// The checker rule (rules.rs) that enforces it, or `output` / `info` (produced / not checked by the model).
    pub rule: &'static str,
    pub cite: &'static str,
    pub entries: &'static [Entry],
}
