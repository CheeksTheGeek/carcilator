// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Spot checks of X/Z semantics and edge cases (the bulk is covered by `golden.rs`).

use carc_number::Number;

fn n(s: &str) -> Number {
    Number::from_verilog(s).unwrap()
}

#[test]
fn div_by_zero_is_x() {
    let mut r = Number::new(8);
    r.op_div(&n("8'h10"), &n("8'h0"));
    assert_eq!(r.ascii(), "8'bxxxxxxxx");
    let mut r = Number::new(8);
    r.op_mod_div(&n("8'h10"), &n("8'h0"));
    assert_eq!(r.ascii(), "8'bxxxxxxxx");
    let mut r = Number::new(100);
    r.op_div_s(&n("100'sh10"), &n("100'sh0"));
    assert!(r.is_all_x());
}

#[test]
fn four_state_arithmetic_is_all_x() {
    let mut r = Number::new(4);
    r.op_add(&n("4'b1x00"), &n("4'b0001"));
    assert_eq!(r.ascii(), "4'bxxxx");
}

#[test]
fn bitwise_x_rules() {
    let mut r = Number::new(4);
    r.op_and(&n("4'b0x1z"), &n("4'b0011"));
    assert_eq!(r.ascii(), "4'b001x");
    let mut r = Number::new(4);
    r.op_or(&n("4'b0x1z"), &n("4'b0000"));
    assert_eq!(r.ascii(), "4'b0x1x");
}

#[test]
fn concat_and_select() {
    let mut r = Number::new(8);
    r.op_concat(&n("4'ha"), &n("4'h5"));
    assert_eq!(r.to_uint(), 0xa5);
    let mut s = Number::new(4);
    s.op_sel(&r, 7, 4);
    assert_eq!(s.to_uint(), 0xa);
    // Out-of-range select yields X.
    let mut s = Number::new(4);
    s.op_sel(&r, 11, 8);
    assert_eq!(s.ascii(), "4'bxxxx");
}

#[test]
fn signed_compare_and_shift() {
    let mut r = Number::new(1);
    r.op_lt_s(&n("8'shff"), &n("8'sh01"));
    assert_eq!(r.to_uint(), 1);
    let mut r = Number::new(8);
    r.op_shift_rs(&n("8'sh80"), &n("32'd2"), 8);
    assert_eq!(r.to_uint(), 0xe0);
}
