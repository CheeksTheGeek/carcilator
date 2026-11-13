// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$display` / `$write` / `$sformatf` formatting.
//!
//! Ports `_vl_vsformat` (`include/verilated.cpp:1068-1515`), `_vl_vsformat_time`
//! (`verilated.cpp:985-1065`), `VL_DECIMAL_NW` (`verilated.cpp:935-975`),
//! `VL_ITOR_D_W` / `VL_ISTOR_D_W` (`verilated.cpp:912-935`), `VL_NTOI_W`
//! (`verilated.cpp:2669`), `VL_TO_STRING(std::string)` (`verilated.cpp:2554`),
//! `vl_time_multiplier` / `vl_time_pow10` (`verilated.cpp:3057-3110`) and
//! `VL_RTOIROUND_Q_D` (`verilated_funcs.h:3392`).
//!
//! The C++ takes a C varargs list of `(attr, [width,] value)` tuples; here that list is a
//! slice of [`Arg`]. The quirks of the original are kept on purpose, notably:
//! * `left` (from `%-`) is declared outside the per-`%` state and is never reset, so one
//!   `%-5d` left-justifies every later conversion of the same format;
//! * a real argument has `lsb == 0`, so `%h`/`%x`/`%s` of a real print one digit/character;
//! * `%d` of a real prints the rounded value as an unsigned 64-bit number.
//!
//! Inputs are masked to their declared bit width (the C++ trusts callers to pass clean
//! values), which only differs for dirty inputs.

use crate::context::Context;
use std::ffi::{c_char, c_int};

unsafe extern "C" {
    fn snprintf(buf: *mut c_char, n: usize, fmt: *const c_char, ...) -> c_int;
}

/// A pre-processed format string (Verilator lower-cases and expands it at compile time).
#[derive(Clone, Copy, Debug)]
pub struct FmtSpec<'a> {
    /// Raw format bytes.
    pub fmt: &'a [u8],
}

impl<'a> FmtSpec<'a> {
    /// From bytes.
    pub const fn new(fmt: &'a [u8]) -> Self {
        Self { fmt }
    }
}

impl<'a> From<&'a str> for FmtSpec<'a> {
    fn from(s: &'a str) -> Self {
        Self::new(s.as_bytes())
    }
}

/// One format argument (`VL_VFORMATATTR_*`).
#[derive(Clone, Copy, Debug)]
pub enum Arg<'a> {
    /// `#` / `~`: a packed value of `bits` bits in little-endian 64-bit limbs.
    Int {
        /// Width in bits.
        bits: u32,
        /// `~`: signed (affects `%d`, `%e`/`%f`/`%g`).
        signed: bool,
        /// Value limbs.
        words: &'a [u64],
    },
    /// `D`: a real.
    Real(f64),
    /// `S`: a SystemVerilog string.
    Str(&'a [u8]),
    /// `!`: any non-POD value, already rendered by the caller.
    Complex(&'a [u8]),
    /// `E` / `F`: an enum value followed by its name (empty if unnamed).
    Enum {
        /// Width in bits.
        bits: u32,
        /// `F`: signed numeric value.
        signed: bool,
        /// Value limbs.
        words: &'a [u64],
        /// Name of the enumerator.
        name: &'a [u8],
    },
    /// `T`: time unit exponent (e.g. -9) for `%t`; only honoured before the first
    /// conversion argument.
    TimeUnit(i32),
    /// `M`: module and scope name for `%m`; only honoured before the first conversion
    /// argument.
    Scope {
        /// Module name.
        module: &'a str,
        /// Scope name.
        scope: &'a str,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attr {
    Unsigned,
    Signed,
    Complex,
    Double,
    Str,
}

/// Value in 32-bit words (`EData`), at least two words, masked to its width.
fn words32(bits: u32, words: &[u64]) -> Vec<u32> {
    let n = (bits as usize).div_ceil(32).max(2);
    let mut w = vec![0u32; n];
    for (i, v) in w.iter_mut().enumerate() {
        let src = words.get(i / 2).copied().unwrap_or(0);
        *v = if i % 2 == 0 {
            src as u32
        } else {
            (src >> 32) as u32
        };
    }
    // Mask bits above `bits`.
    let full = (bits / 32) as usize;
    let rem = bits % 32;
    if rem != 0 && full < n {
        w[full] &= (1u32 << rem) - 1;
        for v in &mut w[full + 1..] {
            *v = 0;
        }
    } else {
        for v in &mut w[full.min(n)..] {
            *v = 0;
        }
    }
    w
}

/// `VL_WORDS_I`.
fn words_i(bits: i32) -> usize {
    (bits.max(0) as usize).div_ceil(32)
}

/// `VL_BITRSHIFT_W(lwp, lsb)` for non-negative `lsb`: the word containing the bit shifted
/// down to bit 0 (no carry from the next word, as in C++).
#[inline]
fn rshift(w: &[u32], lsb: i32) -> u32 {
    if lsb < 0 {
        return 0;
    }
    w.get(lsb as usize / 32).map_or(0, |v| v >> (lsb % 32))
}

fn bit_set(w: &[u32], bit: i32) -> bool {
    rshift(w, bit) & 1 != 0
}

/// `VL_MOSTSETBITP1_W`: one more than the index of the highest set bit, or 0.
fn most_set_bit_p1(words: usize, w: &[u32]) -> i32 {
    for i in (0..words.min(w.len())).rev() {
        if w[i] != 0 {
            return (i as i32) * 32 + (32 - w[i].leading_zeros() as i32);
        }
    }
    0
}

/// `VL_DECIMAL_NW`: unsigned decimal of a wide value.
fn decimal(w: &[u32]) -> String {
    let mut limbs: Vec<u32> = w.to_vec();
    while limbs.last() == Some(&0) {
        limbs.pop();
    }
    if limbs.is_empty() {
        return "0".to_owned();
    }
    let mut chunks: Vec<u32> = Vec::new();
    while !limbs.is_empty() {
        let mut rem = 0u64;
        for l in limbs.iter_mut().rev() {
            let cur = (rem << 32) | u64::from(*l);
            *l = (cur / 1_000_000_000) as u32;
            rem = cur % 1_000_000_000;
        }
        chunks.push(rem as u32);
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
    }
    let mut s = chunks.pop().unwrap().to_string();
    while let Some(c) = chunks.pop() {
        s.push_str(&format!("{c:09}"));
    }
    s
}

/// The `%p` text of an integral element of an aggregate under IEEE 1800-2023 21.2.1.6 ("as they would
/// unformatted"): decimal, signed by the type, and the single `x`/`z`/`X`/`Z` of 21.2.1.3 when a bit
/// is unknown. `val`/`unk` are the two planes (an unknown bit with its value bit set is Z).
pub fn pattern_int(val: &[u64], unk: &[u64], width: u32, signed: bool) -> String {
    let width = width.max(1);
    let nw = (width as usize).div_ceil(64);
    let mask_of = |i: usize| -> u64 {
        let lo = (i as u32) * 64;
        if width - lo >= 64 {
            !0
        } else {
            (1u64 << (width - lo)) - 1
        }
    };
    let get = |p: &[u64], i: usize| p.get(i).copied().unwrap_or(0) & mask_of(i);
    let any_unk = (0..nw).any(|i| get(unk, i) != 0);
    if any_unk {
        let all_unk = (0..nw).all(|i| get(unk, i) == mask_of(i));
        let any_x = (0..nw).any(|i| get(unk, i) & !get(val, i) != 0);
        let all_x = all_unk && (0..nw).all(|i| get(val, i) == 0);
        let all_z = all_unk && (0..nw).all(|i| get(val, i) == mask_of(i));
        return match (all_x, all_z, any_x) {
            (true, _, _) => "x",
            (_, true, _) => "z",
            (_, _, true) => "X",
            _ => "Z",
        }
        .to_owned();
    }
    let w = words32(width, &(0..nw).map(|i| get(val, i)).collect::<Vec<_>>());
    if signed && bit_set(&w, width as i32 - 1) {
        format!("-{}", decimal(&negate_clean(width as i32, &w)))
    } else {
        decimal(&w)
    }
}

/// `VL_ITOR_D_W`.
fn itor_d_w(lbits: i32, w: &[u32]) -> f64 {
    let mut ms = words_i(lbits).max(1) - 1;
    while w.get(ms).copied().unwrap_or(0) == 0 && ms > 0 {
        ms -= 1;
    }
    let g = |i: usize| w.get(i).copied().unwrap_or(0);
    if ms == 0 {
        return f64::from(g(0));
    }
    if ms == 1 {
        return (u64::from(g(1)) << 32 | u64::from(g(0))) as f64;
    }
    let hi = f64::from(g(ms)) * 2f64.powi(64);
    let mid = f64::from(g(ms - 1)) * 2f64.powi(32);
    let lo = f64::from(g(ms - 2));
    (hi + mid + lo) * 2f64.powi(32 * (ms as i32 - 2))
}

/// `VL_NEGATE_W` followed by cleaning to `lbits`.
fn negate_clean(lbits: i32, w: &[u32]) -> Vec<u32> {
    let n = words_i(lbits).max(1);
    let mut out = vec![0u32; n.max(w.len())];
    let mut carry = 1u64;
    for (i, o) in out.iter_mut().enumerate().take(n) {
        let v = u64::from(!w.get(i).copied().unwrap_or(0)) + carry;
        *o = v as u32;
        carry = v >> 32;
    }
    let rem = lbits % 32;
    if rem != 0 {
        out[n - 1] &= (1u32 << rem) - 1;
    }
    out
}

/// `VL_ISTOR_D_W`.
fn istor_d_w(lbits: i32, w: &[u32]) -> f64 {
    if !bit_set(w, lbits - 1) {
        return itor_d_w(lbits, w);
    }
    -itor_d_w(lbits, &negate_clean(lbits, w))
}

/// `VL_RTOIROUND_Q_D`.
fn rtoiround_q_d(v: f64) -> u64 {
    let v = v.round();
    if v == 0.0 {
        return 0;
    }
    let q = v.to_bits();
    let lsb = ((q >> 52) & 0x7ff) as i32 - 1023 - 52;
    let mantissa = (q & ((1u64 << 52) - 1)) | (1u64 << 52);
    let mut out = 0u64;
    if lsb < 0 {
        out = if -lsb < 64 { mantissa >> -lsb } else { 0 };
    } else if lsb < 64 {
        out = mantissa << lsb;
    }
    if v < 0.0 { out.wrapping_neg() } else { out }
}

/// `VL_TO_STRING(const std::string&)`.
fn to_string_quoted(s: &[u8], out: &mut Vec<u8>) {
    out.push(b'"');
    for &ch in s {
        match ch {
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x20..=0x7e => out.push(ch),
            _ => {
                out.push(b'\\');
                out.push(b'0' + ((ch >> 6) & 3));
                out.push(b'0' + ((ch >> 3) & 7));
                out.push(b'0' + (ch & 7));
            }
        }
    }
    out.push(b'"');
}

/// Run `snprintf` with one `double` argument; mirrors `_vl_snprintf_string`.
fn c_double(spec: &[u8], v: f64) -> Vec<u8> {
    let mut cspec = spec.to_vec();
    cspec.push(0);
    c_call(|buf, n| {
        // SAFETY: `cspec` is NUL terminated; the spec only holds `%`, digits, `.`, `-` and
        // a single conversion character (see the parser), consuming exactly one double.
        unsafe { snprintf(buf, n, cspec.as_ptr().cast(), v) }
    })
}

/// `%.*f` with an explicit precision.
fn c_prec_f(prec: i32, v: f64) -> Vec<u8> {
    c_call(|buf, n| {
        // SAFETY: the literal is NUL terminated and consumes one int and one double.
        unsafe { snprintf(buf, n, c"%.*f".as_ptr(), prec as c_int, v) }
    })
}

fn c_call(f: impl Fn(*mut c_char, usize) -> c_int) -> Vec<u8> {
    let mut buf = vec![0u8; 129];
    let req = f(buf.as_mut_ptr().cast(), 129).max(0) as usize;
    if req > 128 {
        buf = vec![0u8; req + 1];
        f(buf.as_mut_ptr().cast(), req + 1);
    }
    buf.truncate(req);
    buf
}

/// `vl_time_multiplier` (`verilated.cpp:3057`): the same decimal literals, parsed once.
pub(crate) fn time_multiplier(scale: i32) -> f64 {
    format!("1e{scale}").parse().unwrap_or(1.0)
}

/// `vl_time_pow10` (`verilated.cpp:3103`).
fn time_pow10(n: i32) -> u64 {
    if (0..20).contains(&n) {
        10u64.pow(n as u32)
    } else {
        0
    }
}

/// Integer-or-real operand of `%t`.
enum TimeVal {
    Int(u64),
    Real(f64),
}

/// `_vl_vsformat_time`.
fn format_time(ctx: &Context, ld: TimeVal, timeunit: i32, left: bool, width: usize) -> Vec<u8> {
    let tf = &ctx.time_format;
    let user_units = ctx.time_format_units();
    let frac_digits = tf.precision;
    let shift = -user_units + frac_digits + timeunit;
    let mut tmp: Vec<u8>;
    match ld {
        TimeVal::Int(ld) => {
            let mut shifted = u128::from(ld);
            if shift < 0 {
                let p = u128::from(time_pow10(-shift));
                shifted = shifted.checked_div(p).unwrap_or(0);
            } else {
                shifted = shifted.wrapping_mul(u128::from(time_pow10(shift)));
            }
            let fp = u128::from(time_pow10(frac_digits));
            let integer = shifted.checked_div(fp).unwrap_or(0);
            let frac = shifted.checked_rem(fp).unwrap_or(0);
            tmp = integer.to_string().into_bytes();
            if frac_digits != 0 {
                tmp.push(b'.');
                let w = frac_digits.max(0) as usize;
                tmp.extend_from_slice(format!("{:0>w$}", frac as u64).as_bytes());
            }
            tmp.extend_from_slice(tf.suffix.as_bytes());
        }
        TimeVal::Real(ld) => {
            let scaled = ld * time_multiplier(shift);
            let whole = scaled / time_multiplier(frac_digits);
            tmp = c_prec_f(frac_digits, whole);
            tmp.extend_from_slice(tf.suffix.as_bytes());
        }
    }
    let needmore = width as i64 - tmp.len() as i64;
    if needmore > 0 {
        let pad = vec![b' '; needmore as usize];
        if left {
            tmp.extend_from_slice(&pad);
            tmp
        } else {
            let mut o = pad;
            o.extend_from_slice(&tmp);
            o
        }
    } else {
        tmp
    }
}

fn pad_into(out: &mut Vec<u8>, body: &[u8], need: i64, left: bool, pad: u8) {
    if need > 0 {
        if left {
            out.extend_from_slice(body);
            out.resize(out.len() + need as usize, b' ');
        } else {
            out.resize(out.len() + need as usize, pad);
            out.extend_from_slice(body);
        }
    } else {
        out.extend_from_slice(body);
    }
}

/// Format `args` according to `spec` (`_vl_vsformat`). Reads the `$timeformat` state from
/// `ctx`.
pub fn format(ctx: &Context, spec: &FmtSpec<'_>, args: &[Arg<'_>]) -> Vec<u8> {
    let format = spec.fmt;
    let argc = args.len()
        + args
            .iter()
            .filter(|a| matches!(a, Arg::Enum { .. }))
            .count();

    // Look ahead at args to capture any %m/%t baseline information.
    let mut argn = 0usize;
    let mut next = 0usize;
    let mut module: Option<&str> = None;
    let mut scope: Option<&str> = None;
    let mut timeunit = 0i32;
    while let Some(a) = args.get(next) {
        match *a {
            Arg::TimeUnit(t) => timeunit = t,
            Arg::Scope {
                module: m,
                scope: s,
            } => {
                module = Some(m);
                scope = Some(s);
            }
            _ => break,
        }
        argn += 1;
        next += 1;
    }

    let mut output: Vec<u8> = Vec::with_capacity(format.len());
    let mut pctit = format.len(); // most recent '%' position
    let mut in_pct = false;
    let mut width_set = false;
    let mut left = false; // deliberately never reset: see module docs
    let mut width: usize = 0;

    let mut pos = 0usize;
    while pos < format.len() {
        let c = format[pos];
        if !in_pct && c == b'%' {
            pctit = pos;
            in_pct = true;
            width_set = false;
            width = 0;
            pos += 1;
            continue;
        }
        if !in_pct {
            let mut ep = pos;
            while ep < format.len() && format[ep] != b'%' {
                ep += 1;
            }
            output.extend_from_slice(&format[pos..ep]);
            pos = ep;
            continue;
        }
        // Format character.
        in_pct = false;
        let mut fmt = c.to_ascii_lowercase();
        let this_pos = pos;
        pos += 1;
        match fmt {
            b'0'..=b'9' => {
                in_pct = true;
                width_set = true;
                width = width.wrapping_mul(10).wrapping_add(usize::from(fmt - b'0'));
                continue;
            }
            b'-' => {
                left = true;
                in_pct = true;
                continue;
            }
            b'.' => {
                in_pct = true;
                continue;
            }
            b'%' => {
                output.push(b'%');
                continue;
            }
            b'l' => {
                output.extend_from_slice(b"----");
                continue;
            }
            b'm' => {
                if let Some(m) = module {
                    output.extend_from_slice(m.as_bytes());
                }
                if module.is_some_and(|m| !m.is_empty()) && scope.is_some_and(|s| !s.is_empty()) {
                    output.push(b'.');
                }
                if let Some(s) = scope {
                    output.extend_from_slice(s.as_bytes());
                }
                continue;
            }
            b'b' | b'c' | b'd' | b'e' | b'f' | b'g' | b'h' | b'o' | b'p' | b's' | b't' | b'u'
            | b'v' | b'x' | b'z' => {}
            _ => {
                output.push(b'%');
                output.push(fmt);
                continue;
            }
        }

        // At this point only escapes that expect arguments remain.
        argn += 1;
        if argn > argc {
            output.push(b'%');
            output.push(fmt);
            continue;
        }
        // Mid-list T/M arguments are not supported by the C++ either (they would be taken as
        // a numeric argument); skip them here.
        while matches!(args.get(next), Some(Arg::TimeUnit(_) | Arg::Scope { .. })) {
            next += 1;
        }
        let Some(arg) = args.get(next).copied() else {
            output.push(b'%');
            output.push(fmt);
            continue;
        };
        next += 1;

        let mut lbits: i32 = 0;
        let mut thing: Option<&[u8]> = None;
        let mut ld: u64 = 0;
        let mut w: Vec<u32> = Vec::new();
        let mut lsb: i32 = 0;
        let mut real = 0.0f64;
        let mut attr;

        match arg {
            Arg::Complex(s) => {
                attr = Attr::Complex;
                thing = Some(s);
                if fmt != b'p' {
                    fmt = b's';
                }
            }
            Arg::Real(r) => {
                attr = Attr::Double;
                real = r;
                ld = rtoiround_q_d(r);
                w = vec![ld as u32, (ld >> 32) as u32];
                lbits = 64;
            }
            Arg::Str(s) => {
                attr = Attr::Str;
                thing = Some(s);
                if fmt != b'p' && fmt != b'x' {
                    fmt = b's';
                }
            }
            Arg::Enum {
                bits,
                signed,
                words,
                name,
            } => {
                let numeric = if signed { Attr::Signed } else { Attr::Unsigned };
                lbits = bits as i32;
                w = words32(bits, words);
                ld = u64::from(w[0]) | u64::from(w[1]) << 32;
                lsb = lbits - 1;
                argn += 1; // the enum name counts as an argument
                attr = numeric;
                if fmt != b'p' && fmt != b's' {
                    // numeric
                } else if !name.is_empty() {
                    attr = if fmt == b'p' {
                        Attr::Complex
                    } else {
                        Attr::Str
                    };
                    thing = Some(name);
                } else if fmt == b'p' && width_set && width == 0 {
                    output.extend_from_slice(b"'h");
                    fmt = b'h';
                    attr = Attr::Unsigned;
                } else {
                    if fmt == b'p' {
                        width = 0;
                    }
                    width_set = true;
                    fmt = b'd';
                    attr = numeric;
                }
                if width_set && width == 0 {
                    while lsb != 0 && !bit_set(&w, lsb) {
                        lsb -= 1;
                    }
                }
            }
            Arg::Int {
                bits,
                signed,
                words,
            } => {
                attr = if signed { Attr::Signed } else { Attr::Unsigned };
                lbits = bits as i32;
                w = words32(bits, words);
                ld = u64::from(w[0]) | u64::from(w[1]) << 32;
                if fmt == b'p' {
                    if width_set && width == 0 {
                        output.extend_from_slice(b"'h");
                        fmt = b'h';
                    } else {
                        width_set = true;
                        width = 0;
                        fmt = b'd';
                    }
                }
                lsb = lbits - 1;
                if width_set && width == 0 {
                    while lsb != 0 && !bit_set(&w, lsb) {
                        lsb -= 1;
                    }
                }
            }
            Arg::TimeUnit(_) | Arg::Scope { .. } => unreachable!("skipped above"),
        }

        match fmt {
            b'c' => output.push((ld & 0xff) as u8),
            b'e' | b'f' | b'g' => {
                match attr {
                    Attr::Signed => real = istor_d_w(lbits, &w),
                    Attr::Unsigned => real = itor_d_w(lbits, &w),
                    _ => {}
                }
                output.extend_from_slice(&c_double(&format[pctit..=this_pos], real));
            }
            b's' => {
                if let Some(s) = thing {
                    let need = width as i64 - s.len() as i64;
                    pad_into(&mut output, s, need, left, b' ');
                } else {
                    let mut field = Vec::new();
                    while lsb >= 0 {
                        lsb = (lsb / 8) * 8;
                        let ch = (rshift(&w, lsb) & 0xff) as u8;
                        field.push(if ch == 0 { b' ' } else { ch });
                        lsb -= 1;
                    }
                    let need = width as i64 - field.len() as i64;
                    pad_into(&mut output, &field, need, left, b' ');
                }
            }
            b'p' => match attr {
                Attr::Double => output.extend_from_slice(&c_double(b"%g", real)),
                Attr::Str => to_string_quoted(thing.unwrap_or(b""), &mut output),
                Attr::Complex => output.extend_from_slice(thing.unwrap_or(b"")),
                _ => {}
            },
            b'd' => {
                let append: String;
                if attr == Attr::Signed {
                    if lbits <= 64 {
                        let sh = 64 - lbits.max(1);
                        append = (((ld << sh) as i64) >> sh).to_string();
                    } else if bit_set(&w, lbits - 1) {
                        append = format!("-{}", decimal(&negate_clean(lbits, &w)));
                    } else {
                        append = decimal(&w);
                    }
                } else if lbits <= 64 {
                    append = ld.to_string();
                } else {
                    append = decimal(&w);
                }
                let digits = append.len() as i64;
                if !width_set {
                    let mantissabits =
                        f64::from(lbits) - if attr == Attr::Signed { 1.0 } else { 0.0 };
                    #[allow(clippy::approx_constant)] // the C++ literal, kept verbatim
                    let mut dchars = mantissabits / 3.321_928_094_887_362 + 1.0;
                    if attr == Attr::Signed {
                        dchars += 1.0;
                    }
                    width = dchars as i32 as usize;
                }
                let need = width as i64 - digits;
                let zero = pctit < format.len() && format.get(pctit + 1) == Some(&b'0');
                pad_into(
                    &mut output,
                    append.as_bytes(),
                    need,
                    left,
                    if zero { b'0' } else { b' ' },
                );
            }
            b't' => {
                if !width_set {
                    width = ctx.time_format.width as usize;
                }
                let v = if attr == Attr::Double {
                    TimeVal::Real(real)
                } else {
                    TimeVal::Int(ld)
                };
                output.extend_from_slice(&format_time(ctx, v, timeunit, left, width));
            }
            b'b' | b'h' | b'o' | b'x' => {
                if attr == Attr::Str {
                    let s = thing.unwrap_or(b"");
                    let chars = s.len() as i32;
                    let mut trunc_front = if width_set {
                        chars - (width as i32 / 2)
                    } else {
                        0
                    };
                    if trunc_front < 0 {
                        trunc_front = 0;
                    }
                    lbits = chars * 8;
                    lsb = lbits - 1;
                    // VL_NTOI_W: chars are sign-extended `char`s OR-ed into 32-bit words.
                    w = vec![0u32; words_i(lbits)];
                    let mut p = chars - 1 - trunc_front;
                    let mut bit = 0i32;
                    while bit < lbits && p >= 0 {
                        let c = i32::from(s[p as usize] as i8) as u32;
                        w[bit as usize / 32] |= c << (bit % 32);
                        bit += 8;
                        p -= 1;
                    }
                    if let Some(last) = w.last_mut() {
                        let rem = lbits % 32;
                        if rem != 0 {
                            *last &= (1u32 << rem) - 1;
                        }
                    }
                }
                if width_set || left {
                    lsb = most_set_bit_p1(words_i(lbits), &w);
                    lsb = if lsb < 1 { 0 } else { lsb - 1 };
                }
                let mut append = Vec::new();
                let digits: i64;
                match fmt {
                    b'b' => {
                        digits = i64::from(lsb) + 1;
                        while lsb >= 0 {
                            append.push((rshift(&w, lsb) & 1) as u8 + b'0');
                            lsb -= 1;
                        }
                    }
                    b'o' => {
                        digits = (i64::from(lsb) + 1 + 2) / 3;
                        while lsb >= 0 {
                            lsb = (lsb / 3) * 3;
                            let b = |o: i32| lsb + o < lbits && bit_set(&w, lsb + o);
                            append.push(
                                b'0' + u8::from(b(0)) + 2 * u8::from(b(1)) + 4 * u8::from(b(2)),
                            );
                            lsb -= 1;
                        }
                    }
                    _ => {
                        digits = (i64::from(lsb) + 1 + 3) / 4;
                        while lsb >= 0 {
                            lsb = (lsb / 4) * 4;
                            append.push(b"0123456789abcdef"[(rshift(&w, lsb) & 0xf) as usize]);
                            lsb -= 1;
                        }
                    }
                }
                let need = width as i64 - digits;
                pad_into(&mut output, &append, need, left, b'0');
            }
            b'u' | b'z' => {
                let is_4_state = fmt == b'z';
                let mut bytes_to_go = (lbits + 7) / 8;
                let mut bit = 0;
                while bytes_to_go > 0 {
                    let wr = bytes_to_go.min(4);
                    for _ in 0..wr {
                        output.push((rshift(&w, bit) & 0xff) as u8);
                        bit += 8;
                    }
                    output.resize(output.len() + (4 - wr) as usize, 0);
                    if is_4_state {
                        output.extend_from_slice(&[0; 4]);
                    }
                    bytes_to_go -= wr;
                }
            }
            b'v' => {
                lsb = lbits - 1;
                while lsb >= 0 {
                    output.extend_from_slice(if bit_set(&w, lsb) { b"St1 " } else { b"St0 " });
                    lsb -= 1;
                }
            }
            _ => unreachable!("conversion filtered above"),
        }
    }
    output
}

/// `VL_WRITEF_NX`: format and print. The frontend appends the `\n` of `$display` to the
/// format string, so none is added here.
pub fn display(ctx: &mut Context, spec: &FmtSpec<'_>, args: &[Arg<'_>]) {
    let out = format(ctx, spec, args);
    ctx.print(&out);
}
