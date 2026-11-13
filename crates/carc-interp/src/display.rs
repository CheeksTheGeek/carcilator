// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$display` formatting: LRM four-state rendering on top of `carcilator_rt::fmt`.
//!
//! The runtime formatter takes two-state integers only. Conversions whose argument has X/Z bits
//! are rendered here (LRM 21.2.1.2: `%b` per bit, `%h`/`%o` per digit with `x`/`X`/`z`/`Z`, `%d`
//! `x`/`X`/`z`/`Z`) and substituted as `%s` arguments.

use crate::bitvec::{Bit, BitVec};
use crate::value::Value;
use carc_ir::types::{Type, TypeId, TypeTable};
use carcilator_rt::context::Context;
use carcilator_rt::fmt::{Arg, FmtSpec, format};

/// One formatting argument: the value and its signedness.
pub struct FmtArg {
    pub value: Value,
    pub signed: bool,
    /// `%p` text of an aggregate (unpacked array, queue, associative array, struct).
    pub text: Option<Vec<u8>>,
    /// `%p` text of a packed structure (IEEE 1800-2023 21.2.1.6), used by a marked `%p` only.
    pub ptext: Option<Vec<u8>>,
}

/// The `%p` rendering of `v` of type `ty` inside an aggregate (Verilator's `VL_TO_STRING`):
/// integers as `'h<hex>`, strings quoted, structs as `'{name:value, ...}`.
pub fn pattern_text(
    ctx: &Context,
    types: &TypeTable,
    v: &Value,
    ty: TypeId,
    lrm: bool,
) -> Option<String> {
    let join = |items: Vec<String>| format!("'{{{}}}", items.join(", "));
    Some(match (types.get(ty), v) {
        (
            Type::Unpacked { elem, .. } | Type::Dynamic { elem } | Type::Queue { elem, .. },
            Value::Array(a),
        ) => join(
            a.iter()
                .map(|x| pattern_text(ctx, types, x, *elem, lrm))
                .collect::<Option<_>>()?,
        ),
        (Type::Struct { fields }, Value::Array(a)) => join(
            fields
                .iter()
                .zip(a)
                .map(|((n, t), x)| Some(format!("{}:{}", n, pattern_text(ctx, types, x, *t, lrm)?)))
                .collect::<Option<_>>()?,
        ),
        (Type::Assoc { elem, key }, Value::Map(m)) => join(
            m.iter()
                .map(|(k, x)| {
                    let k = match key {
                        Some(kt) => pattern_text(ctx, types, k, *kt, lrm)?,
                        None => pattern_text(ctx, types, k, *elem, lrm)?,
                    };
                    Some(format!("{k}:{}", pattern_text(ctx, types, x, *elem, lrm)?))
                })
                .collect::<Option<_>>()?,
        ),
        (Type::Enum { base, items }, Value::Bits(b)) => {
            match items
                .iter()
                .find(|(_, c)| b.to_u64() == c.value.first().copied())
            {
                Some((n, _)) => n.to_string(),
                None => pattern_text(ctx, types, v, *base, lrm)?,
            }
        }
        (Type::String, Value::Str(s)) => format!("\"{}\"", String::from_utf8_lossy(s)),
        (Type::Real(_), Value::Real(r)) => {
            String::from_utf8_lossy(&format(ctx, &FmtSpec::new(b"%g"), &[Arg::Real(*r)])).into()
        }
        (
            Type::Bits {
                view: Some(carc_ir::types::PackedView::Struct(fields)),
                ..
            },
            Value::Bits(b),
        ) if lrm => join(
            fields
                .iter()
                .map(|f| {
                    let w = types.bits_info(f.ty)?.width;
                    let sub = Value::Bits(b.sel(i64::from(f.lsb), w));
                    Some(format!(
                        "{}:{}",
                        f.name,
                        pattern_text(ctx, types, &sub, f.ty, lrm)?
                    ))
                })
                .collect::<Option<_>>()?,
        ),
        (_, Value::Bits(b)) if lrm => {
            let signed = types.bits_info(ty).is_some_and(|i| i.signed);
            carcilator_rt::fmt::pattern_int(b.val_plane(), b.unk_plane(), b.width(), signed)
        }
        (_, Value::Bits(b)) => {
            let t = radix_string(b, 4);
            let t = t.trim_start_matches('0');
            format!("'h{}", if t.is_empty() { "0" } else { t })
        }
        _ => return None,
    })
}

fn digit(bits: &[Bit]) -> char {
    // `bits` is one digit's bits (any length, LSB first).
    if bits.iter().all(|b| *b == Bit::X) {
        'x'
    } else if bits.iter().all(|b| *b == Bit::Z) {
        'z'
    } else if bits.contains(&Bit::X) {
        'X'
    } else if bits.contains(&Bit::Z) {
        'Z'
    } else {
        let v = bits
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, b)| a | (u32::from(*b == Bit::One) << i));
        char::from_digit(v, 16).unwrap_or('0')
    }
}

fn radix_string(b: &BitVec, bits_per_digit: u32) -> String {
    let n = b.width().div_ceil(bits_per_digit);
    let mut s = String::new();
    for d in (0..n).rev() {
        let digit_bits: Vec<Bit> = (0..bits_per_digit)
            .map(|k| {
                let i = d * bits_per_digit + k;
                if i < b.width() { b.bit(i) } else { Bit::Zero }
            })
            .collect();
        s.push(digit(&digit_bits));
    }
    s
}

/// Render an argument with unknown bits for a conversion; `None` if this conversion keeps the
/// default path.
fn render_unknown(conv: u8, arg: &FmtArg, minimal: bool) -> Option<String> {
    let b = arg.value.bits().ok()?;
    if !b.has_unknown() {
        return None;
    }
    let s = match conv {
        b'b' => (0..b.width()).rev().map(|i| b.bit(i).to_char()).collect(),
        b'o' => radix_string(b, 3),
        b'h' | b'x' => radix_string(b, 4),
        b'd' => {
            let all = |t: Bit| (0..b.width()).all(|i| b.bit(i) == t);
            let c = if all(Bit::X) {
                'x'
            } else if all(Bit::Z) {
                'z'
            } else if (0..b.width()).any(|i| b.bit(i) == Bit::X) {
                'X'
            } else {
                'Z'
            };
            let digits = (f64::from(b.width()) * std::f64::consts::LOG10_2).floor() as usize
                + 1
                + usize::from(arg.signed);
            if minimal {
                c.to_string()
            } else {
                format!("{c:>digits$}")
            }
        }
        _ => return None,
    };
    if minimal && conv != b'd' {
        let t = s.trim_start_matches('0');
        return Some(if t.is_empty() { "0".into() } else { t.into() });
    }
    Some(s)
}

/// `%v` (LRM 21.2.1.4, Table 21-3): the strength and value of each bit in three characters
/// (`St0`, `St1`, `StX`, `HiZ`), blank separated for a vector.
/// The bytes `%u` / `%z` write (21.2.1.7): little-endian 32-bit words of the value; `%u` is two-state
/// (x and z are 0), `%z` follows each word with the b plane (a=1,b=0 is 1; a=0,b=1 is z; a=1,b=1 is x),
/// the layout `$fscanf("%z")` reads back.
fn binary_bytes(b: &BitVec, four: bool) -> Vec<u8> {
    let words = b.width().div_ceil(32) as usize;
    let (mut a, mut u) = (vec![0u32; words], vec![0u32; words]);
    for i in 0..b.width() {
        let (w, k) = ((i / 32) as usize, i % 32);
        let (abit, bbit) = match b.bit(i) {
            Bit::Zero => (0, 0),
            Bit::One => (1, 0),
            Bit::Z => (0, 1),
            Bit::X => (1, 1),
        };
        if four {
            a[w] |= abit << k;
            u[w] |= bbit << k;
        } else {
            a[w] |= u32::from(abit == 1 && bbit == 0) << k;
        }
    }
    let mut out = Vec::new();
    for w in 0..words {
        out.extend_from_slice(&a[w].to_le_bytes());
        if four {
            out.extend_from_slice(&u[w].to_le_bytes());
        }
    }
    out
}

fn strength_text(b: &BitVec) -> String {
    (0..b.width())
        .rev()
        .map(|i| match b.bit(i) {
            Bit::Zero => "St0",
            Bit::One => "St1",
            Bit::X => "StX",
            Bit::Z => "HiZ",
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `%v` of a net with the known strength levels `s0` and `s1` (LRM 28.12 numbering: supply 7,
/// strong 6, pull 5, large 4, weak 3, medium 2, small 1, highz 0): `Su0`, `Pu1`, `WeX`, `HiZ`.
fn strength_text_levels(b: &BitVec, s0: u8, s1: u8) -> String {
    // level 9: the argument is a strength vector (`SysFn::NetStrength`), one byte per bit
    if s0 == 9 {
        let sv: Vec<u8> = (0..b.width() / 8)
            .map(|i| {
                (0..8).fold(0u8, |a, k| {
                    a | (u8::from(b.bit(i * 8 + k) == Bit::One) << k)
                })
            })
            .collect();
        return carcilator_rt::native::strength::format_vector(&sv);
    }
    let name = |l: u8| match l {
        7 => "Su",
        6 => "St",
        5 => "Pu",
        4 => "La",
        3 => "We",
        2 => "Me",
        1 => "Sm",
        _ => "Hi",
    };
    (0..b.width())
        .rev()
        .map(|i| match b.bit(i) {
            Bit::Zero => format!("{}0", name(s0)),
            Bit::One => format!("{}1", name(s1)),
            // 21.2.1.4: a mnemonic when the strengths of 0 and 1 agree, else their two digits
            Bit::X if s0 == 0 => format!("{}H", name(s1)),
            Bit::X if s1 == 0 => format!("{}L", name(s0)),
            Bit::X if s0 == s1 => format!("{}X", name(s0)),
            Bit::X => format!("{s0}{s1}X"),
            Bit::Z => "HiZ".to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Format `fmt` with `args`; `unit` is the module's time unit exponent for `%t`.
pub fn render(
    ctx: &Context,
    fmt: &str,
    args: &[FmtArg],
    unit: i32,
    module: &str,
    scope: &str,
) -> Vec<u8> {
    let bytes = fmt.as_bytes();
    let mut new_fmt: Vec<u8> = Vec::with_capacity(bytes.len());
    // Per consumed argument: None keeps the value; Some(text) replaces it with a string.
    let mut subst: Vec<Option<String>> = Vec::new();
    // End offset in `new_fmt` of each conversion, and whether it consumes an argument. Each
    // conversion is formatted on its own: the runtime's `%-` flag would otherwise leak into every
    // later conversion of the same format (a Verilator quirk that the LRM does not have; the
    // reference constant-folds such displays, so it does not show there either).
    let mut cuts: Vec<(usize, bool)> = Vec::new();
    // `%u` / `%z` (21.2.1.7): the raw bytes of the argument, keyed by the index in `cuts`.
    let mut raws: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            new_fmt.push(bytes[i]);
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        let mut left = false;
        let mut zero_minimal = false;
        let mut width_digits = String::new();
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'-' || bytes[i] == b'.')
        {
            match bytes[i] {
                b'-' => left = true,
                b'.' => {}
                c => {
                    if width_digits.is_empty() && c == b'0' {
                        zero_minimal = true;
                    } else {
                        width_digits.push(c as char);
                    }
                }
            }
            i += 1;
        }
        if i >= bytes.len() {
            new_fmt.extend_from_slice(&bytes[start..]);
            break;
        }
        let conv = bytes[i].to_ascii_lowercase();
        i += 1;
        let before = subst.len();
        match conv {
            b'%' | b'm' | b'l' => new_fmt.extend_from_slice(&bytes[start..i]),
            b'b' | b'o' | b'h' | b'x' | b'd' => {
                let idx = subst.len();
                let minimal = zero_minimal && width_digits.is_empty();
                match args.get(idx).and_then(|a| render_unknown(conv, a, minimal)) {
                    Some(text) => {
                        new_fmt.push(b'%');
                        if left {
                            new_fmt.push(b'-');
                        }
                        new_fmt.extend_from_slice(width_digits.as_bytes());
                        new_fmt.push(b's');
                        subst.push(Some(text));
                    }
                    None => {
                        new_fmt.extend_from_slice(&bytes[start..i]);
                        subst.push(None);
                    }
                }
            }
            // `%p` after the LRM marker (21.2.1.6): a packed structure prints by member, an unknown
            // scalar as `x`/`z`/`X`/`Z`
            b'p' if start > 0 && bytes[start - 1] == 1 => {
                if new_fmt.last() == Some(&1) {
                    new_fmt.pop();
                }
                let idx = subst.len();
                let text = args.get(idx).and_then(|a| {
                    if let Some(t) = &a.ptext {
                        return Some(String::from_utf8_lossy(t).into_owned());
                    }
                    let b = a.value.bits().ok().filter(|b| b.has_unknown())?;
                    Some(carcilator_rt::fmt::pattern_int(
                        b.val_plane(),
                        b.unk_plane(),
                        b.width(),
                        a.signed,
                    ))
                });
                match text {
                    Some(text) => {
                        new_fmt.push(b'%');
                        if left {
                            new_fmt.push(b'-');
                        }
                        new_fmt.extend_from_slice(width_digits.as_bytes());
                        new_fmt.push(b's');
                        subst.push(Some(text));
                    }
                    None => {
                        new_fmt.extend_from_slice(&bytes[start..i]);
                        subst.push(None);
                    }
                }
            }
            // `%v` after the LRM marker (`carc_elab`, 21.2.1.4): three characters per scalar
            // `%v` after the long marker (`\u{2}`, level of 0, level of 1): that strength
            b'v' if start > 2 && bytes[start - 3] == 2 => {
                for _ in 0..3 {
                    new_fmt.pop();
                }
                let (s0, s1) = (
                    bytes[start - 2].wrapping_sub(b'0'),
                    bytes[start - 1].wrapping_sub(b'0'),
                );
                let idx = subst.len();
                match args.get(idx).and_then(|a| a.value.bits().ok()) {
                    Some(b) => {
                        new_fmt.push(b'%');
                        if left {
                            new_fmt.push(b'-');
                        }
                        new_fmt.extend_from_slice(width_digits.as_bytes());
                        new_fmt.push(b's');
                        subst.push(Some(strength_text_levels(b, s0, s1)));
                    }
                    None => {
                        new_fmt.extend_from_slice(&bytes[start..i]);
                        subst.push(None);
                    }
                }
            }
            b'v' if start > 0 && bytes[start - 1] == 1 => {
                if new_fmt.last() == Some(&1) {
                    new_fmt.pop();
                }
                let idx = subst.len();
                match args.get(idx).and_then(|a| a.value.bits().ok()) {
                    Some(b) => {
                        new_fmt.push(b'%');
                        if left {
                            new_fmt.push(b'-');
                        }
                        new_fmt.extend_from_slice(width_digits.as_bytes());
                        new_fmt.push(b's');
                        subst.push(Some(strength_text(b)));
                    }
                    None => {
                        new_fmt.extend_from_slice(&bytes[start..i]);
                        subst.push(None);
                    }
                }
            }
            // `%u` (two-state, x and z write as 0) and `%z` (four-state a and b planes): the argument's
            // own bits as raw bytes, not through the text formatter
            b'u' | b'z' => {
                let idx = subst.len();
                match args.get(idx).and_then(|a| a.value.bits().ok()) {
                    Some(b) => {
                        raws.push((cuts.len(), binary_bytes(b, conv == b'z')));
                        subst.push(Some(String::new()));
                    }
                    None => {
                        new_fmt.extend_from_slice(&bytes[start..i]);
                        subst.push(None);
                    }
                }
            }
            _ => {
                new_fmt.extend_from_slice(&bytes[start..i]);
                subst.push(None);
            }
        }
        let raw_here = raws.last().is_some_and(|(c, _)| *c == cuts.len());
        cuts.push((new_fmt.len(), subst.len() > before && !raw_here));
    }
    let arg_of = |k: usize| -> Arg<'_> {
        if let Some(Some(text)) = subst.get(k) {
            return Arg::Str(text.as_bytes());
        }
        if let Some(t) = &args[k].text {
            return Arg::Complex(t);
        }
        match &args[k].value {
            Value::Bits(b) => Arg::Int {
                bits: b.width(),
                signed: args[k].signed,
                words: b.val_plane(),
            },
            Value::Real(r) => Arg::Real(*r),
            Value::Str(s) => Arg::Str(s),
            _ => Arg::Complex(b"<complex>"),
        }
    };
    let mut out = Vec::new();
    let (mut prev, mut next_arg) = (0, 0);
    for (ci, (end, consumes)) in cuts.into_iter().enumerate() {
        let raw = raws.iter().find(|(c, _)| *c == ci).map(|(_, r)| r);
        if raw.is_some() {
            next_arg += 1;
        }
        let mut rt: Vec<Arg<'_>> = vec![Arg::TimeUnit(unit), Arg::Scope { module, scope }];
        if consumes && next_arg < args.len() {
            rt.push(arg_of(next_arg));
        }
        if consumes {
            next_arg += 1;
        }
        out.extend(format(ctx, &FmtSpec::new(&new_fmt[prev..end]), &rt));
        if let Some(r) = raw {
            out.extend_from_slice(r);
        }
        prev = end;
    }
    let rt: Vec<Arg<'_>> = vec![Arg::TimeUnit(unit), Arg::Scope { module, scope }];
    out.extend(format(ctx, &FmtSpec::new(&new_fmt[prev..]), &rt));
    out
}
