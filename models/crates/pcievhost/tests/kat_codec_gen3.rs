// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_codec_gen3.c`: host KAT (known-answer / self-consistency) tests for the Gen3 128b/130b block codec
//! and 23-bit per-lane scrambler (Gate G1). Same vectors, same PRNG, same expected values. The C "nodes" NODE_TX / NODE_RX /
//! NODE_REF are separate banks, here separate `Gen3State` values.

use pcievhost::codec_gen3::*;

/// The C test's deterministic PRNG (`g_rng`), one per test run (the C runs all tests in one process off one stream, so each
/// test here keeps its own stream; the assertions never depend on the specific values).
struct Rng(u32);

impl Rng {
    fn new() -> Self {
        Rng(0x1234_5678)
    }
    fn byte(&mut self) -> u8 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 16) as u8
    }
}

fn fresh() -> Gen3State {
    let mut s = Gen3State::default();
    gen3_codec_init(&mut s);
    s
}

// Test 1: block round-trip over many random payloads and all 16 lanes.
#[test]
fn test1_block_round_trip_all_lanes_data_and_os() {
    let mut rng = Rng::new();
    let (mut tx, mut rx) = (fresh(), fresh());
    for it in 0..2000 {
        for lane in 0..MAX_GEN3_LANES as i32 {
            // Re-sync both ends so each (iter,lane) starts in lockstep.
            gen3_scrambler_sync_reset(&mut tx);
            gen3_scrambler_sync_reset(&mut rx);

            let mut inp = Block130 { sync: if it & 1 != 0 { GEN3_SYNC_OS } else { GEN3_SYNC_DATA }, data: [0; 16] };
            for b in inp.data.iter_mut() {
                *b = rng.byte();
            }

            let mut payload = [0u8; 16];
            let mut sync_out = 0;
            gen3_encode_block(&inp, lane, &mut tx, &mut payload, Some(&mut sync_out));

            let mut out = Block130::default();
            gen3_decode_block(&payload, sync_out, lane, &mut rx, &mut out);

            assert!(out.sync == inp.sync && out.data == inp.data, "round trip it={it} lane={lane}");
            // For DATA blocks, ciphertext must actually differ from plaintext (the scrambler did something).
            if inp.sync == GEN3_SYNC_DATA {
                assert!(payload != inp.data, "scrambler was a no-op it={it} lane={lane}");
            }
        }
    }
}

// Test 2: scrambler self-consistency over a long byte stream (TX scrambles, independently-seeded RX descrambles).
#[test]
fn test2_scrambler_self_consistency_4096_bytes() {
    let mut rng = Rng::new();
    let (mut tx, mut rx) = (fresh(), fresh());
    let lane = 5;
    for i in 0..4096 {
        let plain = rng.byte();
        let cipher = gen3_scramble(plain, lane, &mut tx);
        let recov = gen3_descramble(cipher, lane, &mut rx);
        assert_eq!(recov, plain, "byte {i}");
    }
}

// Test 3: per-lane independence: identical input on lane i and lane j yields different scrambled output, and each lane
// descrambles correctly on its own.
#[test]
fn test3_per_lane_independence() {
    let mut rng = Rng::new();
    const LEN: usize = 256;

    // (a) seeds must all be distinct and non-zero.
    for i in 0..MAX_GEN3_LANES as i32 {
        let si = gen3_lane_seed_value(i);
        assert_ne!(si, 0);
        for j in (i + 1)..MAX_GEN3_LANES as i32 {
            assert_ne!(si, gen3_lane_seed_value(j), "lanes {i} {j}");
        }
    }

    // (b) same input on every distinct lane pair must diverge somewhere, and each lane must still descramble correctly.
    let mut input = [0u8; LEN];
    for b in input.iter_mut() {
        *b = rng.byte();
    }
    for li in 0..MAX_GEN3_LANES as i32 {
        for lj in (li + 1)..MAX_GEN3_LANES as i32 {
            let (mut tx, mut rx) = (fresh(), fresh());
            let mut differ = false;
            for &x in input.iter() {
                let ci = gen3_scramble(x, li, &mut tx);
                let cj = gen3_scramble(x, lj, &mut tx);
                if ci != cj {
                    differ = true;
                }
                assert_eq!(gen3_descramble(ci, li, &mut rx), x);
                assert_eq!(gen3_descramble(cj, lj, &mut rx), x);
            }
            assert!(differ, "lanes {li} and {lj} produced identical ciphertext");
        }
    }
}

// Test 4: sync-header classification (data vs OS) survives encode/decode, including pack/unpack.
#[test]
fn test4_sync_header_classification_and_pack_unpack() {
    let (mut tx, mut rx) = (fresh(), fresh());
    for (s, &sync) in [GEN3_SYNC_DATA, GEN3_SYNC_OS].iter().enumerate() {
        gen3_scrambler_sync_reset(&mut tx);
        gen3_scrambler_sync_reset(&mut rx);

        let mut inp = Block130 { sync, data: [0; 16] };
        for (i, b) in inp.data.iter_mut().enumerate() {
            *b = (i + s) as u8;
        }

        let mut payload = [0u8; 16];
        let mut sync_out = 0;
        gen3_encode_block(&inp, 0, &mut tx, &mut payload, Some(&mut sync_out));

        // Pack/unpack the 130-bit block too, verifying the header survives.
        let mut packed = [0u8; GEN3_PACKED_BLOCK_BYTES];
        gen3_pack_block(sync_out, &payload, &mut packed);
        let mut sync_unpacked = 0;
        let mut payload_unpacked = [0u8; 16];
        gen3_unpack_block(&packed, Some(&mut sync_unpacked), &mut payload_unpacked);

        let mut out = Block130::default();
        gen3_decode_block(&payload_unpacked, sync_unpacked, 0, &mut rx, &mut out);

        let expect_data = sync == GEN3_SYNC_DATA;
        assert_eq!(sync_out, sync);
        assert_eq!(sync_unpacked, sync);
        assert_eq!(out.sync, sync);
        assert_eq!(out.sync == GEN3_SYNC_DATA, expect_data);
        assert_eq!(out.data, inp.data);
    }
}

// Test 5: reseed: after `gen3_scrambler_reseed` on both ends with the same value (SKP-OS LFSR reload), TX and RX stay in
// lockstep.
#[test]
fn test5_reseed_lockstep() {
    let mut rng = Rng::new();
    let lane = 9;
    let (mut tx, mut rx) = (fresh(), fresh());

    // Run a while to advance both away from the initial seed.
    for _ in 0..100 {
        let p = rng.byte();
        let c = gen3_scramble(p, lane, &mut tx);
        assert_eq!(gen3_descramble(c, lane, &mut rx), p);
    }

    // Mid-stream reseed (as a SKP OS would carry) on both ends.
    let reload = 0x0123AB;
    gen3_scrambler_reseed(lane, &mut tx, reload);
    gen3_scrambler_reseed(lane, &mut rx, reload);

    for _ in 0..500 {
        let p = rng.byte();
        let c = gen3_scramble(p, lane, &mut tx);
        assert_eq!(gen3_descramble(c, lane, &mut rx), p);
    }

    // A reseed to a *different* value on only one end must break lockstep (negative control).
    gen3_scrambler_reseed(lane, &mut tx, 0x000001);
    let mut broke = false;
    for _ in 0..64 {
        let p = rng.byte();
        let c = gen3_scramble(p, lane, &mut tx);
        if gen3_descramble(c, lane, &mut rx) != p {
            broke = true;
        }
    }
    assert!(broke, "negative control did not break lockstep");
}

// Test 6: Gen4/Gen5 precoder: (a) precode then deprecode is the identity per lane over a random stream; (b) the full TX
// datapath (scramble->precode) inverted by the RX datapath (deprecode->descramble); (c) negative control, precode alone
// changes the data.
#[test]
fn test6_precoder_identity() {
    let mut rng = Rng::new();
    let (mut tx, mut rx) = (fresh(), fresh());

    // (a) bare precode -> deprecode identity, per-lane, long stream.
    for lane in 0..MAX_GEN3_LANES as i32 {
        for _ in 0..1000 {
            let p = rng.byte();
            let y = gen3_precode(p, lane, &mut tx);
            let x = gen3_deprecode(y, lane, &mut rx);
            assert_eq!(x, p, "lane {lane}");
        }
    }

    // (b) full datapath, with the per-packet reset both ends perform at a framing token.
    for pkt in 0..64 {
        gen3_scrambler_sync_reset(&mut tx); // also resets precoder state
        gen3_scrambler_sync_reset(&mut rx);
        for lane in 0..MAX_GEN3_LANES as i32 {
            for _ in 0..32 {
                let p = rng.byte();
                let s = gen3_scramble(p, lane, &mut tx);
                let txb = gen3_precode(s, lane, &mut tx);
                let d = gen3_deprecode(txb, lane, &mut rx);
                let rxb = gen3_descramble(d, lane, &mut rx);
                assert_eq!(rxb, p, "pkt {pkt} lane {lane}");
            }
        }
    }

    // (c) negative control: precode without the inverse must (for at least some inputs) differ from the original.
    gen3_codec_init(&mut tx);
    let mut differs = false;
    for _ in 0..256 {
        let p = rng.byte();
        if gen3_precode(p, 0, &mut tx) != p {
            differs = true;
        }
    }
    assert!(differs);
}

// Helpers for the 4.2.2.4 scrambling-domain tests (Tests 7-11).

/// Encode one DATA block of the given plaintext on a bank, returning the ciphertext. Advances the LFSR by 16 symbols.
fn enc_data(st: &mut Gen3State, lane: i32, plain: &[u8; 16], out: &mut [u8; 16]) {
    let b = Block130 { sync: GEN3_SYNC_DATA, data: *plain };
    let mut sync = 0;
    gen3_encode_block(&b, lane, st, out, Some(&mut sync));
}

/// Encode one OS block of the given payload/class on a bank.
fn enc_os(st: &mut Gen3State, lane: i32, cls: Gen3OsScramClass, payload: &[u8; 16], out: &mut [u8; 16]) {
    let b = Block130 { sync: GEN3_SYNC_OS, data: *payload };
    let mut sync = 0;
    gen3_encode_os_block(&b, cls, lane, st, out, Some(&mut sync));
}

/// Draw 16 keystream bytes from a bank's current LFSR position (scrambling zeros yields the raw keystream).
fn draw_keystream(st: &mut Gen3State, lane: i32) -> [u8; 16] {
    let mut ks = [0u8; 16];
    for k in ks.iter_mut() {
        *k = gen3_scramble(0x00, lane, st);
    }
    ks
}

// Test 7: TS1/TS2 scrambling domain (spec 4.2.2.4 p.332): Symbol 0 of a TS OS bypasses scrambling; Symbols 1-13 ARE scrambled
// (this model also scrambles 14-15). Verified byte-exactly against a reference keystream from an identically-seeded bank.
#[test]
fn test7_ts_symbols_1_to_13_scrambled_symbol_0_bypasses() {
    let lane = 3;
    let (mut tx, mut reference) = (fresh(), fresh());

    // A TS-shaped payload: Symbol 0 = COM-like marker, Symbols 1-15 pattern.
    let mut ts = [0u8; 16];
    for (i, b) in ts.iter_mut().enumerate() {
        *b = (0x4A + i) as u8;
    }

    // Reference keystream for the same LFSR position (fresh seed).
    let ks = draw_keystream(&mut reference, lane);

    let mut out = [0u8; 16];
    enc_os(&mut tx, lane, Gen3OsScramClass::Ts, &ts, &mut out);

    // Symbol 0: bypasses scrambling (transmitted verbatim)...
    assert_eq!(out[0], ts[0]);
    // ...but the LFSR still advanced for it: Symbols 1-13 carry keystream bytes ks[1..13], NOT ks[0..12].
    for i in 1..=13 {
        assert_eq!(out[i], ts[i] ^ ks[i], "symbol {i}");
    }
    // Symbols 14-15 scrambled too (no DC-balance substitution modelled).
    for i in 14..16 {
        assert_eq!(out[i], ts[i] ^ ks[i], "symbol {i}");
    }
    // Non-vacuity: at least one scrambled Symbol actually changed on the wire.
    assert!((1..=13).any(|i| out[i] != ts[i]));

    // TX/RX symmetry: an identically-seeded RX recovers the TS exactly.
    let mut rx = fresh();
    let mut rxb = Block130::default();
    gen3_decode_os_block(&out, Gen3OsScramClass::Ts, lane, &mut rx, &mut rxb);
    assert_eq!(rxb.data, ts);
}

// Test 8: the LFSR ADVANCES across a non-SKP OS (spec p.332). Keystream position is compared against a reference bank running
// three DATA blocks.
#[test]
fn test8_lfsr_advances_across_a_non_skp_os() {
    let mut rng = Rng::new();
    let lane = 6;
    let mut d1 = [0u8; 16];
    let mut d3 = [0u8; 16];
    let fts = [0x55u8; 16]; // FTS-like OS payload
    for i in 0..16 {
        d1[i] = rng.byte();
        d3[i] = rng.byte();
    }

    let mut out_tx = [[0u8; 16]; 3];
    let mut out_ref = [[0u8; 16]; 3];

    // Test stream: DATA, non-SKP OS (FTS class), DATA.
    let mut tx = fresh();
    enc_data(&mut tx, lane, &d1, &mut out_tx[0]);
    enc_os(&mut tx, lane, Gen3OsScramClass::Other, &fts, &mut out_tx[1]);
    enc_data(&mut tx, lane, &d3, &mut out_tx[2]);

    // Reference stream: three DATA blocks (block 2's payload irrelevant).
    let mut reference = fresh();
    enc_data(&mut reference, lane, &d1, &mut out_ref[0]);
    enc_data(&mut reference, lane, &fts, &mut out_ref[1]);
    enc_data(&mut reference, lane, &d3, &mut out_ref[2]);

    // Block 3 ciphertexts must MATCH: the OS advanced the LFSR by exactly 16 Symbols, the same as a DATA block.
    assert_eq!(out_tx[2], out_ref[2]);
    // The OS payload itself must be on the wire UNscrambled (bypass).
    assert_eq!(out_tx[1], fts);

    // NON-VACUITY (negative control): an OS treated as SKP (LFSR held) must land block 3 at a DIFFERENT keystream position.
    let mut neg = fresh();
    let mut out_neg = [0u8; 16];
    enc_data(&mut neg, lane, &d1, &mut out_neg);
    enc_os(&mut neg, lane, Gen3OsScramClass::Skp, &fts, &mut out_neg);
    enc_data(&mut neg, lane, &d3, &mut out_neg);
    assert_ne!(out_neg, out_ref[2]);
}

// Test 9: a SKP OS does NOT advance the LFSR (spec p.332).
#[test]
fn test9_skp_os_holds_the_lfsr() {
    let mut rng = Rng::new();
    let lane = 11;
    let mut d1 = [0u8; 16];
    let mut d2 = [0u8; 16];
    let skp = [0xAAu8; 16]; // SKP-symbol payload
    for i in 0..16 {
        d1[i] = rng.byte();
        d2[i] = rng.byte();
    }

    let mut out_skp = [0u8; 16];
    let mut out_d2_tx = [0u8; 16];
    let mut out_d2_ref = [0u8; 16];
    let mut scratch = [0u8; 16];

    // Test stream: DATA, SKP OS, DATA.
    let mut tx = fresh();
    enc_data(&mut tx, lane, &d1, &mut scratch);
    enc_os(&mut tx, lane, Gen3OsScramClass::Skp, &skp, &mut out_skp);
    enc_data(&mut tx, lane, &d2, &mut out_d2_tx);

    // Reference stream: DATA, DATA (no OS at all).
    let mut reference = fresh();
    enc_data(&mut reference, lane, &d1, &mut scratch);
    enc_data(&mut reference, lane, &d2, &mut out_d2_ref);

    // The SKP payload passes through unscrambled...
    assert_eq!(out_skp, skp);
    // ...and the block after the SKP scrambles as if the SKP were never there (LFSR held).
    assert_eq!(out_d2_tx, out_d2_ref);

    // NON-VACUITY (negative control): the same stream with the SKP treated as an advancing OS must NOT match.
    let mut neg = fresh();
    let mut out_neg = [0u8; 16];
    enc_data(&mut neg, lane, &d1, &mut scratch);
    enc_os(&mut neg, lane, Gen3OsScramClass::Other, &skp, &mut scratch);
    enc_data(&mut neg, lane, &d2, &mut out_neg);
    assert_ne!(out_neg, out_d2_ref);
}

// Test 10: EIEOS re-initializes the LFSR (spec p.332).
#[test]
fn test10_eieos_reinitializes_the_lfsr_to_the_lane_seed() {
    let mut rng = Rng::new();
    let lane = 2;
    let mut d1 = [0u8; 16];
    let mut d2 = [0u8; 16];
    let mut eieos = [0u8; 16];
    for i in 0..16 {
        d1[i] = rng.byte();
        d2[i] = rng.byte();
        eieos[i] = if i & 1 != 0 { 0xFF } else { 0x00 }; // EIEOS alternating pattern
    }

    let mut scratch = [0u8; 16];
    let mut out_after_eieos = [0u8; 16];
    let mut out_fresh = [0u8; 16];

    // Test stream: DATA, EIEOS, DATA.
    let mut tx = fresh();
    enc_data(&mut tx, lane, &d1, &mut scratch);
    enc_os(&mut tx, lane, Gen3OsScramClass::Eieos, &eieos, &mut scratch);
    // After the EIEOS the lane LFSR must equal the per-lane seed again.
    assert_eq!(gen3_get_scrambler_lfsr(lane, &tx), gen3_lane_seed_value(lane));
    enc_data(&mut tx, lane, &d2, &mut out_after_eieos);

    // Reference: d2 as the FIRST block of a freshly-seeded bank.
    let mut reference = fresh();
    enc_data(&mut reference, lane, &d2, &mut out_fresh);

    // The post-EIEOS block must scramble with the fresh-seed keystream.
    assert_eq!(out_after_eieos, out_fresh);

    // NON-VACUITY (negative control): without the re-init (EIEOS treated as a plain advancing OS) the post-OS block must NOT
    // equal the fresh-seed ciphertext.
    let mut neg = fresh();
    let mut out_neg = [0u8; 16];
    enc_data(&mut neg, lane, &d1, &mut scratch);
    enc_os(&mut neg, lane, Gen3OsScramClass::Other, &eieos, &mut scratch);
    enc_data(&mut neg, lane, &d2, &mut out_neg);
    assert_ne!(out_neg, out_fresh);
}

// Test 11: TX/RX symmetry over mixed streams: scramble->descramble identity across randomized sequences of DATA / TS / SKP /
// EIEOS / FTS-class OS blocks on multiple lanes.
#[test]
fn test11_tx_rx_symmetry_over_mixed_streams() {
    let mut rng = Rng::new();
    const BLOCKS: usize = 400;

    for lane in (0..MAX_GEN3_LANES as i32).step_by(5) {
        let (mut tx, mut rx) = (fresh(), fresh());

        for n in 0..BLOCKS {
            let mut inp = Block130::default();
            let mut wire = [0u8; 16];
            let mut sync = 0;
            let mut rxb = Block130::default();
            let pick = rng.byte() % 5;

            for b in inp.data.iter_mut() {
                *b = rng.byte();
            }

            if pick == 0 {
                inp.sync = GEN3_SYNC_DATA;
                gen3_encode_block(&inp, lane, &mut tx, &mut wire, Some(&mut sync));
                gen3_decode_block(&wire, sync, lane, &mut rx, &mut rxb);
            } else {
                let cls = match pick {
                    1 => Gen3OsScramClass::Ts,
                    2 => Gen3OsScramClass::Skp,
                    3 => Gen3OsScramClass::Eieos,
                    _ => Gen3OsScramClass::Other,
                };
                inp.sync = GEN3_SYNC_OS;
                gen3_encode_os_block(&inp, cls, lane, &mut tx, &mut wire, Some(&mut sync));
                gen3_decode_os_block(&wire, cls, lane, &mut rx, &mut rxb);
            }

            assert!(rxb.sync == inp.sync && rxb.data == inp.data, "lane {lane} block {n}");
        }
    }
}
