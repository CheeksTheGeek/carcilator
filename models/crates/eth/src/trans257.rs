// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 64B/66B to 256B/257B transcoder of IEEE 802.3-2022 91.5.2.5 (transmit) and 91.5.3.5 (receive), the same function in Clause 108 (25GBASE-R RS-FEC), Clause 119
//! (200GBASE-R / 400GBASE-R) and Clause 172. Four 66-bit blocks of the PCS (already scrambled) become one 257-bit block; a control block loses the second nibble (in
//! transmission order) of its block type field, which the receiver restores from the first nibble (Figure 82-5) and re-scrambles with the bits of the block before it.
//!
//! Bit vectors are `[u8]` with one bit per element and index 0 the first transmitted bit: a 66-bit block is the two sync header bits then payload bits 0..63.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::pcs::Block;

/// The 66 bits of a block, first transmitted first.
pub fn block_bits(b: &Block) -> [u8; 66] {
    let mut v = [0u8; 66];
    v[0] = b.hdr & 1;
    v[1] = b.hdr >> 1 & 1;
    for i in 0..64 {
        v[2 + i] = (b.payload >> i & 1) as u8;
    }
    v
}

pub fn bits_block(v: &[u8]) -> Block {
    let mut p = 0u64;
    for i in 0..64 {
        p |= u64::from(v[2 + i] & 1) << i;
    }
    Block { hdr: (v[0] & 1) | (v[1] & 1) << 1, payload: p }
}

/// The high nibble of the block type for a given low nibble (Figure 82-5 / Figure 49-7: the block type of a control block is one of fifteen values whose low nibbles are
/// all different); `None` when the nibble is not the low nibble of a block type.
pub fn type_high_nibble(low: u8) -> Option<u8> {
    const T: [u8; 15] = [0x1E, 0x2D, 0x33, 0x66, 0x55, 0x78, 0x4B, 0x87, 0x99, 0xAA, 0xB4, 0xCC, 0xD2, 0xE1, 0xFF];
    T.iter().find(|&&t| t & 0xF == low).map(|&t| t >> 4)
}

/// Transcode four blocks to a 257-bit block (scrambled header bits included): the transcoder of 91.5.2.5.
pub fn encode(blocks: &[Block; 4]) -> [u8; 257] {
    encode_with(blocks, true)
}

/// The transcoder of 119.2.4.2 (and 172.2.4.4): "differs from that described in 91.5.2.5, there is no scrambling of the first 5 bits since this clause scrambles the complete
/// 257-bit blocks after transcoding"; its input are the unscrambled 66-bit blocks.
pub fn encode_119(blocks: &[Block; 4]) -> [u8; 257] {
    encode_with(blocks, false)
}

fn encode_with(blocks: &[Block; 4], scramble_first_five: bool) -> [u8; 257] {
    let coded: Vec<[u8; 66]> = blocks.iter().map(block_bits).collect();
    let mut x = [0u8; 257];
    let all_data = coded.iter().all(|c| c[0] == 0 && c[1] == 1);
    if all_data {
        x[0] = 1;
        for j in 0..4 {
            for i in 0..64 {
                x[64 * j + 1 + i] = coded[j][2 + i];
            }
        }
    } else {
        let valid = coded.iter().all(|c| c[0] != c[1]);
        x[0] = 0;
        let mut c = 0;
        if valid {
            for j in 0..4 {
                x[j + 1] = coded[j][1];
            }
            c = (0..4).find(|&j| coded[j][0] == 1).unwrap();
        } else {
            for j in 0..4 {
                x[j + 1] = 1;
            }
        }
        let mut p = [0u8; 256];
        for j in 0..4 {
            for i in 0..64 {
                p[64 * j + i] = coded[j][2 + i];
            }
        }
        // omit payload bits 64c+4 .. 64c+7
        for m in 0..(64 * c + 4) {
            x[5 + m] = p[m];
        }
        for m in 0..(256 - (64 * c + 8)) {
            x[64 * c + 9 + m] = p[64 * c + 8 + m];
        }
    }
    let x0 = x;
    if scramble_first_five {
        for i in 0..5 {
            x[i] = x0[i] ^ x0[8 + i];
        }
    }
    x
}

/// The reverse transcoder of 119.2.5.7: the four blocks of a 257-bit block (header bit 0 = 1: four data blocks; else the sync header bits <4:1> say which blocks are control blocks,
/// the omitted second nibble of the block type of the first control block is restored from its first nibble).
pub fn decode_119(rx: &[u8; 257]) -> [Block; 4] {
    let mut coded = [[0u8; 66]; 4];
    if rx[0] == 1 {
        for j in 0..4 {
            coded[j][1] = 1;
            for i in 0..64 {
                coded[j][2 + i] = rx[64 * j + 1 + i];
            }
        }
    } else {
        let c = (0..4).find(|&j| rx[j + 1] == 0).unwrap_or(0);
        let mut p = [0u8; 256];
        for m in 0..(64 * c + 4) {
            p[m] = rx[5 + m];
        }
        for m in 0..(256 - (64 * c + 8)) {
            p[64 * c + 8 + m] = rx[64 * c + 9 + m];
        }
        let low = p[64 * c] | p[64 * c + 1] << 1 | p[64 * c + 2] << 2 | p[64 * c + 3] << 3;
        let high = type_high_nibble(low).unwrap_or(0);
        for i in 0..4 {
            p[64 * c + 4 + i] = high >> i & 1;
        }
        for j in 0..4 {
            coded[j][0] = u8::from(rx[j + 1] == 0);
            coded[j][1] = rx[j + 1];
            for i in 0..64 {
                coded[j][2 + i] = p[64 * j + i];
            }
        }
    }
    [bits_block(&coded[0]), bits_block(&coded[1]), bits_block(&coded[2]), bits_block(&coded[3])]
}

/// The receive transcoder: keeps the last block of the previous group (the scrambler history of the block type nibble).
#[derive(Clone, Debug)]
pub struct Decoder {
    prev: [u8; 66],
}

impl Default for Decoder {
    fn default() -> Self {
        // 2 sync bits then a zero history until the first group has passed
        Decoder { prev: [0; 66] }
    }
}

impl Decoder {
    /// Transcode one 257-bit block back to four 66-bit blocks.
    pub fn decode(&mut self, rx: &[u8; 257]) -> [Block; 4] {
        self.decode_checked(rx).0
    }

    /// As `decode`; the flag is false when the 257-bit block cannot be the transcoding of four valid 66-bit blocks: the form that carries invalid sync headers, or a control
    /// block whose block type nibble does not restore (91.5.3.5 f2, i2, a3).
    pub fn decode_checked(&mut self, rx: &[u8; 257]) -> ([Block; 4], bool) {
        let mut valid = true;
        let mut x = *rx;
        for i in 0..5 {
            x[i] = rx[i] ^ rx[8 + i];
        }
        let mut coded = [[0u8; 66]; 4];
        if x[0] == 1 {
            for j in 0..4 {
                coded[j][0] = 0;
                coded[j][1] = 1;
                for i in 0..64 {
                    coded[j][2 + i] = x[64 * j + 1 + i];
                }
            }
        } else {
            let first_ctl = (0..4).find(|&j| x[j + 1] == 0);
            let c = first_ctl.unwrap_or(0);
            let mut p = [0u8; 256];
            for m in 0..(64 * c + 4) {
                p[m] = x[5 + m];
            }
            for m in 0..(256 - (64 * c + 8)) {
                p[64 * c + 8 + m] = x[64 * c + 9 + m];
            }
            for j in 0..4 {
                for i in 0..64 {
                    coded[j][2 + i] = p[64 * j + i];
                }
            }
            let prev: [u8; 66] = if c == 0 { self.prev } else { coded[c - 1] };
            let h = if first_ctl.is_some() {
                let g: Vec<u8> = (0..4).map(|i| coded[c][2 + i] ^ prev[i + 8] ^ prev[i + 27]).collect();
                let low = g[0] | g[1] << 1 | g[2] << 2 | g[3] << 3;
                type_high_nibble(low).unwrap_or(0)
            } else {
                0
            };
            if first_ctl.is_some() {
                for j in 0..4 {
                    if x[j + 1] == 0 {
                        coded[j][0] = 1;
                        coded[j][1] = 0;
                    } else {
                        coded[j][0] = 0;
                        coded[j][1] = 1;
                    }
                }
                if h == 0 {
                    coded[c][1] = 1;
                    valid = false;
                }
            } else {
                valid = false;
                coded[0][0] = 0;
                coded[0][1] = 0;
                coded[2][0] = 0;
                coded[2][1] = 0;
                coded[1][0] = 1;
                coded[1][1] = 1;
                coded[3][0] = 1;
                coded[3][1] = 1;
            }
            for i in 0..4 {
                let s = (h >> i & 1) ^ prev[i + 12] ^ prev[i + 31];
                coded[c][6 + i] = s;
            }
        }
        self.prev = coded[3];
        ([bits_block(&coded[0]), bits_block(&coded[1]), bits_block(&coded[2]), bits_block(&coded[3])], valid)
    }
}
