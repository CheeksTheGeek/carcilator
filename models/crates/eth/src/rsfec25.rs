// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RS-FEC sublayer of 25GBASE-R (IEEE 802.3-2022 Clause 108, the 25GBASE-R PCS being the Clause 49 PCS at 25.78125 Gb/s, Clause 107): the 64B/66B blocks are transcoded four at a
//! time to 257-bit blocks (108.5.2.3 = 91.5.2.5), twenty form the message of an RS(528,514) codeword (108.5.2.5 = 91.5.2.7), and a codeword marker (a 257-bit block of four alignment
//! markers followed by a zero bit, BIP3 = 0x33, BIP7 = 0xCC) replaces the first block of every 1024th codeword (108.5.2.4). `Rs25Tx` is the golden transmit function,
//! `Rs25Checker` judges the symbol stream of a transmitting RS-FEC (rules ETH-Q1 .. Q4; the interface delivers a `start` indication on the first symbols of a codeword, defined here),
//! `Rs25RxJudge` a receiving decoder (ETH-Q5).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::mlpcs::{AM40, AM100};
use crate::pcs::{Block, PcsChecker};
use crate::rs::{self, Rs, syms_to_bits};
use crate::rules::{Log, PcsRule, Rs25Rule};
use crate::trans257::{self, block_bits};
use periph::Ps;

/// Codewords between codeword markers (108.5.2.4: every 1024th codeword).
pub const CWM_CODEWORDS: u64 = 1024;

/// `tx_cwm<256:0>`: bits <65:2> of the markers of PCS lanes 0 (Table 82-2) and 1, 2, 3 (Table 82-3) with BIP3 0x33 and BIP7 0xCC, then a zero bit (108.5.2.4 a) to e)).
pub fn cwm() -> [u8; 257] {
    let ms = [AM100[0], AM40[1], AM40[2], AM40[3]];
    let mut v = [0u8; 257];
    for (l, m) in ms.iter().enumerate() {
        let bytes = [m[0], m[1], m[2], 0x33, !m[0], !m[1], !m[2], 0xCC];
        for (k, b) in bytes.iter().enumerate() {
            for i in 0..8 {
                v[64 * l + 8 * k + i] = b >> i & 1;
            }
        }
    }
    v
}

/// Golden transmitter: blocks in, codewords out (the stream starts with a codeword marker).
pub struct Rs25Tx {
    pub rs: Rs,
    idx: u64,
    pending: Vec<Block>,
    /// codewords between markers (`CWM_CODEWORDS`; a test may change it)
    pub period: u64,
    pub tweak_cwm: Option<Box<dyn FnMut(u64, &mut [u8; 257])>>,
}

impl Default for Rs25Tx {
    fn default() -> Self {
        Rs25Tx::new()
    }
}

impl Rs25Tx {
    pub fn new() -> Rs25Tx {
        Rs25Tx { rs: Rs::new(528, 514), idx: 0, pending: Vec::new(), period: CWM_CODEWORDS, tweak_cwm: None }
    }

    fn want(&self) -> usize {
        if self.idx.is_multiple_of(self.period) { 76 } else { 80 }
    }

    /// One 66-bit block; returns a codeword when this block completes one.
    pub fn block(&mut self, b: Block) -> Option<Vec<u16>> {
        self.pending.push(b);
        if self.pending.len() < self.want() {
            return None;
        }
        let mut bits: Vec<u8> = Vec::new();
        if self.idx.is_multiple_of(self.period) {
            let mut c = cwm();
            if let Some(f) = self.tweak_cwm.as_mut() {
                f(self.idx / self.period, &mut c);
            }
            bits.extend_from_slice(&c);
        }
        for g in self.pending.chunks(4) {
            bits.extend_from_slice(&trans257::encode(&[g[0], g[1], g[2], g[3]]));
        }
        self.pending.clear();
        self.idx += 1;
        Some(self.rs.encode(&rs::bits_to_syms(&bits)))
    }
}

/// Judges the symbol stream of a transmitting 25GBASE-R RS-FEC.
pub struct Rs25Checker {
    pub rs: Rs,
    pub log: Log<Rs25Rule>,
    pub pcs: PcsChecker,
    pub pcs_log: Log<PcsRule>,
    pcs_moved: usize,
    cw: Vec<u16>,
    open: bool,
    idx: u64,
    cwm_at: Option<u64>,
    dec: trans257::Decoder,
    pub codewords: u64,
    pub markers: u64,
    pub blocks: u64,
}

impl Default for Rs25Checker {
    fn default() -> Self {
        Rs25Checker::new()
    }
}

impl Rs25Checker {
    pub fn new() -> Rs25Checker {
        Rs25Checker { rs: Rs::new(528, 514), log: Log::default(), pcs: PcsChecker::new(), pcs_log: Log::default(), pcs_moved: 0, cw: Vec::new(), open: false, idx: 0, cwm_at: None, dec: trans257::Decoder::default(), codewords: 0, markers: 0, blocks: 0 }
    }

    /// One clock: four symbols and `start` (they are the first four symbols of a codeword).
    pub fn symbols(&mut self, t: Ps, syms: [u16; 4], start: bool) {
        if start {
            self.cw.clear();
            self.open = true;
        }
        if !self.open {
            return;
        }
        self.cw.extend_from_slice(&syms);
        if self.cw.len() >= 528 {
            self.open = false;
            let cw = std::mem::take(&mut self.cw);
            self.codeword(t, cw);
        }
    }

    fn flush_pcs(&mut self) {
        while self.pcs_moved < self.pcs.log.v.len() {
            let v = self.pcs.log.v[self.pcs_moved].clone();
            self.pcs_moved += 1;
            self.pcs_log.v.push(v);
        }
    }

    fn codeword(&mut self, t: Ps, mut cw: Vec<u16>) {
        self.codewords += 1;
        let idx = self.idx;
        self.idx += 1;
        if !self.rs.is_codeword(&cw) {
            self.log.report(Rs25Rule::Parity, t, format!("codeword {idx}: the parity symbols are not those of RS(528, 514)"));
            let mut c2 = cw.clone();
            if matches!(self.rs.decode(&mut c2), rs::Decode::Corrected(_)) {
                cw = c2;
            }
        }
        let bits = syms_to_bits(&cw[..514]);
        let want = cwm();
        // a codeword marker block: lane 0's fixed bytes at the start and their inversion (bits 32..56)
        let m0 = AM100[0];
        let shaped = (0..3).all(|k| (0..8).all(|i| bits[8 * k + i] == m0[k] >> i & 1)) && (0..3).all(|k| (0..8).all(|i| bits[32 + 8 * k + i] == !m0[k] >> i & 1));
        let mut at = 0;
        if shaped {
            if let Some(prev) = self.cwm_at {
                if idx - prev != crate::mutation::lim("Q4.period", CWM_CODEWORDS as i64) as u64 {
                    self.log.report(Rs25Rule::CwmPeriod, t, format!("codeword marker {} codewords after the previous one, {CWM_CODEWORDS} required", idx - prev));
                }
            }
            self.cwm_at = Some(idx);
            self.markers += 1;
            if bits[..257] != want[..] {
                self.log.report(Rs25Rule::CwmContent, t, "the codeword marker differs from tx_cwm (four markers, BIP3 0x33, BIP7 0xCC, zero bit)".into());
            }
            at = 257;
        } else if let Some(prev) = self.cwm_at {
            if idx - prev == CWM_CODEWORDS {
                self.log.report(Rs25Rule::CwmPeriod, t, format!("no codeword marker in codeword {idx}, {CWM_CODEWORDS} codewords after the previous one"));
            }
        }
        if self.cwm_at.is_none() {
            return;
        }
        while at + 257 <= bits.len() {
            let mut x = [0u8; 257];
            x.copy_from_slice(&bits[at..at + 257]);
            at += 257;
            let (blocks, valid) = self.dec.decode_checked(&x);
            if !valid {
                self.log.report(Rs25Rule::Transcode, t, "a 257-bit block is not the transcoding of four valid 66-bit blocks".into());
                self.pcs.finish();
                self.flush_pcs();
                self.pcs = PcsChecker::new();
                self.pcs_moved = 0;
                continue;
            }
            for b in blocks {
                self.pcs.block(t, &b);
                self.blocks += 1;
            }
        }
    }

    pub fn finish(&mut self) {
        self.pcs.finish();
        self.flush_pcs();
    }
}

/// Compares a receiving 25GBASE-R RS-FEC decoder with the model (ETH-Q5).
pub struct Rs25RxJudge {
    pub rs: Rs,
    pub log: Log<Rs25Rule>,
}

impl Default for Rs25RxJudge {
    fn default() -> Self {
        Rs25RxJudge::new()
    }
}

impl Rs25RxJudge {
    pub fn new() -> Rs25RxJudge {
        Rs25RxJudge { rs: Rs::new(528, 514), log: Log::default() }
    }

    pub fn codeword(&mut self, t: Ps, sent: &[u16], rx: &[u16], delivered: &[u16], flagged: bool) {
        let mut c = rx.to_vec();
        let ok = !matches!(self.rs.decode(&mut c), rs::Decode::Uncorrectable);
        if ok {
            if flagged || delivered != sent {
                self.log.report(Rs25Rule::Correction, t, "a codeword within the correction capability is not delivered corrected".into());
            }
        } else if !flagged {
            self.log.report(Rs25Rule::Correction, t, "an uncorrectable codeword is not flagged".into());
        }
    }
}

/// The 66 bits of blocks, for tests.
pub fn blocks_bits(b: &[Block]) -> Vec<u8> {
    b.iter().flat_map(|x| block_bits(x).to_vec()).collect()
}
