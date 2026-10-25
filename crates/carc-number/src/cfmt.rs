// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! C `printf` floating-point conversions (`%e %f %g`) and C++ `ostream` default double output,
//! needed to reproduce `V3Number::displayed`, `ascii`, `toRealString` and `emitC` exactly.
//! (Mirrors the glibc behaviour of `snprintf` used at `V3Number.cpp:759,791,994`.)

fn exp_digits(e: i32) -> String {
    let sign = if e < 0 { '-' } else { '+' };
    format!("{sign}{:02}", e.abs())
}

/// `%.{prec}e` of a non-negative finite value.
fn body_e(v: f64, prec: usize, upper: bool, alt: bool) -> String {
    let s = format!("{v:.prec$e}");
    let (mant, exp) = s.split_once('e').expect("rust exponent format");
    let e: i32 = exp.parse().expect("exponent");
    let mut mant = mant.to_string();
    if alt && prec == 0 {
        mant.push('.');
    }
    format!("{mant}{}{}", if upper { 'E' } else { 'e' }, exp_digits(e))
}

/// `%.{prec}f` of a non-negative finite value.
fn body_f(v: f64, prec: usize, alt: bool) -> String {
    let mut s = format!("{v:.prec$}");
    if alt && prec == 0 {
        s.push('.');
    }
    s
}

/// `%.{prec}g` of a non-negative finite value.
fn body_g(v: f64, prec: usize, upper: bool, alt: bool) -> String {
    let p = if prec == 0 { 1 } else { prec };
    // Exponent X of the value rounded to P significant digits.
    let probe = format!("{v:.prec$e}", prec = p - 1);
    let x: i32 = probe.split_once('e').expect("exp").1.parse().expect("exp");
    let mut s = if (x as i64) < p as i64 && x >= -4 {
        body_f(v, (p as i32 - 1 - x) as usize, alt)
    } else {
        body_e(v, p - 1, upper, alt)
    };
    if !alt {
        let (mant, rest) = match s.find(['e', 'E']) {
            Some(i) => (s[..i].to_string(), s[i..].to_string()),
            None => (s.clone(), String::new()),
        };
        let mut mant = mant;
        if mant.contains('.') {
            while mant.ends_with('0') {
                mant.pop();
            }
            if mant.ends_with('.') {
                mant.pop();
            }
        }
        s = mant + &rest;
    }
    s
}

/// One printf double conversion: `conv` in `e f g E F G`.
#[allow(clippy::too_many_arguments)]
fn convert(
    v: f64,
    conv: u8,
    prec: Option<usize>,
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    alt: bool,
    width: usize,
) -> String {
    let upper = conv.is_ascii_uppercase();
    let neg = v.is_sign_negative();
    let sign = if neg {
        "-"
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };
    let finite = v.is_finite();
    let body = if v.is_nan() {
        if upper { "NAN" } else { "nan" }.to_string()
    } else if v.is_infinite() {
        if upper { "INF" } else { "inf" }.to_string()
    } else {
        let a = v.abs();
        let p = prec.unwrap_or(6);
        match conv.to_ascii_lowercase() {
            b'e' => body_e(a, p, upper, alt),
            b'f' => body_f(a, p, alt),
            _ => body_g(a, p, upper, alt),
        }
    };
    let len = sign.len() + body.len();
    if len >= width {
        return format!("{sign}{body}");
    }
    let pad = width - len;
    if left {
        format!("{sign}{body}{}", " ".repeat(pad))
    } else if zero && finite {
        format!("{sign}{}{body}", "0".repeat(pad))
    } else {
        format!("{}{sign}{body}", " ".repeat(pad))
    }
}

/// `MAX_SPRINTF_DOUBLE_SIZE` (V3Number.cpp:30): the reference formats %e/%f/%g into a
/// `char[1100]` with `snprintf`, so at most 1099 characters survive.
const MAX_SPRINTF_DOUBLE_SIZE: usize = 1100;

/// `snprintf(buf, n, spec, v)` for a spec made of `%[flags][width][.prec]{e,f,g,E,F,G}`.
/// Anything else is returned verbatim.
pub(crate) fn snprintf_double(spec: &str, v: f64) -> String {
    let mut out = snprintf_double_unbounded(spec, v);
    out.truncate(MAX_SPRINTF_DOUBLE_SIZE - 1);
    out
}

fn snprintf_double_unbounded(spec: &str, v: f64) -> String {
    let b = spec.as_bytes();
    let mut i = 0;
    if b.first() != Some(&b'%') {
        return spec.to_string();
    }
    i += 1;
    let (mut left, mut zero, mut plus, mut space, mut alt) = (false, false, false, false, false);
    while i < b.len() {
        match b[i] {
            b'-' => left = true,
            b'0' => zero = true,
            b'+' => plus = true,
            b' ' => space = true,
            b'#' => alt = true,
            _ => break,
        }
        i += 1;
    }
    let mut width = 0usize;
    while i < b.len() && b[i].is_ascii_digit() {
        width = width
            .saturating_mul(10)
            .saturating_add(usize::from(b[i] - b'0'));
        i += 1;
    }
    let mut prec = None;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let mut p = 0usize;
        while i < b.len() && b[i].is_ascii_digit() {
            p = p
                .saturating_mul(10)
                .saturating_add(usize::from(b[i] - b'0'));
            i += 1;
        }
        // Clamping keeps the surviving 1099-char prefix identical (and %g's e/f choice,
        // since the decimal exponent is at most 308) while bounding allocation.
        prec = Some(p.min(MAX_SPRINTF_DOUBLE_SIZE));
    }
    let width = width.min(MAX_SPRINTF_DOUBLE_SIZE);
    match b.get(i) {
        Some(&c) if matches!(c, b'e' | b'f' | b'g' | b'E' | b'F' | b'G') => {
            convert(v, c, prec, left, zero, plus, space, alt, width)
        }
        _ => spec.to_string(),
    }
}

/// C++ `ostream << double` with `precision(p)` and default floatfield (`%.{p}g`).
pub(crate) fn ostream_double(v: f64, precision: usize) -> String {
    convert(
        v,
        b'g',
        Some(precision),
        false,
        false,
        false,
        false,
        false,
        0,
    )
}
