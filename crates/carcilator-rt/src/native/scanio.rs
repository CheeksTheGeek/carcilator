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
        c => digits_to_bits(w, c, text),
    }
}
