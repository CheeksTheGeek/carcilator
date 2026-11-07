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
/// output whose readers are woken by byte range.)
#[inline(always)]
pub fn ne_range<T>(a: &T, b: &T, lo: usize, hi: usize) -> bool {
    let n = std::mem::size_of::<T>();
    debug_assert!(lo <= hi && hi <= n);
    // SAFETY: `a` and `b` are valid for `size_of::<T>()` bytes, read as plain bytes.
    unsafe {
        let x = std::slice::from_raw_parts(std::ptr::from_ref(a).cast::<u8>(), n);
        let y = std::slice::from_raw_parts(std::ptr::from_ref(b).cast::<u8>(), n);
        x[lo..hi] != y[lo..hi]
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
}
