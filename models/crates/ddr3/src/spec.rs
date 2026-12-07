// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated JESD79-3F tables (`generated.rs`, produced by `tools/ddr3/gen_tables.py` from
//! `docs/ref/ddr3/*.toml`). These are the raw, as-printed rows; [`crate::timing`], [`crate::speedbin`],
//! [`crate::command`] and [`crate::mr`] interpret them.

/// Printed unit column of a `timing.toml` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Nck,
    Ps,
    Ns,
    Us,
    /// tCK(avg): a fraction of the clock period.
    Tck,
    /// Unit column blank (the row's form carries its own units).
    Blank,
}

/// Page size of tRRD / tFAW rows (JESD79-3F §2.11, pp.15-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSize {
    K1,
    K2,
}

/// The AC / DC input level a setup or hold base value is referenced to (Tables 70, 76).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    AC175,
    AC150,
    AC135,
    AC125,
    DC100,
}

/// Variant key of a row (rows otherwise unique per name and grade).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    None,
    Page(PageSize),
    /// tRFC rows: density in Mb.
    Density(u32),
    /// tREFI rows: `hot` = 85 C < Tcase <= 95 C.
    Temp {
        hot: bool,
    },
    /// tIS/tIH/tDS/tDH base values: the reference level.
    Level(Level),
    /// tWRPDEN / tWRAPDEN burst-mode variants.
    Burst(&'static str),
}

/// A symbolic cell of `timing.toml`, one variant per distinct printed expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula {
    TckAbsMin,
    TckAbsMax,
    TerrNper {
        max: bool,
    },
    /// WR + roundup(tRP / tCK(avg)).
    Tdal,
    TrfcPlus10ns,
    Tdllk,
    TckePlus1,
    Tcke,
    NineTrefi,
    RlPlus4Plus1,
    /// WL + burst + roundup(tWR / tCK).
    WlPlusBurstPlusTwr {
        burst: u32,
    },
    /// WL + burst + WR + 1.
    WlPlusBurstPlusWrPlus1 {
        burst: u32,
    },
    Tmod,
    WlMinus2,
    WlMinus1,
}

/// One min or max cell as printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lim {
    /// Dash or not printed: no limit.
    Absent,
    /// A number in the row's unit, in thousandths (`exclusive` = printed with '<').
    Value {
        milli: i64,
        exclusive: bool,
    },
    /// max(nck nCK, ns ns).
    MaxNckNs {
        nck: u32,
        ns_milli: i64,
    },
    /// max(nck nCK, formula).
    MaxNckFormula {
        nck: u32,
        formula: Formula,
    },
    Formula(Formula),
    /// "See 12.3 Standard Speed Bins".
    SpeedBin,
    SeeNote(u16),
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

pub const GRADES: [&str; 6] = [
    "DDR3-800",
    "DDR3-1066",
    "DDR3-1333",
    "DDR3-1600",
    "DDR3-1866",
    "DDR3-2133",
];

#[derive(Clone, Copy, Debug)]
pub struct SpeedBin {
    pub name: &'static str,
    pub grade: usize,
    pub cl_nrcd_nrp: &'static str,
    /// tAA = tRCD = tRP (ps).
    pub taa_ps: i64,
    pub trc_ps: i64,
    pub tras_ps: i64,
    /// The lower value printed in parentheses (notes 5, 11, 14) for devices supporting the optional down-bin CLs.
    pub taa_opt_ps: Option<i64>,
    pub trc_opt_ps: Option<i64>,
    pub optional_bin: bool,
    pub supported_cl: &'static str,
    pub src: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct ClRow {
    pub bin: &'static str,
    pub cl: u32,
    pub cwl: u32,
    pub reserved: bool,
    pub optional: bool,
    /// tCK(avg) band in ps: min inclusive, max exclusive unless `max_incl`.
    pub tck_min_ps: i64,
    pub tck_max_ps: i64,
    pub max_incl: bool,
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
    pub a12: &'static str,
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

/// One supported cell of a derating table: the setup / hold correction in ps at (slew, reference slew) in thousandths of V/ns.
#[derive(Clone, Copy, Debug)]
pub struct DeratingCell {
    pub table: &'static str,
    pub kind: &'static str,
    pub threshold: &'static str,
    pub grades: &'static str,
    /// CMD/ADD slew (tIS/tIH) or DQ slew (tDS/tDH).
    pub slew_milli: i64,
    /// CK,CK# differential slew (tIS/tIH) or DQS,DQS# differential slew (tDS/tDH).
    pub ref_slew_milli: i64,
    pub d_setup_ps: i64,
    pub d_hold_ps: i64,
}
