// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHK case tables. Every case builds, for `bad = false`, scenarios with the limit met exactly (the checker reports nothing) and,
//! for `bad = true`, the same scenarios one clock (or one ps for ps limits) inside the limit (the checker reports exactly the
//! case's rule plus the shadow rules the specification makes inevitable). Limits are derived from `Device::timings()` (the
//! pristine values), never from the checker's own tables.
#![allow(dead_code)]

use crate::common::*;
use lpddr2::Rule;

/// One CHK case: a rule, the rules that necessarily fire with it and the scenario builder.
pub struct Case {
    pub rule: Rule,
    pub shadow: &'static [Rule],
    pub f: fn(bool) -> Vec<Tb>,
}

macro_rules! case {
    ($v:ident, $rule:expr, $shadow:expr, $f:expr) => {
        $v.push($crate::chk_cases::Case { rule: $rule, shadow: $shadow, f: $f })
    };
}

pub mod bank;
pub mod data;
pub mod init;
pub mod nvmcases;
pub mod power;

/// The SDRAM speed bins of Table 103.
pub const SD_BINS: [u32; 7] = [1066, 933, 800, 667, 533, 400, 333];

/// `x - 1` for a negative (one clock inside) scenario, `x` for the positive one.
pub fn lim(x: u32, bad: bool) -> u64 {
    x as u64 - bad as u64
}

pub fn all() -> Vec<Case> {
    let mut v = Vec::new();
    init::cases(&mut v);
    bank::cases(&mut v);
    power::cases(&mut v);
    data::cases(&mut v);
    nvmcases::cases(&mut v);
    v
}
