// SPDX-License-Identifier: GPL-3.0-or-later
//! One lane of the 128b/130b transmit and receive side: the scrambling domains of 4.2.2.4 (p.332), the 32 GT/s precoder of 4.2.2.5.1
//! (p.338), the Data Parity of 4.2.8.2 (pp.531-532) and the TS DC Balance of p.411. The block payload in and out is the byte
//! sequence of one lane; the sync header is [`SYNC_DATA`] / [`SYNC_OS`].

use super::os::{self, classify, dc_symbols, OsKind, Rate};
use super::scrambler::Lfsr;

/// Sync header `10b`: Data Block.
pub const SYNC_DATA: u8 = 0b10;
/// Sync header `01b`: Ordered Set Block.
pub const SYNC_OS: u8 = 0b01;

/// Transmitter / receiver configuration of one lane.
#[derive(Clone, Copy, Debug)]
pub struct LaneCfg {
    pub rate: Rate,
    /// Flit Mode negotiated (changes only the SKP parity initialisation of 8 GT/s).
    pub flit: bool,
    /// 32 GT/s precoding on (Transmitter Precoding On).
    pub precode: bool,
}

/// Is TS symbol `i` scrambled when it is not a DC Balance Symbol?
fn ts_scrambled(i: usize) -> bool {
    i >= 1
}

fn bit_parity(b: u8) -> u8 {
    (b.count_ones() & 1) as u8
}

/// Precode one scrambled byte, LSB first: `y = x ^ prev`, `prev = y` (p.338).
fn precode_byte(b: u8, prev: &mut u8) -> u8 {
    let mut o = 0;
    for i in 0..8 {
        let y = ((b >> i) & 1) ^ *prev;
        o |= y << i;
        *prev = y;
    }
    o
}

/// The inverse: `x = y ^ prev_received`.
fn deprecode_byte(b: u8, prev: &mut u8) -> u8 {
    let mut o = 0;
    for i in 0..8 {
        let y = (b >> i) & 1;
        o |= (y ^ *prev) << i;
        *prev = y;
    }
    o
}

/// The transmit side of a lane.
#[derive(Clone, Debug)]
pub struct LaneTx {
    pub cfg: LaneCfg,
    pub lfsr: Lfsr,
    /// Data Parity: even parity of the scrambled bits of the Data Blocks since the last initialisation.
    pub parity: u8,
    /// Running DC Balance of the TS1/TS2 wire bits (saturating +/-511).
    pub dc: i32,
}

impl LaneTx {
    /// A transmitter of logical lane `lane`.
    pub fn new(lane: usize, cfg: LaneCfg) -> Self {
        LaneTx { cfg, lfsr: Lfsr::new(lane), parity: 0, dc: 0 }
    }

    /// Electrical idle exit (running DC Balance cleared, p.411).
    pub fn exit_idle(&mut self) {
        self.dc = 0;
    }

    /// Recovery.Speed: parity initialised (p.532).
    pub fn speed_change(&mut self) {
        self.parity = 0;
    }

    /// A Data Block payload (16 bytes, scrambled and, at 32 GT/s with precoding, precoded).
    pub fn data_block(&mut self, p: &[u8; 16]) -> [u8; 16] {
        let mut prev = 1;
        let mut o = [0u8; 16];
        for i in 0..16 {
            let s = self.lfsr.scramble(p[i]);
            self.parity ^= bit_parity(s);
            o[i] = if self.cfg.precode { precode_byte(s, &mut prev) } else { s };
        }
        o
    }

    /// An Ordered Set block (any OS; a SKP OS is returned as given). `os` is unscrambled; TS blocks get their DC Balance Symbols
    /// added here (the caller passes the TS with identifier symbols in 14, 15).
    pub fn os_block(&mut self, os: &[u8]) -> Vec<u8> {
        match classify(os, self.cfg.rate) {
            OsKind::Skp => {
                // no advance, no scrambling; parity rules of 4.2.8.2
                let std = os.get(os.len().wrapping_sub(4)).copied() == Some(os::SKP_END);
                if !std || (self.cfg.rate == Rate::G3 && !self.cfg.flit) {
                    self.parity = 0;
                }
                os.to_vec()
            }
            OsKind::Ts1 | OsKind::Ts2 => self.ts_block(os),
            kind => {
                // EIEOS, EIOS, FTS, SDS (and unknown 16-symbol sets): bypass scrambling, advance the LFSR over all 16 symbols
                for _ in 0..16 {
                    self.lfsr.step();
                }
                match kind {
                    OsKind::Eieos => {
                        self.lfsr.reset();
                        self.dc = 0;
                    }
                    OsKind::Sds => self.parity = 0,
                    _ => {}
                }
                os.to_vec()
            }
        }
    }

    fn ts_block(&mut self, os: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; 16];
        let mut prev = 1;
        let mut bal = 0i32;
        let mut dcs = (None, None);
        for i in 0..16 {
            let ks = self.lfsr.step();
            if i == 12 {
                // the decision is taken on the balance at the end of symbol 11 (p.411)
                dcs = dc_symbols(self.dc + bal);
            }
            if i == 14 || i == 15 {
                let d = if i == 14 { dcs.0 } else { dcs.1 };
                if let Some(sym) = d {
                    // DC Balance Symbols bypass scrambling (and precoding)
                    out[i] = sym;
                    bal += sym.count_ones() as i32 * 2 - 8;
                    continue;
                }
            }
            let sc = if ts_scrambled(i) { os[i] ^ ks } else { os[i] };
            let w = if self.cfg.precode && ts_scrambled(i) { precode_byte(sc, &mut prev) } else { sc };
            out[i] = w;
            if i >= 1 {
                bal += w.count_ones() as i32 * 2 - 8;
            }
        }
        self.dc = (self.dc + bal).clamp(-511, 511);
        out
    }

    /// A Standard SKP OS carrying this lane's LFSR and parity (`after_data`: the previous block was a Data Block).
    pub fn skp_std(&mut self, groups: usize, after_data: bool) -> Vec<u8> {
        let v = os::skp_std(self.cfg.rate, groups, self.lfsr.state, self.parity, after_data);
        self.os_block(&v)
    }

    /// A Control SKP OS carrying this lane's parity (retimer parity bits copy it, p.532).
    pub fn skp_ctl(&mut self, groups: usize, margin: u16) -> Vec<u8> {
        let p = self.parity;
        let v = os::skp_ctl(self.cfg.rate, groups, p, p, p, margin);
        let o = self.os_block(&v);
        self.parity = 0;
        o
    }
}

/// What a lane receiver extracted from one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RxBlock {
    pub sync: u8,
    /// Unscrambled symbols (for a SKP OS: as received).
    pub symbols: Vec<u8>,
    /// OS class (None for a Data Block).
    pub kind: Option<OsKind>,
    /// A SKP OS whose Data Parity bit disagreed with the receiver's parity (Standard at 16/32 GT/s: not compared).
    pub parity_mismatch: bool,
    /// A Standard SKP OS whose LFSR differs from the receiver's (the receiver reloads it, p.533).
    pub lfsr_reloaded: bool,
}

/// The receive side of a lane.
#[derive(Clone, Debug)]
pub struct LaneRx {
    pub cfg: LaneCfg,
    pub lfsr: Lfsr,
    pub parity: u8,
    prev_after_data: bool,
    /// Polling.Compliance: the SKP OS of the Modified Compliance Pattern carries an error status where the LFSR would be (Table 4-52), so the receiver
    /// does not reload its scrambler from it.
    pub compliance: bool,
}

impl LaneRx {
    pub fn new(lane: usize, cfg: LaneCfg) -> Self {
        LaneRx { cfg, lfsr: Lfsr::new(lane), parity: 0, prev_after_data: false, compliance: false }
    }

    /// Recovery.Speed.
    pub fn speed_change(&mut self) {
        self.parity = 0;
    }

    /// Receive one block of one lane.
    pub fn block(&mut self, sync: u8, raw: &[u8]) -> RxBlock {
        let mut out = RxBlock { sync, symbols: raw.to_vec(), kind: None, parity_mismatch: false, lfsr_reloaded: false };
        if sync == SYNC_DATA {
            let mut prev = 1;
            for i in 0..raw.len().min(16) {
                let x = if self.cfg.precode { deprecode_byte(raw[i], &mut prev) } else { raw[i] };
                self.parity ^= bit_parity(x);
                out.symbols[i] = self.lfsr.scramble(x);
            }
            self.prev_after_data = true;
            return out;
        }
        let kind = classify(raw, self.cfg.rate);
        out.kind = Some(kind);
        match kind {
            OsKind::Skp => {
                if let Ok(info) = os::parse_skp(raw, self.cfg.rate) {
                    if info.control {
                        out.parity_mismatch = info.bit7 != self.parity;
                        self.parity = 0;
                    } else {
                        let compare = self.cfg.rate == Rate::G3 && !self.cfg.flit;
                        if self.prev_after_data && compare {
                            out.parity_mismatch = info.bit7 != self.parity;
                        }
                        if compare {
                            self.parity = 0;
                        }
                        let have = self.lfsr.state;
                        // bit 22 is not transmitted after a Data Block; the receiver keeps its own and reloads bits [21:0]
                        let rel = (have & 0x40_0000) | ((info.lfsr_hi7 as u32 & 0x3F) << 16) | info.lfsr_low as u32;
                        if !self.compliance {
                            out.lfsr_reloaded = rel != have;
                            self.lfsr.state = rel;
                        }
                    }
                }
            }
            OsKind::Ts1 | OsKind::Ts2 => {
                let mut prev = 1;
                for i in 0..16 {
                    let ks = self.lfsr.step();
                    if i == 0 {
                        continue;
                    }
                    let mut p2 = prev;
                    let x = if self.cfg.precode { deprecode_byte(raw[i], &mut p2) } else { raw[i] };
                    let d = x ^ ks;
                    if i >= 14 {
                        let body = if kind == OsKind::Ts1 { os::TS1_BODY } else { os::TS2_BODY };
                        let dcs: [u8; 2] = if i == 14 { [0xDF, 0x20] } else { [0xF7, 0x08] };
                        if d != body && dcs.contains(&raw[i]) {
                            out.symbols[i] = raw[i];
                            continue;
                        }
                    }
                    prev = p2;
                    out.symbols[i] = d;
                }
            }
            OsKind::Eieos => {
                for _ in 0..16 {
                    self.lfsr.step();
                }
                self.lfsr.reset();
            }
            OsKind::Sds => {
                for _ in 0..16 {
                    self.lfsr.step();
                }
                self.parity = 0;
            }
            _ => {
                for _ in 0..16 {
                    self.lfsr.step();
                }
            }
        }
        self.prev_after_data = false;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(rate: Rate, precode: bool) -> LaneCfg {
        LaneCfg { rate, flit: false, precode }
    }

    #[test]
    fn data_block_uses_the_spec_keystream() {
        let mut tx = LaneTx::new(0, cfg(Rate::G3, false));
        let b = tx.data_block(&[0; 16]);
        // Appendix C.2 scrambled 00h stream, lane 0
        assert_eq!(b, [0x6C, 0xBD, 0x94, 0x98, 0x53, 0xC6, 0xD8, 0xCE, 0x50, 0x6A, 0x75, 0xC1, 0x04, 0x4F, 0xC3, 0x07]);
        assert_eq!(tx.parity, (b.iter().map(|x| x.count_ones()).sum::<u32>() & 1) as u8);
    }

    #[test]
    fn ts_symbol0_and_dc_symbols_bypass_scrambling() {
        let mut tx = LaneTx::new(1, cfg(Rate::G3, false));
        let t = os::Ts::new(false, 0x0F);
        let w = tx.os_block(&t.symbols((None, None)));
        assert_eq!(w[0], 0x1E);
        assert_ne!(w[1], t.link); // scrambled
        let mut rx = LaneRx::new(1, cfg(Rate::G3, false));
        let r = rx.block(SYNC_OS, &w);
        assert_eq!(r.kind, Some(OsKind::Ts1));
        assert_eq!(r.symbols, t.symbols((None, None)).to_vec());
        assert_eq!(tx.lfsr, rx.lfsr);
    }

    #[test]
    fn dc_balance_symbols_are_inserted_and_recognised() {
        let mut tx = LaneTx::new(0, cfg(Rate::G3, false));
        tx.dc = 500;
        let t = os::Ts::new(false, 0x0F);
        let w = tx.os_block(&t.symbols((None, None)));
        assert_eq!((w[14], w[15]), (0x20, 0x08));
        let mut rx = LaneRx::new(0, cfg(Rate::G3, false));
        let r = rx.block(SYNC_OS, &w);
        assert_eq!((r.symbols[14], r.symbols[15]), (0x20, 0x08));
        assert_eq!(os::parse_ts(&r.symbols.clone().try_into().unwrap()), Ok(t));
    }

    #[test]
    fn eieos_resets_the_lfsr_and_skp_does_not_advance_it() {
        let mut tx = LaneTx::new(2, cfg(Rate::G4, false));
        tx.data_block(&[7; 16]);
        let st = tx.lfsr.state;
        assert_ne!(st, tx.lfsr.seed());
        let s = tx.skp_std(1, true);
        assert_eq!(tx.lfsr.state, st);
        assert_eq!(&s[5..8], [(st >> 16) as u8 & 0x7F | (tx.parity << 7), (st >> 8) as u8, st as u8]);
        tx.os_block(&os::eieos(Rate::G4));
        assert_eq!(tx.lfsr.state, tx.lfsr.seed());
    }

    #[test]
    fn tx_rx_stay_locked_over_a_mixed_stream_all_rates() {
        for (rate, precode) in [(Rate::G3, false), (Rate::G4, false), (Rate::G5, false), (Rate::G5, true)] {
            for lane in [0usize, 5, 11] {
                let c = cfg(rate, precode);
                let (mut tx, mut rx) = (LaneTx::new(lane, c), LaneRx::new(lane, c));
                let mut n = 0u8;
                for round in 0..40 {
                    n = n.wrapping_add(17);
                    let blk = [n; 16];
                    let w = tx.data_block(&blk);
                    assert_eq!(rx.block(SYNC_DATA, &w).symbols, blk.to_vec());
                    if round % 5 == 4 {
                        let w = tx.skp_std(1 + round % 5, true);
                        let r = rx.block(SYNC_OS, &w);
                        assert!(!r.parity_mismatch && !r.lfsr_reloaded, "{rate:?} {round}");
                    }
                    if round % 7 == 6 {
                        let w = tx.os_block(&os::eieos(rate));
                        rx.block(SYNC_OS, &w);
                    }
                    assert_eq!(tx.lfsr, rx.lfsr, "{rate:?} lane {lane} round {round}");
                }
            }
        }
    }

    #[test]
    fn precoder_resets_its_previous_bit_to_one_every_block() {
        let mut tx = LaneTx::new(0, cfg(Rate::G5, true));
        let mut plain = LaneTx::new(0, cfg(Rate::G5, false));
        let a = tx.data_block(&[0; 16]);
        let s = plain.data_block(&[0; 16]);
        // y0 = s0 ^ 1 (prev = 1), later bits ripple: y[n] = s[n] ^ y[n-1]
        assert_eq!(a[0] & 1, (s[0] & 1) ^ 1);
        // a second block starts again from prev = 1
        let b = tx.data_block(&[0; 16]);
        let s2 = plain.data_block(&[0; 16]);
        assert_eq!(b[0] & 1, (s2[0] & 1) ^ 1);
    }
}
