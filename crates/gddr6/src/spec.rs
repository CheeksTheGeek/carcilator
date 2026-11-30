// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated tables (`gen_timing.rs`, `gen_tables.rs`), produced from `docs/ref/gddr6` by `tools/gddr6`.

/// Unit of a timing parameter value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Ps,
    Ns,
    Us,
    Ms,
    Tck,
    Ui,
    Mhz,
    Twck,
}

/// Where a number comes from: printed in JESD250D, computed by a printed formula, or DEFINED HERE (README Resolved 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    Spec,
    Formula,
    Defined,
}

/// One row of `timing.toml`.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub unit: Unit,
    pub grade: &'static str,
    pub density: &'static str,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub src: Src,
    pub cite: &'static str,
    pub rule: &'static str,
}

/// One command of the truth table (Table 30): per CK cycle the 11 CA values (CA10..CA0) at the rising and the falling edge.
#[derive(Clone, Copy, Debug)]
pub struct CmdRow {
    pub name: &'static str,
    pub symbol: &'static str,
    pub cke_prev: u8,
    pub cke_cur: u8,
    pub cycles: &'static [(&'static str, &'static str)],
}

/// One mode register field.
#[derive(Clone, Copy, Debug)]
pub struct MrField {
    pub mr: u8,
    pub name: &'static str,
    pub hi: u8,
    pub lo: u8,
}
