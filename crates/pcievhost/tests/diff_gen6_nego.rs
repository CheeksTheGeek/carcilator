// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2): `gen6_nego` against the C `gen6_nego.c` (linked through `pcievhost-cref`). Small domains are
//! covered exhaustively; the 32-bit lane mask and widths with deterministic pseudo-random inputs.

mod common;

use common::{is_gen8_rate, Rng};
use pcievhost::gen6_nego::*;
use pcievhost_cref::gen6_nego as c;

#[test]
fn rate_negotiation_and_flit_mode_every_rate_pair() {
    // Every 8-bit rate encoding (including the change-speed / change-auto flag bits and every unknown value) pairwise.
    for a in 0..=0xFFi32 {
        for b in 0..=0xFFi32 {
            if is_gen8_rate(a) || is_gen8_rate(b) {
                continue; // Gen8 exists only in the Rust model
            }
            let want = unsafe { c::Gen6NegotiateRate(a, b) };
            assert_eq!(gen6_negotiate_rate(a, b), want, "a={a:#x} b={b:#x}");
        }
    }
    // Beyond the mask, and random 32-bit values.
    let mut r = Rng::new(0x6e90_0001);
    for _ in 0..20_000 {
        let (a, b) = (r.i32(), r.i32());
        if is_gen8_rate(a) || is_gen8_rate(b) {
            continue;
        }
        assert_eq!(gen6_negotiate_rate(a, b), unsafe { c::Gen6NegotiateRate(a, b) }, "a={a:#x} b={b:#x}");
    }
    for a in -4..=0x2FFi32 {
        if is_gen8_rate(a) {
            continue;
        }
        assert_eq!(gen6_is_flit_mode(a), unsafe { c::Gen6IsFlitMode(a) }, "a={a:#x}");
        assert_eq!(gen6_rate_downshift(a), unsafe { c::Gen6RateDownshift(a) }, "a={a:#x}");
    }
    for _ in 0..20_000 {
        let a = r.i32();
        if is_gen8_rate(a) {
            continue;
        }
        assert_eq!(gen6_is_flit_mode(a), unsafe { c::Gen6IsFlitMode(a) }, "a={a:#x}");
        assert_eq!(gen6_rate_downshift(a), unsafe { c::Gen6RateDownshift(a) }, "a={a:#x}");
    }
}

#[test]
fn lane_reverse_map_and_deskew() {
    for width in -3..=40 {
        for logical in -3..=40 {
            assert_eq!(gen6_lane_reverse_map(logical, width), unsafe { c::Gen6LaneReverseMap(logical, width) }, "l={logical} w={width}");
        }
    }
    let mut r = Rng::new(0x6e90_0002);
    for _ in 0..10_000 {
        // Kept within +-2^29 so the C expression `width - 1 - logical` stays free of signed overflow (UB in C).
        let (logical, width) = (r.i32() >> 2, r.i32() >> 2);
        assert_eq!(gen6_lane_reverse_map(logical, width), unsafe { c::Gen6LaneReverseMap(logical, width) });
    }
    for width in 0..=16 {
        for reversed in [0, 1, 2, -1] {
            for _ in 0..200 {
                let mut inp = [0u8; 16];
                for b in inp.iter_mut() {
                    *b = r.byte();
                }
                // Both outputs start from the same garbage, so bytes the function must not touch are compared too.
                let mut garbage = [0u8; 16];
                for b in garbage.iter_mut() {
                    *b = r.byte();
                }
                let (mut out_r, mut out_c) = (garbage, garbage);
                gen6_lane_deskew(&inp, &mut out_r, width, reversed);
                unsafe { c::Gen6LaneDeskew(inp.as_ptr(), out_c.as_mut_ptr(), width, reversed) };
                assert_eq!(out_r, out_c, "width={width} reversed={reversed}");
            }
        }
    }
}

#[test]
fn best_width_and_degrade() {
    let mut r = Rng::new(0x6e90_0003);
    let mut masks: Vec<u32> = Vec::new();
    // Every contiguous-run shape, with and without a hole just past the run.
    for k in 0..=32u32 {
        let run = if k == 32 { u32::MAX } else { (1u32 << k) - 1 };
        masks.push(run);
        for bit in 0..32 {
            masks.push(run ^ (1u32 << bit));
        }
    }
    for _ in 0..20_000 {
        let m = r.u32();
        masks.push(m);
        masks.push(m | 0xFFFF);
        masks.push(m & !1);
    }
    for &m in &masks {
        for desired in [-1, 0, 1, 2, 3, 4, 5, 7, 8, 11, 12, 13, 15, 16, 17, 32, 33, 1000] {
            let want = unsafe { c::Gen6BestWidth(m, desired) };
            assert_eq!(gen6_best_width(m, desired), want, "mask={m:#x} desired={desired}");
        }
    }
    let rates = [0x02, 0x06, 0x0E, 0x1E, 0x3E, 0x2F, 0x3F, 0x00, 0x0A, 0xC2, 0x86, 0x42];
    for &m in masks.iter().take(4000) {
        for desired_w in [0, 1, 4, 16, 20] {
            for &tsr in &rates {
                for sustainable in [0, 1, 7] {
                    let cw = unsafe { c::Gen6Degrade(c::Gen6LinkConfig_t { width: desired_w, tsRate: tsr }, m, sustainable) };
                    let rw = gen6_degrade(Gen6LinkConfig { width: desired_w, ts_rate: tsr }, m, sustainable);
                    assert_eq!((rw.width, rw.ts_rate), (cw.width, cw.tsRate), "mask={m:#x} w={desired_w} rate={tsr:#x} s={sustainable}");
                }
            }
        }
    }
}

#[test]
fn alt_proto_negotiation_every_bitmap_pair() {
    for a in 0..=0xFFu8 {
        assert_eq!(gen6_cxl_enabled(a), unsafe { c::Gen6CxlEnabled(a) }, "a={a:#x}");
        for b in 0..=0xFFu8 {
            assert_eq!(gen6_alt_proto_negotiate(a, b), unsafe { c::Gen6AltProtoNegotiate(a, b) }, "a={a:#x} b={b:#x}");
        }
    }
}
