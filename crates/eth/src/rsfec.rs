// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Reed-Solomon FEC sublayer of 100GBASE-R (IEEE 802.3-2022 Clause 91): the 64B/66B blocks of the 20 PCS lanes (alignment markers removed) are transcoded four at a time to
//! 257-bit blocks (91.5.2.5), twenty 257-bit blocks form the message of an RS(528,514) or RS(544,514) codeword (91.5.2.7), the 20 alignment markers of a marker round are
//! mapped to 1285 bits and replace the first five blocks of every 4096th codeword (91.5.2.6, Figure 91-4), and the symbols go round robin to 4 FEC lanes (91.5.2.8).
//!
//! `RsTx` is the golden transmit function (used by the tests). `RsChecker` judges the symbol stream of the 4 FEC lanes of a transmitting RS-FEC (rules ETH-S1 .. S7):
//! it assembles codewords (the interface delivers a `start` indication on the first symbols of a codeword: 94.2.1.1.1 defines it for 100GBASE-KP4, it is used here for every
//! RS(n,514) interface: defined here), decodes them back to 66-bit blocks and judges those with the Clause 49 block rules.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::mlpcs::{AM100, Bip, am_block, am_shape};
use crate::pcs::{Block, PcsChecker};
use crate::rs::{self, Rs, syms_to_bits};
use crate::rules::{Log, PcsRule, RsRule};
use crate::trans257::{self, block_bits};
use periph::Ps;

/// Codewords between alignment marker mappings (91.5.2.6: every 4096th codeword).
pub const AM_CODEWORDS: u64 = 4096;
/// Message bits of the mapped alignment markers (1280 + 5 pad).
pub const AM_BITS: usize = 1285;
/// The 257-bit blocks of a message.
pub const MSG_BLOCKS: usize = 20;
const PAD_A: [u8; 5] = [1, 0, 1, 0, 0]; // 00101 with the leftmost bit at the highest index: bit 1280 first
const PAD_B: [u8; 5] = [0, 1, 0, 1, 1]; // 11010

/// The fixed-byte entry (`M0..M2`) a mapped marker of PCS lane `x` carries: lanes 0..3 the entry of lane 0, lanes 16..19 that of lane 16 with a four-lane PMD (91.5.2.6 a).
pub fn am_y(x: usize, four_lane: bool) -> usize {
    if x <= 3 {
        0
    } else if x >= 16 && four_lane {
        16
    } else {
        x
    }
}

/// `am_txmapped<1284:0>` (bit 0 first) for the 20 markers with the given BIP3 values; `pad_a`: the pad value 00101 (else 11010).
pub fn am_mapped(bip3: &[u8; 20], four_lane: bool, pad_a: bool) -> Vec<u8> {
    // amp_tx_x<63:0>: M0 M1 M2 (24 bits, octets LSB first), BIP3, M4 M5 M6 (inverted), BIP7 = ~BIP3
    let mut amp = [[0u8; 64]; 20];
    for x in 0..20 {
        let m = AM100[am_y(x, four_lane)];
        let bytes = [m[0], m[1], m[2], bip3[x], !m[0], !m[1], !m[2], !bip3[x]];
        for (k, b) in bytes.iter().enumerate() {
            for i in 0..8 {
                amp[x][8 * k + i] = b >> i & 1;
            }
        }
    }
    let mut out = vec![0u8; AM_BITS];
    for i in 0..4 {
        // row i: amp_tx_{i+4j} for j = 0..4 concatenated: 320 bits
        let mut row = Vec::with_capacity(320);
        for j in 0..5 {
            row.extend_from_slice(&amp[i + 4 * j]);
        }
        for k in 0..32 {
            let y = i + 4 * k;
            out[10 * y..10 * y + 10].copy_from_slice(&row[10 * k..10 * k + 10]);
        }
    }
    out[1280..1285].copy_from_slice(if pad_a { &PAD_A } else { &PAD_B });
    out
}

/// The fields of mapped markers: per PCS lane `(M0..M2, BIP3, M4..M6, BIP7)`, and the pad.
pub struct AmFields {
    pub m012: [[u8; 3]; 20],
    pub bip3: [u8; 20],
    pub m456: [[u8; 3]; 20],
    pub bip7: [u8; 20],
    pub pad: [u8; 5],
}

/// The inverse of `am_mapped` (91.5.3.7).
pub fn am_unmap(bits: &[u8]) -> AmFields {
    let mut rows = [[0u8; 320]; 4];
    for i in 0..4 {
        for k in 0..32 {
            let y = i + 4 * k;
            rows[i][10 * k..10 * k + 10].copy_from_slice(&bits[10 * y..10 * y + 10]);
        }
    }
    let byte = |r: &[u8], o: usize| (0..8).fold(0u8, |v, i| v | (r[o + i] & 1) << i);
    let mut f = AmFields { m012: [[0; 3]; 20], bip3: [0; 20], m456: [[0; 3]; 20], bip7: [0; 20], pad: [0; 5] };
    for x in 0..20 {
        let (i, j) = (x % 4, x / 4);
        let r = &rows[i][64 * j..64 * j + 64];
        f.m012[x] = [byte(r, 0), byte(r, 8), byte(r, 16)];
        f.bip3[x] = byte(r, 24);
        f.m456[x] = [byte(r, 32), byte(r, 40), byte(r, 48)];
        f.bip7[x] = byte(r, 56);
    }
    f.pad.copy_from_slice(&bits[1280..1285]);
    f
}

/// Transmit golden model: feed rounds of 20 blocks (one per PCS lane, aligned, in lane order); codewords come out as 10-bit symbols. The stream starts at the first marker round.
pub struct RsTx {
    pub rs: Rs,
    pub four_lane: bool,
    started: bool,
    pad_a: bool,
    bits: Vec<u8>,
    need_rounds: usize,
    rounds: usize,
    pending: Vec<Block>,
    /// fault injection: may change the 1285 mapped marker bits of a marker codeword (called with the 0-based marker codeword number) before they are encoded
    pub tweak_am: Option<Box<dyn FnMut(usize, &mut Vec<u8>)>>,
    am_count: usize,
}

impl RsTx {
    pub fn new(n: usize, four_lane: bool) -> RsTx {
        RsTx { rs: Rs::new(n, 514), four_lane, started: false, pad_a: true, bits: Vec::new(), need_rounds: 4, rounds: 0, pending: Vec::new(), tweak_am: None, am_count: 0 }
    }

    /// One round; returns the symbols of a codeword when this round completes one.
    pub fn round(&mut self, round: &[Block]) -> Option<Vec<u16>> {
        assert_eq!(round.len(), 20);
        let is_am = round.iter().all(|b| am_shape(b).is_some());
        if is_am {
            let mut bip3 = [0u8; 20];
            for (x, b) in round.iter().enumerate() {
                bip3[x] = am_shape(b).unwrap().1;
            }
            self.bits = am_mapped(&bip3, self.four_lane, self.pad_a);
            self.pad_a = !self.pad_a;
            if let Some(f) = self.tweak_am.as_mut() {
                f(self.am_count, &mut self.bits);
            }
            self.am_count += 1;
            self.started = true;
            self.need_rounds = 3;
            self.rounds = 0;
            self.pending.clear();
            return None;
        }
        if !self.started {
            return None;
        }
        self.pending.extend_from_slice(round);
        self.rounds += 1;
        if self.rounds < self.need_rounds {
            return None;
        }
        for g in self.pending.chunks(4) {
            let x = trans257::encode(&[g[0], g[1], g[2], g[3]]);
            self.bits.extend_from_slice(&x);
        }
        let msg = rs::bits_to_syms(&self.bits);
        let cw = self.rs.encode(&msg);
        self.bits.clear();
        self.pending.clear();
        self.rounds = 0;
        self.need_rounds = 4;
        Some(cw)
    }
}

/// Judges the symbol stream of a transmitting RS-FEC at the PMA service interface.
pub struct RsChecker {
    pub rs: Rs,
    pub four_lane: bool,
    pub log: Log<RsRule>,
    pub pcs: PcsChecker,
    /// the Clause 49 block violations of the reassembled stream (a group that cannot be transcoded restarts the block checker: it is judged as ETH-S3 only)
    pub pcs_log: Log<PcsRule>,
    pcs_moved: usize,
    cw: Vec<u16>,
    open: bool,
    cw_idx: u64,
    am_cw: Option<u64>,
    last_pad_a: Option<bool>,
    dec: trans257::Decoder,
    agg: u64,
    lane_bip: Vec<Bip>,
    lane_am: Vec<bool>,
    pub codewords: u64,
    pub am_groups: u64,
    pub blocks: u64,
}

impl RsChecker {
    pub fn new(n: usize, four_lane: bool) -> RsChecker {
        RsChecker {
            rs: Rs::new(n, 514),
            four_lane,
            log: Log::default(),
            pcs: PcsChecker::new(),
            pcs_log: Log::default(),
            pcs_moved: 0,
            cw: Vec::new(),
            open: false,
            cw_idx: 0,
            am_cw: None,
            last_pad_a: None,
            dec: trans257::Decoder::default(),
            agg: 0,
            lane_bip: vec![Bip::default(); 20],
            lane_am: vec![false; 20],
            codewords: 0,
            am_groups: 0,
            blocks: 0,
        }
    }

    /// One clock: the symbols of FEC lanes 0..3 (lane `i` carries symbols `i, i + 4, ..` of a codeword) and `start`: they are the first four symbols of a codeword.
    pub fn symbols(&mut self, t: Ps, syms: [u16; 4], start: bool) {
        if start {
            self.cw.clear();
            self.open = true;
        }
        if !self.open {
            return;
        }
        self.cw.extend_from_slice(&syms);
        if self.cw.len() >= self.rs.n {
            self.open = false;
            let cw = std::mem::take(&mut self.cw);
            self.codeword(t, cw);
        }
    }

    fn codeword(&mut self, t: Ps, mut cw: Vec<u16>) {
        self.codewords += 1;
        let idx = self.cw_idx;
        self.cw_idx += 1;
        if !self.rs.is_codeword(&cw) {
            // a lane permutation that makes it a codeword is a distribution fault, anything else a parity fault
            let mut fixed = None;
            let perms: Vec<[usize; 4]> = (0..24).map(perm4).filter(|p| *p != [0, 1, 2, 3]).collect();
            for p in perms {
                let c2: Vec<u16> = cw.chunks(4).flat_map(|g| p.iter().map(|&k| g[k]).collect::<Vec<u16>>()).collect();
                if self.rs.is_codeword(&c2) {
                    fixed = Some(c2);
                    break;
                }
            }
            match fixed {
                Some(c2) => {
                    self.log.report(RsRule::Distribution, t, "the symbols are not distributed round robin to FEC lanes 0..3 (a lane permutation makes the codeword valid)".into());
                    cw = c2;
                }
                None => {
                    self.log.report(RsRule::Parity, t, format!("codeword {idx}: the parity symbols are not those of RS({}, 514)", self.rs.n));
                    // judge the rest of the stream as a receiver would: with the symbol errors corrected when they are within t
                    let mut c2 = cw.clone();
                    if matches!(self.rs.decode(&mut c2), rs::Decode::Corrected(_)) {
                        cw = c2;
                    }
                }
            }
        }
        let bits = syms_to_bits(&cw[..514]);
        // a marker codeword: the mapped markers of PCS lanes 0..3 carry the fixed bytes of lane 0 and their inversion (91.5.2.6 a)
        let shaped = {
            let f = am_unmap(&bits[..AM_BITS]);
            let m0 = AM100[0];
            // at least two of the four lanes show the pattern (one damaged lane is a mapping fault, not a missing marker group)
            (0..4).filter(|&x| f.m012[x] == m0 && f.m456[x] == [!m0[0], !m0[1], !m0[2]]).count() >= 2
        };
        let mut at = 0;
        if shaped {
            if let Some(prev) = self.am_cw {
                if idx - prev != crate::mutation::lim("S5.period", AM_CODEWORDS as i64) as u64 {
                    self.log.report(RsRule::AmPeriod, t, format!("mapped alignment markers {} codewords after the previous ones, {AM_CODEWORDS} required", idx - prev));
                }
            }
            let joining = self.am_cw.is_none();
            self.am_cw = Some(idx);
            self.am_groups += 1;
            self.am(t, &bits[..AM_BITS]);
            if joining {
                // the block type nibble of the first control block after the join cannot be restored without the block before it: the lanes' parity is judged from the next interval on
                self.lane_am.iter_mut().for_each(|a| *a = false);
            }
            at = AM_BITS;
        } else if let Some(prev) = self.am_cw {
            if idx - prev == AM_CODEWORDS {
                self.log.report(RsRule::AmPeriod, t, format!("no mapped alignment markers in codeword {idx}, {AM_CODEWORDS} codewords after the previous ones"));
            }
        }
        if self.am_cw.is_none() {
            return; // before the first marker the lane alignment is unknown
        }
        while at + 257 <= bits.len() {
            let mut x = [0u8; 257];
            x.copy_from_slice(&bits[at..at + 257]);
            at += 257;
            let (blocks, valid) = self.dec.decode_checked(&x);
            if !valid {
                self.log.report(RsRule::Transcode, t, "a 257-bit block is not the transcoding of four valid 66-bit blocks (91.5.3.5)".into());
                self.restart_pcs();
                // the lanes' parity cannot be followed through a group that does not transcode: it is not judged at the next markers
                self.lane_am.iter_mut().for_each(|a| *a = false);
                self.agg += 4;
                continue;
            }
            for b in blocks {
                let lane = (self.agg % 20) as usize;
                self.agg += 1;
                self.lane_bip[lane].add(&b);
                self.pcs.block(t, &b);
                self.blocks += 1;
            }
        }
    }

    /// The mapped marker group of an AM codeword.
    fn am(&mut self, t: Ps, bits: &[u8]) {
        let f = am_unmap(bits);
        for x in 0..20 {
            let m = AM100[am_y(x, self.four_lane)];
            if f.m012[x] != m || f.m456[x] != [!m[0], !m[1], !m[2]] || f.bip7[x] != !f.bip3[x] {
                self.log.report(RsRule::AmMap, t, format!("PCS lane {x}: the mapped marker fixed bytes are not those of Table 82-2 (lane {}), their inversion and BIP7 = ~BIP3", am_y(x, self.four_lane)));
                break;
            }
        }
        if f.pad != PAD_A && f.pad != PAD_B {
            self.log.report(RsRule::AmPad, t, format!("the 5 pad bits are {:?}, 00101 or 11010 required", f.pad));
        } else {
            let a = f.pad == PAD_A;
            if self.last_pad_a == Some(a) {
                self.log.report(RsRule::AmPad, t, "the pad value does not alternate between 00101 and 11010".into());
            }
            self.last_pad_a = Some(a);
        }
        // BIP3 of every PCS lane: the parity of the blocks of the lane since (and including) the previous marker
        for x in 0..20 {
            if self.lane_am[x] && self.lane_bip[x].acc_for_check() != f.bip3[x] {
                self.log.report(RsRule::Bip3, t, format!("PCS lane {x}: BIP3 {:02X} carried, {:02X} computed over the lane's blocks", f.bip3[x], self.lane_bip[x].acc_for_check()));
            }
            let b = am_block(AM100[x], f.bip3[x]);
            self.lane_bip[x] = Bip::default();
            self.lane_bip[x].add(&b);
            self.lane_am[x] = true;
        }
        self.agg = 0;
    }

    fn flush_pcs(&mut self) {
        while self.pcs_moved < self.pcs.log.v.len() {
            let v = self.pcs.log.v[self.pcs_moved].clone();
            self.pcs_moved += 1;
            self.pcs_log.v.push(v);
        }
    }

    fn restart_pcs(&mut self) {
        self.pcs.finish();
        self.flush_pcs();
        self.pcs = PcsChecker::new();
        self.pcs_moved = 0;
    }

    /// The Clause 49 violations found so far (call `finish` first at the end of the stream).
    pub fn pcs_violations(&mut self) -> &Log<PcsRule> {
        self.flush_pcs();
        &self.pcs_log
    }

    pub fn finish(&mut self) {
        self.pcs.finish();
        self.flush_pcs();
    }
}

/// Compares a receiving RS-FEC decoder with the model (ETH-S8): `sent` is the message sent, `rx` the codeword received (with symbol errors), `delivered` the message symbols the
/// decoder delivers and `flagged` whether it flagged the codeword uncorrected.
pub struct RsRxJudge {
    pub rs: Rs,
    pub log: Log<RsRule>,
}

impl RsRxJudge {
    pub fn new(n: usize) -> RsRxJudge {
        RsRxJudge { rs: Rs::new(n, 514), log: Log::default() }
    }

    pub fn codeword(&mut self, t: Ps, sent: &[u16], rx: &[u16], delivered: &[u16], flagged: bool) {
        let mut c = rx.to_vec();
        let o = self.rs.decode(&mut c);
        let want_ok = !matches!(o, rs::Decode::Uncorrectable);
        if want_ok {
            if flagged || delivered != sent {
                self.log.report(RsRule::Correction, t, "a codeword within the correction capability is not delivered corrected".into());
            }
        } else if !flagged {
            self.log.report(RsRule::Correction, t, "an uncorrectable codeword is not flagged".into());
        }
    }
}

/// The `k`-th permutation of 0..4.
fn perm4(k: usize) -> [usize; 4] {
    let mut pool = vec![0usize, 1, 2, 3];
    let mut k = k;
    let mut out = [0usize; 4];
    for (i, f) in [6, 2, 1, 1].iter().enumerate() {
        let j = k / f;
        k %= f;
        out[i] = pool.remove(j);
    }
    out
}

/// The 66-bit blocks of a 257-bit block, for tests: bits of a block.
pub fn blocks_bits(b: &[Block]) -> Vec<u8> {
    b.iter().flat_map(|x| block_bits(x).to_vec()).collect()
}
