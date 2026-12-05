// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Character Blocks, the Super Block and the placement of the Reed-Solomon parity (6.5.2 .. 6.5.4, Figures 6-39, 6-42 .. 6-46).
//!
//! A Character Block is 510 characters: 502 carry FRL packets, 8 carry the parity (PS0..PS3 of four RS blocks) in the LAST 8 characters. The 1020 bytes of a Character Block
//! (character c holds bytes 2c = its 8 LSbs and 2c + 1 = its 8 MSbs) are dealt to the four RS blocks; each RS block gets 251 payload bytes and then its 4 parity bytes.
//!
//! The dealing rule below reproduces every printed fact: all 16 "Byte i of 16 loaded into RSx" lines of 6.5.4.2 (checked in the tests against the listed bytes) and the
//! parity cells of Figures 6-42 .. 6-46:
//! * with k the character number in the Super Block (0 .. 2039) and `hi` the MSB byte, the byte is dealt to RS block `2 * (k mod 2) + hi`, XOR 2 when "swapped";
//! * 3 lanes: never swapped (the order is the same in all four Character Blocks); 4 lanes: swapped when `(k / 4)` is odd (the 8-byte groups alternate natural / swapped
//!   and the sequence runs on across Character Block boundaries: Character Block 1 starts with the second half of a swapped group).
//!
//! Within an RS block the bytes are taken in increasing order of position, so the parity bytes (positions 1004 .. 1019 of the Character Block) are the last four.

use super::lanes::{BLOCK_CHARS, BLOCK_PAYLOAD, Lanes, SB_CHARS, SB_PAYLOAD};
use super::rs::{self, Rs};

/// The RS block (0..3) that byte `hi` (false: the 8 LSbs) of Super Block character `k` is dealt to.
pub fn rs_block(lanes: Lanes, k: usize, hi: bool) -> usize {
    let base = 2 * (k % 2) + usize::from(hi);
    let swapped = lanes == Lanes::L4 && (k / 4) % 2 == 1;
    if swapped { base ^ 2 } else { base }
}

/// For Character Block `b`: the 1020 byte positions of each of the four RS blocks, in order (251 payload positions, then the 4 parity positions).
fn deal(lanes: Lanes, b: usize) -> [Vec<usize>; 4] {
    let mut r: [Vec<usize>; 4] = Default::default();
    for c in 0..BLOCK_CHARS {
        for hi in [false, true] {
            r[rs_block(lanes, b * BLOCK_CHARS + c, hi)].push(2 * c + usize::from(hi));
        }
    }
    r
}

/// Build the 2040 characters of a Super Block from its 2008 payload characters (4 x 502), computing and placing the RS parity.
pub fn build(lanes: Lanes, payload: &[u16]) -> Vec<u16> {
    assert_eq!(payload.len(), SB_PAYLOAD);
    let mut out = Vec::with_capacity(SB_CHARS);
    for b in 0..4 {
        let mut bytes = [0u8; 2 * BLOCK_CHARS];
        for c in 0..BLOCK_PAYLOAD {
            let w = payload[b * BLOCK_PAYLOAD + c];
            bytes[2 * c] = w as u8;
            bytes[2 * c + 1] = (w >> 8) as u8;
        }
        for pos in deal(lanes, b) {
            let data: Vec<u8> = pos[..rs::K].iter().map(|&p| bytes[p]).collect();
            let par = rs::parity(&data);
            for (i, &p) in pos[rs::K..].iter().enumerate() {
                bytes[p] = par[i];
            }
        }
        for c in 0..BLOCK_CHARS {
            out.push(u16::from(bytes[2 * c]) | u16::from(bytes[2 * c + 1]) << 8);
        }
    }
    out
}

/// A received Super Block after RS decoding.
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The 2008 payload characters (corrected where a block was correctable, as received otherwise).
    pub payload: Vec<u16>,
    /// The outcome of each of the 16 RS blocks, `[character block][rs block]`.
    pub blocks: [[Rs; 4]; 4],
    /// Symbols corrected in this Super Block.
    pub corrected: usize,
    pub uncorrectable: bool,
}

/// Decode (and correct) a received Super Block of 2040 characters.
pub fn extract(lanes: Lanes, chars: &[u16]) -> Decoded {
    assert_eq!(chars.len(), SB_CHARS);
    let mut payload = Vec::with_capacity(SB_PAYLOAD);
    let mut blocks: [[Rs; 4]; 4] = std::array::from_fn(|_| std::array::from_fn(|_| Rs::Clean));
    let (mut corrected, mut unc) = (0, false);
    for b in 0..4 {
        let mut bytes = [0u8; 2 * BLOCK_CHARS];
        for c in 0..BLOCK_CHARS {
            let w = chars[b * BLOCK_CHARS + c];
            bytes[2 * c] = w as u8;
            bytes[2 * c + 1] = (w >> 8) as u8;
        }
        for (r, pos) in deal(lanes, b).iter().enumerate() {
            let mut blk: Vec<u8> = pos.iter().map(|&p| bytes[p]).collect();
            let res = rs::decode(&mut blk);
            match &res {
                Rs::Corrected(p) => corrected += p.len(),
                Rs::Uncorrectable => unc = true,
                Rs::Clean => {}
            }
            if !matches!(res, Rs::Uncorrectable) {
                for (i, &p) in pos.iter().enumerate() {
                    bytes[p] = blk[i];
                }
            }
            blocks[b][r] = res;
        }
        for c in 0..BLOCK_PAYLOAD {
            payload.push(u16::from(bytes[2 * c]) | u16::from(bytes[2 * c + 1]) << 8);
        }
    }
    Decoded { payload, blocks, corrected, uncorrectable: unc }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pseudo(n: usize, mut s: u64) -> Vec<u16> {
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                s as u16
            })
            .collect()
    }

    /// The 16 lines of 6.5.4.2: "Breaking Character Block b up into groups of 16 bytes, Byte ... get loaded into RSx", with the local byte of the block (position 0 is the
    /// first byte of the Character Block).
    const LISTED: [(usize, usize, [usize; 4]); 16] = [
        (0, 0, [0, 4, 10, 14]),
        (1, 0, [2, 4, 8, 14]),
        (2, 0, [2, 6, 8, 12]),
        (3, 0, [0, 6, 10, 12]),
        (0, 1, [1, 5, 11, 15]),
        (1, 1, [3, 5, 9, 15]),
        (2, 1, [3, 7, 9, 13]),
        (3, 1, [1, 7, 11, 13]),
        (0, 2, [2, 6, 8, 12]),
        (1, 2, [0, 6, 10, 12]),
        (2, 2, [0, 4, 10, 14]),
        (3, 2, [2, 4, 8, 14]),
        (0, 3, [3, 7, 9, 13]),
        (1, 3, [1, 7, 11, 13]),
        (2, 3, [1, 5, 11, 15]),
        (3, 3, [3, 5, 9, 15]),
    ];

    #[test]
    fn four_lane_dealing_reproduces_every_listed_byte_of_6_5_4_2() {
        for (cb, rsb, bytes) in LISTED {
            let mut got = Vec::new();
            for j in 0..1004usize {
                // block-local byte j: character j / 2 of the Character Block
                let k = cb * BLOCK_CHARS + j / 2;
                if rs_block(Lanes::L4, k, j % 2 == 1) == rsb && bytes.contains(&(j % 16)) {
                    got.push(j % 16);
                }
            }
            got.sort();
            got.dedup();
            assert_eq!(got, bytes.to_vec(), "Character Block {cb}, RS block {rsb}");
            // and no other byte of a 16 byte group goes to that RS block
            for j in 0..1004usize {
                let k = cb * BLOCK_CHARS + j / 2;
                if rs_block(Lanes::L4, k, j % 2 == 1) == rsb {
                    assert!(bytes.contains(&(j % 16)), "block {cb} byte {j} -> RS{rsb} is not listed");
                }
            }
        }
    }

    #[test]
    fn three_lane_dealing_is_every_fourth_byte_and_the_same_in_all_blocks() {
        // "Every 4th byte, from B0 through B1000 gets loaded into RS Block 0 ... B3 through B1003 into RS Block 3"
        for b in 0..4 {
            for j in 0..1004usize {
                assert_eq!(rs_block(Lanes::L3, b * BLOCK_CHARS + j / 2, j % 2 == 1), j % 4);
            }
        }
    }

    #[test]
    fn every_rs_block_gets_251_payload_bytes_and_4_parity_bytes_in_both_modes() {
        for lanes in [Lanes::L3, Lanes::L4] {
            for b in 0..4 {
                for pos in deal(lanes, b) {
                    assert_eq!(pos.len(), 255);
                    assert!(pos[..251].iter().all(|&p| p < 1004), "{lanes:?} block {b}: payload positions");
                    assert!(pos[251..].iter().all(|&p| p >= 1004), "{lanes:?} block {b}: parity positions");
                }
            }
        }
    }

    #[test]
    fn parity_cells_of_the_figures() {
        // Figure 6-42 (3 lanes): character 502 holds PS00 (low) and PS10 (high), 503 PS20 / PS30, 504 PS01 / PS11, ... 509 PS23 / PS33
        let d = deal(Lanes::L3, 0);
        for (c, lo_blk, hi_blk, y) in [(502, 0, 1, 0), (503, 2, 3, 0), (504, 0, 1, 1), (505, 2, 3, 1), (506, 0, 1, 2), (507, 2, 3, 2), (508, 0, 1, 3), (509, 2, 3, 3)] {
            assert_eq!(d[lo_blk][251 + y], 2 * c, "3 lanes char {c} low");
            assert_eq!(d[hi_blk][251 + y], 2 * c + 1, "3 lanes char {c} high");
        }
        // Figure 6-43 (4 lanes, Character Block 0): 502 = PS20 / PS30, 503 = PS00 / PS10, 504 = PS01 / PS11, 505 = PS21 / PS31, 506 = PS02 / PS12, 507 = PS22 / PS32
        let d = deal(Lanes::L4, 0);
        for (c, lo_blk, hi_blk, y) in [(502, 2, 3, 0), (503, 0, 1, 0), (504, 0, 1, 1), (505, 2, 3, 1), (506, 0, 1, 2), (507, 2, 3, 2)] {
            assert_eq!(d[lo_blk][251 + y], 2 * c, "4 lanes char {c} low");
            assert_eq!(d[hi_blk][251 + y], 2 * c + 1, "4 lanes char {c} high");
        }
        // Figure 6-44 (Character Block 1): 502 = PS20 / PS30, 503 = PS00 / PS10, 504 = PS21 / PS31, 505 = PS01 / PS11, 506 = PS02 / PS12
        let d = deal(Lanes::L4, 1);
        for (c, lo_blk, hi_blk, y) in [(502, 2, 3, 0), (503, 0, 1, 0), (504, 2, 3, 1), (505, 0, 1, 1), (506, 0, 1, 2)] {
            assert_eq!(d[lo_blk][251 + y], 2 * c, "4 lanes block 1 char {c} low");
            assert_eq!(d[hi_blk][251 + y], 2 * c + 1);
        }
    }

    #[test]
    fn build_extract_round_trip_with_clean_correctable_and_uncorrectable_errors() {
        for lanes in [Lanes::L3, Lanes::L4] {
            let payload = pseudo(SB_PAYLOAD, 7);
            let sb = build(lanes, &payload);
            assert_eq!(sb.len(), SB_CHARS);
            let d = extract(lanes, &sb);
            assert_eq!(d.payload, payload);
            assert_eq!((d.corrected, d.uncorrectable), (0, false));
            // one corrupted character damages two bytes in two different RS blocks: both corrected
            let mut bad = sb.clone();
            bad[777] ^= 0xA5C3;
            let d = extract(lanes, &bad);
            assert_eq!(d.payload, payload);
            assert_eq!((d.corrected, d.uncorrectable), (2, false), "{lanes:?}");
            // two corrupted characters in one RS block's reach: still within t = 2 per block
            let mut bad2 = sb.clone();
            bad2[10] ^= 0x1111;
            bad2[1700] ^= 0x2222;
            let d = extract(lanes, &bad2);
            assert_eq!(d.payload, payload);
            assert_eq!(d.corrected, 4);
            // a burst of characters beyond t in one block is uncorrectable (the RS blocks involved are reported)
            let mut bad3 = sb.clone();
            for w in &mut bad3[100..110] {
                *w ^= 0xFFFF;
            }
            let d = extract(lanes, &bad3);
            assert!(d.uncorrectable || d.payload != payload, "ten corrupted characters cannot be silently right");
        }
    }
}
