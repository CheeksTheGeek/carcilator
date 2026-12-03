// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated JESD79F tables (`generated.rs`, produced by `tools/ddr1/gen_tables.py` from `docs/ref/ddr1/*.toml`). These are the
//! raw, as-printed rows; [`crate::timing`], [`crate::command`] and [`crate::mr`] interpret them.

/// Printed unit column of a `timing.toml` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Nck,
    Ps,
    Ns,
    Us,
    /// A fraction of the clock period.
    Tck,
}

/// Variant key of a row (rows otherwise unique per name and grade).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    None,
    /// tRFC / tXSNR / tREFI rows: density in Mb.
    Density(u32),
}

/// A symbolic cell of `timing.toml`, one variant per distinct printed expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula {
    /// (tWR / tCK) + (tRP / tCK), each rounded up (note 27).
    Tdal,
}

/// One min or max cell as printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lim {
    /// Dash or not printed: no limit.
    Absent,
    /// A number in the row's unit, in thousandths.
    Value(i64),
    Formula(Formula),
}

#[derive(Clone, Copy, Debug)]
pub struct TimingRow {
    pub name: &'static str,
    /// Index into [`GRADES`].
    pub grade: usize,
    pub variant: Variant,
    pub min: Lim,
    pub max: Lim,
    pub unit: Unit,
    pub src: &'static str,
}

pub const GRADES: [&str; 4] = ["DDR200", "DDR266", "DDR333", "DDR400"];

#[derive(Clone, Copy, Debug)]
pub struct SpeedBin {
    pub name: &'static str,
    pub grade: usize,
    pub cl_nrcd_nrp: &'static str,
    pub trcd_ps: i64,
    pub trp_ps: i64,
    pub trc_ps: i64,
    pub tras_ps: i64,
    pub tras_max_ps: i64,
    pub trrd_ps: i64,
    pub twr_ps: i64,
    pub src: &'static str,
}

/// One (bin, CL) cell of the tCK matrix: CL in half clocks (`cl_x2` = 4 for CL 2, 5 for CL 2.5, 6 for CL 3), tCK min / max in ps.
#[derive(Clone, Copy, Debug)]
pub struct ClCell {
    pub bin: &'static str,
    pub cl_x2: u32,
    pub tck_min_ps: i64,
    pub tck_max_ps: i64,
    pub optional: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CommandRow {
    pub abbr: &'static str,
    pub name: &'static str,
    pub cke_prev: &'static str,
    pub cke: &'static str,
    pub cs: &'static str,
    pub ras: &'static str,
    pub cas: &'static str,
    pub we: &'static str,
    pub ba: &'static str,
    pub a_other: &'static str,
    pub a10: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct CkeRow {
    pub state: &'static str,
    pub prev: &'static str,
    pub cur: &'static str,
    pub command: &'static str,
    pub action: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct MrField {
    pub mr: u32,
    pub name: &'static str,
    pub bits: &'static [&'static str],
    pub codes: &'static [(&'static str, &'static str)],
}
