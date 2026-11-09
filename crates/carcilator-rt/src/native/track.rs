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

/// Do the bytes `lo..hi` of `a` and `b` (two values of one type) differ? (The pieces of a wide
/// output whose readers are woken by byte range, and a whole wide value.)
///
/// A value of 8-byte alignment is compared one aligned limb at a time, the partial first and last
/// limbs masked. Not by vector loads: the cluster has just written the value with limb or vector
/// stores, and a 16-byte (or overlapped tail) load that spans two of them cannot be forwarded from
/// the store buffer on Zen (`ls_bad_status2.stli_other`), it waits for the stores to commit. The
/// aligned limb loads each sit inside one store. Above 16 limbs `bcmp` is the faster compare.
/// For a compile-time range every branch folds away. (The earlier `bcmp` call cost a PLT jump and
/// its own overlapped vector loads; BlackParrot 1x1 `stli_other` 812 M against Verilator's 295 M.)
#[inline(always)]
pub fn ne_range<T>(a: &T, b: &T, lo: usize, hi: usize) -> bool {
    let n = std::mem::size_of::<T>();
    debug_assert!(lo <= hi && hi <= n);
    if std::mem::align_of::<T>() < 8 || n % 8 != 0 || (hi - lo) / 8 > 16 {
        return ne_range_mem(a, b, lo, hi);
    }
    let pa = std::ptr::from_ref(a).cast::<u64>();
    let pb = std::ptr::from_ref(b).cast::<u64>();
    let mut acc = 0u64;
    let mut i = lo / 8;
    while i * 8 < hi {
        // bytes of limb `i` that lie in `lo..hi`
        let from = lo.saturating_sub(i * 8);
        let to = (hi - i * 8).min(8);
        let mask = if to - from == 8 {
            u64::MAX
        } else {
            ((1u64 << ((to - from) * 8)) - 1) << (from * 8)
        };
        // SAFETY: `i * 8 < hi <= n`, both values are valid and 8-aligned for `n` bytes; the
        // volatile loads keep LLVM from merging neighbouring limbs into straddling vector loads.
        let d = unsafe { pa.add(i).read_volatile() ^ pb.add(i).read_volatile() };
        acc |= d & mask;
        i += 1;
    }
    acc != 0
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
/// `bcmp` call the array comparison compiles to (and with its loads aligned: see [`ne_range`]).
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
        #[repr(C, align(8))]
        #[derive(Clone, Copy)]
        struct A8<const N: usize>([u8; N]);
        fn check8<const N: usize>() {
            let a = A8([0x5au8; N]);
            for lo in 0..=N {
                for hi in lo..=N {
                    assert!(!ne_range(&a, &a, lo, hi), "equal N={N} {lo}..{hi}");
                    for i in 0..N {
                        let mut b = a;
                        b.0[i] ^= 0x80;
                        let want = (lo..hi).contains(&i);
                        assert_eq!(ne_range(&a, &b, lo, hi), want, "A8 N={N} {lo}..{hi} byte {i}");
                    }
                }
            }
        }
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
        check8::<8>();
        check8::<48>();
        check8::<56>();
        check8::<64>();
        check8::<136>();
        check8::<160>();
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
