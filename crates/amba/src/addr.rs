// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Burst address calculation, byte lanes, the 4 KB rule and the AXI5 atomic operations
//! (`docs/ref/axi/burst.md`, `exclusive-atomic.md`).
//!
//! Two independent implementations of the address sequence are kept on purpose: [`beat_addrs`] follows the specification's
//! `DataTransfer()` pseudocode (H A3.4.2 / L A3.1.7) and [`beat_addr_eq`] its closed-form equations (H A3.4.1 / L A3.1.6);
//! the tests compare them exhaustively.

use crate::types::{FIXED, Req, WRAP};

/// Bytes per beat of `AxSIZE` = `size`.
pub fn nbytes(size: u8) -> u64 {
    1u64 << size.min(7)
}

/// Address of every beat, from the `DataTransfer()` pseudocode.
pub fn beat_addrs(start: u64, size: u8, beats: u32, burst: u8) -> Vec<u64> {
    let n = nbytes(size);
    let container = n * u64::from(beats);
    let mut addr = start;
    let aligned_addr = (addr / n) * n;
    let mut aligned = aligned_addr == addr;
    let lower_wrap = (addr / container) * container;
    let upper_wrap = lower_wrap + container;
    let mut out = Vec::with_capacity(beats as usize);
    for _ in 0..beats {
        out.push(addr);
        if burst != FIXED {
            if aligned {
                addr += n;
                if burst == WRAP && addr >= upper_wrap {
                    addr = lower_wrap;
                }
            } else {
                addr = aligned_addr + n;
                aligned = true;
            }
        }
    }
    out
}

/// Address of beat `n` (1-based), from the closed-form equations.
pub fn beat_addr_eq(start: u64, size: u8, beats: u32, burst: u8, n: u32) -> u64 {
    let nb = nbytes(size);
    let aligned = (start / nb) * nb;
    if n == 1 {
        return start;
    }
    let k = u64::from(n - 1);
    match burst {
        FIXED => start,
        WRAP => {
            let c = nb * u64::from(beats);
            let wb = (start / c) * c;
            let a = aligned + k * nb;
            if a >= wb + c {
                // the address that equals the upper boundary is Wrap_Boundary; later beats are `Aligned + (n-1)*N - N*L`
                a - c
            } else {
                a
            }
        }
        _ => aligned + k * nb,
    }
}

/// Byte lanes `(lower, upper)` used by beat `n` (1-based) at address `addr_n` on a `bus`-byte data bus, from the pseudocode:
/// beat 1 uses the start address, later INCR/WRAP beats are aligned; a FIXED burst keeps the beat-1 lanes.
pub fn lanes(start: u64, burst: u8, size: u8, n: u32, addr_n: u64, bus: usize) -> (usize, usize) {
    let nb = nbytes(size);
    let b = bus as u64;
    let aligned_addr = (start / nb) * nb;
    let first_style = n == 1 || burst == FIXED;
    let addr = if burst == FIXED { start } else { addr_n };
    let lower = addr - (addr / b) * b;
    let upper = if first_style && aligned_addr != start {
        aligned_addr + nb - 1 - (addr / b) * b
    } else {
        lower + nb - 1
    };
    (lower as usize, upper as usize)
}

/// Bit mask of the byte lanes the beat may drive WSTRB for.
pub fn lane_mask(lo: usize, hi: usize) -> u128 {
    let width = hi - lo + 1;
    let ones = if width >= 128 { u128::MAX } else { (1u128 << width) - 1 };
    ones << lo
}

/// Lanes of every beat of the request.
pub fn req_lanes(r: &Req, bus: usize) -> Vec<(usize, usize)> {
    let addrs = beat_addrs(r.addr, r.size, r.beats(), r.burst);
    addrs.iter().enumerate().map(|(i, &a)| lanes(r.addr, r.burst, r.size, i as u32 + 1, a, bus)).collect()
}

/// The container `[lo, hi)` of the transaction (H A3.4.1): `Aligned..Aligned+N*L` for INCR, the wrap window for WRAP; for FIXED
/// the single beat.
pub fn container(r: &Req) -> (u64, u64) {
    let nb = nbytes(r.size);
    let total = nb * u64::from(r.beats());
    match r.burst {
        WRAP => {
            let wb = (r.addr / total) * total;
            (wb, wb + total)
        }
        FIXED => {
            let a = (r.addr / nb) * nb;
            (a, a + nb)
        }
        _ => {
            let a = (r.addr / nb) * nb;
            (a, a + total)
        }
    }
}

/// True if the transaction crosses a `boundary`-byte boundary (4096 per H A3.4.1 / L A3.1; the AXI5 `Max_Transaction_Bytes`
/// when smaller). The test is on the container, not on `start + N*L` (which overstates an unaligned burst).
pub fn crosses(r: &Req, boundary: u64) -> bool {
    let (lo, hi) = container(r);
    lo / boundary != (hi - 1) / boundary
}

/// Total bytes of the transaction container `N * L`.
pub fn total_bytes(r: &Req) -> u64 {
    nbytes(r.size) * u64::from(r.beats())
}

// ---- atomic transactions (AXI5; H E1.1, L A6.4)

/// The eight Store/Load operators (`AWATOP[2:0]`, H Table E1-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomicOp {
    Add,
    Clr,
    Eor,
    Set,
    Smax,
    Smin,
    Umax,
    Umin,
}

/// Decoded `AWATOP` (H Table E1-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Atop {
    /// `000000`: not atomic.
    None,
    /// `01exxx`.
    Store { op: AtomicOp, big: bool },
    /// `10exxx`.
    Load { op: AtomicOp, big: bool },
    /// `110000`.
    Swap,
    /// `110001`.
    Compare,
    /// any other value.
    Reserved,
}

pub fn decode_atop(v: u8) -> Atop {
    let v = v & 0x3f;
    let op = match v & 7 {
        0 => AtomicOp::Add,
        1 => AtomicOp::Clr,
        2 => AtomicOp::Eor,
        3 => AtomicOp::Set,
        4 => AtomicOp::Smax,
        5 => AtomicOp::Smin,
        6 => AtomicOp::Umax,
        _ => AtomicOp::Umin,
    };
    let big = v & 8 != 0;
    match v >> 4 {
        0 if v == 0 => Atop::None,
        1 => Atop::Store { op, big },
        2 => Atop::Load { op, big },
        3 if v == 0x30 => Atop::Swap,
        3 if v == 0x31 => Atop::Compare,
        _ => Atop::Reserved,
    }
}

/// Encode an `AWATOP` value.
pub fn encode_atop(a: Atop) -> u8 {
    let code = |op: AtomicOp| match op {
        AtomicOp::Add => 0,
        AtomicOp::Clr => 1,
        AtomicOp::Eor => 2,
        AtomicOp::Set => 3,
        AtomicOp::Smax => 4,
        AtomicOp::Smin => 5,
        AtomicOp::Umax => 6,
        AtomicOp::Umin => 7,
    };
    match a {
        Atop::None | Atop::Reserved => 0,
        Atop::Store { op, big } => 0x10 | (u8::from(big) << 3) | code(op),
        Atop::Load { op, big } => 0x20 | (u8::from(big) << 3) | code(op),
        Atop::Swap => 0x30,
        Atop::Compare => 0x31,
    }
}

impl Atop {
    pub fn is_atomic(self) -> bool {
        !matches!(self, Atop::None)
    }
    /// The atomic returns read data (everything but Store).
    pub fn has_read(self) -> bool {
        matches!(self, Atop::Load { .. } | Atop::Swap | Atop::Compare)
    }
}

fn to_u64(b: &[u8], big: bool) -> u64 {
    let mut v = 0u64;
    if big {
        for &x in b {
            v = (v << 8) | u64::from(x);
        }
    } else {
        for &x in b.iter().rev() {
            v = (v << 8) | u64::from(x);
        }
    }
    v
}

fn from_u64(v: u64, n: usize, big: bool) -> Vec<u8> {
    let le: Vec<u8> = (0..n).map(|i| (v >> (8 * i)) as u8).collect();
    if big { le.into_iter().rev().collect() } else { le }
}

/// `op(old, data)` for AtomicStore / AtomicLoad on `old.len()` bytes (1, 2, 4 or 8). `big` selects the byte order of the
/// arithmetic operators (ADD, SMAX, SMIN, UMAX, UMIN); the bitwise ones ignore it (H E1.1.6).
pub fn atomic_apply(op: AtomicOp, big: bool, old: &[u8], data: &[u8]) -> Vec<u8> {
    let n = old.len();
    let bits = 8 * n as u32;
    let mask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let sext = |v: u64| -> i64 {
        if bits >= 64 { v as i64 } else { ((v << (64 - bits)) as i64) >> (64 - bits) }
    };
    match op {
        AtomicOp::Clr => old.iter().zip(data).map(|(o, d)| o & !d).collect(),
        AtomicOp::Eor => old.iter().zip(data).map(|(o, d)| o ^ d).collect(),
        AtomicOp::Set => old.iter().zip(data).map(|(o, d)| o | d).collect(),
        _ => {
            let (o, d) = (to_u64(old, big), to_u64(data, big));
            let r = match op {
                AtomicOp::Add => o.wrapping_add(d) & mask,
                AtomicOp::Smax => (if sext(o) >= sext(d) { o } else { d }) & mask,
                AtomicOp::Smin => (if sext(o) <= sext(d) { o } else { d }) & mask,
                AtomicOp::Umax => o.max(d),
                _ => o.min(d),
            };
            from_u64(r, n, big)
        }
    }
}

/// Lanes of the data window of beat `n` (1-based) of an atomic request (H E1.1.3: "within the data window as specified by
/// AWADDR and AWSIZE"): the size-aligned container for a single beat, the full bus for multi-beat (size = bus width).
pub fn atomic_window(r: &Req, n: u32, bus: usize) -> (usize, usize) {
    let nb = nbytes(r.size);
    if r.beats() == 1 || n == 1 && nb as usize != bus {
        let a = (r.addr / nb) * nb;
        let lo = (a % bus as u64) as usize;
        (lo, lo + nb as usize - 1)
    } else {
        (0, bus - 1)
    }
}

/// Lanes of the data window of every write beat of an atomic.
pub fn atomic_w_lanes(r: &Req, bus: usize) -> Vec<(usize, usize)> {
    (1..=r.beats()).map(|n| atomic_window(r, n, bus)).collect()
}

/// Lanes of every read beat of an atomic. The specification fixes the number of beats and the byte count (H E1.1.1, E1.1.7)
/// but not the lanes of the returned data; this model uses the request lanes for Load/Swap and, for Compare, the value
/// size at the address (single beat) or full-width beats (multi-beat).
pub fn atomic_r_lanes(a: Atop, r: &Req, bus: usize) -> Vec<(usize, usize)> {
    match a {
        Atop::Load { .. } | Atop::Swap => req_lanes(r, bus),
        Atop::Compare => {
            let n = atomic_read_beats(a, r) as usize;
            if r.beats() == 1 {
                let v = atomic_value_bytes(a, r) as usize;
                let lo = (r.addr % bus as u64) as usize;
                vec![(lo, lo + v - 1)]
            } else {
                vec![(0, bus - 1); n]
            }
        }
        _ => Vec::new(),
    }
}

/// Split wire-order bytes into per-beat `(data, strb)` over the given lanes (data bus of `bus` bytes).
pub fn bytes_to_beats(lanes: &[(usize, usize)], bus: usize, bytes: &[u8]) -> Vec<(Vec<u8>, u128)> {
    let mut it = bytes.iter();
    lanes
        .iter()
        .map(|&(lo, hi)| {
            let mut d = vec![0u8; bus];
            for slot in d.iter_mut().take(hi + 1).skip(lo) {
                *slot = it.next().copied().unwrap_or(0);
            }
            (d, lane_mask(lo, hi))
        })
        .collect()
}

/// Gather wire-order bytes from per-beat data over the given lanes.
pub fn beats_to_bytes(lanes: &[(usize, usize)], beats: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for (&(lo, hi), d) in lanes.iter().zip(beats) {
        out.extend_from_slice(&d[lo..=hi]);
    }
    out
}

/// For AtomicCompare, whether the first half of the wire data is the compare value (burst INCR, address in the lower half)
/// or the swap value (WRAP, upper half) (H E1.1.3).
pub fn compare_first_is_compare(r: &Req) -> bool {
    r.burst != WRAP
}

/// Number of read data beats an atomic returns (H E1.1.7, A6.4.7): Store none, Load/Swap `AWLEN+1`, Compare half (at least 1).
pub fn atomic_read_beats(a: Atop, r: &Req) -> u32 {
    match a {
        Atop::Load { .. } | Atop::Swap => r.beats(),
        Atop::Compare => (r.beats() / 2).max(1),
        _ => 0,
    }
}

/// Size in bytes of the value an atomic returns / operates on: the outbound size, halved for Compare.
pub fn atomic_value_bytes(a: Atop, r: &Req) -> u64 {
    let t = total_bytes(r);
    if a == Atop::Compare { t / 2 } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::INCR;

    #[test]
    fn pseudocode_equals_equations_exhaustive() {
        let mut checked = 0u64;
        for burst in [FIXED, INCR, WRAP] {
            for size in 0..=7u8 {
                for beats in 1..=16u32 {
                    if burst == WRAP && !matches!(beats, 2 | 4 | 8 | 16) {
                        continue;
                    }
                    let nb = nbytes(size);
                    let span = nb * u64::from(beats);
                    for start in 0..(2 * span + 130).min(600) {
                        if burst == WRAP && start % nb != 0 {
                            continue;
                        }
                        let p = beat_addrs(start, size, beats, burst);
                        for n in 1..=beats {
                            assert_eq!(p[n as usize - 1], beat_addr_eq(start, size, beats, burst, n), "burst {burst} size {size} len {beats} start {start} beat {n}");
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 100_000);
    }

    #[test]
    fn lanes_equation_cross_check() {
        // the equations of H A3.4.1 for INCR / WRAP, written out literally
        for bus in [1usize, 4, 8, 16, 32, 128] {
            for size in 0..=7u8 {
                if nbytes(size) as usize > bus {
                    continue;
                }
                for burst in [INCR, WRAP] {
                    for beats in [1u32, 2, 4, 8, 16] {
                        for start in 0..260u64 {
                            if burst == WRAP && (beats < 2 || start % nbytes(size) != 0) {
                                continue;
                            }
                            let addrs = beat_addrs(start, size, beats, burst);
                            let nb = nbytes(size);
                            let b = bus as u64;
                            for n in 1..=beats {
                                let (lo, hi) = lanes(start, burst, size, n, addrs[n as usize - 1], bus);
                                let (el, eu) = if n == 1 {
                                    let aligned = (start / nb) * nb;
                                    (start - (start / b) * b, aligned + (nb - 1) - (start / b) * b)
                                } else {
                                    let l = addrs[n as usize - 1] - (addrs[n as usize - 1] / b) * b;
                                    (l, l + nb - 1)
                                };
                                assert_eq!((lo as u64, hi as u64), (el, eu), "bus {bus} size {size} burst {burst} len {beats} start {start} beat {n}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn spec_figure_examples() {
        // H Figure A3-8: five 8-bit INCR transfers from address 0 on a 32-bit bus use lanes 0,1,2,3,0
        let a = beat_addrs(0, 0, 5, INCR);
        let l: Vec<usize> = a.iter().enumerate().map(|(i, &x)| lanes(0, INCR, 0, i as u32 + 1, x, 4).0).collect();
        assert_eq!(l, [0, 1, 2, 3, 0]);
        // H Figure A3-9: three 32-bit transfers from 4 on a 64-bit bus: upper lanes, lower lanes, upper lanes
        let a = beat_addrs(4, 2, 3, INCR);
        let l: Vec<(usize, usize)> = a.iter().enumerate().map(|(i, &x)| lanes(4, INCR, 2, i as u32 + 1, x, 8)).collect();
        assert_eq!(l, [(4, 7), (0, 3), (4, 7)]);
        // H Figure A3-13 third row: start 0x01, 32-bit INCR, 5 transfers on a 32-bit bus: addresses 1,4,8,12,16; beat 1 lanes 1..3
        assert_eq!(beat_addrs(1, 2, 5, INCR), [1, 4, 8, 12, 16]);
        assert_eq!(lanes(1, INCR, 2, 1, 1, 4), (1, 3));
        // fourth row: start 0x07: addresses 7, 8, 12, 16, 20; beat 1 lane 3 only
        assert_eq!(beat_addrs(7, 2, 5, INCR), [7, 8, 12, 16, 20]);
        assert_eq!(lanes(7, INCR, 2, 1, 7, 4), (3, 3));
        // H Figure A3-14 second row: start 7, 32-bit, 4 transfers on a 64-bit bus: first beat lane 7, then 0x08 (lanes 0-3) ...
        assert_eq!(beat_addrs(7, 2, 4, INCR), [7, 8, 12, 16]);
        assert_eq!(lanes(7, INCR, 2, 1, 7, 8), (7, 7));
        // H Figure A3-15: WRAP 32-bit x4 from 0x04 on a 64-bit bus: 0x04, 0x08, 0x0C, 0x00
        assert_eq!(beat_addrs(4, 2, 4, WRAP), [4, 8, 12, 0]);
        // wrap boundary cases: 16-beat 4-byte wrap from 0x3C within a 64-byte window
        let w = beat_addrs(0x3c, 2, 16, WRAP);
        assert_eq!(w[0], 0x3c);
        assert_eq!(w[1], 0x00);
        assert_eq!(w[15], 0x38);
        // FIXED keeps the address and the lanes
        assert_eq!(beat_addrs(0x13, 1, 4, FIXED), [0x13; 4]);
        for n in 1..=4 {
            assert_eq!(lanes(0x13, FIXED, 1, n, 0x13, 8), (3, 3));
        }
    }

    #[test]
    fn four_kb_rule() {
        let mk = |addr: u64, size: u8, len: u8, burst: u8| Req { addr, size, len, burst, ..Default::default() };
        // INCR 16 beats of 4 bytes ending exactly at 4 KB: legal; one beat more: not
        assert!(!crosses(&mk(0xfc0, 2, 15, INCR), 4096));
        assert!(crosses(&mk(0xfc4, 2, 15, INCR), 4096));
        // unaligned start: start + N*L overstates; the container ends at the aligned bound: 0xff1 aligned to 0xff0, 4 beats of 4 = 0xff0..0x1000
        let r = mk(0xff1, 2, 3, INCR);
        assert!(r.addr + total_bytes(&r) > 0x1000);
        assert!(!crosses(&r, 4096), "container ends exactly at the boundary");
        assert!(crosses(&mk(0xff1, 2, 4, INCR), 4096));
        // 256-beat INCR of 4 bytes is exactly 1 KB; 256 beats of 128 bytes is 32 KB: crosses wherever it starts
        assert!(!crosses(&mk(0x0, 2, 255, INCR), 4096));
        assert!(crosses(&mk(0x0, 7, 255, INCR), 4096));
        // WRAP never crosses (the container is naturally aligned, at most 16 * 128 = 2 KB)
        assert!(!crosses(&mk(0xff8, 3, 3, WRAP), 4096));
        // FIXED never crosses
        assert!(!crosses(&mk(0xfff, 0, 15, FIXED), 4096));
        // a smaller Max_Transaction_Bytes boundary
        assert!(crosses(&mk(0x3c0, 2, 31, INCR), 256));
    }

    #[test]
    fn atop_codec_roundtrip() {
        let mut n = 0;
        for v in 0..64u8 {
            match decode_atop(v) {
                Atop::Reserved => {
                    assert!(v >> 4 == 3 && v != 0x30 && v != 0x31 || v >> 4 == 0 && v != 0);
                }
                a => {
                    assert_eq!(encode_atop(a), v);
                    n += 1;
                }
            }
        }
        assert_eq!(n, 1 + 16 + 16 + 2);
    }

    #[test]
    fn atomic_operators() {
        // ADD wraps within the size; big endian reads the bytes MSB first
        assert_eq!(atomic_apply(AtomicOp::Add, false, &[0xff, 0xff], &[1, 0]), [0, 0]);
        assert_eq!(atomic_apply(AtomicOp::Add, true, &[0x01, 0xff], &[0x00, 0x01]), [0x02, 0x00]);
        assert_eq!(atomic_apply(AtomicOp::Clr, false, &[0xf0], &[0x30]), [0xc0]);
        assert_eq!(atomic_apply(AtomicOp::Eor, true, &[0xf0], &[0xff]), [0x0f]);
        assert_eq!(atomic_apply(AtomicOp::Set, false, &[0x0f], &[0xf0]), [0xff]);
        // signed vs unsigned: 0x80 is -128 or 128
        assert_eq!(atomic_apply(AtomicOp::Smax, false, &[0x80], &[0x01]), [0x01]);
        assert_eq!(atomic_apply(AtomicOp::Umax, false, &[0x80], &[0x01]), [0x80]);
        assert_eq!(atomic_apply(AtomicOp::Smin, false, &[0x80], &[0x01]), [0x80]);
        assert_eq!(atomic_apply(AtomicOp::Umin, false, &[0x80], &[0x01]), [0x01]);
        assert_eq!(atomic_apply(AtomicOp::Smin, false, &[0, 0, 0, 0, 0, 0, 0, 0x80], &[1, 0, 0, 0, 0, 0, 0, 0]), [0, 0, 0, 0, 0, 0, 0, 0x80]);
    }

    #[test]
    fn atomic_compare_layout() {
        // L Figure A6.2 / H Example E1-1 on a 64-bit bus: where the compare (C) and swap (S) values sit
        let r = |addr: u64, size: u8, len: u8, burst: u8| Req { addr, size, len, burst, atop: 0x31, ..Default::default() };
        // single beat: window lanes and which half comes first
        let cases = [
            (r(0x00, 1, 0, INCR), (0usize, 1usize), true),
            (r(0x01, 1, 0, WRAP), (0, 1), false),
            (r(0x04, 2, 0, INCR), (4, 7), true),
            (r(0x06, 2, 0, WRAP), (4, 7), false),
            (r(0x00, 3, 0, INCR), (0, 7), true),
            (r(0x04, 3, 0, WRAP), (0, 7), false),
        ];
        for (q, win, first_cmp) in cases {
            assert_eq!(atomic_window(&q, 1, 8), win, "{q:?}");
            assert_eq!(compare_first_is_compare(&q), first_cmp, "{q:?}");
        }
        // two beats of 8 bytes: INCR sends compare first, WRAP (addr 0x08) swap first
        assert!(compare_first_is_compare(&r(0x00, 3, 1, INCR)));
        assert!(!compare_first_is_compare(&r(0x08, 3, 1, WRAP)));
        assert_eq!(beat_addrs(0x08, 3, 2, WRAP), [0x08, 0x00]);
        // read beat counts
        assert_eq!(atomic_read_beats(Atop::Compare, &r(0, 3, 1, INCR)), 1);
        assert_eq!(atomic_read_beats(Atop::Compare, &r(0, 3, 0, INCR)), 1);
        assert_eq!(atomic_value_bytes(Atop::Compare, &r(0, 3, 0, INCR)), 4);
        assert_eq!(atomic_read_beats(Atop::Swap, &Req { size: 3, len: 0, ..Default::default() }), 1);
    }
}
