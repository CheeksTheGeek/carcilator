// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated JESD79-2F tables (`generated.rs`, produced by `tools/ddr2/gen_tables.py` from `docs/ref/ddr2/*.toml`). These are the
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
    /// 1 (KB) or 2 (KB) page size of tRRD / tFAW rows (JESD79-2F 2.4 Tables 2-7).
    Page(u32),
    /// tRFC rows: density in Mb.
    Density(u32),
    /// tREFI rows: `hot` = 85 C < TCASE <= 95 C.
    Temp {
        hot: bool,
    },
}

/// A symbolic cell of `timing.toml`, one variant per distinct printed expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula {
    /// WR + RU(tRP / tCK) (specific note 33).
    Tdal,
    /// tRFC(min) + 10 ns.
    TrfcPlus10ns,
    /// n - AL clocks.
    NMinusAl(u32),
    /// tIS + tCK + tIH.
    TDelay,
    TacMin,
    TacMax,
    /// tAC(max) + x ps.
    TacMaxPlus(i64),
    /// tAC(min) + x ps.
    TacMinPlus(i64),
    /// 2 x tAC(min).
    TwoTacMin,
    /// (tck_x2 / 2) x tCK + tAC(max) + plus ps.
    TckMulTacMaxPlus {
        tck_x2: i64,
        plus: i64,
    },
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

pub const GRADES: [&str; 4] = ["DDR2-400", "DDR2-533", "DDR2-667", "DDR2-800"];

#[derive(Clone, Copy, Debug)]
pub struct SpeedBin {
    pub name: &'static str,
    pub grade: usize,
    pub cl_nrcd_nrp: &'static str,
    pub trcd_ps: i64,
    pub trp_ps: i64,
    pub trc_ps: i64,
    pub tras_ps: i64,
    pub src: &'static str,
}

/// One (bin, CL) cell of the tCK matrix: `tck_min_ps` inclusive (0 for an Optional cell); the maximum is 8000 ps for every grade.
#[derive(Clone, Copy, Debug)]
pub struct ClCell {
    pub bin: &'static str,
    pub cl: u32,
    pub tck_min_ps: i64,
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
