// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Literal parsing (`V3Number::create`) behaviour.

use carc_number::Number;

#[test]
fn parse_based_literals() {
    let n = Number::from_verilog("4'b10x1").unwrap();
    assert_eq!(n.width(), 4);
    assert_eq!(n.ascii(), "4'b10x1");

    let n = Number::from_verilog("'hff").unwrap();
    assert_eq!(n.width(), 32);
    assert!(!n.sized());
    assert_eq!(n.to_uint(), 0xff);
    assert_eq!(n.ascii(), "?32?hff");

    // Leading '-' is an extension over V3Number::create (which rejects it): negate the result.
    let n = Number::from_verilog("-8'sd3").unwrap();
    assert_eq!(n.width(), 8);
    assert!(n.is_signed());
    assert_eq!(n.to_sint(), -3);
    assert_eq!(n.ascii(), "8'shfd");

    let n = Number::from_verilog("12'o777").unwrap();
    assert_eq!(n.width(), 12);
    assert_eq!(n.to_uint(), 0o777);
}

#[test]
fn parse_x_extension_and_errors() {
    // 2'bx becomes 2'bxx (X/Z extend on specific widths).
    assert_eq!(Number::from_verilog("2'bx").unwrap().ascii(), "2'bxx");
    assert_eq!(Number::from_verilog("'1").unwrap().ascii(), "'1");
    assert!(Number::from_verilog("4'b102").is_err());
    assert!(Number::from_verilog("8'h").is_err());
    // The raw reference `create` rejects a leading '-'.
    assert!(Number::create("-8'sd3").is_err());
}

#[test]
fn parse_wide_decimal() {
    let n = Number::from_verilog("128'd340282366920938463463374607431768211455").unwrap();
    assert!(n.is_eq_all_ones(0));
    assert_eq!(n.to_decimal_u(), "340282366920938463463374607431768211455");
}

#[test]
fn unsized_literal_width_bound_is_clamped_to_max_num_width() {
    use carc_number::diag;
    diag::clear();
    // 40000 hex digits = 160000 bits > default max_num_width (65536).
    let src = format!("'h{}", "f".repeat(40000));
    let n = Number::create(&src).unwrap();
    assert!(n.width() <= 65536, "width {}", n.width());
    let d = diag::take();
    assert!(
        d.iter()
            .any(|x| x.code == diag::Code::WidthDigits && x.message.contains("Too many digits")),
        "{d:?}"
    );
    // Within the limit nothing changes.
    let n = Number::create(&format!("'h{}", "f".repeat(100))).unwrap();
    assert_eq!(n.width(), 400);
    assert!(diag::take().is_empty());
}
