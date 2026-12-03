// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR3 addenda as versioned, optional rules (add-only: the default `Options::standard` is JESD79-3F and every default trace is unchanged):
//! JESD79-3-1A.01 (DDR3L, 1.35 V), JESD79-3-2 (DDR3U, 1.25 V: setup / hold base values and the supply ranges) and JESD79-3-3 (3D stacked DDR3,
//! `crate::stack`). Data: `docs/ref/ddr3/addenda.toml`, generated into `addenda_gen.rs` by `tools/ddr3/gen_addenda.py`.

use crate::addenda_gen::{ORGS, STACK_ROWS, STD_ROWS, SUPPLY_ROWS};
use std::fmt;

/// The specification version a device conforms to (`Options::standard`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Standard {
    /// JESD79-3F (the base specification, 1.5 V).
    #[default]
    Jesd79_3F,
    /// JESD79-3-1A.01: DDR3L, 1.35 V operation (a DDR3L device can also run the 1.5 V DDR3 parameters).
    Ddr3L,
    /// JESD79-3-2: DDR3U, 1.25 V operation (also supports 1.35 V DDR3L operation).
    Ddr3U,
}

impl Standard {
    pub fn id(self) -> u8 {
        match self {
            Standard::Jesd79_3F => 0,
            Standard::Ddr3L => 1,
            Standard::Ddr3U => 2,
        }
    }
    pub fn from_id(i: u32) -> Option<Standard> {
        match i {
            0 => Some(Standard::Jesd79_3F),
            1 => Some(Standard::Ddr3L),
            2 => Some(Standard::Ddr3U),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Standard::Jesd79_3F => "JESD79-3F",
            Standard::Ddr3L => "JESD79-3-1A.01 (DDR3L)",
            Standard::Ddr3U => "JESD79-3-2 (DDR3U)",
        }
    }
}

/// One setup / hold base value row: ps per DDR3-800 .. DDR3-2133 (-1 = dash).
#[derive(Clone, Copy, Debug)]
pub struct StdRow {
    pub standard: u8,
    pub name: &'static str,
    pub level: &'static str,
    pub values_ps: [i64; 6],
    pub src: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct SupplyRow {
    pub standard: u8,
    pub label: &'static str,
    pub min_mv: i64,
    pub max_mv: i64,
    pub src: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct StackRow {
    pub name: &'static str,
    pub density_gb: u32,
    pub value: i64,
    pub unit_ns: bool,
    pub src: &'static str,
}

/// The primary threshold of each setup / hold row for a standard and grade, in the order of preference (defined here, see addenda.toml).
fn preference(std: Standard, name: &str) -> &'static [&'static str] {
    match (std, name) {
        (Standard::Ddr3L, "tIS(base)") => &["AC160", "AC135"],
        (Standard::Ddr3L, "tDS(base)") => &["AC160", "AC135", "AC130"],
        (Standard::Ddr3U, "tIS(base)") => &["AC150", "AC130"],
        (Standard::Ddr3U, "tDS(base)") => &["AC150", "AC130"],
        _ => &["DC90"],
    }
}

/// The base value (ps) of `name` (tIS(base), tIH(base), tDS(base), tDH(base)) for the standard and grade index, at the preferred threshold that has a value.
pub fn base_value_ps(std: Standard, name: &str, grade: usize) -> Option<(i64, &'static StdRow)> {
    for lv in preference(std, name) {
        if let Some(r) = STD_ROWS.iter().find(|r| r.standard == std.id() && r.name == name && r.level == *lv)
            && r.values_ps[grade] >= 0
        {
            return Some((r.values_ps[grade], r));
        }
    }
    None
}

/// All rows of a standard (for the tests and the documentation).
pub fn std_rows(std: Standard) -> impl Iterator<Item = &'static StdRow> {
    STD_ROWS.iter().filter(move |r| r.standard == std.id())
}

/// The supply range (mV) of an operating class: 0 = 1.5 V DDR3, 1 = 1.35 V DDR3L, 2 = 1.25 V DDR3U.
pub fn supply_range_mv(class: u8) -> (i64, i64) {
    let r = SUPPLY_ROWS.iter().find(|r| r.standard == class).expect("supply row");
    (r.min_mv, r.max_mv)
}

/// The specification whose parameters apply to a device of `std` when its supply is `mv` (None = out of every range the device supports).
/// A DDR3L device runs the DDR3L parameters up to 1.425 V and the JESD79-3F parameters above it (JESD79-3-1A.01 Table 2 notes 1-2); a DDR3U device
/// runs the DDR3U parameters in its own range and the DDR3L parameters up to 1.425 V (JESD79-3-2 Table 2).
pub fn standard_at_supply(std: Standard, mv: i64) -> Option<Standard> {
    let in_range = |class: u8| {
        let (lo, hi) = supply_range_mv(class);
        mv >= lo && mv <= hi
    };
    match std {
        Standard::Jesd79_3F => in_range(0).then_some(Standard::Jesd79_3F),
        Standard::Ddr3L => {
            if in_range(1) {
                Some(Standard::Ddr3L)
            } else if in_range(0) {
                Some(Standard::Jesd79_3F)
            } else {
                None
            }
        }
        Standard::Ddr3U => {
            if in_range(2) {
                Some(Standard::Ddr3U)
            } else if mv > supply_range_mv(2).1 && mv <= supply_range_mv(1).1 {
                Some(Standard::Ddr3L)
            } else {
                None
            }
        }
    }
}

/// A 3DS timing row (`tRFC_slr`, `tRFC_dlr` by logical rank density in Gb, `tRRD_dlr` / `tFAW_dlr` / `tCCD_dlr` density 0).
pub fn stack_row(name: &str, density_gb: u32) -> Option<&'static StackRow> {
    STACK_ROWS.iter().find(|r| r.name == name && (r.density_gb == density_gb || r.density_gb == 0))
}

/// (logical ranks, CS_n inputs, CKE inputs, ODT inputs) of Table 1.
pub fn organizations() -> &'static [(u32, u32, u32, u32)] {
    &ORGS
}

/// A rule that exists only in an addendum (the base rule registry, `Rule`, is unchanged).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AddRule {
    /// The supply voltage is outside every range the device supports (JESD79-3-1A.01 Tables 2 / 3, JESD79-3-2 Table 1).
    VddRange,
    /// A DDR3L device moved between 1.35 V and 1.5 V operation outside reset (JESD79-3-1A.01 Table 2 note 4).
    VddChange,
    /// 3DS: ACT to ACT of different logical ranks closer than tRRD_dlr.
    TrrdDlr,
    /// 3DS: a fifth ACT to the stack inside tFAW_dlr.
    TfawDlr,
    /// 3DS: RD to RD / WR to WR of different logical ranks closer than tCCD.
    TccdDlr,
    /// 3DS: WR after RD / RD after WR of different logical ranks closer than the turnaround.
    TturnDlr,
    /// 3DS: REF to REF of different logical ranks closer than tRFC_dlr.
    TrfcDlr,
    /// 3DS: more than one chip select low for a command other than MRS.
    CsMulti,
    /// 3DS: a chip ID / chip select beyond the stack height.
    CidRange,
}

impl AddRule {
    pub const ALL: &'static [AddRule] = &[
        AddRule::VddRange,
        AddRule::VddChange,
        AddRule::TrrdDlr,
        AddRule::TfawDlr,
        AddRule::TccdDlr,
        AddRule::TturnDlr,
        AddRule::TrfcDlr,
        AddRule::CsMulti,
        AddRule::CidRange,
    ];
    pub fn name(self) -> &'static str {
        match self {
            AddRule::VddRange => "VDD(range)",
            AddRule::VddChange => "VDD(change)",
            AddRule::TrrdDlr => "tRRD_dlr",
            AddRule::TfawDlr => "tFAW_dlr",
            AddRule::TccdDlr => "tCCD_dlr",
            AddRule::TturnDlr => "tTURN_dlr",
            AddRule::TrfcDlr => "tRFC_dlr",
            AddRule::CsMulti => "CS(multi)",
            AddRule::CidRange => "CID(range)",
        }
    }
    /// The specification version that introduces the rule.
    pub fn standard(self) -> &'static str {
        match self {
            AddRule::VddRange | AddRule::VddChange => "JESD79-3-1A.01 / JESD79-3-2",
            _ => "JESD79-3-3",
        }
    }
    pub fn src(self) -> &'static str {
        match self {
            AddRule::VddRange => "JESD79-3-1A.01 Tables 2 / 3 (p.1-2); JESD79-3-2 Table 1 (p.2)",
            AddRule::VddChange => "JESD79-3-1A.01 Table 2 note 4 (p.1): DDR3 operation only if the device is in reset while VDD / VDDQ change",
            AddRule::TrrdDlr => "JESD79-3-3 §4.2, Table 33 (tRRD_dlr = 4 nCK)",
            AddRule::TfawDlr => "JESD79-3-3 §4.2, Table 33 (tFAW_dlr = 16 nCK for the whole stack)",
            AddRule::TccdDlr => "JESD79-3-3 §4.4 Table 9 (read after read / write after write: tCCD, also between logical ranks)",
            AddRule::TturnDlr => "JESD79-3-3 §4.4 Table 9 (write after read: RL + BL/2 + 2 - WL; read after write: CWL + BL/2 + tWTR)",
            AddRule::TrfcDlr => "JESD79-3-3 §4.5, Table 27 (tRFC_dlr)",
            AddRule::CsMulti => "JESD79-3-3 §4.5, Tables 5-11 (one chip select active per command; MRS and ZQ calibration may address all ranks: defined here)",
            AddRule::CidRange => "JESD79-3-3 §2.5, §2.7, Table 1 (chip selects and CID of the stack organization)",
        }
    }
}

/// One reported addendum violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddViolation {
    pub rule: AddRule,
    pub t_ps: u64,
    /// The logical rank, if the rule is rank-scoped.
    pub lr: Option<u32>,
    pub detail: String,
}

impl fmt::Display for AddViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DDR3 {} violated at {} ps", self.rule.name(), self.t_ps)?;
        if let Some(l) = self.lr {
            write!(f, " (logical rank {l})")?;
        }
        write!(f, ": {} [{}]", self.detail, self.rule.src())
    }
}

impl crate::device::Device {
    /// The supply voltage (VDD = VDDQ) in mV. The specification version that applies at it selects the timing set (a DDR3L device above 1.425 V
    /// runs the JESD79-3F parameters); a value outside every supported range is `AddRule::VddRange`, and a change between the 1.35 V and the
    /// 1.5 V class while the device is out of reset is `AddRule::VddChange` (JESD79-3-1A.01 Table 2 note 4). Never called = no supply modelled.
    pub fn set_supply_mv(&mut self, t_ps: u64, mv: i64) {
        let std = self.cfg.options.standard;
        let want = standard_at_supply(std, mv);
        let Some(active) = want else {
            self.add_viol.push(AddViolation { rule: AddRule::VddRange, t_ps, lr: None, detail: format!("{mv} mV is outside every supply range of a {} device", std.label()) });
            self.supply_mv = Some(mv);
            return;
        };
        let was_active = self.active_std;
        let in_reset = matches!(self.rank_state(), crate::device::RankState::PowerOn | crate::device::RankState::Reset);
        if self.supply_mv.is_some() && active != was_active && !in_reset {
            self.add_viol.push(AddViolation { rule: AddRule::VddChange, t_ps, lr: None, detail: format!("{} to {} parameters outside reset", was_active.label(), active.label()) });
        }
        self.supply_mv = Some(mv);
        if active != was_active || self.supply_mv.is_none() {
            self.active_std = active;
        }
        self.active_std = active;
        if active != was_active || std != Standard::Jesd79_3F {
            let mut c = self.cfg.clone();
            c.options.standard = active;
            self.tm = crate::timing::Timings::resolve_checker(&c);
            self.tm_true = crate::timing::Timings::resolve(&c);
        }
    }

    /// The specification version whose timing set currently applies.
    pub fn active_standard(&self) -> Standard {
        self.active_std
    }

    pub fn addenda_violations(&self) -> &[AddViolation] {
        &self.add_viol
    }

    pub fn take_addenda_violations(&mut self) -> Vec<AddViolation> {
        std::mem::take(&mut self.add_viol)
    }
}
