// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated JESD235D tables (`generated.rs`, produced by `tools/hbm2/gen_ref.py` from the same data as
//! `docs/ref/hbm2/*.toml`). Raw, as-transcribed rows; [`crate::timing`] interprets them.

/// A limit cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum L {
    /// No limit / not printed.
    None,
    /// Picoseconds.
    Ps(i64),
    /// Clocks.
    Nck(i64),
    /// Millionths of tCK.
    Tck(i64),
    /// MAX(nck nCK, ps).
    MaxNckPs(i64, i64),
    /// A formula evaluated by `timing.rs` from the mode registers and other rows.
    Sym(&'static str),
}

/// Which specification revision a row applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V {
    Both,
    Hbm1,
    Hbm2,
}

/// One timing parameter of one speed bin.
#[derive(Clone, Copy, Debug)]
pub struct TimingRow {
    pub name: &'static str,
    /// Density key for per-density rows (`4Gb`, `8Gb-die`), else empty.
    pub key: &'static str,
    pub group: &'static str,
    /// Index into [`BINS`].
    pub bin: usize,
    pub var: V,
    pub min: L,
    pub max: L,
    /// The value is not printed in JESD235D (vendor specific): fixed by this model, overridable.
    pub defined_here: bool,
    pub src: &'static str,
}

/// A speed bin (Table 67) with the defined-here latency defaults.
#[derive(Clone, Copy, Debug)]
pub struct BinRow {
    pub id: &'static str,
    pub gbps_x10: u32,
    pub tck_min_ps: i64,
    pub tck_max_ps: i64,
    pub fck_max_mhz: u32,
    pub rl: u32,
    pub wl: u32,
    pub wr: u32,
    pub ras: u32,
    pub imprp: u32,
}

/// One rule of the registry (docs/ref/hbm2/rules.toml).
#[derive(Clone, Copy, Debug)]
pub struct RuleRow {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    pub defined_here: bool,
    pub src: &'static str,
}
