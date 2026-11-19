// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$display` formatting: LRM four-state rendering on top of `carcilator_rt::fmt`.
//!
//! The runtime formatter takes two-state integers only. Conversions whose argument has X/Z bits
//! are rendered here (LRM 21.2.1.2: `%b` per bit, `%h`/`%o` per digit with `x`/`X`/`z`/`Z`, `%d`
//! `x`/`X`/`z`/`Z`) and substituted as `%s` arguments.

use super::bitvec::{Bit, BitVec};
use crate::context::Context;
use crate::fmt::{Arg, FmtSpec, format};

/// A formatted value.
pub enum FmtVal<'a> {
    /// A bit vector.
    Bits(&'a BitVec),
    /// A packed structure under IEEE 1800-2023 21.2.1.6: the vector and the `%p` shape of its members
    /// (`k(name@lsb@width:shape,...)`, see `pat`).
    PBits(&'a BitVec, &'static str),
    /// A real.
    Real(f64),
    /// A string.
    Str(&'a [u8]),
    /// A composite (queue, class handle, struct, ...): printed as `<complex>` like the interpreter.
    Complex,
    /// An aggregate printed by `%p`; the shape string says how (see `pattern_text`).
    Pat(&'a super::dynv::Value, &'static str),
}

/// The `%p` text of `v` for a shape: `h` integer (`d` decimal and `i` signed decimal under IEEE 1800-2023
/// 21.2.1.6), `s` string, `r` real, `a(E)` array/queue,
/// `m(K,E)` associative array, `t(name:S,...)` struct. Returns the text and the rest of `shape`.
fn pat<'s>(ctx: &Context, v: &super::dynv::Value, shape: &'s str) -> Option<(String, &'s str)> {
    use super::dynv::Value as V;
    let head = shape.as_bytes().first()?;
    let rest = &shape[1..];
    let join = |items: Vec<String>| format!("'{{{}}}", items.join(", "));
    match (head, v) {
        (b'h', V::Bits(b)) => {
            let t = radix_string(b, 4);
            let t = t.trim_start_matches('0');
            Some((format!("'h{}", if t.is_empty() { "0" } else { t }), rest))
        }
        (b'k', V::Bits(b)) => {
            let mut cur = rest.strip_prefix('(')?;
            let mut items = Vec::new();
            while !cur.starts_with(')') {
                let at = cur.find('@')?;
                let name = &cur[..at];
                let r = &cur[at + 1..];
                let at2 = r.find('@')?;
                let lsb: i64 = r[..at2].parse().ok()?;
                let r = &r[at2 + 1..];
                let colon = r.find(':')?;
                let w: u32 = r[..colon].parse().ok()?;
                let sub = V::Bits(b.sel(lsb, w));
                let (t, r) = pat(ctx, &sub, &r[colon + 1..])?;
                items.push(format!("{name}:{t}"));
                cur = r.strip_prefix(',').unwrap_or(r);
            }
            Some((join(items), &cur[1..]))
        }
        (b'd' | b'i', V::Bits(b)) => Some((
            crate::fmt::pattern_int(b.val_plane(), b.unk_plane(), b.width(), *head == b'i'),
            rest,
        )),
        (b's', V::Str(s)) => Some((format!("\"{}\"", String::from_utf8_lossy(s)), rest)),
        (b'r', V::Real(r)) => Some((
            String::from_utf8_lossy(&format(ctx, &FmtSpec::new(b"%g"), &[Arg::Real(*r)])).into(),
            rest,
        )),
        (b'a', V::Array(a)) => {
            let inner = rest.strip_prefix('(')?;
            let mut after = inner;
            let mut items = Vec::new();
            for x in a {
                let (t, r) = pat(ctx, x, inner)?;
                items.push(t);
                after = r;
            }
            if a.is_empty() {
                after = skip(inner)?;
            }
            Some((join(items), after.strip_prefix(')')?))
        }
        (b'm', V::Map(m)) => {
            let inner = rest.strip_prefix('(')?;
            let kend = skip(inner)?;
            let eshape = kend.strip_prefix(',')?;
            let aend = skip(eshape)?;
            let mut items = Vec::new();
            for (k, x) in m.iter() {
                let (kt, _) = pat(ctx, k, inner)?;
                let (xt, _) = pat(ctx, x, eshape)?;
                items.push(format!("{kt}:{xt}"));
            }
            Some((join(items), aend.strip_prefix(')')?))
        }
        (b't', V::Array(a)) => {
            let mut cur = rest.strip_prefix('(')?;
            let mut items = Vec::new();
            let mut vals = a.iter();
            while !cur.starts_with(')') {
                let colon = cur.find(':')?;
                let name = &cur[..colon];
                let (t, r) = pat(ctx, vals.next()?, &cur[colon + 1..])?;
                items.push(format!("{name}:{t}"));
                cur = r.strip_prefix(',').unwrap_or(r);
            }
            Some((join(items), &cur[1..]))
        }
        _ => None,
    }
}

/// The remainder of `shape` after one complete shape.
fn skip(shape: &str) -> Option<&str> {
    let head = *shape.as_bytes().first()?;
    let rest = &shape[1..];
    match head {
        b'h' | b's' | b'r' | b'd' | b'i' => Some(rest),
        b'k' => {
            let mut cur = rest.strip_prefix('(')?;
            while !cur.starts_with(')') {
                let colon = cur.find(':')?;
                let r = skip(&cur[colon + 1..])?;
                cur = r.strip_prefix(',').unwrap_or(r);
            }
            Some(&cur[1..])
        }
        b'a' => skip(rest.strip_prefix('(')?)?.strip_prefix(')'),
        b'm' => {
            let r = skip(rest.strip_prefix('(')?)?.strip_prefix(',')?;
            skip(r)?.strip_prefix(')')
        }
        b't' => {
            let mut cur = rest.strip_prefix('(')?;
            while !cur.starts_with(')') {
                let colon = cur.find(':')?;
                let r = skip(&cur[colon + 1..])?;
                cur = r.strip_prefix(',').unwrap_or(r);
            }
            Some(&cur[1..])
        }
        _ => None,
    }
}

/// One formatting argument: the value and its signedness.
pub struct FmtArg<'a> {
    pub value: FmtVal<'a>,
    pub signed: bool,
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
    let (FmtVal::Bits(b) | FmtVal::PBits(b, _)) = arg.value else {
        return None;
    };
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
        return crate::native::strength::format_vector(&sv);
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
                match args.get(idx).and_then(|a| match &a.value {
                    FmtVal::Bits(b) => Some(*b),
                    _ => None,
                }) {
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
                match args.get(idx).and_then(|a| match &a.value {
                    FmtVal::Bits(b) | FmtVal::PBits(b, _) => Some(*b),
                    _ => None,
                }) {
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
            // `%p` after the LRM marker (21.2.1.6): a packed structure prints by member, an unknown scalar
            // as `x`/`z`/`X`/`Z`
            b'p' if start > 0 && bytes[start - 1] == 1 => {
                if new_fmt.last() == Some(&1) {
                    new_fmt.pop();
                }
                let idx = subst.len();
                let text = args.get(idx).and_then(|a| match &a.value {
                    FmtVal::PBits(b, shape) => {
                        pat(ctx, &super::dynv::Value::Bits((*b).clone()), shape).map(|(t, _)| t)
                    }
                    FmtVal::Bits(b) if b.has_unknown() => Some(crate::fmt::pattern_int(
                        b.val_plane(),
                        b.unk_plane(),
                        b.width(),
                        a.signed,
                    )),
                    _ => None,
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
            // `%u` (two-state, x and z write as 0) and `%z` (four-state a and b planes): the argument's
            // own bits as raw bytes, not through the text formatter
            b'u' | b'z' => {
                let idx = subst.len();
                match args.get(idx).and_then(|a| match &a.value {
                    FmtVal::Bits(b) | FmtVal::PBits(b, _) => Some(binary_bytes(b, conv == b'z')),
                    _ => None,
                }) {
                    Some(raw) => {
                        raws.push((cuts.len(), raw));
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
    let pats: Vec<Option<String>> = args
        .iter()
        .map(|a| match &a.value {
            FmtVal::Pat(v, shape) => pat(ctx, v, shape).map(|(t, _)| t),
            _ => None,
        })
        .collect();
    let arg_of = |k: usize| -> Arg<'_> {
        if let Some(Some(text)) = subst.get(k) {
            return Arg::Str(text.as_bytes());
        }
        if let Some(Some(t)) = pats.get(k) {
            return Arg::Complex(t.as_bytes());
        }
        match &args[k].value {
            FmtVal::Bits(b) | FmtVal::PBits(b, _) => Arg::Int {
                bits: b.width(),
                signed: args[k].signed,
                words: b.val_plane(),
            },
            FmtVal::Real(r) => Arg::Real(*r),
            FmtVal::Str(s) => Arg::Str(s),
            FmtVal::Complex | FmtVal::Pat(..) => Arg::Complex(b"<complex>"),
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
