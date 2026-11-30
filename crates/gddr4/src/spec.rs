// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row types of the generated tables (`generated.rs`, from docs/ref/gddr4/*.toml) and small shared helpers.

/// Where a parameter's number comes from (docs/ref/gddr4/README.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Printed in the standard.
    Spec,
    /// Follows from a formula / rule the standard states.
    Formula,
    /// The standard gives no value: defined here.
    Defined,
    /// A device output characteristic the model produces.
    Produced,
    /// Recorded, not checked.
    Note,
}

/// Unit of a parameter row: ps, thousandths of tCK, nCK, multiples of tREFI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Ps,
    Tck,
    Nck,
    Trefi,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub unit: Unit,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub min_expr: Option<&'static str>,
    pub src: &'static str,
}

#[derive(Clone, Debug)]
pub struct BinRow {
    pub name: &'static str,
    pub rate_mbps: u32,
    pub tck_min_ps: u32,
    pub tck_max_dll_on_ps: u32,
    pub cl_min: u32,
    pub cl_max: u32,
    pub wl_legal: &'static [u8],
}

#[derive(Clone, Debug)]
pub struct Resolved {
    pub bin: &'static str,
    pub id: &'static str,
    pub min_ps: Option<i64>,
    pub max_ps: Option<i64>,
    pub min_nck: Option<i64>,
    pub max_nck: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct MrFieldRow {
    pub reg: &'static str,
    pub sel: u8,
    pub name: &'static str,
    pub lo: u8,
    pub hi: u8,
    /// (code, numeric value if the code has one)
    pub enc: &'static [(u8, Option<i32>)],
}

#[derive(Clone, Debug)]
pub struct CmdRow {
    pub name: &'static str,
    pub abbr: &'static str,
    pub cke_prev: &'static str,
    pub cke: &'static str,
    pub csrcw: &'static str,
}

/// FNV-1a 64 (the same function tools/gddr4/gen_tables.py uses).
pub fn fnv1a(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &c in b {
        h = (h ^ c as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Ceiling division (section 6.6: divide and round up).
pub fn ceil_div(a: u64, b: u64) -> u64 {
    a.div_ceil(b)
}

pub fn param(id: &str) -> &'static Param {
    crate::generated::PARAMS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("gddr4: no timing parameter `{id}`"))
}

pub fn bin(name: &str) -> Option<&'static BinRow> {
    crate::generated::BINS.iter().find(|b| b.name == name)
}

pub fn mr_field(reg: &str, name: &str) -> &'static MrFieldRow {
    crate::generated::MR_FIELDS
        .iter()
        .find(|f| f.reg == reg && f.name == name)
        .unwrap_or_else(|| panic!("gddr4: no mode register field {reg}.{name}"))
}
