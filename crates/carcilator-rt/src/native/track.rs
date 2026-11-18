// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Change detection over a contiguous block of state bytes.
//!
//! A combinational cluster's cross-cluster outputs are laid out contiguously (generated state
//! struct, `#[repr(C)]`); the cluster copies the block before running and compares it afterwards
//! 16 bytes at a time, instead of one scalar snapshot and compare per output.

/// The `N` bytes starting at `first` (the first field of a block of `N` bytes, no padding).
#[inline(always)]
pub fn snap<T, const N: usize>(first: &T) -> [u8; N] {
    // SAFETY: the generated state struct is `#[repr(C)]` and the block's fields are declared
    // consecutively, sorted by descending size and padded to `N` bytes with an explicit array,
    // so the `N` bytes from the first field are initialised fields of the same struct.
    unsafe { std::ptr::read_unaligned(std::ptr::from_ref(first).cast::<[u8; N]>()) }
}

/// The `N` bytes at byte offset `off` of `p` (a wide value the cluster writes in one small range: only
/// that range is saved at the entry, not the whole `[u64; K]`, whose by-value copy is a libc `memcpy`
/// above 128 bytes). `N` is at most 128 (the caller decides), so the copy is inline loads and stores.
/// v9-widet.
#[inline(always)]
pub fn snap_at<T, const N: usize>(p: &T, off: usize) -> [u8; N] {
    debug_assert!(off + N <= std::mem::size_of::<T>());
    // SAFETY: the generator emits `off + N <= size_of::<T>()` (a range of the value's own bytes), read
    // unaligned as plain bytes.
    unsafe {
        std::ptr::read_unaligned(
            std::ptr::from_ref(p)
                .cast::<u8>()
                .add(off)
                .cast::<[u8; N]>(),
        )
    }
}

/// Do the `N` bytes at byte offset `off` of `p` differ from the saved `o` ([`snap_at`])?
#[inline(always)]
pub fn ne_at<T, const N: usize>(p: &T, off: usize, o: &[u8; N]) -> bool {
    debug_assert!(off + N <= std::mem::size_of::<T>());
    // SAFETY: as for `snap_at`; `o` is `N` bytes.
    unsafe { ne_bytes(std::ptr::from_ref(p).cast::<u8>().add(off), o.as_ptr(), N) }
}

/// Do the bytes `lo..hi` of `a` and `b` (two values of one type) differ? (The pieces of a wide
/// output whose readers are woken by byte range.) Branch-free for a constant range: 16-byte vector
/// loads xor-ed and or-ed (the last one overlapping the previous when the length is not a multiple of
/// 16), 8/4/2/1-byte loads below 16 bytes; libc `bcmp` (a call, 40-50 instructions for 33-64 bytes)
/// is not involved. `CARC_NO_*` switches do not exist for this: the result is exact. v8-widechg.
#[inline(always)]
pub fn ne_range<T>(a: &T, b: &T, lo: usize, hi: usize) -> bool {
    let n = std::mem::size_of::<T>();
    debug_assert!(lo <= hi && hi <= n);
    let len = hi - lo;
    // SAFETY: `a` and `b` are valid for `size_of::<T>()` bytes and every load below lies in
    // `lo..hi`, read unaligned as plain bytes.
    unsafe {
        let pa = std::ptr::from_ref(a).cast::<u8>().add(lo);
        let pb = std::ptr::from_ref(b).cast::<u8>().add(lo);
        ne_bytes(pa, pb, len)
    }
}

/// Bit `i` set when byte `i` of `a` and `b` (two values of one type of 16 to 64 bytes) differ: one
/// vector compare per 16 bytes, the last one overlapping the previous when the size is not a multiple
/// of 16. The pieces of a wide output with several reader sets test the mask instead of comparing
/// byte ranges one by one.
#[inline(always)]
pub fn diff_t<T>(a: &T, b: &T) -> u64 {
    let n = std::mem::size_of::<T>();
    debug_assert!((16..=64).contains(&n));
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__m128i, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8};
        let (pa, pb) = (
            std::ptr::from_ref(a).cast::<u8>(),
            std::ptr::from_ref(b).cast::<u8>(),
        );
        let eq = |j: usize| -> u64 {
            // SAFETY: `j + 16 <= n`, both values are valid for `n` bytes; SSE2 is the x86_64 baseline.
            let e = unsafe {
                _mm_movemask_epi8(_mm_cmpeq_epi8(
                    _mm_loadu_si128(pa.add(j).cast::<__m128i>()),
                    _mm_loadu_si128(pb.add(j).cast::<__m128i>()),
                ))
            } as u32;
            u64::from(!e & 0xffff) << j
        };
        let mut m = 0u64;
        let mut j = 0;
        while j + 16 <= n {
            m |= eq(j);
            j += 16;
        }
        if j < n {
            m |= eq(n - 16);
        }
        m
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        // SAFETY: both values are valid for `n` bytes.
        let (x, y) = unsafe {
            (
                std::slice::from_raw_parts(std::ptr::from_ref(a).cast::<u8>(), n),
                std::slice::from_raw_parts(std::ptr::from_ref(b).cast::<u8>(), n),
            )
        };
        let mut m = 0u64;
        for j in 0..n {
            m |= u64::from(x[j] != y[j]) << j;
        }
        m
    }
}

/// Do the bits of `mask` differ between `a` and `b` (two values of one 16-byte type, the value plane `[u64; 2]` of a
/// narrow four-state variable)? A masked xor of the two 128-bit values. v10-rwake.
#[inline(always)]
pub fn ne_bits<T>(a: &T, b: &T, mask: u128) -> bool {
    debug_assert_eq!(std::mem::size_of::<T>(), 16);
    // SAFETY: `a` and `b` are valid for 16 bytes (the generator emits it for a `[u64; 2]` plane only), read unaligned
    // as plain integers.
    let x = unsafe {
        std::ptr::read_unaligned(std::ptr::from_ref(a).cast::<u128>())
            ^ std::ptr::read_unaligned(std::ptr::from_ref(b).cast::<u128>())
    };
    x & mask != 0
}

/// Do `a` and `b` differ (all their bytes, `ne_range` over the whole value)?
#[inline(always)]
pub fn ne_all<T>(a: &T, b: &T) -> bool {
    ne_range(a, b, 0, std::mem::size_of::<T>())
}

/// Do the `len` bytes at `pa` and `pb` differ?
///
/// # Safety
/// Both pointers are valid for reads of `len` bytes.
#[inline(always)]
unsafe fn ne_bytes(pa: *const u8, pb: *const u8, len: usize) -> bool {
    use std::ptr::read_unaligned as rd;
    // SAFETY: the caller guarantees `len` readable bytes; every offset below is within `0..len`.
    unsafe {
        if len > 128 {
            // a long range: libc's vector compare is shorter than an unrolled SSE2 one. Up to 128 bytes
            // (eight 16-byte chunks, about 35 instructions) the inline compare wins: a `bcmp` call is a
            // PLT jump, a length dispatch with mispredicted branches and 40-50 instructions (v8-bpperf2:
            // Vortex:mini spent 9 % of its cycles and 10 % of its branch misses in libc, mostly 65-80 byte
            // compares of the clocked wrappers and of cluster outputs).
            let x = std::slice::from_raw_parts(pa, len);
            let y = std::slice::from_raw_parts(pb, len);
            return x != y;
        }
        if len >= 16 {
            #[cfg(target_arch = "x86_64")]
            {
                use std::arch::x86_64::{
                    __m128i, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_or_si128,
                    _mm_setzero_si128, _mm_xor_si128,
                };
                let ld = |p: *const u8, i: usize| _mm_loadu_si128(p.add(i).cast::<__m128i>());
                let mut acc = _mm_xor_si128(ld(pa, 0), ld(pb, 0));
                let mut i = 16;
                while i + 16 <= len {
                    acc = _mm_or_si128(acc, _mm_xor_si128(ld(pa, i), ld(pb, i)));
                    i += 16;
                }
                if i < len {
                    let t = len - 16;
                    acc = _mm_or_si128(acc, _mm_xor_si128(ld(pa, t), ld(pb, t)));
                }
                return _mm_movemask_epi8(_mm_cmpeq_epi8(acc, _mm_setzero_si128())) != 0xffff;
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let x = std::slice::from_raw_parts(pa, len);
                let y = std::slice::from_raw_parts(pb, len);
                return x != y;
            }
        }
        if len >= 8 {
            let t = len - 8;
            return (rd(pa.cast::<u64>()) ^ rd(pb.cast::<u64>()))
                | (rd(pa.add(t).cast::<u64>()) ^ rd(pb.add(t).cast::<u64>()))
                != 0;
        }
        if len >= 4 {
            let t = len - 4;
            return (rd(pa.cast::<u32>()) ^ rd(pb.cast::<u32>()))
                | (rd(pa.add(t).cast::<u32>()) ^ rd(pb.add(t).cast::<u32>()))
                != 0;
        }
        if len >= 2 {
            let t = len - 2;
            return (rd(pa.cast::<u16>()) ^ rd(pb.cast::<u16>()))
                | (rd(pa.add(t).cast::<u16>()) ^ rd(pb.add(t).cast::<u16>()))
                != 0;
        }
        len == 1 && *pa != *pb
    }
}

/// Bit `i` set when byte `i` differs between `a` and `b` (`N` is a multiple of 16, at most 64).
#[inline(always)]
pub fn diff<const N: usize>(a: &[u8; N], b: &[u8; N]) -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8};
        let mut m = 0u64;
        let mut j = 0;
        while j < N {
            // SAFETY: `j + 16 <= N`; SSE2 is part of the x86_64 baseline.
            let eq = unsafe {
                let x = _mm_loadu_si128(a.as_ptr().add(j).cast());
                let y = _mm_loadu_si128(b.as_ptr().add(j).cast());
                _mm_movemask_epi8(_mm_cmpeq_epi8(x, y)) as u32
            };
            m |= u64::from(!eq & 0xffff) << j;
            j += 16;
        }
        m
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let mut m = 0u64;
        for j in 0..N {
            m |= u64::from(a[j] != b[j]) << j;
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(C)]
    struct S {
        a: u128,
        b: u64,
        c: u32,
        d: u16,
        e: u8,
        f: [u8; 1],
    }

    #[test]
    fn snap_and_diff_find_the_changed_bytes() {
        let mut s = S {
            a: 1,
            b: 2,
            c: 3,
            d: 4,
            e: 5,
            f: [0],
        };
        let before: [u8; 32] = snap(&s.a);
        assert_eq!(diff(&before, &snap(&s.a)), 0);
        s.c = 0x0100_0000;
        let m = diff(&before, &snap(&s.a));
        // `c` sits at byte 24..28: only its changed bytes are flagged
        assert_eq!(m & !(0xf << 24), 0);
        assert_ne!(m, 0);
        s.e = 9;
        let m = diff(&before, &snap(&s.a));
        assert_ne!(m & (1 << 30), 0);
    }

    #[test]
    fn snap_at_and_ne_at_see_exactly_the_saved_bytes() {
        let mut v: [u64; 64] = std::array::from_fn(|i| (i as u64) * 0x0101_0101_0101_0101);
        let (o3, o40): ([u8; 3], [u8; 40]) = (snap_at(&v, 261), snap_at(&v, 100));
        assert!(!ne_at(&v, 261, &o3) && !ne_at(&v, 100, &o40));
        // a byte outside both ranges changes: neither compare sees it
        v[0] ^= 1;
        v[63] ^= 1 << 56;
        assert!(!ne_at(&v, 261, &o3) && !ne_at(&v, 100, &o40));
        // every byte inside a range changes the compare of that range only
        for k in 0..64 * 8 {
            let mut w = v;
            w[k / 8] ^= 0x10 << (8 * (k % 8));
            assert_eq!(ne_at(&w, 261, &o3), (261..264).contains(&k), "byte {k}");
            assert_eq!(ne_at(&w, 100, &o40), (100..140).contains(&k), "byte {k}");
        }
        // an empty range never differs
        assert!(!ne_at(&v, 7, &snap_at::<_, 0>(&v, 7)));
    }

    #[test]
    fn ne_range_equals_the_slice_compare_for_every_range() {
        const N: usize = 144;
        let a: [u8; N] = std::array::from_fn(|i| (i * 7 + 3) as u8);
        for lo in 0..=N {
            for hi in lo..=N {
                // equal everywhere, then one differing byte at every position
                assert!(!ne_range(&a, &a, lo, hi), "{lo}..{hi} equal");
                for k in 0..N {
                    let mut b = a;
                    b[k] ^= 0x40;
                    assert_eq!(
                        ne_range(&a, &b, lo, hi),
                        (lo..hi).contains(&k),
                        "{lo}..{hi} byte {k}"
                    );
                }
            }
        }
    }

    #[test]
    fn diff_t_flags_exactly_the_differing_bytes() {
        for n in [17usize, 24, 32, 33, 46, 56, 64] {
            // sizes are types: use arrays of u8 through a macro-free dispatch
            fn run<const N: usize>() {
                let a: [u8; N] = std::array::from_fn(|i| (i * 5 + 1) as u8);
                assert_eq!(diff_t(&a, &a), 0);
                for k in 0..N {
                    let mut b = a;
                    b[k] ^= 1;
                    assert_eq!(diff_t(&a, &b), 1u64 << k, "N={N} byte {k}");
                }
            }
            match n {
                17 => run::<17>(),
                24 => run::<24>(),
                32 => run::<32>(),
                33 => run::<33>(),
                46 => run::<46>(),
                56 => run::<56>(),
                _ => run::<64>(),
            }
        }
    }
}
