// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Untrusted-input robustness of $display-style formatting.

use carc_number::{Number, VFormatAttr, diag};

#[test]
fn huge_and_negative_field_widths_are_bounded() {
    let n = Number::from_verilog("8'd5").unwrap();
    for f in [
        "%99999999999999d",
        "%-99999999999999d",
        "%4294967295d",
        "%2147483648d",
        "%99999999999999h",
        "%99999999999999s",
    ] {
        diag::clear();
        let out = n.displayed(f, VFormatAttr::Unsigned);
        assert!(out.len() <= (1 << 21), "{f}: {}", out.len());
        // An out-of-range width is reported, not silently honoured.
        assert!(diag::error_count() > 0, "{f}");
    }
    // Sane widths still pad exactly.
    diag::clear();
    assert_eq!(n.displayed("%5d", VFormatAttr::Unsigned), b"    5");
    assert_eq!(diag::error_count(), 0);
}

#[test]
fn printf_double_is_truncated_like_the_1100_byte_buffer() {
    // Reference: char tmp[1100]; snprintf(tmp, 1100, ...) => at most 1099 chars.
    let mut r = Number::new(64);
    r.set_double(1.5);
    for f in [
        "%99999999999f",
        "%.99999999999e",
        "%-99999999999g",
        "%.99999999999f",
        "%2000.2000f",
    ] {
        let out = r.displayed(f, VFormatAttr::Double);
        assert!(out.len() <= 1099, "{f}: {}", out.len());
    }
    let out = r.displayed("%.2000f", VFormatAttr::Double);
    assert_eq!(out.len(), 1099);
    assert!(out.starts_with(b"1.5000"));
    assert_eq!(r.displayed("%5.2f", VFormatAttr::Double), b" 1.50");
}
