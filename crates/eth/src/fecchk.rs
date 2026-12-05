// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Checkers of the BASE-R FEC sublayer (IEEE 802.3-2022 Clause 74): `FecChecker` judges the FEC blocks a transmitting FEC puts on the PMA service interface (rules ETH-F1 ..
//! F3) and hands the reconstructed 64B/66B blocks to the 10GBASE-R block checker; `FecRxJudge` compares what a receiving FEC delivers and reports with the model of
//! `fec74` (ETH-F4 .. F6).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::fec74::{self, BLOCK_BITS, MSG_BITS, Outcome, Phy, pn2112};
use crate::pcs::{Block, HDR_CTRL, HDR_DATA, PcsChecker};
use crate::rules::{FecRule, Log};
use periph::Ps;

/// The reconstruction of the blocks of an FEC block with the transcode bit taken as the sync bit itself (no XOR with payload bit 8): the explanation of ETH-F3.
fn reconstruct_raw_t(msg: &[u8]) -> Vec<Block> {
    (0..fec74::BLOCKS)
        .map(|k| {
            let w = &msg[k * 65..k * 65 + 65];
            let mut p = 0u64;
            for i in 0..64 {
                p |= u64::from(w[1 + i]) << i;
            }
            Block { hdr: if w[0] == 1 { HDR_DATA } else { HDR_CTRL }, payload: p }
        })
        .collect()
}

/// Judges the FEC blocks of a transmitting FEC; the caller delivers aligned blocks of 2112 bits (as transmitted, first bit first).
pub struct FecChecker {
    pub log: Log<FecRule>,
    /// the block checker of the blocks reconstructed per 74.7.4.5
    pub pcs: PcsChecker,
    alt: PcsChecker,
    pn: Vec<u8>,
    pub blocks: u64,
    pub good: u64,
}

impl Default for FecChecker {
    fn default() -> Self {
        FecChecker::new()
    }
}

impl FecChecker {
    pub fn new() -> FecChecker {
        FecChecker { log: Log::default(), pcs: PcsChecker::new(), alt: PcsChecker::new(), pn: pn2112(), blocks: 0, good: 0 }
    }

    /// One FEC block at time `t`.
    pub fn block(&mut self, t: Ps, bits: &[u8]) {
        assert_eq!(bits.len(), BLOCK_BITS);
        self.blocks += 1;
        let desc: Vec<u8> = bits.iter().zip(&self.pn).map(|(&a, &n)| a ^ n).collect();
        let valid = |v: &[u8]| fec74::parity(&v[..MSG_BITS]) == v[MSG_BITS..].iter().fold(0u32, |a, &b| a << 1 | u32::from(b));
        let msg: Vec<u8> = if valid(&desc) {
            self.good += 1;
            desc[..MSG_BITS].to_vec()
        } else if valid(bits) {
            self.log.report(FecRule::Scrambled, t, "the FEC block is not scrambled with PN-2112 (its parity is valid without descrambling)".into());
            bits[..MSG_BITS].to_vec()
        } else {
            let inv: Vec<u8> = bits.iter().zip(&self.pn).map(|(&a, &n)| a ^ n ^ 1).collect();
            if valid(&inv) {
                self.log.report(FecRule::Scrambled, t, "the FEC block is scrambled with the complement of PN-2112".into());
                inv[..MSG_BITS].to_vec()
            } else {
                self.log.report(FecRule::Parity, t, "the 32 parity bits do not match p(x) = x^32 m(x) mod g(x)".into());
                desc[..MSG_BITS].to_vec()
            }
        };
        for (b, a) in fec74::reconstruct(&msg, &Outcome::Good, false, Phy::R10or25).into_iter().zip(reconstruct_raw_t(&msg)) {
            self.pcs.block(t, &b);
            self.alt.block(t, &a);
        }
    }

    /// End of the stream: when the reconstructed block stream is invalid but is valid with the transcode bit taken as the sync bit, the transcoder is wrong (ETH-F3); the block
    /// checker's own violations are kept otherwise.
    pub fn finish(&mut self, t: Ps) {
        self.pcs.finish();
        self.alt.finish();
        if !self.pcs.log.is_empty() && self.alt.log.is_empty() {
            self.pcs.log.v.clear();
            self.log.report(FecRule::Transcode, t, "the 64B/66B blocks are valid only when the transcode bit is the sync bit itself: T must be SH.1 XOR payload bit 8".into());
        }
    }
}

/// Compares a receiving FEC with the model.
pub struct FecRxJudge {
    pub log: Log<FecRule>,
    lock: fec74::Lock,
    pub phy: Phy,
    pub indicate: bool,
}

impl FecRxJudge {
    pub fn new(phy: Phy, indicate: bool) -> FecRxJudge {
        FecRxJudge { log: Log::default(), lock: fec74::Lock::new(), phy, indicate }
    }

    /// One FEC block: the 32 blocks sent, the (scrambled, possibly corrupted) bits the receiver got and the 32 blocks it delivered.
    pub fn block(&mut self, t: Ps, sent: &[Block], rx_bits: &[u8], delivered: &[Block]) {
        let (o, msg) = fec74::decode_bits(rx_bits);
        let want = fec74::reconstruct(&msg, &o, self.indicate, self.phy);
        match o {
            Outcome::Good | Outcome::Corrected(_) => {
                if delivered != sent {
                    // 74.7.4.5.1: the decoder corrects the block (ETH-F5); the sync-header 11 marking is the
                    // error indication (ETH-F4). A block whose payloads all arrive corrected and whose only
                    // difference is a header marked 11 is an indication defect. A wrong payload means the
                    // correction failed, whatever the headers say: a decoder that cannot correct a burst also
                    // marks the block uncorrectable, and that mark is a consequence, not a second defect.
                    let payload_ok = delivered.len() == sent.len()
                        && delivered.iter().zip(sent).all(|(d, s)| d.payload == s.payload && (d.hdr == s.hdr || d.hdr == 0b11));
                    if payload_ok {
                        self.log.report(FecRule::ErrorIndication, t, "a block of a correctable FEC block is marked with sync header 11".into());
                    } else {
                        self.log.report(FecRule::Correction, t, "the delivered blocks differ from the blocks sent although the errors are within the correction capability".into());
                    }
                }
            }
            Outcome::Uncorrectable => {
                if delivered != want.as_slice() {
                    if self.indicate {
                        self.log.report(FecRule::ErrorIndication, t, "the sync headers of an uncorrectable block are not marked as 74.7.4.5 b) requires".into());
                    } else {
                        self.log.report(FecRule::Correction, t, "an uncorrectable block is delivered differently from the model".into());
                    }
                }
            }
        }
    }

    /// A tested candidate block (`parity_good`) and the `fec_block_lock` the receiver reports after it.
    pub fn lock(&mut self, t: Ps, parity_good: bool, dut_lock: bool) {
        self.lock.block(parity_good);
        if self.lock.fec_block_lock != dut_lock {
            self.log.report(FecRule::Lock, t, format!("fec_block_lock {dut_lock} reported, the state diagram says {}", self.lock.fec_block_lock));
        }
    }
}
