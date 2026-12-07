// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known answers of IEEE 802.3-2022 Annex 74A (BASE-R FEC) and Annex 91A (RS-FEC, 64B/66B to 256B/257B transcoding, RS(528,514) and RS(544,514)) from
//! `tests/kat/spec_kat.txt` (extracted by `tools/eth/extract_kat.py`), the generator polynomial tables of Table 91-1, error correction and the FEC lock diagram.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::fec74;
use eth::pcs::Block;
use eth::rs::{self, Decode, Rs};
use eth::trans257;
use std::collections::HashMap;

pub fn kat() -> HashMap<String, String> {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/kat/spec_kat.txt")).expect("spec_kat.txt");
    t.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| {
        let (k, v) = l.split_once(' ').unwrap();
        (k.to_string(), v.to_string())
    }).collect()
}

/// Hex digits (most significant bit transmitted first) to a bit vector, first bit first.
pub fn hex_bits(s: &str) -> Vec<u8> {
    s.chars().flat_map(|c| { let v = c.to_digit(16).unwrap(); (0..4).map(move |i| (v >> (3 - i) & 1) as u8) }).collect()
}

fn bits_u64(b: &[u8]) -> u64 {
    b.iter().enumerate().fold(0u64, |v, (i, &x)| v | u64::from(x) << i)
}

fn blocks_from(sync: &str, payload: &str) -> Vec<Block> {
    (0..sync.len() / 2).map(|i| {
        let b0 = sync.as_bytes()[2 * i] - b'0';
        let b1 = sync.as_bytes()[2 * i + 1] - b'0';
        Block { hdr: b0 | b1 << 1, payload: bits_u64(&hex_bits(&payload[16 * i..16 * i + 16])) }
    }).collect()
}

fn arr32(v: &[Block]) -> [Block; 32] {
    v.try_into().unwrap()
}

#[test]
fn pn2112_matches_table_74a_4() {
    let k = kat();
    let want = hex_bits(&k["t74a4"]);
    assert_eq!(fec74::pn2112(), want);
}

#[test]
fn fec_block_matches_tables_74a_2_and_74a_3() {
    let k = kat();
    let blocks = arr32(&blocks_from(&k["t74a1_sync"], &k["t74a1_payload"]));
    let msg = fec74::transcode(&blocks);
    // Table 74A-2: the T bits (after the XOR with data bit 8) and the payloads
    let t_want = &k["t74a2_t"];
    for i in 0..32 {
        assert_eq!(msg[65 * i], t_want.as_bytes()[i] - b'0', "T bit {i}");
    }
    assert_eq!(fec74::parity(&msg), u32::from_str_radix(&k["t74a2_parity"], 16).unwrap());
    // Table 74A-3: after the PN-2112 scrambler
    assert_eq!(fec74::encode(&blocks), hex_bits(&k["t74a3"]));
}

#[test]
fn decoder_restores_the_blocks_and_corrects_every_burst_up_to_11_bits() {
    let k = kat();
    let blocks = arr32(&blocks_from(&k["t74a1_sync"], &k["t74a1_payload"]));
    let tx = fec74::encode(&blocks);
    let (o, msg) = fec74::decode_bits(&tx);
    assert_eq!(o, fec74::Outcome::Good);
    assert_eq!(fec74::reconstruct(&msg, &o, false, fec74::Phy::R10or25), blocks.to_vec());
    let mut n = 0;
    for len in 1..=11usize {
        for start in (0..2112 - len).step_by(37).chain([0, 2112 - len]) {
            let mut rx = tx.clone();
            // a burst: first and last bit of the span flipped, a pattern inside
            for i in 0..len {
                if i == 0 || i == len - 1 || (i * 7 + start) % 3 == 0 {
                    rx[start + i] ^= 1;
                }
            }
            let (o, msg) = fec74::decode_bits(&rx);
            assert!(matches!(o, fec74::Outcome::Corrected(_)), "len {len} at {start}: {o:?}");
            assert_eq!(fec74::reconstruct(&msg, &o, false, fec74::Phy::R10or25), blocks.to_vec());
            n += 1;
        }
    }
    assert!(n > 500);
}

#[test]
fn error_indication_marks_the_blocks_of_74_7_4_5() {
    let k = kat();
    let blocks = arr32(&blocks_from(&k["t74a1_sync"], &k["t74a1_payload"]));
    let tx = fec74::encode(&blocks);
    let mut rx = tx.clone();
    for i in (100..2000).step_by(50) {
        rx[i] ^= 1;
    }
    let (o, msg) = fec74::decode_bits(&rx);
    assert_eq!(o, fec74::Outcome::Uncorrectable);
    let marked = |phy| fec74::reconstruct(&msg, &o, true, phy).iter().enumerate().filter(|(_, b)| b.hdr == 0b11).map(|(i, _)| i).collect::<Vec<_>>();
    assert_eq!(marked(fec74::Phy::R10or25), vec![0, 8, 16, 24, 31]);
    assert_eq!(marked(fec74::Phy::R40or100), (0..32).collect::<Vec<_>>());
    assert!(fec74::reconstruct(&msg, &o, false, fec74::Phy::R40or100).iter().all(|b| b.hdr != 0b11));
}

#[test]
fn fec_lock_acquires_after_four_good_blocks_at_any_offset_and_drops_after_eight_bad() {
    let k = kat();
    let blocks = arr32(&blocks_from(&k["t74a1_sync"], &k["t74a1_payload"]));
    let tx = fec74::encode(&blocks);
    for off in [0usize, 1, 5, 1000, 2111] {
        let mut s = fec74::Sync::new();
        let mut x = 0x1234_5678_9ABC_DEF0u64;
        for _ in 0..off {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.push((x >> 40 & 1) as u8);
        }
        for _ in 0..12 {
            for &b in &tx {
                s.push(b);
            }
        }
        assert!(s.lock.fec_block_lock, "offset {off}");
        assert!(s.slips as usize >= off.min(1) && s.slips as usize <= 2112 + 8, "offset {off}: {} slips", s.slips);
        assert!(s.good_blocks >= 8, "offset {off}");
        // garbage drops the lock after eight bad blocks
        for _ in 0..8 * 2112 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.push((x >> 40 & 1) as u8);
        }
        assert!(!s.lock.fec_block_lock || s.slips > 0);
    }
    let mut l = fec74::Lock::new();
    for _ in 0..3 {
        assert!(!l.block(true));
    }
    assert!(!l.fec_block_lock);
    assert!(!l.block(true));
    assert!(l.fec_block_lock);
    for _ in 0..7 {
        assert!(!l.block(false));
        assert!(l.fec_block_lock);
    }
    assert!(l.block(false), "the eighth bad block slips");
    assert!(!l.fec_block_lock);
    assert!(l.block(false), "an invalid block while not locked slips at once");
}

#[test]
fn generator_polynomials_match_table_91_1() {
    let c528: [u16; 15] = [432, 290, 945, 265, 592, 391, 614, 900, 925, 656, 32, 701, 6, 904, 1];
    let r = Rs::new(528, 514);
    assert_eq!(r.g, c528.to_vec());
    let c544: [u16; 31] = [523, 834, 128, 158, 185, 127, 392, 193, 610, 788, 361, 883, 503, 942, 385, 495, 720, 94, 132, 593, 249, 282, 565, 108, 1, 552, 230, 187, 552, 575, 1];
    let r = Rs::new(544, 514);
    assert_eq!(r.g, c544.to_vec());
}

fn groups() -> Vec<[Block; 4]> {
    let k = kat();
    let b = blocks_from(&k["t91a1_sync"], &k["t91a1_payload"]);
    b.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()
}

#[test]
fn transcoder_and_both_rs_codes_match_tables_91a_2_and_91a_3() {
    let k = kat();
    let g = groups();
    assert_eq!(g.len(), 20);
    let mut msg_bits = Vec::new();
    for (r, grp) in g.iter().enumerate() {
        let x = trans257::encode(grp);
        let mut want = hex_bits(&k["t91a2_blk"][63 * r..63 * r + 63]);
        let mut h = k["t91a2_hdr"].as_bytes()[5 * r..5 * r + 5].iter().map(|c| c - b'0').collect::<Vec<u8>>();
        h.append(&mut want);
        assert_eq!(x.to_vec(), h, "257-bit block {r}");
        msg_bits.extend_from_slice(&x);
    }
    let msg = rs::bits_to_syms(&msg_bits);
    assert_eq!(msg.len(), 514);
    let p528 = Rs::new(528, 514).parity(&msg);
    let want = hex_bits(&k["t91a2_parity"]);
    assert_eq!(rs::syms_to_bits(&p528), want);
    let p544 = Rs::new(544, 514).parity(&msg);
    assert_eq!(rs::syms_to_bits(&p544), hex_bits(&k["t91a3_parity"]));
}

#[test]
fn receive_transcoder_restores_the_blocks() {
    let g = groups();
    let mut d = trans257::Decoder::default();
    // the first group has no history for the scrambled block type nibble; every later group must come back exactly
    let _ = d.decode(&trans257::encode(&g[0]));
    for grp in &g[1..] {
        let back = d.decode(&trans257::encode(grp));
        assert_eq!(&back, grp);
    }
}

#[test]
fn rs_decoder_corrects_up_to_t_symbols_and_flags_more() {
    for (n, k) in [(528usize, 514usize), (544, 514)] {
        let r = Rs::new(n, k);
        let mut x = 0xDEAD_BEEFu64;
        let mut rnd = || {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 33) as usize
        };
        let msg: Vec<u16> = (0..k).map(|_| (rnd() % 1024) as u16).collect();
        let cw = r.encode(&msg);
        assert!(r.is_codeword(&cw));
        for nerr in 0..=r.t {
            let mut c = cw.clone();
            let mut used = std::collections::HashSet::new();
            while used.len() < nerr {
                let p = rnd() % n;
                if used.insert(p) {
                    c[p] ^= 1 + (rnd() % 1023) as u16;
                }
            }
            let o = r.decode(&mut c);
            assert_eq!(c, cw, "RS({n},{k}) with {nerr} errors: {o:?}");
            assert_eq!(o, if nerr == 0 { Decode::Clean } else { Decode::Corrected(nerr) });
        }
        // t + 1 errors: never silently accepted as the original
        let mut miscorrect = 0;
        for trial in 0..20 {
            let mut c = cw.clone();
            let mut used = std::collections::HashSet::new();
            while used.len() < r.t + 1 + trial % 3 {
                let p = rnd() % n;
                if used.insert(p) {
                    c[p] ^= 1 + (rnd() % 1023) as u16;
                }
            }
            match r.decode(&mut c) {
                Decode::Uncorrectable => {}
                _ => {
                    assert_ne!(c, cw);
                    miscorrect += 1;
                }
            }
        }
        assert!(miscorrect < 3, "{miscorrect} miscorrections");
    }
}
