// SPDX-License-Identifier: GPL-3.0-or-later
//! G1 port of `test/kat/test_tlp_prefix.c`: TLP Prefix skip + Malformed detection (spec 2.2.10.1 p.199). Buffers are `u16`
//! (one wire byte per element), matching `PktData_t`.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rep;
use pcievhost::tlp_prefix::*;

/// Build a 1DW header element block from a Fmt+Type first byte.
fn put_dw(p: &mut [u16], b0: u16) {
    p[0] = b0;
    p[1] = 0;
    p[2] = 0;
    p[3] = 0;
}

const LOCAL_PFX: u16 = TLP_PREFIX_FMT << 5; // Fmt=100b, Type[4]=0
const EE_PFX: u16 = (TLP_PREFIX_FMT << 5) | 0x10; // Fmt=100b, Type[4]=1
const MWR32: u16 = 0x40; // a normal header (Fmt!=100b)

#[test]
fn kat_tlp_prefix() {
    let mut r = Rep::new();
    let mut buf = [0u16; 64];
    let mut npfx = 0;

    println!("=== TLP Prefix skip + Malformed (spec 2.2.10.1 p.199) ===");

    // 1. No prefix: unchanged, npfx=0, not malformed, header intact.
    buf.fill(0);
    put_dw(&mut buf, MWR32);
    r.report(
        "no prefix -> npfx 0, not malformed, header at [0]",
        tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 0 && npfx == 0 && buf[0] == MWR32,
    );

    // 2. One Local prefix then a header.
    buf.fill(0);
    put_dw(&mut buf, LOCAL_PFX);
    put_dw(&mut buf[4..], MWR32);
    r.report(
        "1 Local prefix + header -> skipped, MWR32 now at [0]",
        tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 0 && npfx == 1 && buf[0] == MWR32,
    );

    // 3. Two Local prefixes then a header.
    buf.fill(0);
    put_dw(&mut buf, LOCAL_PFX);
    put_dw(&mut buf[4..], LOCAL_PFX);
    put_dw(&mut buf[8..], MWR32);
    r.report(
        "2 Local prefixes + header -> npfx 2, MWR32 at [0]",
        tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 0 && npfx == 2 && buf[0] == MWR32,
    );

    // 4. Local then End-End then header: legal order.
    buf.fill(0);
    put_dw(&mut buf, LOCAL_PFX);
    put_dw(&mut buf[4..], EE_PFX);
    put_dw(&mut buf[8..], MWR32);
    r.report(
        "Local before End-End + header -> legal, npfx 2",
        tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 0 && npfx == 2 && buf[0] == MWR32,
    );

    // 5. MALFORMED: Local AFTER End-End (ordering rule).
    buf.fill(0);
    put_dw(&mut buf, EE_PFX);
    put_dw(&mut buf[4..], LOCAL_PFX);
    put_dw(&mut buf[8..], MWR32);
    r.report("MALFORMED: Local after End-End -> rc 1", tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 1);

    // 6. MALFORMED: prefix with no underlying header (prefix then END).
    buf.fill(0);
    put_dw(&mut buf, LOCAL_PFX);
    buf[4] = TLP_PREFIX_END_CODE;
    r.report("MALFORMED: prefix then END (no header) -> rc 1", tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 1);

    // 7. MALFORMED: unbounded prefix run (all prefixes).
    buf.fill(0);
    for i in 0..16 {
        put_dw(&mut buf[i * 4..], LOCAL_PFX);
    }
    r.report("MALFORMED: unbounded prefix run -> rc 1", tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 1);

    // 8. Non-vacuity: a legal prefixed TLP is NOT flagged malformed.
    buf.fill(0);
    put_dw(&mut buf, LOCAL_PFX);
    put_dw(&mut buf[4..], MWR32);
    r.report("non-vacuity: legal 1-prefix TLP is NOT malformed", tlp_prefix_skip(&mut buf, 64, Some(&mut npfx)) == 0);

    let passes = r.lines.iter().filter(|l| l.starts_with("[PASS]")).count();
    let fails = r.lines.len() - passes;
    println!("\nSUMMARY: {} ({} passed, {} failed)", if fails != 0 { "FAIL" } else { "PASS" }, passes, fails);
    r.finish();
}
