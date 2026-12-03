// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The BASE-R forward error correction sublayer (IEEE 802.3-2022 Clause 74) for 10GBASE-R, 25GBASE-R, 40GBASE-R and 100GBASE-R: the shortened cyclic code (2112, 2080)
//! with `g(x) = x^32 + x^23 + x^21 + x^11 + x^2 + 1` (74.7.1, Equation 74-1), the FEC block of 32 transcoded 65-bit words and 32 parity bits (Table 74-1), the transcode bit
//! `T = SH.1 xor payload bit 8` (74.7.4.2), the PN-2112 scrambler (74.7.4.4.1), a decoder that corrects bursts of up to 11 bits, the error indication through the sync bits
//! (74.7.4.5) and the FEC lock state diagram (Figure 74-11, `n = 4`, `m = 8`).
//!
//! Bit streams are `[u8]`, one bit per element, index 0 the first transmitted bit. The code word polynomial has the first transmitted bit as its highest coefficient.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::pcs::Block;

pub const BLOCK_BITS: usize = 2112;
pub const MSG_BITS: usize = 2080;
pub const BLOCKS: usize = 32;
const G_LOW: u64 = (1 << 23) | (1 << 21) | (1 << 11) | (1 << 2) | 1;
const G_FULL: u64 = (1 << 32) | G_LOW;
/// Largest burst (bits) the decoder is required to correct (74.7.1, 74.7.4.5.1).
pub const BURST: u32 = 11;
/// FEC lock constants (74.10.2.1).
pub const LOCK_M: u32 = 8;
pub const LOCK_N: u32 = 4;

/// The PN-2112 sequence (74.7.4.4.1): the generator `1 + x^39 + x^58` free running from `S57 = 1, S(i-1) = Si xor 1`, 2112 bits.
pub fn pn2112() -> Vec<u8> {
    let mut s = [0u8; 58];
    for (i, v) in s.iter_mut().enumerate() {
        *v = u8::from((57 - i) % 2 == 0);
    }
    (0..BLOCK_BITS)
        .map(|_| {
            let out = s[38] ^ s[57];
            for i in (1..58).rev() {
                s[i] = s[i - 1];
            }
            s[0] = out;
            out
        })
        .collect()
}

/// `p(x) = x^32 m(x) mod g(x)` for the bits of `m(x)`, first bit the highest power (Equations 74-2 and 74-3): the parity word, its bit 31 transmitted first.
pub fn parity(msg: &[u8]) -> u32 {
    let mut r = 0u64;
    for &b in msg {
        let fb = (r >> 31 & 1) ^ u64::from(b & 1);
        r = (r << 1) & 0xFFFF_FFFF;
        if fb == 1 {
            r ^= G_LOW;
        }
    }
    r as u32
}

/// The 2080 message bits of 32 blocks: for each block the transcode bit then the 64 payload bits (Table 74-1).
pub fn transcode(blocks: &[Block; BLOCKS]) -> Vec<u8> {
    let mut v = Vec::with_capacity(MSG_BITS);
    for b in blocks {
        let sh1 = b.hdr >> 1 & 1;
        v.push(sh1 ^ (b.payload >> 8 & 1) as u8);
        for i in 0..64 {
            v.push((b.payload >> i & 1) as u8);
        }
    }
    v
}

/// One FEC block as transmitted: encoder, then the PN-2112 scrambler over all 2112 bits.
pub fn encode(blocks: &[Block; BLOCKS]) -> Vec<u8> {
    let mut v = transcode(blocks);
    let p = parity(&v);
    v.extend((0..32).map(|i| (p >> (31 - i) & 1) as u8));
    for (b, n) in v.iter_mut().zip(pn2112()) {
        *b ^= n;
    }
    v
}

/// `c(x) x^32 mod g(x)`: zero exactly when the 2112 bits (descrambled) are a codeword.
fn crc_all(bits: &[u8]) -> u32 {
    parity(bits)
}

fn mul_xinv(t: u64) -> u64 {
    if t & 1 == 1 { (t ^ G_FULL) >> 1 } else { t >> 1 }
}

/// The result of decoding one FEC block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// parity matched
    Good,
    /// a burst of this many bits was corrected
    Corrected(u32),
    Uncorrectable,
}

/// Decode 2112 scrambled bits: descramble, check, correct bursts of up to 11 bits. Returns the outcome and the (corrected) 2080 message bits.
pub fn decode_bits(rx: &[u8]) -> (Outcome, Vec<u8>) {
    assert_eq!(rx.len(), BLOCK_BITS);
    let mut v: Vec<u8> = rx.iter().zip(pn2112()).map(|(&a, n)| (a ^ n) & 1).collect();
    let s = crc_all(&v);
    if s == 0 {
        v.truncate(MSG_BITS);
        return (Outcome::Good, v);
    }
    // true syndrome S = c(x) mod g(x) = (c x^32 mod g) x^-32; a burst e = x^j b(x), deg b <= 10, has S = x^j b mod g: trap it by dividing by x until the syndrome is short
    let mut t = u64::from(s);
    for _ in 0..32 {
        t = mul_xinv(t);
    }
    for j in 0..BLOCK_BITS {
        if t < (1 << BURST) {
            let len = 64 - t.leading_zeros() as usize; // bits of b(x)
            if j + len <= BLOCK_BITS {
                for k in 0..len {
                    if t >> k & 1 == 1 {
                        let power = j + k;
                        v[BLOCK_BITS - 1 - power] ^= 1;
                    }
                }
                debug_assert_eq!(crc_all(&v), 0);
                v.truncate(MSG_BITS);
                return (Outcome::Corrected(len as u32), v);
            }
            break;
        }
        t = mul_xinv(t);
    }
    v.truncate(MSG_BITS);
    (Outcome::Uncorrectable, v)
}

/// How a decoder with error indication marks an uncorrectable block (74.7.4.5): the 10GBASE-R and 25GBASE-R PHYs mark blocks 1, 9, 17, 25 and 32 (indices 0, 8, 16, 24
/// and 31), the 40GBASE-R and 100GBASE-R PHYs all thirty-two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phy {
    R10or25,
    R40or100,
}

/// The 32 blocks of a decoded FEC block (the sync headers restored from the transcode bits, `T' = T xor bit 8`: 1 is data `01`, 0 is control `10`); with
/// `indicate` and an uncorrectable block the marked blocks get sync header `11`.
pub fn reconstruct(msg: &[u8], outcome: &Outcome, indicate: bool, phy: Phy) -> Vec<Block> {
    let mut out = Vec::with_capacity(BLOCKS);
    for k in 0..BLOCKS {
        let w = &msg[k * 65..k * 65 + 65];
        let mut p = 0u64;
        for i in 0..64 {
            p |= u64::from(w[1 + i]) << i;
        }
        let t = w[0] ^ (p >> 8 & 1) as u8;
        let mut hdr = if t == 1 { crate::pcs::HDR_DATA } else { crate::pcs::HDR_CTRL };
        if indicate && *outcome == Outcome::Uncorrectable {
            let marked = match phy {
                Phy::R10or25 => matches!(k, 0 | 8 | 16 | 24 | 31),
                Phy::R40or100 => true,
            };
            if marked {
                hdr = 0b11;
            }
        }
        out.push(Block { hdr, payload: p });
    }
    out
}

/// The FEC lock state diagram (Figure 74-11): one `block` call per tested FEC block.
#[derive(Clone, Debug, Default)]
pub struct Lock {
    pub fec_block_lock: bool,
    good: u32,
    invalid: u32,
}

impl Lock {
    pub fn new() -> Lock {
        Lock::default()
    }
    /// A candidate block was tested with `parity_good`; returns true when the state diagram enters SLIP (the candidate start moves by one bit).
    pub fn block(&mut self, parity_good: bool) -> bool {
        if parity_good {
            self.good += 1;
            self.invalid = 0;
            if self.good >= crate::mutation::lim("F5.n", LOCK_N as i64) as u32 {
                self.fec_block_lock = true;
            }
            false
        } else {
            self.invalid += 1;
            self.good = 0;
            if !self.fec_block_lock || self.invalid >= crate::mutation::lim("F5.m", LOCK_M as i64) as u32 {
                self.fec_block_lock = false;
                self.invalid = 0;
                true
            } else {
                false
            }
        }
    }
}

/// Bit-serial FEC block synchronisation: feeds bits, tests candidate blocks with the lock diagram and slips one bit at a time (all 2112 positions are visited).
pub struct Sync {
    buf: Vec<u8>,
    /// stream index of the candidate start
    cand: usize,
    pub lock: Lock,
    /// parity of the PN-2112 pattern alone: a received window is a codeword when `crc(window) == crc(pn)`
    pn_crc: u32,
    pub slips: u64,
    pub tested: u64,
    pub good_blocks: u64,
    /// the descrambled blocks of the locked stream (message bits of each block that passed)
    pub blocks: Vec<Vec<u8>>,
    base: usize,
}

impl Default for Sync {
    fn default() -> Self {
        Sync::new()
    }
}

impl Sync {
    pub fn new() -> Sync {
        Sync { buf: Vec::new(), cand: 0, lock: Lock::new(), pn_crc: crc_all(&pn2112()), slips: 0, tested: 0, good_blocks: 0, blocks: Vec::new(), base: 0 }
    }

    pub fn push(&mut self, bit: u8) {
        self.buf.push(bit & 1);
        while self.cand + BLOCK_BITS <= self.base + self.buf.len() {
            let a = self.cand - self.base;
            let win = &self.buf[a..a + BLOCK_BITS];
            let good = crc_all(win) == self.pn_crc;
            self.tested += 1;
            if good {
                self.good_blocks += 1;
            }
            let slip = self.lock.block(good);
            if slip {
                self.slips += 1;
                self.cand += 1;
            } else {
                if self.lock.fec_block_lock && good {
                    let d: Vec<u8> = win.iter().zip(pn2112()).map(|(&x, n)| x ^ n).collect();
                    self.blocks.push(d[..MSG_BITS].to_vec());
                }
                self.cand += BLOCK_BITS;
            }
            // keep only what a later candidate can need
            if self.cand - self.base > 4 * BLOCK_BITS {
                let drop = self.cand - self.base - BLOCK_BITS;
                self.buf.drain(..drop);
                self.base += drop;
            }
        }
    }
}
