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

/// Do the `n` bytes at `pa` and `pb` differ? Inline for `n <= 128` (a few 16-byte vector loads
/// with the differences ORed together, the tail loaded overlapped), `bcmp` above that. For a
/// compile-time `n` every branch folds away. `bcmp` itself costs a PLT call, an indirect branch
/// and its own size dispatch per compare, which on a design with thousands of wide cluster outputs
/// was a fifth of the instructions.
///
/// # Safety
/// `pa` and `pb` are valid for reads of `n` bytes.
#[inline(always)]
unsafe fn ne_span(pa: *const u8, pb: *const u8, n: usize) -> bool {
    use std::ptr::read_unaligned as rd;
    // SAFETY: every load below stays inside `0..n` of both pointers (the tail loads end at `n`).
    unsafe {
        if n > 128 {
            return std::slice::from_raw_parts(pa, n) != std::slice::from_raw_parts(pb, n);
        }
        if n >= 16 {
            #[cfg(target_arch = "x86_64")]
            {
                use std::arch::x86_64::{
                    __m128i, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_or_si128,
                    _mm_setzero_si128, _mm_xor_si128,
                };
                let mut acc = _mm_setzero_si128();
                let mut j = 0;
                while j + 16 <= n {
                    let x = _mm_loadu_si128(pa.add(j).cast::<__m128i>());
                    let y = _mm_loadu_si128(pb.add(j).cast::<__m128i>());
                    acc = _mm_or_si128(acc, _mm_xor_si128(x, y));
                    j += 16;
                }
                if j < n {
                    let x = _mm_loadu_si128(pa.add(n - 16).cast::<__m128i>());
                    let y = _mm_loadu_si128(pb.add(n - 16).cast::<__m128i>());
                    acc = _mm_or_si128(acc, _mm_xor_si128(x, y));
                }
                return _mm_movemask_epi8(_mm_cmpeq_epi8(acc, _mm_setzero_si128())) != 0xffff;
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let mut acc = 0u64;
                let mut j = 0;
                while j + 8 <= n {
                    acc |= rd::<u64>(pa.add(j).cast()) ^ rd::<u64>(pb.add(j).cast());
                    j += 8;
                }
                if j < n {
                    acc |= rd::<u64>(pa.add(n - 8).cast()) ^ rd::<u64>(pb.add(n - 8).cast());
                }
                return acc != 0;
            }
        }
        if n >= 8 {
            let x = rd::<u64>(pa.cast()) ^ rd::<u64>(pb.cast());
            let y = rd::<u64>(pa.add(n - 8).cast()) ^ rd::<u64>(pb.add(n - 8).cast());
            return (x | y) != 0;
        }
        if n >= 4 {
            let x = rd::<u32>(pa.cast()) ^ rd::<u32>(pb.cast());
            let y = rd::<u32>(pa.add(n - 4).cast()) ^ rd::<u32>(pb.add(n - 4).cast());
            return (x | y) != 0;
        }
        if n >= 2 {
            let x = rd::<u16>(pa.cast()) ^ rd::<u16>(pb.cast());
            let y = rd::<u16>(pa.add(n - 2).cast()) ^ rd::<u16>(pb.add(n - 2).cast());
            return (x | y) != 0;
        }
        n == 1 && *pa != *pb
    }
}

/// Do the bytes `lo..hi` of `a` and `b` (two values of one type) differ? (The pieces of a wide
/// output whose readers are woken by byte range.)
#[inline(always)]
pub fn ne_range<T>(a: &T, b: &T, lo: usize, hi: usize) -> bool {
    let n = std::mem::size_of::<T>();
    debug_assert!(lo <= hi && hi <= n);
    // SAFETY: `a` and `b` are valid for `size_of::<T>()` bytes, read as plain bytes.
    unsafe {
        ne_span(
            std::ptr::from_ref(a).cast::<u8>().add(lo),
            std::ptr::from_ref(b).cast::<u8>().add(lo),
            hi - lo,
        )
    }
}

/// The previous `ne_range` (`slice != slice`, a `bcmp` call): `CARC_NO_WIDE_CMP=1`.
#[inline(always)]
pub fn ne_range_mem<T>(a: &T, b: &T, lo: usize, hi: usize) -> bool {
    let n = std::mem::size_of::<T>();
    debug_assert!(lo <= hi && hi <= n);
    // SAFETY: `a` and `b` are valid for `size_of::<T>()` bytes, read as plain bytes.
    unsafe {
        let x = std::slice::from_raw_parts(std::ptr::from_ref(a).cast::<u8>(), n);
        let y = std::slice::from_raw_parts(std::ptr::from_ref(b).cast::<u8>(), n);
        x[lo..hi] != y[lo..hi]
    }
}

/// `a != b` for a wide value kept as an array of limbs (no padding, plain integers), without the
/// `bcmp` call the array comparison compiles to.
#[inline(always)]
pub fn ne_wide<T>(a: &T, b: &T) -> bool {
    ne_range(a, b, 0, std::mem::size_of::<T>())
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
    fn ne_range_and_ne_wide_agree_with_slice_compare() {
        // every length 0..=140 at every offset class, a difference at each byte in turn
        fn check<const N: usize>() {
            let a = [0x5au8; N];
            for lo in 0..=N.min(20) {
                for hi in lo..=N {
                    assert!(!ne_range(&a, &a, lo, hi), "equal N={N} {lo}..{hi}");
                    for i in 0..N {
                        let mut b = a;
                        b[i] ^= 0x80;
                        let want = (lo..hi).contains(&i);
                        assert_eq!(ne_range(&a, &b, lo, hi), want, "N={N} {lo}..{hi} byte {i}");
                        assert_eq!(ne_range_mem(&a, &b, lo, hi), want);
                    }
                }
            }
            let mut b = a;
            if N > 0 {
                b[N - 1] = 0;
                assert!(ne_wide(&a, &b));
                assert!(!ne_wide(&a, &a));
            }
        }
        check::<1>();
        check::<7>();
        check::<9>();
        check::<16>();
        check::<17>();
        check::<31>();
        check::<56>();
        check::<64>();
        check::<82>();
        check::<129>();
        check::<140>();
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
}
