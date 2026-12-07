// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2): `ltssm_rate` (and the `pci_express.h` rate helpers it hosts) against the C header-only functions,
//! through the `c/shims.c` wrappers.

mod common;

use common::{is_gen8_rate, Rng};
use pcievhost::ltssm_rate::*;
use pcievhost_cref::ltssm_rate as c;

const ALL_GENS: [PcieGen; 7] = [PcieGen::Gen1, PcieGen::Gen2, PcieGen::Gen3, PcieGen::Gen4, PcieGen::Gen5, PcieGen::Gen6, PcieGen::Gen7];

#[test]
fn generation_maps_every_value() {
    for g in ALL_GENS {
        assert_eq!(gen_to_ts_rate(g), unsafe { c::cref_GenToTsRate(g as i32) }, "gen {g:?}");
    }
    // TsRateToGen: every value of a 10-bit window (flag bits and unknown encodings), then random 32-bit values.
    for rate in -2..=0x3FFi32 {
        if is_gen8_rate(rate) {
            continue; // Gen8 exists only in the Rust model; C decodes 0x37 as Gen1
        }
        assert_eq!(ts_rate_to_gen(rate) as i32, unsafe { c::cref_TsRateToGen(rate) }, "rate {rate:#x}");
        assert_eq!(is_gen6_plus(rate) as i32, unsafe { c::cref_IsGen6Plus(rate) }, "rate {rate:#x}");
    }
    let mut r = Rng::new(0x1755_0001);
    for _ in 0..50_000 {
        let rate = r.i32();
        if is_gen8_rate(rate) {
            continue;
        }
        assert_eq!(ts_rate_to_gen(rate) as i32, unsafe { c::cref_TsRateToGen(rate) }, "rate {rate:#x}");
        assert_eq!(is_gen6_plus(rate) as i32, unsafe { c::cref_IsGen6Plus(rate) }, "rate {rate:#x}");
    }
}

#[test]
fn rate_symbol_and_negotiation() {
    let mut r = Rng::new(0x1755_0002);
    for g in -2..=0x1FFi32 {
        for cs in [0, 1, 2, -1] {
            for ca in [0, 1, 5, -7] {
                assert_eq!(ts_rate_symbol(g, cs, ca), unsafe { c::cref_TsRateSymbol(g, cs, ca) }, "g={g:#x} cs={cs} ca={ca}");
            }
        }
    }
    for _ in 0..20_000 {
        let (g, cs, ca) = (r.i32(), r.i32(), r.i32());
        assert_eq!(ts_rate_symbol(g, cs, ca), unsafe { c::cref_TsRateSymbol(g, cs, ca) });
    }
    // Every pair of 9-bit encodings.
    for a in 0..=0x1FFi32 {
        for b in 0..=0x1FFi32 {
            if is_gen8_rate(a) || is_gen8_rate(b) {
                continue;
            }
            assert_eq!(negotiate_rate(a, b), unsafe { c::cref_NegotiateRate(a, b) }, "a={a:#x} b={b:#x}");
        }
    }
}

fn to_c(p: &TsEqPayload) -> c::TsEqPayload_t {
    c::TsEqPayload_t {
        preset: p.preset,
        coeff_cm1: p.coeff_cm1,
        coeff_c0: p.coeff_c0,
        coeff_cp1: p.coeff_cp1,
        fs: p.fs,
        lf: p.lf,
        eq_phase: p.eq_phase,
        precode: p.precode,
    }
}

fn from_c(p: &c::TsEqPayload_t) -> TsEqPayload {
    TsEqPayload {
        preset: p.preset,
        coeff_cm1: p.coeff_cm1,
        coeff_c0: p.coeff_c0,
        coeff_cp1: p.coeff_cp1,
        fs: p.fs,
        lf: p.lf,
        eq_phase: p.eq_phase,
        precode: p.precode,
    }
}

fn random_payload(r: &mut Rng) -> TsEqPayload {
    // Half in-range, half full-range (negative and oversized values exercise the masks).
    let wide = r.chance(1, 2);
    let f = |r: &mut Rng, hi: i32| if wide { r.i32() } else { r.range(0, hi) };
    TsEqPayload {
        preset: f(r, 16),
        coeff_cm1: f(r, 64),
        coeff_c0: f(r, 64),
        coeff_cp1: f(r, 64),
        fs: f(r, 64),
        lf: f(r, 64),
        eq_phase: f(r, 4),
        precode: if r.chance(1, 2) { r.range(0, 2) } else { r.i32() },
    }
}

#[test]
fn eq_payload_pack_unpack_and_symbol_value() {
    let mut r = Rng::new(0x1755_0003);
    for _ in 0..50_000 {
        let p = random_payload(&mut r);
        let cp = to_c(&p);

        // Pack into identical garbage: untouched symbols must stay untouched in both.
        let mut garbage = [0u8; 16];
        for b in garbage.iter_mut() {
            *b = r.byte();
        }
        let (mut sr, mut sc) = (garbage, garbage);
        ts_eq_pack(&p, &mut sr);
        unsafe { c::cref_TsEqPack(&cp, sc.as_mut_ptr()) };
        assert_eq!(sr, sc, "pack {p:?}");

        // Per-symbol accessor, in and well out of the 7..13 window.
        for idx in -2..=20 {
            assert_eq!(ts_eq_symbol_value(&p, idx), unsafe { c::cref_TsEqSymbolValue(&cp, idx) }, "idx {idx} {p:?}");
        }

        // Unpack arbitrary bytes into identically pre-filled structs.
        let mut raw = [0u8; 16];
        for b in raw.iter_mut() {
            *b = r.byte();
        }
        let mut ur = random_payload(&mut r);
        let mut uc = to_c(&ur);
        ts_eq_unpack(&raw, &mut ur);
        unsafe { c::cref_TsEqUnpack(raw.as_ptr(), &mut uc) };
        assert_eq!(ur, from_c(&uc), "unpack {raw:?}");
    }
    // Every byte value in the phase symbol (precode bit and phase mask), exhaustively.
    for v in 0..=255u8 {
        let mut raw = [0u8; 16];
        raw[TS_EQ_SYM_PHASE as usize] = v;
        let mut ur = TsEqPayload::default();
        let mut uc = c::TsEqPayload_t::default();
        ts_eq_unpack(&raw, &mut ur);
        unsafe { c::cref_TsEqUnpack(raw.as_ptr(), &mut uc) };
        assert_eq!(ur, from_c(&uc), "phase byte {v:#x}");
    }
}
