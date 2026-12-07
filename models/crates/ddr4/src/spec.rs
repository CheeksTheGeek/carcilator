// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated JESD79-4C tables (`generated.rs`, produced by `tools/ddr4/gen_tables.py` from
//! `docs/ref/ddr4/*.toml`). These are the raw, as-printed rows; [`crate::timing`], [`crate::speedbin`],
//! [`crate::command`] and [`crate::mr`] interpret them.

/// Printed unit column of a `timing.toml` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Nck,
    Ps,
    Ns,
    Us,
    /// tCK or tCK(avg): a fraction of the clock period.
    Tck,
    /// tCK(avg)/2 (UI-relative read data timings).
    HalfTck,
    /// Unit interval = tCK(avg)min / 2 of the grade (note 36).
    Ui,
    /// Unit column blank or '-' (the row's form carries its own units).
    Blank,
}

/// Page-size variant of tRRD/tFAW rows (2K = x16, 1K = x8, 1/2K = x4; JESD79-4C §2.8 Tables 4-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSize {
    K2,
    K1,
    Half,
}

/// The 16 Gb tRFC setting (JESD79-4C §13.4 Table 169/170, note 51).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RfcOption {
    #[default]
    Default,
    Optional1,
    Optional2,
}

/// Variant key of a row (rows otherwise unique per name and grade).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    None,
    Page(PageSize),
    Density {
        gb: u32,
        option: RfcOption,
    },
    /// tREFI rows: fine-granularity mode 1/2/4, `hot` = 85 C < Tcase <= 95 C.
    Refresh {
        mode: u32,
        hot: bool,
    },
}

/// A symbolic cell of `timing.toml`, one variant per distinct printed expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula {
    TmodPlusTcpded,
    TmodPlusTcal,
    /// WL + burst + WR + 1 (tWRAPDEN, tWRAPBC4DEN).
    WlPlusBurstPlusWrPlus1 {
        burst: u32,
    },
    /// WL + burst + roundup(tWR/tCK) (tWRPDEN, tWRPBC4DEN).
    WlPlusBurstPlusTwr {
        burst: u32,
    },
    Tmod,
    Txs,
    Txpr,
    TxmpPlusTxsdll,
    TmodPlusAlPlusPl,
    TisPlusTih,
    Tdllk,
    Tcksrx,
    Tcke,
    TckePlus1,
    TckePlus1PlusPl,
    TckAvgMinPlusJitMin,
    TckAvgMaxPlusJitMax,
    RlPlus4Plus1,
    ProgrammedWrPlusNrp,
    TerrNper {
        max: bool,
    },
    Pl,
    PlPlusNs {
        ns_milli: i64,
    },
    MaxNckNsPlusPl {
        nck: u32,
        ns_milli: i64,
    },
    NineTrefi,
    TmodPlus4,
    TrfcPlus10ns,
    Trfc4Plus10ns,
    TrefiBase,
    TrefiBaseDiv(u32),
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
    /// base + max(nck nCK, ns ns).
    BasePlus {
        base: &'static str,
        nck: u32,
        ns_milli: i64,
    },
    Na,
    Blank,
    SeeNote(u16),
}

/// One `[[param]]` row of `timing.toml` (JESD79-4C §13.4 Tables 169/170, §13.2, §4.9.2).
#[derive(Clone, Copy, Debug)]
pub struct TimingRow {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// Index into [`crate::config::Grade::ALL`] (DDR4-1600 .. DDR4-3200 column); `None` = every grade (tREFI rows).
    pub grade: Option<usize>,
    pub variant: Variant,
    pub min: Lim,
    pub max: Lim,
    pub unit: Unit,
    pub notes: &'static [u16],
    pub src: &'static str,
}

/// One CL row of a speed-bin table (JESD79-4C §10 Tables 144-150).
#[derive(Clone, Copy, Debug)]
pub struct ClRow {
    pub cwl: &'static [u32],
    pub cl: u32,
    pub cl_dbi: u32,
    pub tck_min_ps: i64,
    pub tck_max_ps: i64,
    pub max_incl: bool,
    pub reserved: bool,
    pub optional: bool,
}

/// One speed bin (JESD79-4C §10 Tables 144-150). Times in ps.
#[derive(Clone, Copy, Debug)]
pub struct SpeedBinRow {
    pub name: &'static str,
    pub rate: u32,
    /// CL-nRCD-nRP as printed in the bin title (e.g. "16-16-16").
    pub cl_nrcd_nrp: &'static str,
    pub taa_min_ps: i64,
    pub taa_max_ps: i64,
    pub trcd_ps: i64,
    pub trp_ps: i64,
    pub tras_min_ps: i64,
    pub trc_ps: i64,
    pub taa_opt_ps: Option<i64>,
    pub trcd_opt_ps: Option<i64>,
    pub trp_opt_ps: Option<i64>,
    pub trc_opt_ps: Option<i64>,
    pub dbi_add: u32,
    pub supported_cl: &'static [u32],
    pub supported_cl_optional: &'static [u32],
    pub supported_cwl: &'static [u32],
    pub cl_rows: &'static [ClRow],
    pub src: &'static str,
}

/// tCK band -> allowed CWL pair (1st set, 2nd set) (JESD79-4C §10, §3.5 Table 21).
#[derive(Clone, Copy, Debug)]
pub struct CwlBand {
    pub cwl: &'static [u32],
    pub tck_min_ps: i64,
    pub tck_max_ps: i64,
    pub max_incl: bool,
}

/// One row of the command truth table (JESD79-4C §4.1 Table 35), cells as printed.
#[derive(Clone, Copy, Debug)]
pub struct CommandRow {
    pub abbr: &'static str,
    pub name: &'static str,
    pub cke_prev: &'static str,
    pub cke_cur: &'static str,
    pub cs_n: &'static str,
    pub act_n: &'static str,
    pub ras_n_a16: &'static str,
    pub cas_n_a15: &'static str,
    pub we_n_a14: &'static str,
    pub bg: &'static str,
    pub ba: &'static str,
    pub c2_c0: &'static str,
    pub a12_bc_n: &'static str,
    pub a17_a13_a11: &'static str,
    pub a10_ap: &'static str,
    pub a9_a0: &'static str,
    pub notes: &'static [u16],
}

/// One row of the CKE truth table (JESD79-4C §4.2 Table 36).
#[derive(Clone, Copy, Debug)]
pub struct CkeRow {
    pub current_state: &'static str,
    pub cke_prev: &'static str,
    pub cke_cur: &'static str,
    pub cmd_n: &'static str,
    pub action_n: &'static str,
    pub notes: &'static [u16],
}

/// One mode-register field (JESD79-4C §3.5 Tables 13-34). `bits` MSB first as printed; `encoding` = (code, meaning).
#[derive(Clone, Copy, Debug)]
pub struct MrFieldRow {
    pub name: &'static str,
    pub bits: &'static [&'static str],
    pub encoding: &'static [(&'static str, &'static str)],
}

/// One mode register.
#[derive(Clone, Copy, Debug)]
pub struct MrRow {
    pub index: u32,
    pub name: &'static str,
    pub select: &'static str,
    pub src: &'static str,
    pub fields: &'static [MrFieldRow],
}
