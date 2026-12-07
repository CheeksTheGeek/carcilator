// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_ltssm_logic.c`: the pure Gen3+ LTSSM rate/EQ logic (Gate G4). Same vectors, same expected values.

use pcievhost::ltssm_rate::*;

/// Test 1: GenToTsRate/TsRateToGen round-trip + exact Gen1/Gen2 wire values.
#[test]
fn test1_rate_roundtrip_and_gen1_gen2_wire_values() {
    let gens = [PcieGen::Gen1, PcieGen::Gen2, PcieGen::Gen3, PcieGen::Gen4, PcieGen::Gen5];

    for &g in &gens {
        let rate = gen_to_ts_rate(g);
        assert_eq!(ts_rate_to_gen(rate), g);
        // Round-trip must survive change-speed/auto flag bits being set.
        assert_eq!(ts_rate_to_gen(rate | TS_DATA_RATE_CHANGE_SPEED | TS_DATA_RATE_CHANGE_AUTO), g);
    }

    // Exact wire values required for byte-identical Gen1/Gen2 behaviour.
    assert_eq!(gen_to_ts_rate(PcieGen::Gen1), 0x02);
    assert_eq!(gen_to_ts_rate(PcieGen::Gen2), 0x06);
    assert_eq!(gen_to_ts_rate(PcieGen::Gen3), 0x0E); // spec Table 4-25
    assert_eq!(gen_to_ts_rate(PcieGen::Gen4), 0x1E);
    assert_eq!(gen_to_ts_rate(PcieGen::Gen5), 0x3E);
}

/// Test 2: NegotiateRate() commits min(local, remote).
#[test]
fn test2_negotiate_rate_commits_min() {
    let cases: [(i32, i32, i32); 7] = [
        (TS_DATA_RATE_GEN5, TS_DATA_RATE_GEN3, TS_DATA_RATE_GEN3), // local fast, remote slower
        (TS_DATA_RATE_GEN2, TS_DATA_RATE_GEN5, TS_DATA_RATE_GEN2), // local slow, remote faster
        (TS_DATA_RATE_GEN1, TS_DATA_RATE_GEN1, TS_DATA_RATE_GEN1), // both Gen1 (default link)
        (TS_DATA_RATE_GEN2, TS_DATA_RATE_GEN2, TS_DATA_RATE_GEN2), // both Gen2
        (TS_DATA_RATE_GEN5, TS_DATA_RATE_GEN5, TS_DATA_RATE_GEN5), // both Gen5
        (TS_DATA_RATE_GEN4, TS_DATA_RATE_GEN3, TS_DATA_RATE_GEN3),
        (TS_DATA_RATE_GEN3, TS_DATA_RATE_GEN1, TS_DATA_RATE_GEN1), // fall back to Gen1
    ];

    for &(local, remote, expect) in &cases {
        assert_eq!(negotiate_rate(local, remote), expect);
        // Commutative: order of local/remote must not matter.
        assert_eq!(negotiate_rate(remote, local), expect);
        // Flag bits on the inputs must be ignored.
        assert_eq!(negotiate_rate(local | TS_DATA_RATE_CHANGE_SPEED, remote | TS_DATA_RATE_CHANGE_AUTO), expect);
    }
}

/// Test 3a: EQ payload pack -> unpack round-trip across the field ranges.
#[test]
fn test3a_eq_payload_pack_parse_roundtrip() {
    for preset in 0..=15 {
        for phase in 0..=3 {
            // Sweep a representative spread of 6-bit coefficient/FS/LF values.
            for &v in &[0, 1, 21, 42, 63] {
                let inp = TsEqPayload {
                    preset,
                    coeff_cm1: v,
                    coeff_c0: (v + 7) & TS_EQ_COEFF_MASK,
                    coeff_cp1: (v + 13) & TS_EQ_COEFF_MASK,
                    fs: (v + 31) & TS_EQ_COEFF_MASK,
                    lf: (v + 5) & TS_EQ_COEFF_MASK,
                    eq_phase: phase,
                    ..Default::default()
                };
                let mut out = TsEqPayload::default();
                let mut sym = [0xffu8; 16];

                ts_eq_pack(&inp, &mut sym);
                ts_eq_unpack(&sym, &mut out);

                assert_eq!(out.preset, inp.preset);
                assert_eq!(out.coeff_cm1, inp.coeff_cm1);
                assert_eq!(out.coeff_c0, inp.coeff_c0);
                assert_eq!(out.coeff_cp1, inp.coeff_cp1);
                assert_eq!(out.fs, inp.fs);
                assert_eq!(out.lf, inp.lf);
                assert_eq!(out.eq_phase, inp.eq_phase);

                // Per-symbol accessor must agree with the packed buffer.
                for s in TS_EQ_SYM_FIRST..=TS_EQ_SYM_LAST {
                    assert_eq!(ts_eq_symbol_value(&inp, s), sym[s as usize] as i32);
                }
            }
        }
    }
}

/// Test 3b: TsRateSymbol() Gen1/Gen2 byte-identity + change-bit signalling.
#[test]
fn test3b_rate_symbol_byte_identity_and_change_bits() {
    // No change bits: must be exactly the legacy wire values.
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN1, 0, 0), 0x02);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN2, 0, 0), 0x06);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN3, 0, 0), 0x0E);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN4, 0, 0), 0x1E);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN5, 0, 0), 0x3E);

    // Change-speed/auto bits OR'd in without disturbing the rate-id bits.
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN3, 1, 0), 0x0E | TS_DATA_RATE_CHANGE_SPEED);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN3, 0, 1), 0x0E | TS_DATA_RATE_CHANGE_AUTO);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN5, 1, 1), 0x3E | TS_DATA_RATE_CHANGE_SPEED | TS_DATA_RATE_CHANGE_AUTO);

    // The masked rate-id of a change-flagged Gen1/Gen2 symbol is still 0x02/0x06.
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN1, 1, 1) & TS_DATA_RATE_MASK, 0x02);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN2, 1, 1) & TS_DATA_RATE_MASK, 0x06);
}
