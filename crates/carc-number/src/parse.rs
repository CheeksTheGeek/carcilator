// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Verilog number literal parsing.  Mirrors Verilator `src/V3Number.cpp`:
//! `V3Number::create` (133-395) and `warnTooMany` (397).

use crate::{Number, diag, opts};

/// C `atoi` as glibc implements it on x86-64 (`strtol` clamped, then truncated to `int`).
pub(crate) fn c_atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut v: i128 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = (v * 10 + i128::from(b[i] - b'0')).min(i128::from(u64::MAX));
        i += 1;
    }
    let v = if neg { -v } else { v };
    let clamped = v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
    clamped as i32
}

fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

impl Number {
    /// `V3Number(nodep, VerilogNumberLiteral, sourcep)`: Verilator's raw literal parser.
    ///
    /// Errors are those Verilator raises with `v3error`; they are also left in [`diag`].
    pub fn create(sourcep: &str) -> Result<Number, String> {
        let before = diag::error_count();
        let mut n = Number::new(0);
        n.create_into(sourcep);
        if diag::error_count() > before {
            let msg = diag::first_error().unwrap_or_default();
            return Err(msg);
        }
        Ok(n)
    }

    /// Parse a Verilog literal.  Unlike [`Number::create`] this also accepts a leading `-`
    /// (a unary minus the Verilator lexer would split off): the literal is parsed and negated.
    pub fn from_verilog(src: &str) -> Result<Number, String> {
        match src.strip_prefix('-') {
            Some(rest) => {
                let n = Number::create(rest)?;
                let mut r = n.clone();
                r.op_negate(&n);
                r.signed = n.signed;
                r.sized = n.sized;
                Ok(r)
            }
            None => Number::create(src),
        }
    }

    /// `V3Number::create(const char*)` (V3Number.cpp:133).
    fn create_into(&mut self, sourcep: &str) {
        // C string semantics: stop at an embedded NUL.
        let sourcep = sourcep.split('\0').next().unwrap_or("");
        let s = sourcep.as_bytes();
        self.ty = crate::DataType::Logic;
        let mut value_start = 0usize;
        if let Some(p) = s.iter().position(|&c| c == b'\'') {
            value_start = p + 1;
        }

        let mut user_sized = false;
        let mut unbased = false;
        let mut base = 0u8;
        let at = |i: usize| s.get(i).copied().unwrap_or(0);
        if value_start != 0 {
            let mut widthn = String::new();
            let mut cp = 0usize;
            while cp < s.len() {
                if s[cp] == b'\'' {
                    cp += 1;
                    break;
                }
                if s[cp] != b'_' {
                    widthn.push(char::from(s[cp]));
                }
                cp += 1;
            }
            while at(cp) == b'_' {
                cp += 1;
            }
            if at(cp) != 0 && at(cp).to_ascii_lowercase() == b's' {
                cp += 1;
                self.signed = true;
            }
            if at(cp) != 0 {
                base = at(cp);
                cp += 1;
            }
            value_start = cp;

            user_sized = !widthn.is_empty();
            let wn = c_atoi(&widthn);
            if wn != 0 {
                let max = opts::get().max_num_width;
                if wn < 0 || wn > max {
                    // atoi might convert large number to negative, so can't tell which
                    diag::error(format!(
                        "Unsupported: Width of number exceeds implementation limit: {sourcep}  (IEEE 1800-2023 6.9.1)"
                    ));
                    self.set_width(max, true);
                } else {
                    self.set_width(wn, true);
                }
            }
        } else {
            unbased = true;
            base = b'd';
        }

        for i in 0..self.words() {
            self.set_w(i, 0, 0);
        }

        // Special SystemVerilog unsized constructs
        if base == b'0' {
            self.set_width(1, false);
            self.set_bit(0, 0);
            self.auto_extend = true;
        } else if base == b'1' {
            self.set_width(1, false);
            self.set_bit(0, 1);
            self.auto_extend = true;
        } else if base.to_ascii_lowercase() == b'z' {
            self.set_width(1, false);
            self.set_bit(0, b'z');
            self.auto_extend = true;
        } else if base.to_ascii_lowercase() == b'x' {
            self.set_width(1, false);
            self.set_bit(0, b'x');
            self.auto_extend = true;
        } else if !self.sized() {
            // Conservative upper bound: never more than 4 bits per digit.
            // The reference computes `max(32, strlen*4)` in `int` with no clamp (it is a
            // C++ overflow/huge-allocation hazard on untrusted text); clamp to
            // `max_num_width`, so excess digits take the ordinary "Too many digits" path.
            let digits = s.len() - value_start.min(s.len());
            let max_w = opts::get().max_num_width.max(32);
            let width_bound = i32::try_from(digits.saturating_mul(4))
                .unwrap_or(i32::MAX)
                .clamp(32, max_w);
            self.set_width(width_bound, false);
            if unbased {
                self.signed = true;
            }
        }

        // Ignore leading blanks
        while at(value_start) == b'_' || is_c_space(at(value_start)) {
            value_start += 1;
        }
        if at(value_start) == 0 && !self.auto_extend {
            diag::error(format!("Number is missing value digits: {sourcep}"));
        }
        if user_sized && self.auto_extend {
            diag::error(format!(
                "Syntax error: size cannot be provided with '0/'1/'x/'z: {sourcep} (IEEE 1800-2023 5.7.1)"
            ));
        }

        let mut obit: i32 = 0;
        let mut base_align: i32 = 1;
        if base.to_ascii_lowercase() == b'd' {
            // Ignore leading zeros so we don't issue too many digit errors
            while at(value_start) == b'_' || at(value_start) == b'0' {
                value_start += 1;
            }
            let mut olen = 0;
            let mut val: u32 = 0;
            let (mut got_x, mut got_z, mut got_01) = (0, 0, 0);
            let mut warned_too_many = false;
            let mut cp = value_start;
            while at(cp) != 0 {
                let c = at(cp);
                match c.to_ascii_lowercase() {
                    b'0'..=b'9' => {
                        if olen <= 7 {
                            val = val.wrapping_mul(10).wrapping_add(u32::from(c - b'0'));
                            self.value[0] = val;
                        } else {
                            // this = (this * 10)/*product*/ + (c-'0')/*addend*/
                            let mut product = Number::new(self.width + 4);
                            let ten = Number::with_value(self.width + 4, 10, true);
                            let addend = Number::with_value(self.width, u32::from(c - b'0'), true);
                            let me = self.clone();
                            product.op_mul(&me, &ten);
                            self.op_add(&product, &addend);
                            if !warned_too_many && product.bits_value(self.width, 4) != 0 {
                                self.warn_too_many(sourcep);
                                warned_too_many = true;
                            }
                        }
                        olen += 1;
                        got_01 = 1;
                    }
                    b'z' | b'?' => {
                        got_z = 1;
                        if !user_sized {
                            self.set_width(32, false);
                        }
                        self.set_all_bits_z();
                    }
                    b'x' => {
                        got_x = 1;
                        if !user_sized {
                            self.set_width(32, false);
                        }
                        self.set_all_bits_x();
                    }
                    b'_' => {}
                    _ => diag::error(format!(
                        "Illegal character in decimal constant: {}",
                        char::from(c)
                    )),
                }
                cp += 1;
            }
            obit = self.width;
            if got_01 + got_x + got_z > 1 {
                diag::error(format!(
                    "Mixing X/Z/? with digits not legal in decimal constant: {}",
                    String::from_utf8_lossy(&s[value_start.min(s.len())..])
                ));
            }
        } else {
            // Convert bin/octal/hex number
            let mut cp = s.len() as isize - 1;
            while cp >= value_start as isize {
                let c = s[cp as usize];
                if c != b'_' && c != b'0' && obit >= self.width {
                    self.warn_too_many(sourcep);
                    break;
                }
                let lc = c.to_ascii_lowercase();
                match base.to_ascii_lowercase() {
                    b'b' => {
                        base_align = 1;
                        match lc {
                            b'0' | b'1' => {
                                self.set_bit(obit, lc);
                                obit += 1;
                            }
                            b'z' | b'?' => {
                                self.set_bit(obit, b'z');
                                obit += 1;
                            }
                            b'x' => {
                                self.set_bit(obit, b'x');
                                obit += 1;
                            }
                            b'_' => {}
                            _ => diag::error(format!(
                                "Illegal character in binary constant: {}",
                                char::from(c)
                            )),
                        }
                    }
                    b'o' | b'c' => {
                        base_align = 3;
                        match lc {
                            b'0'..=b'7' => {
                                let d = lc - b'0';
                                for k in 0..3 {
                                    self.set_bit(obit, b'0' + ((d >> k) & 1));
                                    obit += 1;
                                }
                            }
                            b'z' | b'?' | b'x' => {
                                let v = if lc == b'x' { b'x' } else { b'z' };
                                for _ in 0..3 {
                                    self.set_bit(obit, v);
                                    obit += 1;
                                }
                            }
                            b'_' => {}
                            _ => diag::error("Illegal character in octal constant".to_string()),
                        }
                    }
                    b'h' | b'x' => {
                        base_align = 4;
                        match lc {
                            b'0'..=b'9' | b'a'..=b'f' => {
                                let d = if lc <= b'9' {
                                    lc - b'0'
                                } else {
                                    lc - b'a' + 10
                                };
                                for k in 0..4 {
                                    self.set_bit(obit, b'0' + ((d >> k) & 1));
                                    obit += 1;
                                }
                            }
                            b'z' | b'?' | b'x' => {
                                let v = if lc == b'x' { b'x' } else { b'z' };
                                for _ in 0..4 {
                                    self.set_bit(obit, v);
                                    obit += 1;
                                }
                            }
                            b'_' => {}
                            _ => diag::error(format!(
                                "Illegal character in hex constant: {}",
                                char::from(c)
                            )),
                        }
                    }
                    _ => diag::error(format!("Illegal base character: {}", char::from(base))),
                }
                cp -= 1;
            }
        }

        // If was unsized, trim width per IEEE 1800-2023 5.7.1
        if !user_sized && !self.auto_extend {
            let w = 32.max(base_align * ((self.width_to_fit() + base_align - 1) / base_align));
            self.set_width(w, false);
        }

        // Z or X extend specific width values.  Spec says we don't 1 extend.
        // This fixes 2'bx to become 2'bxx.
        while obit <= self.width && obit != 0 && self.bit_is_xz(obit - 1) {
            let b = self.bit_is(obit - 1);
            self.set_bit(obit, b);
            obit += 1;
        }
        self.op_clean_this(true);
    }

    /// `warnTooMany` (V3Number.cpp:397).
    fn warn_too_many(&self, value: &str) {
        diag::warn(
            diag::Code::WidthDigits,
            format!("Too many digits for {} bit number: '{}'", self.width, value),
        );
    }
}
