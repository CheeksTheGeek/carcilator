// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR6 VREF step time (JESD209-6 Tables 338-340): two writes of the same VREF register (MR12 CA, MR14 DQ, MR15 CS) are at least 250 ns + 0.5 tCK apart after a change of two or more codes
//! (Long) and 200 ns + 0.5 tCK after a single code (Short); the gap is measured R2 to R2 of the MRW-2 commands (`check` probes one command slot below and at the limit at three data rates).
mod common;
use common::*;
use lpddr6::Rule;

fn vref(rule: Rule, ma: u8, first: u8, long: bool) {
    let ns = if long { 250_000i64 } else { 200_000 };
    check(rule, |t| t.dev.config().ps_to_nck(ns + t.tck as i64 / 2), |t, b, g| {
        t.mrw(b, ma, first);
        t.mrw(b + g, ma, first.wrapping_add(if long { 1 } else { 0 }) & 0x7f);
        b + g + 4
    });
}

#[test]
fn t_tvrefca_long() {
    vref(Rule::tVREFCA, 12, 0x58, true);
}
#[test]
fn t_tvrefca_short() {
    vref(Rule::tVREFCA, 12, 0x51, false);
}
#[test]
fn t_tvrefdq_long() {
    vref(Rule::tVREFDQ, 14, 0x58, true);
}
#[test]
fn t_tvrefdq_short() {
    vref(Rule::tVREFDQ, 14, 0x51, false);
}
#[test]
fn t_tvrefcs_long() {
    vref(Rule::tVREFCS, 15, 0x58, true);
}
#[test]
fn t_tvrefcs_short() {
    vref(Rule::tVREFCS, 15, 0x51, false);
}
