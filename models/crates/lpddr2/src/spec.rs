// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The row types of the generated parameter tables (`generated.rs`, produced from `docs/ref/lpddr2/timing.toml` by
//! `tools/lpddr2/gen_timing.py`) and their resolution to clocks.

/// Kind masks of a [`Row`].
pub const K_S2: u8 = 1;
pub const K_S4: u8 = 2;
pub const K_NVM: u8 = 4;

/// One cell of Table 103 for one speed bin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Dash / not specified for the bin.
    None,
    /// A time in ps.
    Ps(i64),
    /// `max(nCK, ps)` as printed in the "min tCK" and ns columns.
    Max(u32, i64),
    /// A number of clocks.
    Nck(u32),
    /// A fraction of tCK(avg) in millionths.
    Tck(i64),
    /// A symbolic expression the checker evaluates itself (see the row's `name`).
    Expr,
}

impl Cell {
    pub fn is_none(self) -> bool {
        self == Cell::None
    }
    /// The time in ps at clock period `tck_ps` (`Max` is the time part; `Nck` n x tCK).
    pub fn ps(self, tck_ps: u32) -> Option<i64> {
        match self {
            Cell::Ps(p) | Cell::Max(_, p) => Some(p),
            Cell::Nck(n) => Some(n as i64 * tck_ps as i64),
            Cell::Tck(ppm) => Some(ppm * tck_ps as i64 / 1_000_000),
            _ => None,
        }
    }
    /// Clocks: `RU(ps / tCK)` floored at the printed minimum (JESD209-2F 12.2.1).
    pub fn nck(self, tck_ps: u32) -> Option<u32> {
        let ru = |p: i64| -> i64 { (p + tck_ps as i64 - 1).div_euclid(tck_ps as i64) };
        match self {
            Cell::Ps(p) => Some(ru(p).max(0) as u32),
            Cell::Max(n, p) => Some((ru(p).max(0) as u32).max(n)),
            Cell::Nck(n) => Some(n),
            Cell::Tck(ppm) => Some(ru(ppm * tck_ps as i64 / 1_000_000).max(0) as u32),
            _ => None,
        }
    }
}

/// One parameter of Table 15 / 103: name, kinds it applies to, per-bin minimum and maximum.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub name: &'static str,
    pub kinds: u8,
    pub group: &'static str,
    pub unit: &'static str,
    pub src: &'static str,
    pub min: [Cell; 10],
    pub max: [Cell; 10],
}

/// One density of Tables 101 (S2) / 102 (S4).
#[derive(Clone, Copy, Debug)]
pub struct Refresh {
    pub kind: &'static str,
    pub density: &'static str,
    pub banks: u8,
    pub r: u32,
    pub trefi_ps: u64,
    pub trefipb_ps: u64,
    pub trfcab_ps: u64,
    pub trfcpb_ps: u64,
}

/// All parameter rows.
pub fn rows() -> &'static [Row] {
    crate::generated::ROWS
}

/// The row named `name` (the printed parameter name; qualifiers in parentheses, see `timing.toml`).
pub fn row(name: &str) -> Option<&'static Row> {
    rows().iter().find(|r| r.name == name)
}
