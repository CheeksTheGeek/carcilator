// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Text rendering of numbers.  Mirrors Verilator `src/V3Number.cpp`:
//! `ascii` (542-614), `displayedFmtHasArg` (616), `displayPad` (643), `displayed` (689-974),
//! `emitC` (976-1035), `toDecimalS/U` (1037-1087), `toRealString` (1089-1105).
//! `displayedEnum`/`displayedEnumName` (649-682) need the AST and are not ported.

use crate::cfmt::{ostream_double, snprintf_double};
use crate::parse::c_atoi;
use crate::{DataType, Number, diag};

/// `VFormatAttr`: how the argument of a `$display`-like format is to be interpreted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VFormatAttr {
    /// `UNSIGNED` (default).
    #[default]
    Unsigned,
    /// `SIGNED`.
    Signed,
    /// `COMPLEX`.
    Complex,
    /// `DOUBLE`.
    Double,
    /// `STRING`.
    String,
}

/// Bytes as a `String`, one char per byte (Latin-1), so arbitrary bytes survive.
pub(crate) fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// `V3OutFormatter::quoteNameControls` (V3File.cpp:928-974, `LA_C`).
fn quote_name_controls(namein: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &c in namein {
        match c {
            b'\\' | b'"' => {
                out.push(b'\\');
                out.push(c);
            }
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x20..=0x7e => out.push(c),
            _ => {
                // `char` is signed on the reference platform: (c >> 6) & 3 of a sign-extended value
                let s = i32::from(c as i8);
                out.extend_from_slice(
                    format!("\\{}{}{}", (s >> 6) & 3, (s >> 3) & 7, s & 7).as_bytes(),
                );
            }
        }
    }
    out
}

/// Largest `$display` field width honoured (padding is allocated eagerly).
const MAX_DISPLAY_PAD: usize = 1 << 20;

/// `static_cast<size_t>(std::atoi(fmtsize))`, made safe for untrusted widths.  The
/// reference turns a negative `atoi` into a ~2^64 `std::string(n, pad)` (throws
/// `length_error`) and honours any positive width; here out-of-range widths are
/// reported through [`diag`] and capped at [`MAX_DISPLAY_PAD`].
fn fmt_size(fmtsize: &str) -> usize {
    let n = c_atoi(fmtsize);
    if n < 0 || n as usize > MAX_DISPLAY_PAD {
        diag::error(format!(
            "$display-like field width out of range (max {MAX_DISPLAY_PAD}): {fmtsize}"
        ));
        return if n < 0 { 0 } else { MAX_DISPLAY_PAD };
    }
    n as usize
}

impl Number {
    /// `ascii()` with default arguments.
    pub fn ascii(&self) -> String {
        self.ascii_with(true, false)
    }

    /// `ascii(prefixed, cleanVerilog)` (V3Number.cpp:542).
    pub fn ascii_with(&self, prefixed: bool, clean_verilog: bool) -> String {
        if self.is_1step {
            return "1step".to_string();
        }
        if self.is_null {
            return "null".to_string();
        }
        let mut out = String::new();
        if self.is_double() {
            if self.width != 64 {
                out.push_str("%E-bad-width-double");
            } else {
                out.push_str(&ostream_double(self.to_double(), 17));
                if self.to_double() == self.to_double().floor() {
                    out.push_str(".0");
                }
            }
            return out;
        } else if self.is_string() {
            let mut s = String::from("\"");
            s.push_str(&latin1(&self.to_string_bytes()));
            s.push('"');
            return s;
        } else if (self.wv(self.words() - 1) | self.wx(self.words() - 1)) & !self.hi_word_mask()
            != 0
        {
            out.push_str("%E-hidden-bits");
        }
        if prefixed {
            if self.sized() {
                out.push_str(&format!("{}'", self.width));
            } else if self.auto_extend() && self.width == 1 {
                out.push('\'');
                if self.bit_is0(0) {
                    out.push('0');
                } else if self.bit_is1(0) {
                    out.push('1');
                } else if self.bit_is_z(0) {
                    out.push('z');
                } else {
                    out.push('x');
                }
                return out;
            } else if clean_verilog {
                out.push('\'');
            } else {
                out.push_str(&format!("?{}?", self.width));
            }
            if self.is_signed() {
                out.push('s');
            }
        }
        if self.is_four_state() {
            out.push('b');
            out.push_str(&latin1(&self.displayed("%0b", VFormatAttr::Unsigned)));
        } else {
            if prefixed {
                out.push('h');
            }
            out.push_str(&latin1(&self.displayed("%0h", VFormatAttr::Unsigned)));
        }
        if self.is_null {
            if !self.is_eq_zero() {
                out.push_str("-%E-null-not-zero");
            } else {
                out.push_str(" [null]");
            }
        }
        out
    }

    /// `displayedFmtHasArg` (V3Number.cpp:616).
    pub fn displayed_fmt_has_arg(format: char, _is_scan: bool) -> bool {
        matches!(
            format.to_ascii_lowercase(),
            'b' | 'c'
                | 'd'
                | 'e'
                | 'f'
                | 'g'
                | 'h'
                | 'o'
                | 'p'
                | 's'
                | 't'
                | 'u'
                | 'v'
                | 'x'
                | 'z'
                | '?'
        )
    }

    /// `displayPad` (V3Number.cpp:643).
    fn display_pad(fmtsize: usize, pad: u8, left: bool, input: &[u8]) -> Vec<u8> {
        let padding = if input.len() < fmtsize {
            vec![pad; fmtsize - input.len()]
        } else {
            Vec::new()
        };
        if left {
            [input, &padding].concat()
        } else {
            [&padding[..], input].concat()
        }
    }

    /// `displayed(fl, vformat, formatAttr)` (V3Number.cpp:689): `$display`-style formatting.
    pub fn displayed(&self, vformat: &str, format_attr: VFormatAttr) -> Vec<u8> {
        let vb = vformat.as_bytes();
        assert!(
            !vb.is_empty() && vb[0] == b'%',
            "$display-like function with non-format argument {}",
            self.ascii()
        );
        let mut pos = 1usize;
        let mut left = false;
        if vb.get(pos) == Some(&b'-') {
            left = true;
            pos += 1;
        }
        let mut fmtsize = String::new();
        while pos < vb.len() && (vb[pos].is_ascii_digit() || vb[pos] == b'.') {
            fmtsize.push(char::from(vb[pos]));
            pos += 1;
        }
        let mut str_: Vec<u8> = Vec::new();
        let mut fmt = vb.get(pos).copied().unwrap_or(0).to_ascii_lowercase();

        // Override user's code for certain data-type determined arguments
        match format_attr {
            VFormatAttr::Complex => {
                if fmt != b'p' {
                    fmt = b's';
                }
            }
            VFormatAttr::String => {
                if fmt == b'h' || fmt == b'x' {
                    let mut strwide = Number::new((self.to_string_bytes().len() * 8) as i32);
                    strwide.op_n_to_i(self);
                    return strwide.displayed(vformat, VFormatAttr::Unsigned);
                }
                if fmt != b'p' {
                    fmt = b's';
                }
            }
            VFormatAttr::Signed | VFormatAttr::Unsigned => {
                if fmt == b'p' {
                    if fmtsize == "0" {
                        str_.extend_from_slice(b"'h");
                        fmt = b'h';
                    } else {
                        fmtsize = "0".to_string();
                        fmt = b'd';
                    }
                }
            }
            VFormatAttr::Double => {
                if !matches!(fmt, b'e' | b'f' | b'g' | b'p' | b't') {
                    let mut nonfloat = Number::new(64);
                    nonfloat.op_r_to_i_round_s(self);
                    return nonfloat.displayed(vformat, VFormatAttr::Signed);
                }
            }
        }

        let float_arg = |this: &Number| -> f64 {
            match format_attr {
                VFormatAttr::Double => this.to_double(),
                VFormatAttr::Signed => this.to_squad() as f64,
                _ => this.to_uquad() as f64,
            }
        };

        match fmt {
            b'c' => {
                if self.width > 8 {
                    diag::warn(
                        diag::Code::WidthTrunc,
                        "$display-like format of %c format of > 8 bit value".to_string(),
                    );
                }
                let v = self.bits_value(0, 8);
                str_.push(v as u8);
                str_
            }
            b'e' | b'f' | b'g' => snprintf_double(vformat, float_arg(self)).into_bytes(),
            b's' => {
                if matches!(format_attr, VFormatAttr::String | VFormatAttr::Complex) {
                    str_ = self.to_string_bytes();
                } else {
                    // Spec says always drop leading zeros, this isn't quite right, we space pad.
                    let mut bit = self.width - 1;
                    let mut start = true;
                    while bit % 8 != 7 {
                        bit += 1;
                    }
                    while bit >= 0 {
                        let v = self.bits_value(bit - 7, 8);
                        if !start || v != 0 {
                            str_.push(if v == 0 { b' ' } else { v as u8 });
                            start = false;
                        } else if fmtsize != "0" {
                            str_.push(b' ');
                        }
                        bit -= 8;
                    }
                }
                let fmtsizen = fmt_size(&fmtsize);
                Number::display_pad(fmtsizen, b' ', left, &str_)
            }
            b'p' => {
                if format_attr == VFormatAttr::Double {
                    return snprintf_double("%g", float_arg(self)).into_bytes();
                }
                if format_attr == VFormatAttr::String {
                    let mut o = vec![b'"'];
                    o.extend(quote_name_controls(&self.to_string_bytes()));
                    o.push(b'"');
                    return o;
                }
                if format_attr == VFormatAttr::Complex {
                    return self.to_string_bytes();
                }
                b"%p".to_vec()
            }
            b'b' | b'o' | b'h' | b'x' => {
                let mut bit = self.width - 1;
                if left || !fmtsize.is_empty() {
                    while bit != 0 && self.bit_is0(bit) {
                        bit -= 1;
                    }
                }
                match fmt {
                    b'b' => {
                        while bit >= 0 {
                            str_.push(if self.bit_is0(bit) {
                                b'0'
                            } else if self.bit_is1(bit) {
                                b'1'
                            } else if self.bit_is_z(bit) {
                                b'z'
                            } else {
                                b'x'
                            });
                            bit -= 1;
                        }
                    }
                    b'o' => {
                        while bit % 3 != 2 {
                            bit += 1;
                        }
                        while bit > 0 {
                            let num_x = self.count_x(bit - 2, 3);
                            let num_z = self.count_z(bit - 2, 3);
                            let rest = self.width - (bit - 2);
                            if num_x == 3 || num_x == rest {
                                str_.push(b'x');
                            } else if num_z == 3 || num_z == rest {
                                str_.push(b'z');
                            } else if num_x > 0 {
                                str_.push(b'X');
                            } else if num_z > 0 {
                                str_.push(b'Z');
                            } else {
                                str_.push(b'0' + self.bits_value(bit - 2, 3) as u8);
                            }
                            bit -= 3;
                        }
                    }
                    _ => {
                        while bit % 4 != 3 {
                            bit += 1;
                        }
                        while bit > 0 {
                            let num_x = self.count_x(bit - 3, 4);
                            let num_z = self.count_z(bit - 3, 4);
                            let rest = self.width - (bit - 3);
                            if num_x == 4 || num_x == rest {
                                str_.push(b'x');
                            } else if num_z == 4 || num_z == rest {
                                str_.push(b'z');
                            } else if num_x > 0 {
                                str_.push(b'X');
                            } else if num_z > 0 {
                                str_.push(b'Z');
                            } else {
                                let v = self.bits_value(bit - 3, 4) as u8;
                                str_.push(if v >= 10 { b'a' + v - 10 } else { b'0' + v });
                            }
                            bit -= 4;
                        }
                    }
                }
                let fmtsizen = fmt_size(&fmtsize);
                Number::display_pad(fmtsizen, if left { b' ' } else { b'0' }, left, &str_)
            }
            b't' | b'd' => {
                let issigned = format_attr == VFormatAttr::Signed;
                if fmtsize.is_empty() && !left {
                    let mantissabits = f64::from(self.width - i32::from(issigned));
                    let mut dchars = mantissabits / std::f64::consts::LOG2_10 + 1.0;
                    if issigned {
                        dchars += 1.0;
                    }
                    fmtsize = (dchars as i32).to_string();
                }
                let mut has_xz = false;
                if self.is_all_x() {
                    str_ = b"x".to_vec();
                    has_xz = true;
                } else if self.is_all_z() {
                    str_ = b"z".to_vec();
                    has_xz = true;
                } else if self.is_any_x() {
                    str_ = b"X".to_vec();
                    has_xz = true;
                } else if self.is_any_z() {
                    str_ = b"Z".to_vec();
                    has_xz = true;
                }
                if !has_xz {
                    str_ = if issigned {
                        if self.width > 64 {
                            self.to_decimal_s()
                        } else {
                            self.to_squad().to_string()
                        }
                    } else if self.width > 64 {
                        self.to_decimal_u()
                    } else {
                        self.to_uquad().to_string()
                    }
                    .into_bytes();
                }
                let zeropad = fmtsize.starts_with('0') && !left;
                let fmtsizen = fmt_size(&fmtsize);
                Number::display_pad(fmtsizen, if zeropad { b'0' } else { b' ' }, left, &str_)
            }
            b'u' => {
                for i in 0..self.words() {
                    str_.extend_from_slice(&self.value[i].to_le_bytes());
                }
                str_
            }
            b'z' => {
                for i in 0..self.words() {
                    str_.extend_from_slice(&self.value[i].to_le_bytes());
                    str_.extend_from_slice(&self.value_x[i].to_le_bytes());
                }
                str_
            }
            b'v' => {
                let mut bit = self.width - 1;
                while bit >= 0 {
                    if self.bit_is0(bit) {
                        str_.extend_from_slice(b"St0 ");
                    } else if self.bit_is1(bit) {
                        str_.extend_from_slice(b"St1 ");
                    } else if self.bit_is_z(bit) {
                        str_.extend_from_slice(b"StZ ");
                    } else {
                        str_.extend_from_slice(b"StX");
                    }
                    bit -= 1;
                }
                str_
            }
            _ => panic!(
                "Unknown $display-like format code for number: %{}",
                char::from(vb.get(pos).copied().unwrap_or(b'?'))
            ),
        }
    }

    /// `emitC` (V3Number.cpp:976).
    pub fn emit_c(&self) -> String {
        if self.is_null {
            return "VlNull{}".to_string();
        }
        if self.is_double() {
            let d = self.to_double();
            if d.is_infinite() || d.is_nan() {
                let mut r = String::new();
                if d.is_sign_negative() {
                    r.push('-');
                }
                r.push_str(if d.is_infinite() {
                    "std::numeric_limits<double>::infinity()"
                } else {
                    "std::numeric_limits<double>::quiet_NaN()"
                });
                return r;
            }
            let fmt = if (d as i32 as f64) == d && -1000.0 < d && d < 1000.0 {
                "%3.1f"
            } else {
                "%.17e"
            };
            return snprintf_double(fmt, d);
        }
        if self.is_string() {
            let quoted = quote_name_controls(&self.to_string_bytes());
            return format!("\"{}\"s", latin1(&quoted));
        }
        if self.words() > 2 {
            let mut result = format!("::VlWide<{}>{{{{", self.words());
            if self.words() > 4 {
                result.push('\n');
            }
            for n in 0..self.words() {
                if n != 0 {
                    result.push_str(if n % 4 != 0 { ", " } else { ",\n" });
                }
                result.push_str(&format!("0x{:08x}", self.edata_word(n as i32)));
            }
            if self.words() > 4 {
                result.push('\n');
            }
            result.push_str("}}");
            result
        } else if self.words() == 2 {
            let q = self.to_uquad();
            if q < 10 {
                format!("{q:x}ULL")
            } else {
                format!("0x{q:016x}ULL")
            }
        } else {
            let u = self.to_uint();
            if u < 10 {
                format!("{u}U")
            } else if self.width > 16 {
                format!("0x{u:08x}U")
            } else if self.width > 8 {
                format!("0x{u:04x}U")
            } else {
                format!("0x{u:02x}U")
            }
        }
    }

    /// `toDecimalS` (V3Number.cpp:1037).
    pub fn to_decimal_s(&self) -> String {
        if self.is_negative() {
            let mut no_sign = self.clone();
            no_sign.op_negate(self);
            format!("-{}", no_sign.to_decimal_u())
        } else {
            self.to_decimal_u()
        }
    }

    /// `toDecimalU` (V3Number.cpp:1048): double-dabble.
    pub fn to_decimal_u(&self) -> String {
        let maxdecwidth = (self.width + 3) * 4 / 3;
        let mut bcd = Number::new(maxdecwidth + 4);
        let mut tmp = Number::new(maxdecwidth + 4);
        let mut tmp2 = Number::new(maxdecwidth + 4);

        let mut from_bit = self.width - 1;
        while from_bit >= 0 && self.bit_is0(from_bit) {
            from_bit -= 1;
        }
        let one = Number::with_value(32, 1, true);
        while from_bit >= 0 {
            let mut nibble_bit = 0;
            while nibble_bit < maxdecwidth {
                if bcd.bits_value(nibble_bit, 4) >= 5 {
                    tmp2.set_all_bits0();
                    tmp2.set_bit(nibble_bit, 1);
                    tmp2.set_bit(nibble_bit + 1, 1);
                    tmp.op_assign(&bcd);
                    bcd.op_add(&tmp, &tmp2);
                }
                nibble_bit += 4;
            }
            tmp.op_assign(&bcd);
            bcd.op_shift_l(&tmp, &one);
            if self.bit_is1(from_bit) {
                bcd.set_bit(0, 1);
            }
            from_bit -= 1;
        }

        let mut output = String::new();
        let mut lsb = (maxdecwidth - 1) & !3;
        while lsb > 0 {
            if bcd.bits_value(lsb, 4) != 0 {
                break;
            }
            lsb -= 4;
        }
        while lsb >= 0 {
            output.push(char::from(b'0' + bcd.bits_value(lsb, 4) as u8));
            lsb -= 4;
        }
        output
    }

    /// `toRealString` (V3Number.cpp:1089).
    pub fn to_real_string(&self) -> String {
        let value = self.to_double();
        let mut result = ostream_double(value, 15);
        if result
            .parse::<f64>()
            .map_or(true, |p| p != value && !(p.is_nan() && value.is_nan()))
        {
            // strtod("nan") is NaN, which != NaN, so the C++ also re-prints with 17 digits.
            result = ostream_double(value, 17);
        }
        if !result.contains(['.', 'e', 'n']) {
            result.push_str(".0");
        }
        result
    }

    /// True for `DataType::Logic` numbers (helper for callers matching the C++ `isNumber` chains).
    pub fn is_logic(&self) -> bool {
        self.ty == DataType::Logic
    }
}
