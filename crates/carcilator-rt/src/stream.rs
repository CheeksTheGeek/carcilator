// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Run-time length bit streams (IEEE 1800-2023 11.4.14): the value of a streaming concatenation
//! that has a dynamically sized operand, and the source of an unpack.
//!
//! A stream is a byte string: `[bit count: u64 LE]` then the bits in stream order (the leftmost
//! bit first), eight to a byte, most significant bit of each byte first. The generated code and
//! the interpreter keep it in a `string`-typed temporary and only the functions here look inside.

/// An empty stream.
pub fn new() -> Vec<u8> {
    vec![0; 8]
}

/// The number of bits.
pub fn len(s: &[u8]) -> u64 {
    s.get(..8)
        .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
}

fn set_len(s: &mut [u8], n: u64) {
    s[..8].copy_from_slice(&n.to_le_bytes());
}

/// Bit `i` of the stream (0 beyond the end).
pub fn bit(s: &[u8], i: u64) -> bool {
    i < len(s) && (s[8 + (i / 8) as usize] >> (7 - (i % 8))) & 1 == 1
}

/// Append one bit.
pub fn push_bit(s: &mut Vec<u8>, b: bool) {
    let n = len(s);
    if n.is_multiple_of(8) {
        s.push(0);
    }
    if b {
        let last = s.len() - 1;
        s[last] |= 1 << (7 - (n % 8));
    }
    set_len(s, n + 1);
}

/// Append the `w` bits held in the little-endian words `words` (bit `w - 1` first).
pub fn push_bits(s: &mut Vec<u8>, words: &[u64], w: u32) {
    for k in (0..w).rev() {
        let word = words.get((k / 64) as usize).copied().unwrap_or(0);
        push_bit(s, (word >> (k % 64)) & 1 == 1);
    }
}

/// Append the bytes of a string (a character is eight bits, the first character first).
pub fn push_bytes(s: &mut Vec<u8>, b: &[u8]) {
    for &x in b {
        for k in (0..8).rev() {
            push_bit(s, (x >> k) & 1 == 1);
        }
    }
}

/// `{<< slice {...}}`: the order of the `slice`-bit blocks, counted from the right end of the
/// stream, is reversed (a partial leftmost block ends up rightmost and smaller).
pub fn reorder(s: &[u8], slice: u32) -> Vec<u8> {
    let n = len(s);
    if slice == 0 || u64::from(slice) >= n {
        return s.to_vec();
    }
    let sl = u64::from(slice);
    let mut out = new();
    let mut end = n;
    while end > 0 {
        let start = end.saturating_sub(sl);
        for i in start..end {
            push_bit(&mut out, bit(s, i));
        }
        end = start;
    }
    out
}

/// The `w` bits at bit `off` of the stream as little-endian words (the first bit most
/// significant; zero past the end).
pub fn take(s: &[u8], off: u64, w: u32) -> Vec<u64> {
    let mut words = vec![0u64; (w as usize).div_ceil(64).max(1)];
    for k in 0..w {
        if bit(s, off + u64::from(k)) {
            let pos = w - 1 - k;
            words[(pos / 64) as usize] |= 1u64 << (pos % 64);
        }
    }
    words
}

/// The elements of `elem_w` bits that cover the stream from bit `off` (the last one padded with
/// zeros), as little-endian word vectors.
pub fn elements(s: &[u8], off: u64, elem_w: u32) -> Vec<Vec<u64>> {
    let n = len(s);
    let ew = u64::from(elem_w.max(1));
    let count = n.saturating_sub(off).div_ceil(ew);
    (0..count).map(|i| take(s, off + i * ew, elem_w)).collect()
}

/// The whole bytes of the stream (a trailing partial byte is dropped), as a string.
pub fn to_bytes(s: &[u8]) -> Vec<u8> {
    (0..len(s) / 8)
        .map(|i| take(s, i * 8, 8)[0] as u8)
        .collect()
}

/// The stream without its first `n` bits (empty when `n` reaches the end).
pub fn skip(s: &[u8], n: u64) -> Vec<u8> {
    let mut out = new();
    for i in n..len(s) {
        push_bit(&mut out, bit(s, i));
    }
    out
}

/// `count` elements of `w` bits from bit `off` as a flat array (zero past the end of the stream);
/// a `count` beyond what the stream could hold by a wide margin is cut (a corrupt `with` range).
pub fn array_n(s: &[u8], off: u64, w: u32, count: u64) -> Nest {
    let count = count.min(1 << 26);
    Nest::Arr(
        (0..count)
            .map(|i| Nest::Leaf(take(s, off + i * u64::from(w), w)))
            .collect(),
    )
}

/// [`array_n`] as a generated-code value.
pub fn array_n_native(s: &[u8], off: u64, w: u32, count: u64) -> crate::native::dynv::Value {
    nest_native(&array_n(s, off, w, count), w)
}

/// A nested array of leaf values (little-endian words), see [`nest`].
pub enum Nest {
    Leaf(Vec<u64>),
    Arr(Vec<Nest>),
}

/// The stream from bit `off` as nested arrays of `w`-bit leaves with the element counts `dims`
/// (outermost first; 0 for the outermost: as many as the stream fills).
pub fn nest(s: &[u8], off: u64, w: u32, dims: &[u32]) -> Nest {
    fn leaves(dims: &[u32]) -> u64 {
        dims.iter().map(|&d| u64::from(d.max(1))).product()
    }
    fn go(s: &[u8], off: &mut u64, w: u32, dims: &[u32], outer_fill: bool) -> Nest {
        let Some((&d, rest)) = dims.split_first() else {
            let l = take(s, *off, w);
            *off += u64::from(w);
            return Nest::Leaf(l);
        };
        let count = if d == 0 && outer_fill {
            let per = u64::from(w.max(1)) * leaves(rest);
            len(s).saturating_sub(*off).div_ceil(per.max(1))
        } else {
            u64::from(d)
        };
        Nest::Arr((0..count).map(|_| go(s, off, w, rest, false)).collect())
    }
    let mut o = off;
    go(s, &mut o, w, dims, true)
}

/// A [`Nest`] as a native array value.
pub fn nest_native(n: &Nest, w: u32) -> crate::native::dynv::Value {
    use crate::native::bitvec::BitVec;
    use crate::native::dynv::Value;
    match n {
        Nest::Leaf(l) => Value::Bits(BitVec::from_planes(w, l, &[])),
        Nest::Arr(v) => Value::Array(v.iter().map(|x| nest_native(x, w)).collect()),
    }
}

/// Append a native bit vector's known bits.
pub fn push_native(s: &mut Vec<u8>, b: &crate::native::bitvec::BitVec) {
    let known: Vec<u64> = b
        .val_plane()
        .iter()
        .enumerate()
        .map(|(i, w)| w & !b.unk_plane().get(i).copied().unwrap_or(0))
        .collect();
    push_bits(s, &known, b.width());
}

/// Append the bits of a native value (integral values, arrays, structs, strings).
pub fn flatten_native(v: &crate::native::dynv::Value, s: &mut Vec<u8>) {
    use crate::native::dynv::Value;
    match v {
        Value::Bits(b) => push_native(s, b),
        Value::Array(a) => a.iter().for_each(|x| flatten_native(x, s)),
        Value::Str(b) => push_bytes(s, b),
        _ => {}
    }
}

/// The stream as a native nested array value (see [`nest`]).
pub fn array_native(s: &[u8], off: u64, w: u32, dims: &[u32]) -> crate::native::dynv::Value {
    nest_native(&nest(s, off, w, dims), w)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_str(bits: &str) -> Vec<u8> {
        let mut s = new();
        for c in bits.chars() {
            push_bit(&mut s, c == '1');
        }
        s
    }
    fn to_str(s: &[u8]) -> String {
        (0..len(s))
            .map(|i| if bit(s, i) { '1' } else { '0' })
            .collect()
    }

    #[test]
    fn reorder_blocks_from_the_right() {
        // 10 bits, blocks of 4 from the right: [6..10) [2..6) [0..2)
        let s = from_str("1100010111");
        assert_eq!(to_str(&reorder(&s, 4)), "0111".to_string() + "0001" + "11");
        assert_eq!(to_str(&reorder(&s, 1)), "1110100011");
        assert_eq!(to_str(&reorder(&s, 20)), "1100010111");
    }

    #[test]
    fn take_and_elements() {
        let s = from_str("111000");
        assert_eq!(take(&s, 0, 6), vec![0b111000]);
        assert_eq!(take(&s, 2, 8), vec![0b10000000]);
        let e = elements(&s, 0, 2);
        assert_eq!(e, vec![vec![3], vec![2], vec![0]]);
    }
}
