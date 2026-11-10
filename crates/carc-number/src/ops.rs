// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The `op*` family.  Mirrors Verilator `src/V3Number.cpp` lines 1379-2852
//! (`opBitsNonXZ` .. `opLteN`).  `self` is the output, as in C++.

use crate::{DataType, Number, diag, opts};

fn assert_logic(n: &Number) {
    assert!(
        n.ty == DataType::Logic,
        "Number operation called with non-logic argument"
    );
}
fn assert_string(n: &Number) {
    assert!(
        n.ty == DataType::String,
        "Number operation called with non-string argument"
    );
}
fn assert_double(n: &Number) {
    assert!(
        n.ty == DataType::Double,
        "Number operation called with non-double argument"
    );
}

fn c_trim(s: &[u8]) -> &[u8] {
    match s.iter().position(|&c| c == 0) {
        Some(p) => &s[..p],
        None => s,
    }
}

/// glibc `strcmp` result (difference of the first differing bytes).
fn c_strcmp(a: &[u8], b: &[u8], fold: bool) -> i32 {
    let (a, b) = (c_trim(a), c_trim(b));
    let mut i = 0;
    loop {
        let mut ca = a.get(i).copied().unwrap_or(0);
        let mut cb = b.get(i).copied().unwrap_or(0);
        if fold {
            ca = ca.to_ascii_lowercase();
            cb = cb.to_ascii_lowercase();
        }
        if ca != cb || ca == 0 {
            return i32::from(ca) - i32::from(cb);
        }
        i += 1;
    }
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// C `strtol(s, NULL, base)`; returns `(value, errno_set)`.
fn c_strtol(s: &[u8], base: u32) -> (i64, bool) {
    let s = c_trim(s);
    let mut i = 0;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let digit = |c: u8| -> Option<u32> {
        let d = match c {
            b'0'..=b'9' => u32::from(c - b'0'),
            b'a'..=b'z' => u32::from(c - b'a') + 10,
            b'A'..=b'Z' => u32::from(c - b'A') + 10,
            _ => return None,
        };
        (d < base).then_some(d)
    };
    if base == 16
        && i + 2 < s.len()
        && s[i] == b'0'
        && (s[i + 1] == b'x' || s[i + 1] == b'X')
        && digit(s[i + 2]).is_some()
    {
        i += 2;
    }
    let mut v: i128 = 0;
    let mut over = false;
    while i < s.len() {
        let Some(d) = digit(s[i]) else { break };
        v = v * i128::from(base) + i128::from(d);
        if v > i128::from(u64::MAX) {
            over = true;
            v = i128::from(u64::MAX);
        }
        i += 1;
    }
    let v = if neg { -v } else { v };
    if over || v > i128::from(i64::MAX) || v < i128::from(i64::MIN) {
        return (0, true);
    }
    (v as i64, false)
}

/// `mant * 2^exp` without overflowing the exponent arithmetic: any exponent beyond the
/// double range saturates to 0 / inf exactly as `atof` would round it.
fn ldexp(mut mant: f64, exp: i64) -> f64 {
    // 2^-1074 * 2^-53 and 2^1024 bound every finite result; beyond this nothing changes.
    let mut e = exp.clamp(-4400, 4400) as i32;
    while e != 0 && mant != 0.0 && mant.is_finite() {
        let step = e.clamp(-1000, 1000);
        mant *= 2f64.powi(step);
        e -= step;
    }
    mant
}

/// C `atof`.
fn c_atof(s: &[u8]) -> f64 {
    let s = c_trim(s);
    let mut i = 0;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let rest = &s[i..];
    let lower: Vec<u8> = rest.iter().map(u8::to_ascii_lowercase).collect();
    let sign = |v: f64| if neg { -v } else { v };
    if lower.starts_with(b"infinity") || lower.starts_with(b"inf") {
        return sign(f64::INFINITY);
    }
    if lower.starts_with(b"nan") {
        return sign(f64::NAN);
    }
    if lower.starts_with(b"0x") {
        // Hexadecimal floating constant.
        let mut j = 2;
        let mut mant = 0f64;
        let mut any = false;
        let mut exp = 0i64;
        while j < lower.len() && lower[j].is_ascii_hexdigit() {
            mant = mant * 16.0 + f64::from((lower[j] as char).to_digit(16).unwrap());
            any = true;
            j += 1;
        }
        if j < lower.len() && lower[j] == b'.' {
            j += 1;
            while j < lower.len() && lower[j].is_ascii_hexdigit() {
                mant = mant * 16.0 + f64::from((lower[j] as char).to_digit(16).unwrap());
                exp = exp.saturating_sub(4);
                any = true;
                j += 1;
            }
        }
        if !any {
            return sign(0.0);
        }
        if j < lower.len() && lower[j] == b'p' {
            let mut k = j + 1;
            let mut eneg = false;
            if k < lower.len() && (lower[k] == b'+' || lower[k] == b'-') {
                eneg = lower[k] == b'-';
                k += 1;
            }
            let st = k;
            let mut e = 0i64;
            while k < lower.len() && lower[k].is_ascii_digit() {
                e = e
                    .saturating_mul(10)
                    .saturating_add(i64::from(lower[k] - b'0'));
                k += 1;
            }
            if k > st {
                exp = exp.saturating_add(if eneg { -e } else { e });
            }
        }
        return sign(ldexp(mant, exp));
    }
    // Decimal: longest valid prefix.
    let mut j = 0;
    let mut digits = 0;
    while j < rest.len() && rest[j].is_ascii_digit() {
        j += 1;
        digits += 1;
    }
    if j < rest.len() && rest[j] == b'.' {
        j += 1;
        while j < rest.len() && rest[j].is_ascii_digit() {
            j += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    let mut end = j;
    if j < rest.len() && (rest[j] == b'e' || rest[j] == b'E') {
        let mut k = j + 1;
        if k < rest.len() && (rest[k] == b'+' || rest[k] == b'-') {
            k += 1;
        }
        let st = k;
        while k < rest.len() && rest[k].is_ascii_digit() {
            k += 1;
        }
        if k > st {
            end = k;
        }
    }
    let text = std::str::from_utf8(&rest[..end]).unwrap_or("0");
    let text = text.strip_suffix('.').unwrap_or(text);
    let text = if text.starts_with('.') {
        format!("0{text}")
    } else {
        text.to_string()
    };
    let v: f64 = text
        .replace(".e", ".0e")
        .replace(".E", ".0E")
        .parse()
        .unwrap_or(0.0);
    sign(v)
}

// Bit-class ops, reductions, counts  (V3Number.cpp:1379-1560)
impl Number {
    /// `opBitsNonXZ`.
    pub fn op_bits_non_xz(&mut self, lhs: &Number) -> &mut Self {
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is0(bit) || lhs.bit_is1(bit) {
                self.set_bit(bit, 1);
            }
        }
        self
    }
    /// `opBitsOne`.
    pub fn op_bits_one(&mut self, lhs: &Number) -> &mut Self {
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is1(bit) {
                self.set_bit(bit, 1);
            }
        }
        self
    }
    /// `opBitsXZ`.
    pub fn op_bits_xz(&mut self, lhs: &Number) -> &mut Self {
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is_xz(bit) {
                self.set_bit(bit, 1);
            }
        }
        self
    }
    /// `opBitsZ`.
    pub fn op_bits_z(&mut self, lhs: &Number) -> &mut Self {
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is_z(bit) {
                self.set_bit(bit, 1);
            }
        }
        self
    }
    /// `opRedOr`.
    pub fn op_red_or(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        let mut outc = 0u8;
        for bit in 0..lhs.width {
            if lhs.bit_is1(bit) {
                return self.set_single_bits(1);
            } else if lhs.bit_is0(bit) {
            } else {
                outc = b'x';
            }
        }
        self.set_single_bits(outc)
    }
    /// `opRedAnd`.
    pub fn op_red_and(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        let mut outc = 1u8;
        for bit in 0..lhs.width {
            if lhs.bit_is0(bit) {
                return self.set_single_bits(0);
            } else if lhs.bit_is1(bit) {
            } else {
                outc = b'x';
            }
        }
        self.set_single_bits(outc)
    }
    /// `opRedXor`.
    pub fn op_red_xor(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        let mut outc = 0u8;
        for bit in 0..lhs.width {
            if lhs.bit_is1(bit) {
                if outc == 1 {
                    outc = 0;
                } else if outc == 0 {
                    outc = 1;
                }
            } else if lhs.bit_is0(bit) {
            } else {
                outc = b'x';
            }
        }
        self.set_single_bits(outc)
    }
    /// `opCountBits`.
    pub fn op_count_bits(
        &mut self,
        expr: &Number,
        c1: &Number,
        c2: &Number,
        c3: &Number,
    ) -> &mut Self {
        assert_logic(expr);
        self.set_zero();
        self.value[0] = expr.count_bits3(c1, c2, c3);
        self.op_clean_this(false);
        self
    }
    /// `opCountOnes`.
    pub fn op_count_ones(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        if lhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_zero();
        self.value[0] = lhs.count_ones();
        self.op_clean_this(false);
        self
    }
    /// `opIsUnknown`.
    pub fn op_is_unknown(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        self.set_single_bits(u8::from(lhs.is_any_xz()))
    }
    /// `opOneHot`.
    pub fn op_one_hot(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        if lhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_single_bits(u8::from(lhs.count_ones() == 1))
    }
    /// `opOneHot0`.
    pub fn op_one_hot0(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        if lhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_single_bits(u8::from(lhs.count_ones() <= 1))
    }
    /// `opCLog2`.
    pub fn op_clog2(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        if lhs.is_four_state() {
            return self.set_all_bits_x();
        }
        let adjust = if lhs.count_ones() == 1 { 0 } else { 1 };
        for bit in (0..lhs.width).rev() {
            if lhs.bit_is1(bit) {
                return self.set_long((bit + adjust) as u32);
            }
        }
        self.set_zero()
    }
    /// `opMostSetBitP1`.
    pub fn op_most_set_bit_p1(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        if lhs.is_four_state() {
            return self.set_all_bits_x();
        }
        for bit in (0..lhs.width).rev() {
            if lhs.bit_is1(bit) {
                return self.set_long((bit + 1) as u32);
            }
        }
        self.set_zero()
    }
    /// `opLogNot`.
    pub fn op_log_not(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        let mut outc = 1u8;
        for bit in 0..lhs.width {
            if lhs.bit_is1(bit) {
                outc = 0;
                break;
            } else if lhs.bit_is_xz(bit) {
                outc = b'x';
            }
        }
        self.set_single_bits(outc)
    }
}

// Bitwise, concat, replicate, stream
impl Number {
    /// `opNot`.
    pub fn op_not(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is0(bit) {
                self.set_bit(bit, 1);
            } else if lhs.bit_is_xz(bit) {
                self.set_bit(bit, b'x');
            }
        }
        self
    }
    /// `opAnd`.
    pub fn op_and(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is1(bit) && rhs.bit_is1(bit) {
                self.set_bit(bit, 1);
            } else if lhs.bit_is0(bit) || rhs.bit_is0(bit) {
            } else {
                self.set_bit(bit, b'x');
            }
        }
        self
    }
    /// `opOr`.
    pub fn op_or(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is1(bit) || rhs.bit_is1(bit) {
                self.set_bit(bit, 1);
            } else if lhs.bit_is0(bit) && rhs.bit_is0(bit) {
            } else {
                self.set_bit(bit, b'x');
            }
        }
        self
    }
    /// `opXor`.
    pub fn op_xor(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        self.set_zero();
        for bit in 0..self.width {
            if lhs.bit_is1(bit) && rhs.bit_is0(bit) {
                self.set_bit(bit, 1);
            } else if lhs.bit_is0(bit) && rhs.bit_is1(bit) {
                self.set_bit(bit, 1);
            } else if lhs.bit_is_xz(bit) || rhs.bit_is_xz(bit) {
                self.set_bit(bit, b'x');
            }
        }
        self
    }
    /// `opConcat`.
    pub fn op_concat(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        self.set_zero();
        if !lhs.sized || !rhs.sized {
            diag::warn(
                diag::Code::WidthConcat,
                "Unsized numbers/parameters not allowed in concatenations.".to_string(),
            );
        }
        self.copy_bits(0, rhs, 0, rhs.width);
        self.copy_bits(rhs.width, lhs, 0, lhs.width);
        self
    }
    /// `opRepl(lhs, rhs)`.
    pub fn op_repl_num(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if !lhs.sized {
            diag::warn(
                diag::Code::WidthConcat,
                "Unsized numbers/parameters not allowed in replications.".to_string(),
            );
        }
        self.op_repl(lhs, rhs.to_uint())
    }
    /// `opRepl(lhs, uint32_t)`.
    pub fn op_repl(&mut self, lhs: &Number, rhsval: u32) -> &mut Self {
        assert_logic(lhs);
        let limit = opts::get().replication_limit;
        if limit != 0 && i64::from(rhsval) > i64::from(limit) {
            diag::warn(
                diag::Code::WidthConcat,
                format!(
                    "Replication of more that --replication-limit {limit} is suspect: {rhsval}"
                ),
            );
        }
        self.set_zero();
        for times in 0..rhsval {
            let dest_lsb = i64::from(times) * i64::from(lhs.width);
            if dest_lsb >= i64::from(self.width) {
                break;
            }
            let dest_lsb = dest_lsb as i32;
            self.copy_bits(dest_lsb, lhs, 0, lhs.width.min(self.width - dest_lsb));
        }
        self
    }
    /// `opStreamL`.
    pub fn op_stream_l(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        self.set_zero();
        if !lhs.sized {
            diag::warn(
                diag::Code::WidthConcat,
                "Unsized numbers/parameters not allowed in streams.".to_string(),
            );
        }
        let ssize = (rhs.to_uint() as i32).min(lhs.width);
        if ssize <= 0 {
            return self;
        }
        let mut istart = 0;
        while istart < lhs.width {
            let ostart = 0.max(lhs.width - ssize - istart);
            self.copy_bits(ostart, lhs, istart, ssize.min(lhs.width - istart));
            istart += ssize;
        }
        self
    }
    /// `opLenN`.
    pub fn op_len_n(&mut self, lhs: &Number) -> &mut Self {
        assert_string(lhs);
        self.set_quad(lhs.string.len() as u64)
    }
}

// Logical operators and comparisons
impl Number {
    /// `opLogAnd`.
    pub fn op_log_and(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        let scan = |n: &Number| {
            let mut outc = 0u8;
            for bit in 0..n.width {
                if n.bit_is1(bit) {
                    outc = 1;
                    break;
                }
                if n.bit_is_xz(bit) && outc == 0 {
                    outc = b'x';
                }
            }
            outc
        };
        let (loutc, routc) = (scan(lhs), scan(rhs));
        let mut outc = b'x';
        if routc == 1 && loutc == 1 {
            outc = 1;
        }
        if routc == 0 || loutc == 0 {
            outc = 0;
        }
        self.set_single_bits(outc)
    }
    /// `opLogOr`.
    pub fn op_log_or(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        let mut outc = 0u8;
        'done: for n in [lhs, rhs] {
            for bit in 0..n.width {
                if n.bit_is1(bit) {
                    outc = 1;
                    break 'done;
                }
                if n.bit_is_xz(bit) && outc == 0 {
                    outc = b'x';
                }
            }
        }
        self.set_single_bits(outc)
    }
    /// `opLogIf`.
    pub fn op_log_if(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        let mut lnot = lhs.clone();
        lnot.op_log_not(lhs);
        self.op_log_or(&lnot, rhs)
    }
    /// `opLogEq`.
    pub fn op_log_eq(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        let mut ifa = lhs.clone();
        ifa.op_log_if(lhs, rhs);
        let mut ifb = rhs.clone();
        ifb.op_log_if(rhs, lhs);
        self.op_log_and(&ifa, &ifb)
    }
    /// `opEq`.
    pub fn op_eq(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        if lhs.is_string() {
            return self.op_eq_n(lhs, rhs);
        }
        if lhs.is_double() {
            return self.op_eq_d(lhs, rhs);
        }
        let mut outc = 1u8;
        for bit in 0..lhs.width.max(rhs.width) {
            if lhs.bit_is1(bit) && rhs.bit_is0(bit) {
                outc = 0;
                break;
            }
            if lhs.bit_is0(bit) && rhs.bit_is1(bit) {
                outc = 0;
                break;
            }
            if lhs.bit_is_xz(bit) {
                outc = b'x';
            }
            if rhs.bit_is_xz(bit) {
                outc = b'x';
            }
        }
        self.set_single_bits(outc)
    }
    /// `opNeq`.
    pub fn op_neq(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        if lhs.is_string() {
            return self.op_neq_n(lhs, rhs);
        }
        if lhs.is_double() {
            return self.op_neq_d(lhs, rhs);
        }
        let mut outc = 0u8;
        for bit in 0..lhs.width.max(rhs.width) {
            if lhs.bit_is1(bit) && rhs.bit_is0(bit) {
                outc = 1;
                break;
            }
            if lhs.bit_is0(bit) && rhs.bit_is1(bit) {
                outc = 1;
                break;
            }
            if lhs.bit_is_xz(bit) {
                outc = b'x';
            }
            if rhs.bit_is_xz(bit) {
                outc = b'x';
            }
        }
        self.set_single_bits(outc)
    }
    /// `opCaseEq`.
    pub fn op_case_eq(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.set_single_bits(u8::from(lhs.is_case_eq(rhs)))
    }
    /// `opCaseNeq`.
    pub fn op_case_neq(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        if lhs.is_string() {
            return self.op_neq_n(lhs, rhs);
        } else if lhs.is_double() {
            return self.op_neq_d(lhs, rhs);
        }
        let mut outc = 0u8;
        for bit in 0..lhs.width.max(rhs.width) {
            if lhs.bit_is(bit) != rhs.bit_is(bit) {
                outc = 1;
                break;
            }
        }
        self.set_single_bits(outc)
    }
    /// `opWildEq`.
    pub fn op_wild_eq(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        // LRM 11.4.6: "compared as for the logical equality": a known mismatch anywhere beats an X/Z
        // left bit seen earlier (Verilator's V3Number stops at the first X/Z bit).
        let mut outc = 1u8;
        for bit in 0..lhs.width.max(rhs.width) {
            if !rhs.bit_is_xz(bit) {
                if lhs.bit_is_xz(bit) {
                    outc = b'x';
                } else if lhs.bit_is(bit) != rhs.bit_is(bit) {
                    outc = 0;
                    break;
                }
            }
        }
        self.set_single_bits(outc)
    }
    /// `opWildNeq`.
    pub fn op_wild_neq(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        let mut outc = 0u8;
        for bit in 0..lhs.width.max(rhs.width) {
            if !rhs.bit_is_xz(bit) {
                if lhs.bit_is_xz(bit) {
                    outc = b'x';
                } else if lhs.bit_is(bit) != rhs.bit_is(bit) {
                    outc = 1;
                    break;
                }
            }
        }
        self.set_single_bits(outc)
    }
    /// `opGt`.
    pub fn op_gt(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        let mut outc = 0u8;
        for bit in 0..lhs.width.max(rhs.width) {
            if lhs.bit_is1(bit) && rhs.bit_is0(bit) {
                outc = 1;
            }
            if rhs.bit_is1(bit) && lhs.bit_is0(bit) {
                outc = 0;
            }
            if lhs.bit_is_xz(bit) {
                outc = b'x';
            }
            if rhs.bit_is_xz(bit) {
                outc = b'x';
            }
        }
        self.set_single_bits(outc)
    }
    /// `opGtS`.
    pub fn op_gt_s(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        let mut outc = 0u8;
        let mbit = (lhs.width - 1).max(rhs.width - 1);
        if lhs.bit_is_xz(mbit) || rhs.bit_is_xz(mbit) {
            outc = b'x';
        } else if lhs.bit_is0(mbit) && rhs.bit_is1_extend(mbit) {
            outc = 1;
        } else if lhs.bit_is1_extend(mbit) && rhs.bit_is0(mbit) {
            outc = 0;
        } else {
            for bit in 0..mbit {
                if lhs.bit_is1_extend(bit) && rhs.bit_is0(bit) {
                    outc = 1;
                }
                if rhs.bit_is1_extend(bit) && lhs.bit_is0(bit) {
                    outc = 0;
                }
                if lhs.bit_is_xz(bit) {
                    outc = b'x';
                }
                if rhs.bit_is_xz(bit) {
                    outc = b'x';
                }
            }
        }
        self.set_single_bits(outc)
    }
    /// `opGte`.
    pub fn op_gte(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_eq(lhs, rhs);
        if self.is_neq_zero() {
            return self;
        }
        self.op_gt(lhs, rhs)
    }
    /// `opGteS`.
    pub fn op_gte_s(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_eq(lhs, rhs);
        if self.is_neq_zero() {
            return self;
        }
        self.op_gt_s(lhs, rhs)
    }
    /// `opLt`.
    pub fn op_lt(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_gt(rhs, lhs)
    }
    /// `opLte`.
    pub fn op_lte(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_gte(rhs, lhs)
    }
    /// `opLtS`.
    pub fn op_lt_s(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_gt_s(rhs, lhs)
    }
    /// `opLteS`.
    pub fn op_lte_s(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_gte_s(rhs, lhs)
    }
}

// Shifts
impl Number {
    fn shift_overflow(rhs: &Number) -> bool {
        rhs.width > 32 && !rhs.is_bits_zero(rhs.width - 1, 32)
    }
    /// `opShiftR`.
    pub fn op_shift_r(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_zero();
        if Number::shift_overflow(rhs) {
            return self;
        }
        let rhsval = rhs.to_uint();
        if rhsval < lhs.width as u32 {
            let r = rhsval as i32;
            self.copy_bits(0, lhs, r, self.width.min(lhs.width - r));
        }
        self
    }
    /// `opShiftRS`.
    pub fn op_shift_rs(&mut self, lhs: &Number, rhs: &Number, lbits: u32) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_zero();
        let fill = lhs.bit_is(lbits.wrapping_sub(1) as i32);
        if !Number::shift_overflow(rhs) {
            let rhsval = rhs.to_uint();
            if rhsval < lbits {
                let copy_width = self.width.min((lbits - rhsval) as i32);
                self.copy_bits(0, lhs, rhsval as i32, copy_width);
                self.fill_bits(copy_width, self.width - copy_width, fill);
                return self;
            }
        }
        self.fill_bits(0, self.width, fill);
        self
    }
    /// `opShiftL`.
    pub fn op_shift_l(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_zero();
        if Number::shift_overflow(rhs) {
            return self;
        }
        let rhsval = rhs.to_uint();
        if rhsval < self.width as u32 {
            let r = rhsval as i32;
            self.copy_bits(r, lhs, 0, (self.width - r).min(lhs.width));
        }
        self
    }
}

// Arithmetic  (V3Number.cpp:2136-2480)
impl Number {
    /// `opNegate`.
    pub fn op_negate(&mut self, lhs: &Number) -> &mut Self {
        assert_logic(lhs);
        if lhs.is_four_state() {
            return self.set_all_bits_x();
        }
        let mut notlhs = Number::new(self.width);
        notlhs.op_not(lhs);
        let one = Number::with_value(self.width, 1, true);
        self.op_add(&notlhs, &one)
    }
    /// `opAdd`.
    pub fn op_add(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_zero();
        let mut carry = 0u64;
        for word in 0..self.words() {
            let sum = u64::from(lhs.wv(word)) + u64::from(rhs.wv(word)) + carry;
            self.value[word] = (sum & 0xffff_ffff) as u32;
            carry = u64::from(sum > 0xffff_ffff);
        }
        self.op_clean_this(false);
        self
    }
    /// `opSub`.
    pub fn op_sub(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        let mut negrhs = Number::new(self.width);
        negrhs.op_negate(rhs);
        self.op_add(lhs, &negrhs)
    }
    /// `opMul`.
    pub fn op_mul(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        self.set_zero();
        if self.width <= 64 {
            self.set_quad(lhs.to_uquad().wrapping_mul(rhs.to_uquad()));
            self.op_clean_this(false);
            return self;
        }
        for lword in 0..lhs.words() {
            let lw = u64::from(lhs.value[lword]);
            if lw == 0 {
                continue;
            }
            for rword in 0..rhs.words() {
                let rw = u64::from(rhs.value[rword]);
                if rw == 0 {
                    continue;
                }
                let mut mul = lw * rw;
                let mut qword = lword + rword;
                while qword < self.words() {
                    mul += u64::from(self.value[qword]);
                    self.value[qword] = (mul & 0xffff_ffff) as u32;
                    mul = (mul >> 32) & 0xffff_ffff;
                    if mul == 0 {
                        break;
                    }
                    qword += 1;
                }
            }
        }
        self.op_clean_this(false);
        self
    }
    fn abs_copy(n: &Number) -> Number {
        let mut r = n.clone();
        if n.is_negative() {
            r.op_negate(n);
        }
        r
    }
    fn signed_finish(&mut self, negative: bool) {
        let q = self.clone();
        if negative {
            self.op_negate(&q);
        } else {
            self.op_assign(&q);
        }
    }
    /// `opMulS`.
    pub fn op_mul_s(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        let l = Number::abs_copy(lhs);
        let r = Number::abs_copy(rhs);
        self.op_mul(&l, &r);
        self.signed_finish(lhs.is_negative() != rhs.is_negative());
        self
    }
    /// `opDiv`.
    pub fn op_div(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        if rhs.is_eq_zero() {
            return self.set_all_bits_x_removed();
        }
        if lhs.width <= 64 {
            return self.set_quad(lhs.to_uquad() / rhs.to_uquad());
        }
        self.op_mod_div_guts(lhs, rhs, false)
    }
    /// `opDivS`.
    pub fn op_div_s(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        if rhs.is_eq_zero() {
            return self.set_all_bits_x_removed();
        }
        let l = Number::abs_copy(lhs);
        let r = Number::abs_copy(rhs);
        self.op_div(&l, &r);
        self.signed_finish(lhs.is_negative() != rhs.is_negative());
        self
    }
    /// `opModDiv`.
    pub fn op_mod_div(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        if rhs.is_eq_zero() {
            return self.set_all_bits_x_removed();
        }
        if lhs.width <= 64 {
            return self.set_quad(lhs.to_uquad() % rhs.to_uquad());
        }
        self.op_mod_div_guts(lhs, rhs, true)
    }
    /// `opModDivS`.
    pub fn op_mod_div_s(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        if rhs.is_eq_zero() {
            return self.set_all_bits_x_removed();
        }
        let l = Number::abs_copy(lhs);
        let r = Number::abs_copy(rhs);
        self.op_mod_div(&l, &r);
        self.signed_finish(lhs.is_negative());
        self
    }

    /// `opModDivGuts`: Knuth algorithm D.
    fn op_mod_div_guts(&mut self, lhs: &Number, rhs: &Number, is_modulus: bool) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        self.set_zero();
        let l_words = lhs.words();
        let umsbp1 = lhs.most_set_bit_p1() as i32;
        let vmsbp1 = rhs.most_set_bit_p1() as i32;
        if vmsbp1 == 0 || umsbp1 == 0 {
            return self;
        }
        let uw = ((umsbp1 + 31) / 32) as usize;
        let vw = ((vmsbp1 + 31) / 32) as usize;
        let lw = |i: usize| lhs.wv(i);
        let rw = |i: usize| rhs.wv(i);

        if vw == 1 {
            let mut k = 0u64;
            for j in (0..uw).rev() {
                let unw64 = (k << 32).wrapping_add(u64::from(lw(j)));
                let q = (unw64 / u64::from(rw(0))) as u32;
                if j < self.words() {
                    self.value[j] = q;
                }
                k = unw64.wrapping_sub(u64::from(q).wrapping_mul(u64::from(rw(0))));
            }
            if is_modulus {
                self.set_zero();
                self.value[0] = k as u32;
            }
            self.op_clean_this(false);
            return self;
        }

        let n = l_words.max(rhs.words()).max(uw) + 2;
        let mut un = vec![0u32; n];
        let mut vn = vec![0u32; n];
        for i in 0..l_words.min(self.words()) {
            self.value[i] = 0;
        }
        let s = (31 - ((vmsbp1 - 1) & 31)) as u32;
        let shl = |v: u32, by: u32| if by >= 32 { 0 } else { v << by };
        let shr = |v: u32, by: u32| if by >= 32 { 0 } else { v >> by };
        let shift_mask: u32 = if s != 0 { 0xffff_ffff } else { 0 };
        for i in (1..vw).rev() {
            vn[i] = shl(rw(i), s) | (shift_mask & shr(rw(i - 1), 32 - s));
        }
        vn[0] = shl(rw(0), s);
        un[uw] = if s != 0 { shr(lw(uw - 1), 32 - s) } else { 0 };
        for i in (1..uw).rev() {
            un[i] = shl(lw(i), s) | (shift_mask & shr(lw(i - 1), 32 - s));
        }
        un[0] = shl(lw(0), s);

        for j in (0..(uw + 1).saturating_sub(vw)).rev() {
            let unw64 = (u64::from(un[j + vw]) << 32) | u64::from(un[j + vw - 1]);
            let mut qhat = unw64 / u64::from(vn[vw - 1]);
            let mut rhat = unw64.wrapping_sub(qhat.wrapping_mul(u64::from(vn[vw - 1])));
            loop {
                if qhat >= 0x1_0000_0000
                    || qhat.wrapping_mul(u64::from(vn[vw - 2]))
                        > (rhat << 32).wrapping_add(u64::from(un[j + vw - 2]))
                {
                    qhat = qhat.wrapping_sub(1);
                    rhat = rhat.wrapping_add(u64::from(vn[vw - 1]));
                    if rhat < 0x1_0000_0000 {
                        continue;
                    }
                }
                break;
            }

            let mut t: i64;
            let mut k = 0u64;
            for i in 0..vw {
                let p = qhat.wrapping_mul(u64::from(vn[i]));
                t = u64::from(un[i + j])
                    .wrapping_sub(k)
                    .wrapping_sub(p & 0xffff_ffff) as i64;
                un[i + j] = t as u32;
                k = (p >> 32).wrapping_sub((t >> 32) as u64);
            }
            t = u64::from(un[j + vw]).wrapping_sub(k) as i64;
            un[j + vw] = t as u32;
            if j < self.words() {
                self.value[j] = qhat as u32;
            }
            if t < 0 {
                if j < self.words() {
                    self.value[j] = self.value[j].wrapping_sub(1);
                }
                let mut k = 0u64;
                for i in 0..vw {
                    let t2 = u64::from(un[i + j])
                        .wrapping_add(u64::from(vn[i]))
                        .wrapping_add(k);
                    un[i + j] = t2 as u32;
                    k = t2 >> 32;
                }
                un[j + vw] = un[j + vw].wrapping_add(k as u32);
            }
        }

        if is_modulus {
            for i in 0..vw {
                if i < self.words() {
                    self.value[i] = shr(un[i], s) | (shift_mask & shl(un[i + 1], 32 - s));
                }
            }
            for i in vw..l_words {
                if i < self.words() {
                    self.value[i] = 0;
                }
            }
        }
        self.op_clean_this(false);
        self
    }

    fn op_pow_gen(&mut self, lhs: &Number, rhs: &Number, lsign: bool, rsign: bool) -> &mut Self {
        assert_logic(lhs);
        assert_logic(rhs);
        if lhs.is_four_state() || rhs.is_four_state() {
            return self.set_all_bits_x();
        }
        if rhs.is_eq_zero() {
            return self.set_value1();
        }
        if rsign && rhs.is_negative() {
            if lhs.is_eq_zero() {
                return self.set_all_bits_x_removed();
            } else if lhs.is_eq_one() {
                return self.set_value1();
            } else if lsign && lhs.is_eq_all_ones(0) {
                if rhs.bit_is1(0) {
                    return self.set_all_bits1();
                }
                return self.set_value1();
            }
            return self.set_zero();
        }
        if lhs.is_eq_zero() {
            return self.set_zero();
        }
        self.set_zero();
        self.value[0] = 1;
        let mut power = Number::new(self.width);
        power.op_assign(lhs);
        for bit in 0..rhs.width {
            if bit > 0 {
                let last_power = power.clone();
                power.op_mul(&last_power, &last_power);
            }
            if rhs.bit_is1(bit) {
                let last_out = self.clone();
                self.op_mul(&last_out, &power);
            }
        }
        self
    }
    /// `opPow(lhs, rhs, false, false)`.
    pub fn op_pow_uu(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_pow_gen(lhs, rhs, false, false)
    }
    /// `opPowSU`.
    pub fn op_pow_su(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_pow_gen(lhs, rhs, true, false)
    }
    /// `opPowSS`.
    pub fn op_pow_ss(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_pow_gen(lhs, rhs, true, true)
    }
    /// `opPowUS`.
    pub fn op_pow_us(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.op_pow_gen(lhs, rhs, false, true)
    }
}

// Misc: assign, select, extend  (V3Number.cpp:2481-2636)
impl Number {
    /// `opBufIf1`.
    pub fn op_buf_if1(&mut self, ens: &Number, if1s: &Number) -> &mut Self {
        assert_logic(ens);
        assert_logic(if1s);
        self.set_zero();
        for bit in 0..self.width {
            if ens.bit_is1(bit) {
                self.set_bit(bit, if1s.bit_is(bit));
            } else {
                self.set_bit(bit, b'z');
            }
        }
        self
    }
    /// `opSetRange`.
    pub fn op_set_range(&mut self, lsb: u32, width: u32, bit_value: u8) -> &mut Self {
        if lsb < self.width as u32 {
            self.fill_bits(
                lsb as i32,
                width.min(self.width as u32 - lsb) as i32,
                bit_value,
            );
        }
        self
    }
    /// `opAssign`.
    pub fn op_assign(&mut self, lhs: &Number) -> &mut Self {
        self.op_assign_non_xz(lhs, false)
    }
    /// `opAssignNonXZ(lhs)` with the header default `ignoreXZ = true`.
    pub fn op_assign_non_xz_default(&mut self, lhs: &Number) -> &mut Self {
        self.op_assign_non_xz(lhs, true)
    }
    /// `opAssignNonXZ(lhs, ignoreXZ)`.
    pub fn op_assign_non_xz(&mut self, lhs: &Number, ignore_xz: bool) -> &mut Self {
        if lhs.is_null {
            self.is_null = true;
        } else if self.is_string() {
            self.string = if lhs.is_string() {
                lhs.string.clone()
            } else {
                lhs.to_string_bytes()
            };
        } else if lhs.is_string() {
            self.set_zero();
        } else if lhs.is_double() {
            self.set_double(lhs.to_double());
        } else if !ignore_xz {
            self.set_zero();
            self.copy_bits(0, lhs, 0, self.width.min(lhs.width));
        } else {
            for word in 0..self.words() {
                let value = if word < lhs.words() {
                    lhs.value[word] & !lhs.value_x[word]
                } else {
                    0
                };
                self.set_w(word, value, 0);
            }
            self.op_clean_this(false);
        }
        self
    }
    /// `opNToI`.
    pub fn op_n_to_i(&mut self, lhs: &Number) -> &mut Self {
        assert_string(lhs);
        self.set_zero();
        let s = lhs.to_string_bytes();
        for n in 0..s.len() {
            let c = s[s.len() - 1 - n];
            for cbit in 0..8 {
                self.set_bit((n * 8 + cbit) as i32, (c >> cbit) & 1);
            }
        }
        self
    }
    /// `opExtendS`.
    pub fn op_extend_s(&mut self, lhs: &Number, lbits: u32) -> &mut Self {
        assert_logic(lhs);
        self.set_zero();
        let copy_width = self.width.min(lbits as i32);
        self.copy_bits(0, lhs, 0, copy_width);
        self.fill_bits(
            copy_width,
            self.width - copy_width,
            lhs.bit_is(lbits.wrapping_sub(1) as i32),
        );
        self
    }
    /// `opExtendXZ`.
    pub fn op_extend_xz(&mut self, lhs: &Number, lbits: u32) -> &mut Self {
        self.op_extend_s(lhs, lbits)
    }
    /// `opClean`.
    pub fn op_clean(&mut self, lhs: &Number, bits: u32) -> &mut Self {
        self.op_sel(lhs, bits.wrapping_sub(1), 0)
    }
    /// `opSel(lhs, msb, lsb)` with number arguments.
    pub fn op_sel_num(&mut self, lhs: &Number, msb: &Number, lsb: &Number) -> &mut Self {
        if lsb.is_four_state() || msb.is_four_state() {
            return self.set_all_bits_x();
        }
        self.op_sel(lhs, msb.to_uint(), lsb.to_uint())
    }
    /// `opSel(lhs, msbval, lsbval)`.
    pub fn op_sel(&mut self, lhs: &Number, msbval: u32, lsbval: u32) -> &mut Self {
        assert_logic(lhs);
        self.set_zero();
        let mut copy_width = 0i32;
        if lsbval <= msbval && lsbval < lhs.width as u32 {
            let selected = u64::from(msbval) - u64::from(lsbval) + 1;
            copy_width = (self.width as u64)
                .min(lhs.width as u64 - u64::from(lsbval))
                .min(selected) as i32;
        }
        self.copy_bits(
            0,
            lhs,
            if copy_width != 0 { lsbval as i32 } else { 0 },
            copy_width,
        );
        let fill = if opts::const_remove_xs() { 0 } else { b'x' };
        self.fill_bits(copy_width, self.width - copy_width, fill);
        self
    }
    /// `opSelInto(lhs, lsb, width)` with a number lsb.
    pub fn op_sel_into_num(&mut self, lhs: &Number, lsb: &Number, width: i32) -> &mut Self {
        self.op_sel_into(lhs, lsb.to_sint(), width)
    }
    /// `opSelInto(lhs, lsbval, width)`.
    pub fn op_sel_into(&mut self, lhs: &Number, lsbval: i32, width: i32) -> &mut Self {
        assert_logic(lhs);
        assert!(lsbval >= 0, "Negative destination bit range");
        let copy_width = 0.max(width.min(lhs.width).min(self.width - lsbval));
        self.copy_bits(lsbval, lhs, 0, copy_width);
        let fill_width = 0.max((width - copy_width).min(self.width - lsbval - copy_width));
        let fill = if opts::const_remove_xs() { 0 } else { b'x' };
        self.fill_bits(lsbval + copy_width, fill_width, fill);
        self
    }
}

// Floating point  (V3Number.cpp:2641-2783)
impl Number {
    /// `opIToRD`.
    pub fn op_i_to_rd(&mut self, lhs: &Number, is_signed: bool) -> &mut Self {
        assert_logic(lhs);
        let mut noxz = lhs.clone();
        noxz.op_assign_non_xz(lhs, true);
        let mut d = 0f64;
        let negate = is_signed && noxz.is_negative();
        if negate {
            let signed = noxz.clone();
            noxz.op_negate(&signed);
        }
        for bit in (0..noxz.width).rev() {
            if noxz.bit_is1(bit) {
                d += f64::from(bit).exp2();
            }
        }
        if negate {
            d = -d;
        }
        self.set_double(d)
    }
    /// `opISToRD`: signed integer to real.
    pub fn op_is_to_rd(&mut self, lhs: &Number) -> &mut Self {
        self.op_i_to_rd(lhs, true)
    }
    /// `opRToIS`.
    pub fn op_r_to_is(&mut self, lhs: &Number) -> &mut Self {
        assert_double(lhs);
        let v = lhs.to_double().trunc();
        // x86 cvttsd2si yields INT_MIN for NaN and out-of-range values.
        let i = if v.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&v) {
            i32::MIN
        } else {
            v as i32
        };
        self.set_long_s(i)
    }
    /// `opRToIRoundS`.
    pub fn op_r_to_i_round_s(&mut self, lhs: &Number) -> &mut Self {
        assert_double(lhs);
        let v = lhs.to_double().round();
        self.set_zero();
        let q = v.to_bits();
        let exp = ((q >> 52) & 0x7ff) as i32 - 1023;
        let lsb = exp - 52;
        let mantissa = (q & ((1u64 << 52) - 1)) | (1u64 << 52);
        if v != 0.0 {
            for bit in 0..=52 {
                if mantissa & (1u64 << bit) != 0 {
                    let outbit = bit + lsb;
                    if outbit >= 0 {
                        self.set_bit(outbit, 1);
                    }
                }
            }
            if v < 0.0 {
                let no_sign = self.clone();
                self.op_negate(&no_sign);
            }
        }
        self
    }
    /// `opRealToBits`.
    pub fn op_real_to_bits(&mut self, lhs: &Number) -> &mut Self {
        assert_double(lhs);
        assert!(
            lhs.width == 64 && self.width == 64,
            "Real operation on wrong sized number"
        );
        self.set_quad(lhs.to_double().to_bits())
    }
    /// `opBitsToRealD`.
    pub fn op_bits_to_real_d(&mut self, lhs: &Number) -> &mut Self {
        assert!(
            lhs.width == 64 && self.width == 64,
            "Real operation on wrong sized number"
        );
        self.set_double(f64::from_bits(lhs.to_uquad()))
    }
    /// `opNegateD`.
    pub fn op_negate_d(&mut self, lhs: &Number) -> &mut Self {
        assert_double(lhs);
        self.set_double(-lhs.to_double())
    }
    /// `opAddD`.
    pub fn op_add_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_double(lhs);
        assert_double(rhs);
        self.set_double(lhs.to_double() + rhs.to_double())
    }
    /// `opSubD`.
    pub fn op_sub_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_double(lhs);
        assert_double(rhs);
        self.set_double(lhs.to_double() - rhs.to_double())
    }
    /// `opMulD`.
    pub fn op_mul_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_double(lhs);
        assert_double(rhs);
        self.set_double(lhs.to_double() * rhs.to_double())
    }
    /// `opDivD`.
    pub fn op_div_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_double(lhs);
        assert_double(rhs);
        self.set_double(lhs.to_double() / rhs.to_double())
    }
    /// `opPowD`.
    pub fn op_pow_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_double(lhs);
        assert_double(rhs);
        self.set_double(lhs.to_double().powf(rhs.to_double()))
    }
    fn cmp_d(&mut self, lhs: &Number, rhs: &Number, f: fn(f64, f64) -> bool) -> &mut Self {
        assert_double(lhs);
        assert_double(rhs);
        self.set_single_bits(u8::from(f(lhs.to_double(), rhs.to_double())))
    }
    /// `opEqD`.
    pub fn op_eq_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_d(lhs, rhs, |a, b| a == b)
    }
    /// `opNeqD`.
    pub fn op_neq_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_d(lhs, rhs, |a, b| a != b)
    }
    /// `opGtD`.
    pub fn op_gt_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_d(lhs, rhs, |a, b| a > b)
    }
    /// `opGteD`.
    pub fn op_gte_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_d(lhs, rhs, |a, b| a >= b)
    }
    /// `opLtD`.
    pub fn op_lt_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_d(lhs, rhs, |a, b| a < b)
    }
    /// `opLteD`.
    pub fn op_lte_d(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_d(lhs, rhs, |a, b| a <= b)
    }
}

// Strings  (V3Number.cpp:1815-1886, 2788-2852)
impl Number {
    /// `opAtoN`.
    pub fn op_ato_n(&mut self, lhs: &Number, base: i32) -> &mut Self {
        assert_string(lhs);
        assert!(
            base == Number::ATOREAL || matches!(base, 2 | 8 | 10 | 16),
            "base must be one of AstAtoN::ATOREAL, 2, 8, 10, or 16."
        );
        let s: Vec<u8> = lhs
            .to_string_bytes()
            .into_iter()
            .filter(|&c| c != b'_')
            .collect();
        if base == Number::ATOREAL {
            return self.set_double(c_atof(&s));
        }
        let (mut v, err) = c_strtol(&s, base as u32);
        if err {
            v = 0;
        }
        self.set_long_s(v as i32)
    }
    /// `opPutcN`.
    pub fn op_putc_n(&mut self, lhs: &Number, rhs: &Number, ths: &Number) -> &mut Self {
        assert_string(lhs);
        let mut s = lhs.to_string_bytes();
        let i = rhs.to_sint();
        let c = ths.to_sint() & 0xff;
        if 0 <= i && (i as usize) < s.len() && c != 0 {
            s[i as usize] = c as u8;
        }
        self.set_string(&s)
    }
    /// `opGetcN`.
    pub fn op_getc_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_string(lhs);
        let s = lhs.to_string_bytes();
        let i = rhs.to_sint();
        let mut v = 0i32;
        if 0 <= i && (i as usize) < s.len() {
            v = i32::from(s[i as usize] as i8);
        }
        self.set_long(v as u32)
    }
    /// `opSubstrN`.
    pub fn op_substr_n(&mut self, lhs: &Number, rhs: &Number, ths: &Number) -> &mut Self {
        assert_string(lhs);
        let s = lhs.to_string_bytes();
        let i = rhs.to_sint();
        let j = ths.to_sint();
        if i < 0 || j < i || (j as u32 as usize) >= s.len() {
            return self.set_string(b"");
        }
        self.set_string(&s[i as usize..=j as usize])
    }
    /// `opCompareNN`.
    pub fn op_compare_nn(&mut self, lhs: &Number, rhs: &Number, ignore_case: bool) -> &mut Self {
        assert_string(lhs);
        assert_string(rhs);
        let r = c_strcmp(&lhs.to_string_bytes(), &rhs.to_string_bytes(), ignore_case);
        self.set_long_s(r)
    }
    /// `opConcatN`.
    pub fn op_concat_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_string(lhs);
        assert_string(rhs);
        let mut s = lhs.to_string_bytes();
        s.extend(rhs.to_string_bytes());
        self.set_string(&s)
    }
    /// `opReplN(lhs, rhs)`.
    pub fn op_repl_n_num(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        assert_logic(rhs);
        self.op_repl_n(lhs, rhs.to_uint())
    }
    /// `opReplN(lhs, rhsval)`.
    pub fn op_repl_n(&mut self, lhs: &Number, rhsval: u32) -> &mut Self {
        assert_string(lhs);
        let s = lhs.to_string_bytes();
        let mut out = Vec::new();
        for _ in 0..rhsval {
            out.extend_from_slice(&s);
        }
        self.set_string(&out)
    }
    /// `opCvtPackString`.
    pub fn op_cvt_pack_string(&mut self, lhs: &Number) -> &mut Self {
        let s = lhs.to_string_bytes();
        self.set_string(&s)
    }
    /// `opToLowerN`.
    pub fn op_to_lower_n(&mut self, lhs: &Number) -> &mut Self {
        assert_string(lhs);
        let s = lhs.to_string_bytes().to_ascii_lowercase();
        self.set_string(&s)
    }
    /// `opToUpperN`.
    pub fn op_to_upper_n(&mut self, lhs: &Number) -> &mut Self {
        assert_string(lhs);
        let s = lhs.to_string_bytes().to_ascii_uppercase();
        self.set_string(&s)
    }
    fn cmp_n(&mut self, lhs: &Number, rhs: &Number, f: fn(&[u8], &[u8]) -> bool) -> &mut Self {
        assert_string(lhs);
        assert_string(rhs);
        let r = f(&lhs.to_string_bytes(), &rhs.to_string_bytes());
        self.set_single_bits(u8::from(r))
    }
    /// `opEqN`.
    pub fn op_eq_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_n(lhs, rhs, |a, b| a == b)
    }
    /// `opNeqN`.
    pub fn op_neq_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_n(lhs, rhs, |a, b| a != b)
    }
    /// `opGtN`.
    pub fn op_gt_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_n(lhs, rhs, |a, b| a > b)
    }
    /// `opGteN`.
    pub fn op_gte_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_n(lhs, rhs, |a, b| a >= b)
    }
    /// `opLtN`.
    pub fn op_lt_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_n(lhs, rhs, |a, b| a < b)
    }
    /// `opLteN`.
    pub fn op_lte_n(&mut self, lhs: &Number, rhs: &Number) -> &mut Self {
        self.cmp_n(lhs, rhs, |a, b| a <= b)
    }
}
