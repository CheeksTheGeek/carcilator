// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! String operations of generated models: a port of `carc-interp`'s `eval_str`
//! (`crates/carc-interp/src/pure.rs`), one function per result shape. Strings are byte vectors;
//! an integral argument is converted with [`bits_to_string`] first by the generated code.

use super::bitvec::BitVec;

/// Characters of an integral value, MSB first, dropping leading NULs.
pub fn bits_to_string(b: &BitVec) -> Vec<u8> {
    let n = b.width().div_ceil(8);
    let mut out = Vec::new();
    for i in (0..n).rev() {
        let byte = b.sel(i as i64 * 8, 8).low_u64() as u8;
        if byte != 0 || !out.is_empty() {
            out.push(byte);
        }
    }
    out
}

/// `std::string::compare`: the difference of the first differing bytes, else the length
/// difference.
pub fn str_diff(a: &[u8], b: &[u8]) -> i64 {
    for (x, y) in a.iter().zip(b) {
        if x != y {
            return i64::from(*x) - i64::from(*y);
        }
    }
    a.len() as i64 - b.len() as i64
}

/// `icompare`.
pub fn icompare(a: &[u8], b: &[u8]) -> i64 {
    str_diff(&a.to_ascii_lowercase(), &b.to_ascii_lowercase())
}

/// `s.substr(lo, hi)`: empty when the range is not inside the string.
pub fn substr(x: &[u8], lo: i64, hi: i64) -> Vec<u8> {
    if lo < 0 || hi < lo || hi as usize >= x.len() {
        Vec::new()
    } else {
        x[lo as usize..=hi as usize].to_vec()
    }
}

/// `{n{s}}` with a negative count taken as zero.
pub fn replicate(x: &[u8], n: i64) -> Vec<u8> {
    x.repeat(n.max(0) as usize)
}

/// `atoi`, `atohex`, `atooct`, `atobin` (radix 10, 16, 8, 2).
pub fn atoi(x: &[u8], radix: u32) -> i64 {
    let text: String = String::from_utf8_lossy(x).replace('_', "");
    let t = text.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let digits: String = t.chars().take_while(|c| c.is_digit(radix)).collect();
    let v = i64::from_str_radix(&digits, radix).unwrap_or(0);
    if neg { -v } else { v }
}

/// `atoi`/`atohex`/`atooct`/`atobin` as IEEE 1800-2023 6.16.9 words them: the leading run of digits
/// and underscores; no sign, no leading white space.
pub fn atoi_lrm(x: &[u8], radix: u32) -> i64 {
    let mut v: i64 = 0;
    for &b in x {
        if b == b'_' {
            continue;
        }
        match (b as char).to_digit(radix) {
            Some(d) => v = v.wrapping_mul(i64::from(radix)).wrapping_add(i64::from(d)),
            None => break,
        }
    }
    v
}

/// `atoreal`.
pub fn atoreal(x: &[u8]) -> f64 {
    String::from_utf8_lossy(x)
        .trim()
        .parse::<f64>()
        .unwrap_or(0.0)
}

/// `s.getc(i)`: 0 when out of range.
pub fn getc(x: &[u8], i: i64) -> i64 {
    if i >= 0 && (i as usize) < x.len() {
        i64::from(x[i as usize])
    } else {
        0
    }
}

/// `s.putc(i, c)` as a value: unchanged when `i` is out of range or `c` is 0.
pub fn putc(mut x: Vec<u8>, i: i64, c: i64) -> Vec<u8> {
    let c = c as u8;
    if i >= 0 && (i as usize) < x.len() && c != 0 {
        x[i as usize] = c;
    }
    x
}

/// `s.itoa(v)`: signed decimal (`"0"` for an unknown value).
pub fn itoa(b: &BitVec, signed: bool) -> Vec<u8> {
    match b.to_i64(signed) {
        Some(v) => v.to_string().into_bytes(),
        None => b"0".to_vec(),
    }
}

/// `hextoa` (`k` = 4), `octtoa` (3), `bintoa` (1): no leading zeros.
pub fn radix_a(b: &BitVec, k: u32) -> Vec<u8> {
    let mut digits = Vec::new();
    let mut lsb = 0;
    while lsb < b.width() {
        let d = b.sel(i64::from(lsb), k).low_u64();
        digits.push(char::from_digit(d as u32, 16).unwrap_or('0') as u8);
        lsb += k;
    }
    while digits.len() > 1 && digits.last() == Some(&b'0') {
        digits.pop();
    }
    digits.reverse();
    digits
}

/// `realtoa`: `%g`.
pub fn realtoa(r: f64) -> Vec<u8> {
    crate::fmt::format(
        &crate::context::Context::new(),
        &crate::fmt::FmtSpec::new(b"%g"),
        &[crate::fmt::Arg::Real(r)],
    )
}

/// A string as an integral value of `w` bits (the first character most significant).
pub fn to_bits(x: &[u8], w: u32) -> BitVec {
    let mut b = BitVec::zero(w);
    for (k, c) in x.iter().rev().enumerate() {
        b.set_slice(k as i64 * 8, &BitVec::from_u64(8, u64::from(*c)));
    }
    b
}
