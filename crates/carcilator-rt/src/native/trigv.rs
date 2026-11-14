// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Vector sampling of the edge triggers of a dense round (lane v9-trig).
//!
//! The sources of the one-bit two-plane triggers (their value planes `qv`, unknown planes `qx`) and the previous
//! samples `tp` are laid out as three contiguous byte runs in the generated state struct. A chunk with no unknown
//! bit in any of its sources samples 16 triggers at a time: a trigger with edge value `v` (1 posedge, 0 negedge) fires when
//! its value bit is `v` and its previous sample is not `v` (the four-state edge terms of LRM 9.4.2 table 9-2 for a
//! known sample), and its previous sample becomes the value bit.

/// Is bit 0 of any of the 16 bytes at `qx` set (an unknown plane with an unknown bit 0)?
///
/// # Safety
/// `qx` is valid for reads of 16 bytes.
#[inline(always)]
pub unsafe fn x16(qx: *const u8) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_movemask_epi8, _mm_slli_epi16};
        // SAFETY: as documented; SSE2 is the x86_64 baseline.
        unsafe {
            // bit 0 of every byte, moved to bit 7 of its byte
            _mm_movemask_epi8(_mm_slli_epi16(_mm_loadu_si128(qx.cast::<__m128i>()), 7)) != 0
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (0..16).any(|j| unsafe { *qx.add(j) } & 1 != 0)
    }
}

/// Sample 16 triggers: `qv` their value planes, `tp` their previous samples (updated to the value bit), `pol` their edge
/// values (1 posedge, 0 negedge). Bit `j` of the result is set when trigger `j` fires.
///
/// # Safety
/// `qv`, `tp` and `pol` are valid for 16 bytes (`tp` for writes) and no source byte has an unknown bit 0 (`x16` was
/// false).
#[inline(always)]
pub unsafe fn sample16(qv: *const u8, tp: *mut u8, pol: *const u8) -> u16 {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{
            __m128i, _mm_and_si128, _mm_andnot_si128, _mm_cmpeq_epi8, _mm_loadu_si128,
            _mm_movemask_epi8, _mm_set1_epi8, _mm_storeu_si128,
        };
        // SAFETY: as documented.
        unsafe {
            let c = _mm_and_si128(_mm_loadu_si128(qv.cast::<__m128i>()), _mm_set1_epi8(1));
            let p = _mm_loadu_si128(tp.cast::<__m128i>());
            let v = _mm_loadu_si128(pol.cast::<__m128i>());
            let fire = _mm_andnot_si128(_mm_cmpeq_epi8(p, v), _mm_cmpeq_epi8(c, v));
            _mm_storeu_si128(tp.cast::<__m128i>(), c);
            _mm_movemask_epi8(fire) as u16
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let mut m = 0u16;
        for j in 0..16 {
            // SAFETY: `j < 16`.
            let (c, p, v) = unsafe { (*qv.add(j) & 1, *tp.add(j), *pol.add(j)) };
            unsafe { *tp.add(j) = c };
            m |= u16::from(c == v && p != v) << j;
        }
        m
    }
}

/// Has any of the 16 triggers selected by `mask` (0xFF bytes) moved since its sample: is the four-state code of its source
/// (`qv` bit 0, `qx` bit 0 above it) different from the previous sample `tp`?
///
/// # Safety
/// `qv`, `qx`, `tp` and `mask` are valid for 16 bytes.
#[inline(always)]
pub unsafe fn moved16(qv: *const u8, qx: *const u8, tp: *const u8, mask: *const u8) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{
            __m128i, _mm_and_si128, _mm_andnot_si128, _mm_cmpeq_epi8, _mm_loadu_si128,
            _mm_movemask_epi8, _mm_or_si128, _mm_set1_epi8, _mm_slli_epi16,
        };
        // SAFETY: as documented.
        unsafe {
            let one = _mm_set1_epi8(1);
            let v = _mm_and_si128(_mm_loadu_si128(qv.cast::<__m128i>()), one);
            let x = _mm_and_si128(_mm_loadu_si128(qx.cast::<__m128i>()), one);
            let c = _mm_or_si128(v, _mm_slli_epi16(x, 1));
            let p = _mm_loadu_si128(tp.cast::<__m128i>());
            let m = _mm_loadu_si128(mask.cast::<__m128i>());
            _mm_movemask_epi8(_mm_andnot_si128(_mm_cmpeq_epi8(c, p), m)) != 0
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (0..16).any(|j| unsafe {
            *mask.add(j) != 0 && ((*qv.add(j) & 1) | ((*qx.add(j) & 1) << 1)) != *tp.add(j)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(s: &mut u64) -> u8 {
        *s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*s >> 33) as u8
    }

    /// The vector bodies equal the byte-at-a-time definitions on random inputs (value planes with junk above bit 0,
    /// previous samples 0..=3, edge values 0 and 1).
    #[test]
    fn the_vector_bodies_equal_the_scalar_definitions() {
        let mut seed = 7u64;
        for round in 0..2000 {
            let mut qv = [0u8; 16];
            let mut qx = [0u8; 16];
            let mut tp = [0u8; 16];
            let mut pol = [0u8; 16];
            let mut mask = [0u8; 16];
            for j in 0..16 {
                qv[j] = next(&mut seed);
                // mostly known, sometimes an unknown bit 0 or junk above it
                qx[j] = if round % 3 == 0 {
                    next(&mut seed) & 0xfe
                } else {
                    next(&mut seed) & u8::from(next(&mut seed) & 15 == 0)
                };
                tp[j] = next(&mut seed) & 3;
                pol[j] = next(&mut seed) & 1;
                mask[j] = if next(&mut seed) & 1 == 0 { 0xff } else { 0 };
            }
            let any_x = qx.iter().any(|x| x & 1 != 0);
            assert_eq!(unsafe { x16(qx.as_ptr()) }, any_x);
            let mut want = 0u16;
            let mut want_tp = tp;
            for j in 0..16 {
                let c = qv[j] & 1;
                want |= u16::from(c == pol[j] && tp[j] != pol[j]) << j;
                want_tp[j] = c;
            }
            let mut got_tp = tp;
            let got = unsafe { sample16(qv.as_ptr(), got_tp.as_mut_ptr(), pol.as_ptr()) };
            assert_eq!(got, want);
            assert_eq!(got_tp, want_tp);
            let moved =
                (0..16).any(|j| mask[j] != 0 && ((qv[j] & 1) | ((qx[j] & 1) << 1)) != tp[j]);
            assert_eq!(
                unsafe { moved16(qv.as_ptr(), qx.as_ptr(), tp.as_ptr(), mask.as_ptr()) },
                moved
            );
        }
    }
}
