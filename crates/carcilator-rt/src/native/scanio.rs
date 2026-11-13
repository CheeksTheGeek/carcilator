// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$test$plusargs` / `$value$plusargs` for generated models: ports of `carc-interp`'s
//! `TestPlusargs`/`ValuePlusargs` (`sys.rs`) and its `scan_value`/`digits_to_bits` converters.

use super::bitvec::{Bit, BitVec};
use super::kernel::Kernel;

pub fn digits_to_bits(w: u32, conv: u8, text: &[u8]) -> BitVec {
    let (neg, text) = match text.first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let digits: Vec<u8> = text.iter().copied().filter(|c| *c != b'_').collect();
    let unk = |c: &u8| matches!(c.to_ascii_lowercase(), b'x' | b'z' | b'?');
    if conv == b'd' || conv == b't' {
        if !digits.is_empty() && digits.iter().all(unk) {
            let z = !digits[0].eq_ignore_ascii_case(&b'x');
            return BitVec::splat(w, if z { Bit::Z } else { Bit::X });
        }
        let v = digits.iter().fold(0u64, |a, c| {
            a.wrapping_mul(10).wrapping_add(u64::from(c - b'0'))
        });
        let v = if neg { v.wrapping_neg() } else { v };
        let b = BitVec::from_u64(64, v);
        return if w >= 64 {
            b.extend(w, neg)
        } else {
            b.resize(w)
        };
    }
    let bpd = match conv {
        b'h' | b'x' => 4,
        b'o' => 3,
        _ => 1,
    };
    let mut b = BitVec::zero(w);
    for (i, c) in digits.iter().rev().enumerate() {
        for k in 0..bpd {
            let pos = i as u32 * bpd + k;
            if pos >= w {
                break;
            }
            b.set_bit(
                pos,
                if unk(c) {
                    if c.eq_ignore_ascii_case(&b'x') {
                        Bit::X
                    } else {
                        Bit::Z
                    }
                } else {
                    if (char::from(*c).to_digit(16).unwrap_or(0) >> k) & 1 == 1 {
                        Bit::One
                    } else {
                        Bit::Zero
                    }
                },
            );
        }
    }
    b
}

/// `$test$plusargs(s)`: does any `+arg` start with `s`?
pub fn test_plusargs<W>(k: &mut Kernel<W>, s: &[u8]) -> bool {
    k.ctx.arg_plus_match("\u{1}"); // the one-time "commandArgs missing" fatal
    let s = String::from_utf8_lossy(s).into_owned();
    k.ctx
        .command_args
        .iter()
        .filter(|a| a.starts_with('+'))
        .any(|a| a.trim_start_matches('+').starts_with(&s))
}

/// `$value$plusargs(fmt, ..)`: the text after the first matching `+name` and the conversion
/// character (`x` reads as `h`), or `None` when no argument matches.
pub fn value_plusargs<W>(k: &mut Kernel<W>, fmt: &str) -> Option<(Vec<u8>, u8)> {
    k.ctx.arg_plus_match("\u{1}");
    let (name, conv) = fmt.split_once('%').unwrap_or((fmt, "d"));
    let conv = conv.chars().next().unwrap_or('d');
    let found = k
        .ctx
        .command_args
        .iter()
        .filter(|a| a.starts_with('+'))
        .find_map(|a| {
            a.trim_start_matches('+')
                .strip_prefix(name)
                .map(str::to_string)
        })?;
    let conv = match conv {
        'x' => b'h',
        c => c as u8,
    };
    Some((found.into_bytes(), conv))
}

/// `scan_value` for a vector target of `w` bits.
pub fn bits_from_text(w: u32, conv: u8, text: &[u8]) -> BitVec {
    let w = w.max(1);
    match conv {
        b'f' => {
            let r: f64 = String::from_utf8_lossy(text).trim().parse().unwrap_or(0.0);
            BitVec::from_i64(w, r.round() as i64)
        }
        b's' | b'c' => {
            let mut b = BitVec::zero(w);
            for (i, c) in text.iter().rev().enumerate() {
                b.set_slice(i as i64 * 8, &BitVec::from_u64(8, u64::from(*c)));
            }
            b
        }
        b'u' | b'z' => binary_to_bits(w, conv, text),
        c => digits_to_bits(w, c, text),
    }
}

/// The value of the raw bytes `%u` / `%z` read: little-endian 32-bit words; for `%z` each word is
/// 4 bytes of the a plane then 4 of the b plane (a=1,b=0 is 1; a=0,b=1 is z; a=1,b=1 is x).
fn binary_to_bits(w: u32, conv: u8, text: &[u8]) -> BitVec {
    let mut b = BitVec::zero(w);
    let stride = if conv == b'u' { 4 } else { 8 };
    for i in 0..w {
        let (word, bit) = ((i / 32) as usize, i % 32);
        let at = |plane: usize| -> bool {
            text.get(word * stride + plane * 4 + (bit / 8) as usize)
                .is_some_and(|byte| (byte >> (bit % 8)) & 1 == 1)
        };
        let a = at(0);
        let unk = conv == b'z' && at(1);
        b.set_bit(
            i,
            match (a, unk) {
                (false, false) => Bit::Zero,
                (true, false) => Bit::One,
                (false, true) => Bit::Z,
                (true, true) => Bit::X,
            },
        );
    }
    b
}

/// One conversion of a `$sscanf`/`$fscanf` format: the conversion letter and the matched text.
pub struct Scanned {
    pub conv: u8,
    pub text: Vec<u8>,
}

/// `$sscanf` core (LRM 21.3.4.3): returns the converted items and the bytes consumed. Matching
/// stops at the first mismatch or when the input runs out.
pub fn scan(fmt: &[u8], inp: &[u8]) -> (Vec<Scanned>, usize) {
    scan_w(fmt, inp, &[])
}

/// [`scan`] with the bit width of each destination (one per converted item, in order): the
/// unformatted conversions `%u` and `%z` (21.3.4.3) read as many bytes as their destination holds,
/// so they need it. A width of 0 (or none) leaves the conversion unsupported (the scan stops).
pub fn scan_w(fmt: &[u8], inp: &[u8], widths: &[u32]) -> (Vec<Scanned>, usize) {
    let mut out = Vec::new();
    let (mut f, mut i) = (0usize, 0usize);
    let skip_ws = |i: &mut usize| {
        while *i < inp.len() && inp[*i].is_ascii_whitespace() {
            *i += 1;
        }
    };
    while f < fmt.len() {
        let c = fmt[f];
        f += 1;
        if c.is_ascii_whitespace() {
            skip_ws(&mut i);
            continue;
        }
        if c != b'%' {
            if inp.get(i) != Some(&c) {
                break;
            }
            i += 1;
            continue;
        }
        let suppress = fmt.get(f) == Some(&b'*');
        if suppress {
            f += 1;
        }
        let mut width = 0usize;
        while let Some(d) = fmt.get(f).filter(|d| d.is_ascii_digit()) {
            width = width * 10 + usize::from(d - b'0');
            f += 1;
        }
        let Some(&conv) = fmt.get(f) else { break };
        f += 1;
        let conv = conv.to_ascii_lowercase();
        if conv == b'%' {
            if inp.get(i) != Some(&b'%') {
                break;
            }
            i += 1;
            continue;
        }
        if matches!(conv, b'u' | b'z') {
            // binary data: no white space is skipped; the destination's words, 4 bytes each
            // (`%z`: 4 bytes of the a plane, then 4 of the b plane)
            let w = widths.get(out.len()).copied().unwrap_or(0) as usize;
            let need = w.div_ceil(32) * if conv == b'u' { 4 } else { 8 };
            if w == 0 || inp.len() - i < need {
                break;
            }
            if !suppress {
                out.push(Scanned {
                    conv,
                    text: inp[i..i + need].to_vec(),
                });
            }
            i += need;
            continue;
        }
        if conv != b'c' {
            skip_ws(&mut i);
        }
        let limit = if width == 0 { usize::MAX } else { width };
        let ok: &dyn Fn(usize, u8) -> bool = match conv {
            b'd' | b't' => &|_, _| false,
            b'c' => &|k, _| k < 1,
            b's' => &|_, ch| !ch.is_ascii_whitespace(),
            b'h' | b'x' => &|_, ch| {
                ch.is_ascii_hexdigit()
                    || matches!(ch.to_ascii_lowercase(), b'_' | b'x' | b'z' | b'?')
            },
            b'o' => &|_, ch| {
                matches!(ch, b'0'..=b'7')
                    || matches!(ch.to_ascii_lowercase(), b'_' | b'x' | b'z' | b'?')
            },
            b'b' => &|_, ch| {
                matches!(ch, b'0' | b'1')
                    || matches!(ch.to_ascii_lowercase(), b'_' | b'x' | b'z' | b'?')
            },
            b'e' | b'f' | b'g' => {
                &|_, ch| ch.is_ascii_digit() || matches!(ch, b'.' | b'-' | b'+' | b'e' | b'E')
            }
            _ => break,
        };
        let mut n = 0;
        if matches!(conv, b'd' | b't') {
            // Table 21-7: an optional sign, then digits and `_`, or a single `x`, `z` or `?`
            let unknown = |c: u8| matches!(c, b'x' | b'X' | b'z' | b'Z' | b'?');
            let sign = n < limit && matches!(inp.get(i), Some(b'-' | b'+'));
            if sign {
                n = 1;
            }
            if i + n < inp.len() && n < limit && unknown(inp[i + n]) {
                n += 1;
            } else {
                while i + n < inp.len()
                    && n < limit
                    && (inp[i + n].is_ascii_digit() || inp[i + n] == b'_')
                {
                    n += 1;
                }
            }
            if sign && n == 1 {
                n = 0; // a sign alone is no number
            }
        } else {
            while i + n < inp.len() && n < limit && ok(n, inp[i + n]) {
                n += 1;
            }
        }
        if n == 0 {
            break;
        }
        let text = inp[i..i + n].to_vec();
        i += n;
        if !suppress {
            let conv = if matches!(conv, b'e' | b'g') {
                b'f'
            } else {
                conv
            };
            out.push(Scanned { conv, text });
        }
    }
    (out, i)
}

/// The value of `$sscanf`/`$fscanf` given the items converted into places and the unread input
/// (`rest`): the number of assignments, or -1 when nothing was assigned and only blanks remain.
pub fn scanf_result(assigned: i64, rest: &[u8]) -> i64 {
    if assigned == 0 && rest.iter().all(u8::is_ascii_whitespace) {
        -1
    } else {
        assigned
    }
}

/// `scan_value` for a `real` target.
pub fn real_from_text(conv: u8, text: &[u8]) -> f64 {
    match conv {
        b'f' => String::from_utf8_lossy(text).trim().parse().unwrap_or(0.0),
        b's' | b'c' => 0.0,
        c => digits_to_bits(64, c, text).to_i64(true).unwrap_or(0) as f64,
    }
}
