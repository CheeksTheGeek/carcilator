// SPDX-License-Identifier: GPL-3.0-or-later
//! C: tlp_prefix.h (TLP Prefix skip + Malformed detection, spec 2.2.10.1 p.199; header-only in C). Port: group A2.
//!
//! In Non-Flit Mode, Fmt[2:0] = 100b in the first TLP header byte marks a 1DW TLP Prefix; Type[4] selects Local (0b) vs
//! End-End (1b). The skip removes prefixes in place so the underlying header lands at index 0, enforcing the two Malformed
//! rules: a prefix must have an underlying header, and all Local prefixes precede any End-End prefixes. The model stores
//! each wire byte as one 16-bit element (so control K-codes above 255 fit); a 1DW prefix is therefore 4 elements.

/// Fmt[2:0] = 100b marks a TLP Prefix.
pub const TLP_PREFIX_FMT: u16 = 0x4;
/// Bound on a prefix run.
pub const TLP_PREFIX_MAX_DW: i32 = 8;
/// 1 DW = 4 byte-elements.
pub const TLP_PREFIX_DW_ELEMS: usize = 4;
/// END (K29.7).
pub const TLP_PREFIX_END_CODE: u16 = 0x1fd;
/// `PKT_TERMINATION`.
pub const TLP_PREFIX_TERM_CODE: u16 = 0xffff;

// C: tlp_prefix.h:TlpPrefixSkip
/// Skip TLP Prefixes at `hdr[0..]` (one byte per element), in place. `maxelems` is the number of readable elements (at least 4
/// whenever a prefix is present). `npfx` (C: may be NULL) receives the prefixes skipped. Returns 0 if the (possibly
/// prefixed) TLP is well-formed, 1 if Malformed.
pub fn tlp_prefix_skip(hdr: &mut [u16], maxelems: i32, mut npfx: Option<&mut i32>) -> i32 {
    let mut seen_ee = false;
    let mut n = 0;

    while ((hdr[0] >> 5) & 0x7) == TLP_PREFIX_FMT {
        let is_ee = ((hdr[0] >> 4) & 0x1) != 0;
        if !is_ee && seen_ee {
            if let Some(p) = npfx.as_deref_mut() {
                *p = n;
            }
            return 1; // Local after End-End
        }
        if is_ee {
            seen_ee = true;
        }
        n += 1;
        if n > TLP_PREFIX_MAX_DW {
            if let Some(p) = npfx.as_deref_mut() {
                *p = n;
            }
            return 1;
        }
        hdr.copy_within(TLP_PREFIX_DW_ELEMS..maxelems as usize, 0);
    }

    if let Some(p) = npfx {
        *p = n;
    }

    // A prefix must have an underlying header: after stripping, the element must not be another prefix indicator, END, or TERM.
    if n > 0
        && (((hdr[0] >> 5) & 0x7) == TLP_PREFIX_FMT || hdr[0] == TLP_PREFIX_END_CODE || hdr[0] == TLP_PREFIX_TERM_CODE)
    {
        return 1;
    }

    0
}
