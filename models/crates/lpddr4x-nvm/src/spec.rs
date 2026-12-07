// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated JESD326-4A tables (`generated.rs`, produced by `tools/lpddr4x-nvm/gen_tables.py` from
//! `docs/ref/lpddr4x-nvm/*.toml`). These are the raw, as-printed rows; [`crate::timing`], [`crate::command`] and [`crate::mr`] interpret them.

/// Printed unit column of a `timing.toml` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Ns,
    Us,
    Ms,
    S,
    Ps,
    Nck,
    /// A fraction of tCK(avg) (value in thousandths).
    Tck,
    /// tCK(avg)/2.
    Ui,
    /// Percent of tCK (SPI clock high / low).
    PctTck,
    /// Analog / per-degree quantities that are not times.
    Other,
}

/// The manufacturer specific values of READ-ID (Table 135 bytes 8, 10, 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msv {
    Trcd,
    Trc,
    Tspr,
}

/// Read-protocol variant of a row (Table 53) or postamble variant (Table 58).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    None,
    Legacy,
    Modified,
    ModifiedPre,
    Nvr,
    Post05,
    Post15,
}

/// A symbolic cell, one variant per distinct printed expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formula {
    /// BL/2 clocks.
    BlHalf,
    /// tRCD + 3 nCK (tMRRI).
    TrcdPlus3,
    /// RU(tADR / tCK) clocks (tCACD).
    RuTadrOverTck,
    /// RL + RU(tDQSCK(max)/tCK) + BL/2 + 3 (MRR to MRW).
    MrrToMrw,
    /// RL + RU(tDQSCK(max)/tCK) + BL/2 + RD(tRPST) + max(RU(7.5 ns / tCK), 8 nCK) (tRTRRD and RD to MRW).
    Trtrrd,
    /// tXP + tMRRI.
    TxpPlusTmrri,
    /// RU(20 ns / tCK) (tODTUP).
    RuTodtup,
    /// 2 tCK + tXP.
    TwoTckPlusTxp,
    /// RL x tCK + tDQSCK(max) + BL/2 x tCK + 1 tCK (read to CKE low, 0.5 tCK postamble).
    RdToCkel1,
    /// ... + 2 tCK (1.5 tCK postamble).
    RdToCkel2,
    /// A device output limit (tLZ, tHZ): produced by the model, not checked.
    DeviceOutput,
}

/// One min or max cell as printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lim {
    /// Dash: no limit.
    Absent,
    /// A number in the row's unit, in thousandths.
    Value(i64),
    /// max(nck nCK, ns_milli/1000 ns): both arms must elapse.
    MaxNckNs { nck: u32, ns_milli: i64 },
    /// max(MSV, nck nCK).
    MaxNckMsv { nck: u32, msv: Msv },
    /// Percent of tCK (thousandths of a percent).
    Pct(i64),
    Expr(Formula),
}

/// A `[[param]]` row of timing.toml.
#[derive(Clone, Copy, Debug)]
pub struct TimingRow {
    pub name: &'static str,
    pub group: &'static str,
    pub rate: u32,
    pub variant: Variant,
    pub min: Lim,
    pub max: Lim,
    pub unit: Unit,
    pub src: &'static str,
}

/// A data-rate grade of speed_bins.toml.
#[derive(Clone, Copy, Debug)]
pub struct GradeRow {
    pub rate: u32,
    pub tck_min_ps: u32,
    pub rl: u8,
    pub rl_code: u8,
}

/// Read protocol of a part (READ-ID byte 7 [7:5]); `Common` = the commands every part has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Proto {
    Common,
    Modified,
    ModifiedPre,
    Legacy16,
    Legacy32,
    Nvr,
}

/// A token of a truth-table cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    H,
    L,
    /// Don't care (pin may float).
    X,
    /// Any defined level.
    V,
    /// Row address bit n.
    R(u8),
    /// Bank address bit n.
    Ba(u8),
    /// Column address bit n.
    C(u8),
    /// Operand bit n (MRW-2, MPC, MRW-1 OP7).
    Op(u8),
    /// Mode register address bit n.
    Ma(u8),
}

/// A row of commands.toml (Table 96): c1 = CS CA0..CA5 at the first edge, c2 at the second.
#[derive(Clone, Copy, Debug)]
pub struct CmdRow {
    pub proto: Proto,
    pub abbr: &'static str,
    pub cycles: u8,
    pub c1: [Tok; 7],
    pub c2: [Tok; 7],
    pub second_of: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    ReadWrite,
}

/// A mode register of mode_registers.toml.
#[derive(Clone, Copy, Debug)]
pub struct MrRow {
    pub index: u8,
    pub name: &'static str,
    pub access: Access,
    pub fsp: bool,
    pub rfu_mask: u8,
    pub default: u8,
    pub src: &'static str,
}
