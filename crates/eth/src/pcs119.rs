// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The transmit path of the 200GBASE-R and 400GBASE-R PCS (IEEE 802.3-2022 Clause 119) from the 257-bit transcoded blocks to the PCS lanes: scrambling of the 257-bit blocks with
//! `1 + x^39 + x^58` (119.2.4.3), the alignment marker group (119.2.4.4: per PCS lane 120 bits, 10-bit interleaved, a PRBS9 pad, the status field), the 10280-bit block with and
//! without the group (40 blocks of 257 bits), the pre-FEC distribution into two RS(544,514) messages (119.2.4.5), the encoder (119.2.4.6, `crate::rs`), the interleaving of the two
//! codewords (119.2.4.7) and the distribution to 8 or 16 PCS lanes (119.2.4.8). Clause 172 (800GBASE-R) follows the same structure with its own parameters (see `pcs172`).
//!
//! Bit vectors are `[u8]`, one bit per element, index 0 the first transmitted bit.

#![allow(clippy::needless_range_loop, clippy::collapsible_if, clippy::manual_is_multiple_of)]

use crate::am119::{AM200, AM400, AM800_F0, AM800_F1};
use crate::rs::{self, Rs};
use crate::rules::{Log, Pcs119Rule};
use periph::Ps;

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
    pub sf: [u8; 3],
    /// fault injection: may change the 10280 bits of a pair before they are encoded (called with the pair number)
    pub tweak: Option<Box<TweakFn>>,
}

pub type TweakFn = dyn FnMut(u64, &mut Vec<u8>) + Send;

impl Pcs119Tx {
    pub fn new(cfg: Cfg, scrambler_seed: u64) -> Pcs119Tx {
        Pcs119Tx { cfg, rs: Rs::new(544, 514), scr: scrambler_seed, prbs: 0x100, pair: 0, period: cfg.period_pairs(), sf: [0; 3], tweak: None }
    }

    /// One pair of codewords: `next` yields the next 257-bit `tx_xcoded` block; returns the 1088 symbols of `tx_out`.
    pub fn pair(&mut self, mut next: impl FnMut() -> Vec<u8>) -> Vec<u16> {
        let with_am = self.pair % self.period == 0;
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
}

impl Pcs119Checker {
    pub fn new(cfg: Cfg) -> Pcs119Checker {
        Pcs119Checker { cfg, rs: Rs::new(544, 514), log: Log::default(), syms: Vec::new(), open: false, pair: 0, last_am: None, pairs: 0, am_groups: 0 }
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
        if block[..20] == expect[..20] {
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
            if !prbs_ok || sf[1] != 0 || sf[2] != 0 {
                self.log.report(Pcs119Rule::AmPad, t, "the pad of the marker group is not a PRBS9 sequence (x^9 + x^5 + 1), or tx_am_sf<1:0> is not zero".into());
            }
        } else if let Some(prev) = self.last_am {
            if idx - prev == self.cfg.period_pairs() {
                self.log.report(Pcs119Rule::AmPeriod, t, format!("no marker group {} codeword pairs after the previous one", idx - prev));
            }
        }
    }
}
