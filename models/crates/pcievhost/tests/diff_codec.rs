// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2) of `codec` against the C `Encode`/`Decode`/`InitCodec*`/`Gen3Reset*Banks`: random operation
//! sequences per node, with the output of every symbol compared (it exposes the per-lane running disparity, both 16-bit
//! scrambler registers and the training-sequence tracking), and after every operation the 23-bit Gen3 LFSR of every lane of
//! the transmit and the receive bank compared through the C `Gen3GetScramblerLfsr`. 8b/10b and 128b/130b, with and without
//! precoding.

mod common;
use common::Rng;
use pcievhost::codec::{
    BITREV8, CodecState, decode, encode, gen3_reset_rx_banks, gen3_reset_tx_banks, init_codec, init_codec_gen3_banks,
};
use pcievhost::codec_gen3::gen3_get_scrambler_lfsr;
use pcievhost_cref::codec as c;
use pcievhost_cref::codec_gen3::Gen3GetScramblerLfsr;
use std::sync::Mutex;

/// The C model keeps its state in process globals: one test at a time.
static C_LOCK: Mutex<()> = Mutex::new(());

const K_CODES: [i32; 12] = [0x1bc, 0x1fb, 0x15c, 0x1fd, 0x1fe, 0x1f7, 0x11c, 0x13c, 0x17c, 0x1fc, 0x19c, 0x1dc];

fn symbol(r: &mut Rng) -> i32 {
    match r.below(10) {
        0..=3 => r.byte() as i32,
        4 | 5 => K_CODES[r.below(12) as usize],
        // K28.x family and arbitrary control-range values
        6 => 0x11c | ((r.below(8) as i32) << 5),
        7 => 0x100 + r.below(0x100) as i32,
        _ => r.below(0x200) as i32,
    }
}

fn check_gen3_banks(node: i32, st: &CodecState, ctx: &str) {
    for lane in 0..16 {
        let (ct, cr) = unsafe { (Gen3GetScramblerLfsr(lane, node), Gen3GetScramblerLfsr(lane, node + 32)) };
        assert_eq!(gen3_get_scrambler_lfsr(lane, &st.gen3_tx), ct, "tx bank lane {lane} {ctx}");
        assert_eq!(gen3_get_scrambler_lfsr(lane, &st.gen3_rx), cr, "rx bank lane {lane} {ctx}");
    }
}

#[test]
fn bitrev8_table_matches_c() {
    for (i, &v) in BITREV8.iter().enumerate() {
        assert_eq!(v, unsafe { c::Bitrev8[i] }, "{i}");
    }
}

fn run(seed: u64, ops: usize, gen3_prob: (u32, u32), base: i32) {
    let _g = C_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng::new(seed);
    for seq in 0..640 {
        let node = base + (seq % 8);
        let linkwidth = [1, 2, 4, 8, 16][r.below(5) as usize];
        unsafe { c::InitCodec(node) };
        let mut st = CodecState::default();
        init_codec(&mut st);
        // The first pass over the nodes starts from the all-zero C static Gen3 banks (each test owns its own node range,
        // banks node and node + 32); later sequences re-seed.
        if seq >= 8 {
            unsafe { c::InitCodecGen3Banks(node) };
            init_codec_gen3_banks(&mut st);
        }
        let mut use128 = r.chance(u64::from(gen3_prob.0), u64::from(gen3_prob.1)) as i32;
        let mut precode = r.below(2) as i32;
        let (mut no_scr, mut no_8b) = (r.below(4) == 0, r.below(6) == 0);
        let mut lane = 0i32;
        for op in 0..ops {
            let ctx = format!("seed {seed} seq {seq} op {op}");
            match r.below(64) {
                0 => use128 = 1 - use128,
                1 => precode = 1 - precode,
                2 => no_scr = !no_scr,
                3 => no_8b = !no_8b,
                4 => {
                    unsafe { c::InitCodecGen3Banks(node) };
                    init_codec_gen3_banks(&mut st);
                }
                5 => {
                    unsafe { c::Gen3ResetTxBanks(node) };
                    gen3_reset_tx_banks(&mut st);
                }
                6 => {
                    unsafe { c::Gen3ResetRxBanks(node) };
                    gen3_reset_rx_banks(&mut st);
                }
                7 => {
                    unsafe { c::InitCodec(node) };
                    init_codec(&mut st);
                }
                _ => {
                    // mostly sweep the lanes in order (as the engine does), sometimes jump to a random lane
                    lane = if r.below(8) == 0 { r.below(16) as i32 } else { (lane + 1) % linkwidth };
                    let in_packet = r.below(4) != 0;
                    let data = symbol(&mut r);
                    let (ns, n8) = (no_scr as i32, no_8b as i32);
                    if r.below(2) == 0 {
                        let e = unsafe { c::Encode(data, ns, n8, lane, linkwidth, node, use128, in_packet as i32, precode) };
                        let a = encode(data, ns, n8, lane, linkwidth, &mut st, use128, in_packet as i32, precode);
                        assert_eq!(a, e, "encode data {data:#x} lane {lane} {ctx}");
                    } else {
                        // decode either a code the encoder would send, or an arbitrary 10-bit value
                        let din = if r.below(2) == 0 { r.below(0x400) as i32 } else { symbol(&mut r) };
                        let e = unsafe { c::Decode(din, ns, n8, lane, linkwidth, node, use128, in_packet as i32, precode) };
                        let a = decode(din, ns, n8, lane, linkwidth, &mut st, use128, in_packet as i32, precode);
                        assert_eq!(a, e, "decode data {din:#x} lane {lane} {ctx}");
                    }
                }
            }
            check_gen3_banks(node, &st, &ctx);
        }
    }
}

#[test]
fn encode_decode_8b10b_matches_c() {
    run(0x8B10, 400, (0, 1), 0);
}

#[test]
fn encode_decode_128b130b_matches_c() {
    run(0x128B, 400, (1, 1), 8);
}

#[test]
fn encode_decode_mixed_modes_match_c() {
    run(0xA11, 400, (1, 2), 16);
}

#[test]
fn encoded_8b10b_stream_decodes_identically_in_c_and_rust() {
    // A realistic path: one node encodes a symbol stream lane by lane, the other decodes it, in C and in Rust; every
    // step is compared, and the Rust decode of the Rust encode recovers the data (checks the pair is a real codec).
    let _g = C_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng::new(0x5EED);
    for lw in [1, 4, 16] {
        let (tx, rx) = (28, 29); // outside the node ranges of `run`
        unsafe {
            c::InitCodec(tx);
            c::InitCodec(rx);
        }
        let (mut st_tx, mut st_rx) = (CodecState::default(), CodecState::default());
        let mut recovered = 0;
        for tick in 0..2000 {
            for lane in 0..lw {
                let data = if tick % 37 == 0 && lane == 0 { 0x1bc } else if r.below(5) == 0 { K_CODES[r.below(12) as usize] } else { r.byte() as i32 };
                let (ec, ac) = unsafe { (c::Encode(data, 0, 0, lane, lw, tx, 0, 0, 0), encode(data, 0, 0, lane, lw, &mut st_tx, 0, 0, 0)) };
                assert_eq!(ac, ec, "encode");
                let (dc, da) = unsafe { (c::Decode(ec as i32, 0, 0, lane, lw, rx, 0, 0, 0), decode(ac as i32, 0, 0, lane, lw, &mut st_rx, 0, 0, 0)) };
                assert_eq!(da, dc, "decode");
                if da as i32 == data {
                    recovered += 1;
                }
            }
        }
        // training-sequence tracking only perturbs scrambling for TS-shaped runs; the bulk of the stream must round-trip
        assert!(recovered > 2000 * lw as usize / 2, "lw {lw}: only {recovered} symbols round-tripped");
    }
}
