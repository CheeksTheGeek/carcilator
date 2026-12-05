// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The transmit path of the 200GBASE-R and 400GBASE-R PCS (IEEE 802.3-2022 Clause 119) from the 257-bit transcoded blocks to the PCS lanes: scrambling of the 257-bit blocks with
//! `1 + x^39 + x^58` (119.2.4.3), the alignment marker group (119.2.4.4: per PCS lane 120 bits, 10-bit interleaved, a PRBS9 pad, the status field), the 10280-bit block with and
//! without the group (40 blocks of 257 bits), the pre-FEC distribution into two RS(544,514) messages (119.2.4.5), the encoder (119.2.4.6, `crate::rs`), the interleaving of the two
//! codewords (119.2.4.7) and the distribution to 8 or 16 PCS lanes (119.2.4.8). Clause 172 (800GBASE-R) follows the same structure with its own parameters (see `pcs172`).
//!
//! Bit vectors are `[u8]`, one bit per element, index 0 the first transmitted bit.

#![allow(clippy::needless_range_loop, clippy::collapsible_if, clippy::manual_is_multiple_of)]

use crate::am119::{AM200, AM400, AM800_F0, AM800_F1};
use crate::pcs::{BT_T, Block, HDR_CTRL, HDR_DATA, PcsChecker};
use crate::rs::{self, Rs};
use crate::trans257;
use crate::rules::{Log, Pcs119Rule};
use periph::Ps;
use std::collections::VecDeque;

/// Parameters of one of the PCS types of this structure.
#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    /// PCS lanes
    pub lanes: usize,
    /// alignment marker group: lanes x 120 bits + pad + 3 status bits = `am_blocks` x 257 bits
    pub am_blocks: usize,
    pub pad: usize,
    /// 257-bit blocks between the alignment marker group and the next one (a 10280-bit block of 40 blocks carries the group in place of `am_blocks` of them)
    pub am_period_blocks: usize,
    /// the marker encodings of the PCS lanes of this flow ({CM0, .., UM5} per lane)
    pub table: &'static [[u8; 15]],
}

pub const G200: Cfg = Cfg { lanes: 8, am_blocks: 4, pad: 65, am_period_blocks: 81920, table: &AM200 };
pub const G400: Cfg = Cfg { lanes: 16, am_blocks: 8, pad: 133, am_period_blocks: 163840, table: &AM400 };
/// Flow 0 and flow 1 of the 800GBASE-R PCS (Clause 172): each is a 400GBASE-R transmit chain with its own marker table (172.2.4.6).
pub const G800_F0: Cfg = Cfg { lanes: 16, am_blocks: 8, pad: 133, am_period_blocks: 163840, table: &AM800_F0 };
pub const G800_F1: Cfg = Cfg { lanes: 16, am_blocks: 8, pad: 133, am_period_blocks: 163840, table: &AM800_F1 };

impl Cfg {
    /// Codeword pairs between alignment marker groups (a pair carries 40 blocks of 257 bits).
    pub fn period_pairs(&self) -> u64 {
        (self.am_period_blocks / 40) as u64
    }
}

/// `am_x<119:0>`: the 15 octets of the marker of PCS lane `x`, each octet LSB first.
pub fn am_bits(cfg: &Cfg, x: usize) -> Vec<u8> {
    cfg.table[x].iter().flat_map(|&b| (0..8).map(move |i| b >> i & 1)).collect()
}

/// The PRBS9 pad generator (`x^9 + x^5 + 1`, 119.2.4.4): `n` output bits from the 9-bit seed `p` (bit i of `p` is P<i>).
pub fn prbs9(seed: u16, n: usize) -> Vec<u8> {
    let mut s = seed & 0x1FF;
    (0..n)
        .map(|_| {
            let out = (s & 1) as u8;
            let fb = (s ^ (s >> 4)) & 1; // s[n+9] = s[n] ^ s[n+4]
            s = (s >> 1) | (fb << 8);
            out
        })
        .collect()
}

/// `am_mapped`: the markers of all lanes 10-bit interleaved in pairs, then the PRBS9 pad and the 3-bit status field `sf` (`tx_am_sf<2:0>`, bit 0 first).
pub fn am_mapped(cfg: &Cfg, pad: &[u8], sf: [u8; 3]) -> Vec<u8> {
    assert_eq!(pad.len(), cfg.pad);
    let am: Vec<Vec<u8>> = (0..cfg.lanes).map(|x| am_bits(cfg, x)).collect();
    let pairs = cfg.lanes / 2;
    let mut out = vec![0u8; 12 * pairs * 20];
    for k in 0..12 {
        for j in 0..pairs {
            let (a, b) = if k % 2 == 0 { (2 * j, 2 * j + 1) } else { (2 * j + 1, 2 * j) };
            let base = 20 * pairs * k + 20 * j;
            out[base..base + 10].copy_from_slice(&am[a][10 * k..10 * k + 10]);
            out[base + 10..base + 20].copy_from_slice(&am[b][10 * k..10 * k + 10]);
        }
    }
    out.extend_from_slice(pad);
    out.extend_from_slice(&sf);
    assert_eq!(out.len(), cfg.am_blocks * 257);
    out
}

/// Scramble a 257-bit block with the self-synchronising scrambler of Equation 49-1: `state` bit i is the register stage S<i> (S<0> the newest).
pub fn scramble(state: &mut u64, block: &[u8]) -> Vec<u8> {
    block
        .iter()
        .map(|&b| {
            let x = (b & 1) ^ (*state >> 38 & 1) as u8 ^ (*state >> 57 & 1) as u8;
            *state = (*state << 1 | u64::from(x)) & ((1 << 58) - 1);
            x
        })
        .collect()
}

/// The 10280-bit block: with an alignment marker group (`am` = `Some(am_mapped)`) it holds the group and `40 - am_blocks` scrambled blocks, else 40 scrambled blocks.
pub fn block_10280(cfg: &Cfg, am: Option<&[u8]>, scrambled: &[Vec<u8>]) -> Vec<u8> {
    let mut v = Vec::with_capacity(10280);
    let n = match am {
        Some(a) => {
            v.extend_from_slice(a);
            40 - cfg.am_blocks
        }
        None => 40,
    };
    for b in &scrambled[..n] {
        v.extend_from_slice(b);
    }
    assert_eq!(v.len(), 10280);
    v
}

/// The pre-FEC distribution (119.2.4.5): messages `mA` and `mB` of 514 symbols, `m[0]` the first symbol (`m<513>`); symbol `i` of the block is bits 20i + 0..9 (bit 0 first) for
/// A and 20i + 10..19 for B.
pub fn pre_fec(block: &[u8]) -> (Vec<u16>, Vec<u16>) {
    let sym = |o: usize| (0..10).fold(0u16, |v, t| v | u16::from(block[o + t]) << t);
    ((0..514).map(|i| sym(20 * i)).collect(), (0..514).map(|i| sym(20 * i + 10)).collect())
}

/// Both codewords of a 10280-bit block, `c[0]` the first symbol (`c<543>`).
pub fn encode_pair(rs: &Rs, block: &[u8]) -> (Vec<u16>, Vec<u16>) {
    let (a, b) = pre_fec(block);
    (rs.encode(&a), rs.encode(&b))
}

/// The interleaving of two codewords (119.2.4.7): symbols of A and B alternate, swapping the order every group of 4 (200GBASE-R) or 8 (400GBASE-R) symbols; returns `tx_out` as
/// a sequence of 1088 symbols, then the PCS lane `l` carries the symbols `l, l + lanes, ..`.
pub fn interleave(cfg: &Cfg, ca: &[u16], cb: &[u16]) -> Vec<u16> {
    let per = if cfg.lanes == 8 { 4 } else { 8 };
    let groups = 544 / per;
    let mut out = Vec::with_capacity(1088);
    for k in 0..groups {
        for j in 0..per {
            let (a, b) = (ca[k * per + j], cb[k * per + j]);
            if k % 2 == 0 {
                out.push(a);
                out.push(b);
            } else {
                out.push(b);
                out.push(a);
            }
        }
    }
    out
}

/// The symbols of PCS lane `l` out of the interleaved symbol sequence.
pub fn lane_symbols(cfg: &Cfg, tx_out: &[u16], l: usize) -> Vec<u16> {
    tx_out.iter().skip(l).step_by(cfg.lanes).copied().collect()
}

/// The golden transmitter: 257-bit transcoded blocks in, symbols of the interleaved codeword pairs out; a marker group opens the first pair and every `period` pairs after.
pub struct Pcs119Tx {
    pub cfg: Cfg,
    pub rs: Rs,
    scr: u64,
    prbs: u16,
    pair: u64,
    /// pairs between marker groups (`Cfg::period_pairs`; a test may change it)
    pub period: u64,
    /// the pair number at which this chain sees its marker group is `(pair + am_offset) % period == 0` (0: the standard; a test or fault run moves one flow of the 800GBASE-R PCS)
    pub am_offset: u64,
    /// `tx_am_sf<0>`, `<1>`, `<2>` (am_mapped<1025>, <1026>, <1027>)
    pub sf: [u8; 3],
    /// fault injection: may change the 10280 bits of a pair before they are encoded (called with the pair number)
    pub tweak: Option<Box<TweakFn>>,
}

pub type TweakFn = dyn FnMut(u64, &mut Vec<u8>) + Send;

impl Pcs119Tx {
    pub fn new(cfg: Cfg, scrambler_seed: u64) -> Pcs119Tx {
        Pcs119Tx { cfg, rs: Rs::new(544, 514), scr: scrambler_seed, prbs: 0x100, pair: 0, period: cfg.period_pairs(), am_offset: 0, sf: [0; 3], tweak: None }
    }

    /// One pair of codewords: `next` yields the next 257-bit `tx_xcoded` block; returns the 1088 symbols of `tx_out`.
    pub fn pair(&mut self, mut next: impl FnMut() -> Vec<u8>) -> Vec<u16> {
        let with_am = (self.pair + self.am_offset) % self.period == 0;
        let n = if with_am { 40 - self.cfg.am_blocks } else { 40 };
        let scr: Vec<Vec<u8>> = (0..n).map(|_| scramble(&mut self.scr, &next())).collect();
        let am = with_am.then(|| {
            let pad = prbs9_run(&mut self.prbs, self.cfg.pad);
            am_mapped(&self.cfg, &pad, self.sf)
        });
        let mut block = Vec::with_capacity(10280);
        if let Some(a) = &am {
            block.extend_from_slice(a);
        }
        for b in &scr {
            block.extend_from_slice(b);
        }
        if let Some(f) = self.tweak.as_mut() {
            f(self.pair, &mut block);
        }
        self.pair += 1;
        let (ca, cb) = encode_pair(&self.rs, &block);
        interleave(&self.cfg, &ca, &cb)
    }
}

/// `n` bits from a running PRBS9 generator (the register carries over to the next group: free running, 119.2.4.4).
pub fn prbs9_run(state: &mut u16, n: usize) -> Vec<u8> {
    (0..n)
        .map(|_| {
            let out = (*state & 1) as u8;
            let fb = (*state ^ (*state >> 4)) & 1;
            *state = (*state >> 1) | (fb << 8);
            out
        })
        .collect()
}

/// Judges the PCS lanes of a transmitting 200GBASE-R / 400GBASE-R PCS (or one flow of an 800GBASE-R PCS): one symbol per lane per step, `start` on the first step of a codeword pair
/// (defined here, as for the RS-FEC of Clause 91). Rules ETH-N1 .. N5.
pub struct Pcs119Checker {
    pub cfg: Cfg,
    pub rs: Rs,
    pub log: Log<Pcs119Rule>,
    syms: Vec<u16>,
    open: bool,
    pair: u64,
    last_am: Option<u64>,
    pub pairs: u64,
    pub am_groups: u64,
    /// the client is a PHY XS: tx_am_sf<1> (TXLD) may be set (172.2.4.6); for an RS-FEC client only the degrade indication tx_am_sf<2> is free
    pub xs_client: bool,
    /// keep the corrected 10280-bit block of every pair in `info` (for the 800GBASE-R collection judge)
    pub keep: bool,
    pub info: VecDeque<PairInfo>,
}

/// One codeword pair as the checker decoded it: its index, whether it opened with an alignment marker group, the 10280 bits.
#[derive(Clone, Debug)]
pub struct PairInfo {
    pub idx: u64,
    pub am: bool,
    pub bits: Vec<u8>,
}

impl Pcs119Checker {
    pub fn new(cfg: Cfg) -> Pcs119Checker {
        Pcs119Checker { cfg, rs: Rs::new(544, 514), log: Log::default(), syms: Vec::new(), open: false, pair: 0, last_am: None, pairs: 0, am_groups: 0, xs_client: false, keep: false, info: VecDeque::new() }
    }

    pub fn symbols(&mut self, t: Ps, lanes: &[u16], start: bool) {
        assert_eq!(lanes.len(), self.cfg.lanes);
        if start {
            self.syms.clear();
            self.open = true;
        }
        if !self.open {
            return;
        }
        self.syms.extend_from_slice(lanes);
        if self.syms.len() >= 1088 {
            self.open = false;
            let s = std::mem::take(&mut self.syms);
            self.pair(t, s);
        }
    }

    fn per(&self) -> usize {
        if self.cfg.lanes == 8 { 4 } else { 8 }
    }

    /// The two codewords out of the symbol sequence `tx_out` (119.2.4.7).
    fn deinterleave(&self, tx: &[u16]) -> (Vec<u16>, Vec<u16>) {
        let per = self.per();
        let (mut a, mut b) = (vec![0u16; 544], vec![0u16; 544]);
        for k in 0..544 / per {
            for j in 0..per {
                let (x, y) = (tx[2 * (k * per + j)], tx[2 * (k * per + j) + 1]);
                if k % 2 == 0 {
                    a[k * per + j] = x;
                    b[k * per + j] = y;
                } else {
                    a[k * per + j] = y;
                    b[k * per + j] = x;
                }
            }
        }
        (a, b)
    }

    fn valid(&self, a: &[u16], b: &[u16]) -> bool {
        self.rs.is_codeword(a) && self.rs.is_codeword(b)
    }

    fn pair(&mut self, t: Ps, tx: Vec<u16>) {
        self.pairs += 1;
        let idx = self.pair;
        self.pair += 1;
        let (mut a, mut b) = self.deinterleave(&tx);
        if !self.valid(&a, &b) {
            // another interleaving or lane order that makes both codewords valid is a distribution fault, anything else a parity fault
            let per = self.per();
            let (mut a2, mut b2) = (vec![0u16; 544], vec![0u16; 544]);
            for g in 0..544 / per {
                for j in 0..per {
                    a2[g * per + j] = tx[2 * (g * per + j)];
                    b2[g * per + j] = tx[2 * (g * per + j) + 1];
                }
            }
            let mut fixed = self.valid(&a2, &b2).then_some((a2, b2));
            if fixed.is_none() {
                for r in 1..self.cfg.lanes {
                    let mut rot = tx.clone();
                    for (i, s) in tx.iter().enumerate() {
                        let lane = i % self.cfg.lanes;
                        rot[i - lane + (lane + r) % self.cfg.lanes] = *s;
                    }
                    let (a3, b3) = self.deinterleave(&rot);
                    if self.valid(&a3, &b3) {
                        fixed = Some((a3, b3));
                        break;
                    }
                }
            }
            match fixed {
                Some((x, y)) => {
                    self.log.report(Pcs119Rule::Distribution, t, "the codewords are valid only with another interleaving or lane order than 119.2.4.7 and 119.2.4.8 give".into());
                    a = x;
                    b = y;
                }
                None => {
                    self.log.report(Pcs119Rule::Parity, t, format!("pair {idx}: a codeword is not a codeword of RS(544,514)"));
                    for c in [&mut a, &mut b] {
                        let mut c2 = c.clone();
                        if matches!(self.rs.decode(&mut c2), rs::Decode::Corrected(_)) {
                            *c = c2;
                        }
                    }
                }
            }
        }
        // the 10280-bit block: symbol i of mA is bits 20i .. 20i + 9, of mB 20i + 10 ..
        let mut block = vec![0u8; 10280];
        for i in 0..514 {
            for k in 0..10 {
                block[20 * i + k] = (a[i] >> k & 1) as u8;
                block[20 * i + 10 + k] = (b[i] >> k & 1) as u8;
            }
        }
        let expect = am_mapped(&self.cfg, &vec![0; self.cfg.pad], [0; 3]);
        let am_len = self.cfg.am_blocks * 257;
        let marker_len = am_len - self.cfg.pad - 3;
        // a pair opens with a group when its first 20 bits are the first markers and either the whole marker area matches or the group is due here (a data pair whose first bits happen to
        // equal the markers, one in a million, is not a group)
        let due_here = self.last_am.map_or(idx == 0, |p| idx - p == crate::mutation::lim("N2.period", self.cfg.period_pairs() as i64) as u64);
        let am = block[..20] == expect[..20] && (block[..marker_len] == expect[..marker_len] || due_here);
        if self.keep {
            self.info.push_back(PairInfo { idx, am, bits: block.clone() });
        }
        if am {
            self.am_groups += 1;
            if let Some(prev) = self.last_am {
                if idx - prev != crate::mutation::lim("N2.period", self.cfg.period_pairs() as i64) as u64 {
                    self.log.report(Pcs119Rule::AmPeriod, t, format!("marker groups {} codeword pairs apart, {} required", idx - prev, self.cfg.period_pairs()));
                }
            }
            self.last_am = Some(idx);
            if block[..marker_len] != expect[..marker_len] {
                self.log.report(Pcs119Rule::AmGroup, t, "the alignment marker group differs from the interleaved markers of the table".into());
            }
            let pad = &block[marker_len..marker_len + self.cfg.pad];
            let sf = &block[marker_len + self.cfg.pad..am_len];
            // a PRBS9 run (x^9 + x^5 + 1, never the all-zero state): s[n] = s[n - 9] ^ s[n - 5]
            let prbs_ok = pad[..9].contains(&1) && (9..pad.len()).all(|n| pad[n] == pad[n - 9] ^ pad[n - 5]);
            if !prbs_ok || sf[0] != 0 || (!self.xs_client && sf[1] != 0) {
                self.log.report(Pcs119Rule::AmPad, t, "the pad of the marker group is not a PRBS9 sequence (x^9 + x^5 + 1), or tx_am_sf<0> (or <1> for an RS-FEC client) is not zero".into());
            }
        } else if let Some(prev) = self.last_am {
            if idx - prev == self.cfg.period_pairs() {
                self.log.report(Pcs119Rule::AmPeriod, t, format!("no marker group {} codeword pairs after the previous one", idx - prev));
            }
        }
    }
}

// ---------------------------------------------------------------- the 66-bit block stream of the end-to-end runs and the 800GBASE-R PCS

fn xs32(mut x: u32) -> u32 {
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    x
}

/// The stream of valid 66-bit blocks the end-to-end runs send (the SystemVerilog reference `eth_p119_tx.sv` generates the same): 1 .. 4 idle blocks, a Start block (/S/ in lane 0),
/// 0 .. 31 data blocks and a Terminate block (/T/ in lane 0 .. 7), the lengths and the data octets from two xorshift32 generators.
pub struct BlockGen {
    gr: u32,
    dr: u32,
    ph: u8,
    cnt: u32,
    m: u32,
    j: usize,
}

impl Default for BlockGen {
    fn default() -> Self {
        BlockGen::new()
    }
}

impl BlockGen {
    pub fn new() -> BlockGen {
        BlockGen { gr: 0x2545_F491, dr: 0x9E37_79B9, ph: 0, cnt: 2, m: 3, j: 1 }
    }

    fn rnd64(&mut self) -> u64 {
        self.dr = xs32(self.dr);
        let lo = u64::from(self.dr);
        self.dr = xs32(self.dr);
        u64::from(self.dr) << 32 | lo
    }

    pub fn next_block(&mut self) -> Block {
        match self.ph {
            0 => {
                self.cnt -= 1;
                if self.cnt == 0 {
                    self.ph = 1;
                }
                Block { hdr: HDR_CTRL, payload: 0x1E }
            }
            1 => {
                let d = self.rnd64() & 0x00FF_FFFF_FFFF_FFFF;
                self.ph = if self.m > 0 { 2 } else { 3 };
                Block { hdr: HDR_CTRL, payload: d << 8 | 0x78 }
            }
            2 => {
                let d = self.rnd64();
                self.m -= 1;
                if self.m == 0 {
                    self.ph = 3;
                }
                Block { hdr: HDR_DATA, payload: d }
            }
            _ => {
                let d = self.rnd64();
                let mask = if self.j == 0 { 0 } else { (1u64 << (8 * self.j)) - 1 };
                let b = Block { hdr: HDR_CTRL, payload: u64::from(BT_T[self.j]) | (d & mask) << 8 };
                self.gr = xs32(self.gr);
                self.cnt = 1 + (self.gr & 3);
                self.m = (self.gr >> 4) & 31;
                self.j = ((self.gr >> 9) & 7) as usize;
                self.ph = 0;
                b
            }
        }
    }

    /// The next 257-bit block (four blocks transcoded, 119.2.4.2).
    pub fn next_257(&mut self) -> Vec<u8> {
        let b = [self.next_block(), self.next_block(), self.next_block(), self.next_block()];
        trans257::encode_119(&b).to_vec()
    }
}

/// The golden 200GBASE-R / 400GBASE-R transmitter of the end-to-end runs: `BlockGen` through the transmit chain of `Pcs119Tx`.
pub struct Pcs119Golden {
    pub tx: Pcs119Tx,
    gen_: BlockGen,
}

impl Pcs119Golden {
    pub fn new(cfg: Cfg) -> Pcs119Golden {
        Pcs119Golden { tx: Pcs119Tx::new(cfg, 0x155_5555_5555_5555), gen_: BlockGen::new() }
    }
    /// The 1088 symbols of the next pair of codewords.
    pub fn pair(&mut self) -> Vec<u16> {
        let g = &mut self.gen_;
        self.tx.pair(|| g.next_257())
    }
}

/// The golden 800GBASE-R transmitter: the 66-bit blocks go alternately to flow 0 and flow 1 (172.2.4.3), each flow is a 400GBASE-R transmit chain with its own marker table and scrambler
/// state (172.2.4.5: different states), both insert the marker group at the same pair.
pub struct Pcs800Golden {
    pub flow: [Pcs119Tx; 2],
    gen_: BlockGen,
    /// distribute the blocks the wrong way round: the first block to flow 1 (a fault model of the end-to-end runs and the tests)
    pub swap: bool,
    pairn: u64,
}

impl Default for Pcs800Golden {
    fn default() -> Self {
        Pcs800Golden::new()
    }
}

impl Pcs800Golden {
    pub fn new() -> Pcs800Golden {
        let s0: u64 = 0x155_5555_5555_5555;
        Pcs800Golden { flow: [Pcs119Tx::new(G800_F0, s0), Pcs119Tx::new(G800_F1, !s0 & ((1u64 << 58) - 1))], gen_: BlockGen::new(), swap: false, pairn: 0 }
    }

    /// The symbols of the next pair of codewords of both flows.
    pub fn pair(&mut self) -> [Vec<u16>; 2] {
        let n: Vec<usize> = (0..2).map(|f| 4 * (40 - if (self.pairn + self.flow[f].am_offset) % self.flow[f].period == 0 { G800_F0.am_blocks } else { 0 })).collect();
        let mut bl: [Vec<Block>; 2] = [Vec::new(), Vec::new()];
        for p in 0..n[0].max(n[1]) {
            for f in 0..2 {
                if p < n[f] {
                    bl[f ^ usize::from(self.swap)].push(self.gen_.next_block());
                }
            }
        }
        self.pairn += 1;
        let mut out = [Vec::new(), Vec::new()];
        for f in 0..2 {
            let mut it = bl[f].chunks(4);
            out[f] = self.flow[f].pair(|| {
                let c = it.next().expect("blocks for the pair");
                trans257::encode_119(&[c[0], c[1], c[2], c[3]]).to_vec()
            });
        }
        out
    }
}

/// Judges the 32 PCS lanes of an 800GBASE-R PCS: `Pcs119Checker` per flow (ETH-N1 .. N5 with Tables 172-2 / 172-3) and the two rules of the flow structure, N6 (both flows open the same
/// pair with the marker group) and N7 (the descrambled, reverse transcoded blocks of the flows, collected alternately, are a valid block stream).
pub struct Pcs800Checker {
    pub flow: [Pcs119Checker; 2],
    pub log: Log<Pcs119Rule>,
    hist: [u64; 2],
    seq: PcsChecker,
    skipped: [usize; 2],
    desync: bool,
    pub pairs: u64,
    pub blocks: u64,
}

impl Default for Pcs800Checker {
    fn default() -> Self {
        Pcs800Checker::new(false)
    }
}

impl Pcs800Checker {
    pub fn new(xs_client: bool) -> Pcs800Checker {
        let mk = |c: Cfg| {
            let mut f = Pcs119Checker::new(c);
            f.keep = true;
            f.xs_client = xs_client;
            f
        };
        Pcs800Checker { flow: [mk(G800_F0), mk(G800_F1)], log: Log::default(), hist: [0; 2], seq: PcsChecker::new(), skipped: [0; 2], desync: false, pairs: 0, blocks: 0 }
    }

    /// One step: the 32 lanes (flow 0 lanes 0 .. 15, flow 1 lanes 16 .. 31), `start` on the first step of a pair of codewords.
    pub fn symbols(&mut self, t: Ps, lanes: &[u16], start: bool) {
        assert_eq!(lanes.len(), 32);
        self.flow[0].symbols(t, &lanes[..16], start);
        self.flow[1].symbols(t, &lanes[16..], start);
        while !self.flow[0].info.is_empty() && !self.flow[1].info.is_empty() {
            let a = self.flow[0].info.pop_front().unwrap();
            let b = self.flow[1].info.pop_front().unwrap();
            self.pair(t, a, b);
        }
    }

    fn pair(&mut self, t: Ps, a: PairInfo, b: PairInfo) {
        self.pairs += 1;
        if a.am != b.am && !self.desync {
            self.log.report(Pcs119Rule::AmAlign, t, format!("pair {}: flow 0 {} a marker group, flow 1 {}", a.idx, if a.am { "opens with" } else { "has no" }, if b.am { "opens with" } else { "has no" }));
            self.desync = true;
        }
        if self.desync {
            return;
        }
        let off = if a.am { G800_F0.am_blocks * 257 } else { 0 };
        let mut q: [Vec<Block>; 2] = [Vec::new(), Vec::new()];
        for (f, info) in [a, b].iter().enumerate() {
            for blk in info.bits[off..].chunks(257) {
                let mut x = [0u8; 257];
                for (i, &bit) in blk.iter().enumerate() {
                    let h = self.hist[f];
                    let out = bit ^ (h >> 38 & 1) as u8 ^ (h >> 57 & 1) as u8;
                    self.hist[f] = (h << 1 | u64::from(bit)) & ((1 << 58) - 1);
                    x[i] = out;
                }
                q[f].extend(trans257::decode_119(&x));
            }
        }
        for k in 0..q[0].len().min(q[1].len()) {
            for f in 0..2 {
                let blk = q[f][k];
                // a joining checker lets the descramblers and the transcoder history synchronise on the first group of each flow (defined here)
                if self.skipped[f] < 4 {
                    self.skipped[f] += 1;
                    continue;
                }
                self.blocks += 1;
                self.seq.block_plain(t, &blk);
            }
        }
        if !self.seq.log.is_empty() {
            self.log.report(Pcs119Rule::Collection, t, format!("pair {}: the collected blocks of the two flows are not a valid 64B/66B block stream ({:?})", self.pairs - 1, self.seq.log.ids()));
            self.seq.log.v.clear();
        }
    }

    /// The distinct rules of both flows and of the flow structure.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.flow[0].log.ids();
        v.extend(self.flow[1].log.ids());
        v.extend(self.log.ids());
        v.sort_unstable();
        v.dedup();
        v
    }
}
