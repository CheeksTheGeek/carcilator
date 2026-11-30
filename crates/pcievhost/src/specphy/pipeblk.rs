// SPDX-License-Identifier: GPL-3.0-or-later
//! PIPE block mode (128b/130b, 8.0 / 16.0 / 32.0 GT/s) on the 32-bit original-PIPE data path (PIPE Rev 7.1, Tables 6-21 / 6-22,
//! sections 8.x: `TxStartBlock`, `TxSyncHeader[1:0]`, `RxStartBlock`, `RxSyncHeader[1:0]`, `TxElecIdle`, `RxValid`): the conversion between
//! the spec-mode lane pins ([`super::pins`]: one byte per symbol time and the sync header on the first symbol of a block) and PIPE
//! words of four symbols.
//!
//! Rules of the interface as modelled (the MAC does block formation and scrambling, the PHY serialises, so a word is just 4 scrambled
//! symbols):
//! * `StartBlock` is asserted with the word whose byte 0 is the first symbol of a block, and `SyncHeader` is read on that word;
//! * a block is 16 symbols (4 words); a SKP OS is 8..24 symbols, always a whole number of words;
//! * `TxElecIdle` deasserts on the clock `TxStartBlock` asserts (Fig 8-35 note); words outside a data stream carry `elec_idle`.

use super::pins;
use std::collections::VecDeque;

/// One PIPE word of one lane (32-bit data path).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PipeWord {
    /// Symbols, byte 0 first.
    pub data: [u8; 4],
    /// `TxStartBlock` / `RxStartBlock`: byte 0 of this word is the first symbol of a block.
    pub start_block: bool,
    /// `TxSyncHeader[1:0]` / `RxSyncHeader[1:0]`, valid with `start_block`.
    pub sync_header: u8,
    /// `TxElecIdle` (transmit) / `RxElecIdle` (receive): no stream on the lane.
    pub elec_idle: bool,
}

/// What a lane's transmitter is in the middle of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blk {
    None,
    /// Symbols still to come in a 16-symbol block.
    Fixed(u32),
    /// A SKP OS: the SKP symbol value, symbols seen so far, and the symbols to go once the END group is seen (`None` before it).
    Skp { sym: u8, seen: u32, tail: Option<u32> },
}

/// Wire pins of one lane to PIPE words.
#[derive(Clone, Debug)]
pub struct WireToPipe {
    skp_sym: u8,
    blk: Blk,
    q: Vec<u8>,
    hdr: u8,
    start: bool,
    idle_n: u32,
    pub words: u64,
    pub blocks: u64,
}

impl WireToPipe {
    /// `skp_sym`: the SKP symbol of the data rate (AAh, 99h at 32 GT/s) so that the end of a SKP OS is found.
    pub fn new(skp_sym: u8) -> Self {
        WireToPipe { skp_sym, blk: Blk::None, q: vec![], hdr: 0, start: false, idle_n: 0, words: 0, blocks: 0 }
    }

    fn adv(&mut self, b: u8) {
        self.blk = match self.blk {
            Blk::Fixed(n) if n > 1 => Blk::Fixed(n - 1),
            Blk::Fixed(_) => Blk::None,
            Blk::Skp { sym, seen, tail: None } => {
                // the group of 4 starting at a multiple of 4 that holds the END symbol (E1h / 78h) is the last full group
                if seen % 4 == 0 && b != sym {
                    Blk::Skp { sym, seen: seen + 1, tail: Some(3) }
                } else {
                    Blk::Skp { sym, seen: seen + 1, tail: None }
                }
            }
            Blk::Skp { tail: Some(1), .. } => Blk::None,
            Blk::Skp { sym, seen, tail: Some(t) } => Blk::Skp { sym, seen: seen + 1, tail: Some(t - 1) },
            Blk::None => Blk::None,
        };
    }

    /// One symbol time of the lane.
    pub fn push(&mut self, pin: u16) -> Option<PipeWord> {
        let (h, b) = pins::unpack(pin);
        if self.blk == Blk::None && h == 0 {
            // no stream: idle words (4 symbol times each)
            self.idle_n += 1;
            if self.idle_n == 4 {
                self.idle_n = 0;
                self.words += 1;
                return Some(PipeWord { elec_idle: true, ..Default::default() });
            }
            return None;
        }
        if h != 0 {
            // a block starts: it must be at byte 0 of a word (an unfinished word of the previous block would be a framing error)
            self.q.clear();
            self.start = true;
            self.hdr = h;
            self.blocks += 1;
            self.blk = if h == 1 && b == self.skp_sym { Blk::Skp { sym: self.skp_sym, seen: 0, tail: None } } else { Blk::Fixed(16) };
            self.idle_n = 0;
        }
        self.q.push(b);
        self.adv(b);
        if self.q.len() == 4 {
            let w = PipeWord { data: [self.q[0], self.q[1], self.q[2], self.q[3]], start_block: self.start, sync_header: if self.start { self.hdr } else { 0 }, elec_idle: false };
            self.q.clear();
            self.start = false;
            self.words += 1;
            return Some(w);
        }
        None
    }
}

/// PIPE words of one lane back to wire pins.
#[derive(Clone, Debug, Default)]
pub struct PipeToWire {
    q: VecDeque<u16>,
    pub words: u64,
}

impl PipeToWire {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_word(&mut self, w: &PipeWord) {
        self.words += 1;
        if w.elec_idle {
            self.q.extend([0u16; 4]);
            return;
        }
        for (i, &b) in w.data.iter().enumerate() {
            self.q.push_back(pins::pack(if i == 0 && w.start_block { w.sync_header } else { 0 }, b));
        }
    }

    /// The pin of this symbol time (zero when the lane is idle).
    pub fn pop(&mut self) -> u16 {
        self.q.pop_front().unwrap_or(0)
    }
}

/// Rule violations of a stream of PIPE words (`TxStartBlock` / `RxStartBlock` side).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordRule {
    /// `PIPE-BLK-02a`: StartBlock asserted while a block is still open (not on a block boundary).
    StartInsideBlock,
    /// `PIPE-BLK-02b`: no StartBlock at the first word of a stream, or data words while idle.
    DataWithoutStart,
    /// `PIPE-BLK-02c`: SyncHeader is neither 01b nor 10b with StartBlock.
    BadSyncHeader,
    /// `PIPE-BLK-02d`: ElecIdle asserted together with StartBlock.
    IdleWithStart,
}

impl WordRule {
    pub fn id(self) -> &'static str {
        match self {
            WordRule::StartInsideBlock => "PIPE-BLK-02a",
            WordRule::DataWithoutStart => "PIPE-BLK-02b",
            WordRule::BadSyncHeader => "PIPE-BLK-02c",
            WordRule::IdleWithStart => "PIPE-BLK-02d",
        }
    }
}

/// Checks the block framing of one lane's PIPE words (original PIPE, 32-bit).
#[derive(Clone, Debug)]
pub struct WordChecker {
    skp_sym: u8,
    blk: Blk,
    pub violations: Vec<(u64, WordRule)>,
    n: u64,
}

impl WordChecker {
    pub fn new(skp_sym: u8) -> Self {
        WordChecker { skp_sym, blk: Blk::None, violations: vec![], n: 0 }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.violations.iter().map(|x| x.1.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn word(&mut self, w: &PipeWord) {
        self.n += 1;
        if w.elec_idle {
            if w.start_block {
                self.violations.push((self.n, WordRule::IdleWithStart));
            }
            self.blk = Blk::None;
            return;
        }
        if w.start_block {
            if !matches!(self.blk, Blk::None) {
                self.violations.push((self.n, WordRule::StartInsideBlock));
            }
            if w.sync_header != 1 && w.sync_header != 2 {
                self.violations.push((self.n, WordRule::BadSyncHeader));
            }
            self.blk = if w.sync_header == 1 && w.data[0] == self.skp_sym { Blk::Skp { sym: self.skp_sym, seen: 0, tail: None } } else { Blk::Fixed(16) };
        } else if matches!(self.blk, Blk::None) {
            self.violations.push((self.n, WordRule::DataWithoutStart));
            return;
        }
        // step the block by the 4 symbols of the word
        let mut inner = WireToPipe::new(self.skp_sym);
        inner.blk = self.blk;
        for &b in &w.data {
            inner.adv(b);
        }
        self.blk = inner.blk;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specphy::block::{LaneCfg, LaneTx, SYNC_DATA, SYNC_OS};
    use crate::specphy::os::{self, Rate};

    /// A lane's wire: EIEOS, SDS, idle data, EDS data, SKP, data, EIOS, with `gap` idle symbols in front.
    fn wire(rate: Rate, gap: usize) -> Vec<u16> {
        let mut t = LaneTx::new(0, LaneCfg { rate, flit: false, precode: false });
        let mut v = vec![0u16; gap];
        let mut blk = |sync: u8, b: Vec<u8>| v.extend(b.iter().enumerate().map(|(i, &x)| pins::pack(if i == 0 { sync } else { 0 }, x)));
        blk(SYNC_OS, t.os_block(&os::eieos(rate)));
        blk(SYNC_OS, t.os_block(&os::sds(rate)));
        blk(SYNC_DATA, t.data_block(&[0; 16]).to_vec());
        let mut e = [0u8; 16];
        e[12..].copy_from_slice(&[0x1F, 0x80, 0x90, 0x00]);
        blk(SYNC_DATA, t.data_block(&e).to_vec());
        blk(SYNC_OS, t.skp_std(3, true));
        blk(SYNC_DATA, t.data_block(&[0; 16]).to_vec());
        blk(SYNC_OS, t.skp_std(1, true));
        blk(SYNC_OS, t.skp_std(5, true));
        blk(SYNC_OS, t.os_block(&os::EIOS));
        v.extend([0u16; 12]);
        v
    }

    #[test]
    fn words_round_trip_and_obey_the_block_rules_at_every_rate_and_phase() {
        for rate in [Rate::G3, Rate::G4, Rate::G5] {
            for gap in [0usize, 1, 2, 3, 6, 9] {
                let src = wire(rate, gap);
                let (mut tx, mut rx, mut chk) = (WireToPipe::new(rate.skp_symbol()), PipeToWire::new(), WordChecker::new(rate.skp_symbol()));
                let mut out = vec![];
                let mut words = vec![];
                for &p in &src {
                    if let Some(w) = tx.push(p) {
                        chk.word(&w);
                        rx.push_word(&w);
                        words.push(w);
                    }
                    out.push(rx.pop());
                }
                // flush
                for _ in 0..8 {
                    if let Some(w) = tx.push(0) {
                        chk.word(&w);
                        rx.push_word(&w);
                    }
                    out.push(rx.pop());
                }
                assert!(chk.violations.is_empty(), "{rate:?} gap {gap}: {:?}", chk.violations);
                let starts = words.iter().filter(|w| w.start_block).count();
                assert_eq!(starts as u64, tx.blocks);
                assert!(starts >= 9);
                // the symbols come back (a constant delay of the word assembly, idle padded to whole words)
                let strip = |v: &[u16]| v.iter().copied().skip_while(|&x| x == 0).collect::<Vec<_>>();
                let a = strip(&src);
                let b = strip(&out);
                let n = a.len().min(b.len());
                assert_eq!(a[..n - 8], b[..n - 8], "{rate:?} gap {gap}");
            }
        }
    }

    fn start(h: u8, d0: u8) -> PipeWord {
        PipeWord { data: [d0, 0, 0, 0], start_block: true, sync_header: h, elec_idle: false }
    }

    fn plain() -> PipeWord {
        PipeWord { data: [1, 2, 3, 4], ..Default::default() }
    }

    fn run(ws: &[PipeWord]) -> Vec<&'static str> {
        let mut c = WordChecker::new(0xAA);
        ws.iter().for_each(|w| c.word(w));
        c.ids()
    }

    #[test]
    fn neg_pipe_blk_01_start_inside_a_block() {
        assert_eq!(run(&[start(2, 0), plain(), start(2, 0), plain(), plain(), plain()]), vec!["PIPE-BLK-02a"]);
    }

    #[test]
    fn neg_pipe_blk_02_data_without_start() {
        assert_eq!(run(&[plain()]), vec!["PIPE-BLK-02b"]);
    }

    #[test]
    fn neg_pipe_blk_03_bad_sync_header() {
        assert_eq!(run(&[start(3, 0), plain(), plain(), plain()]), vec!["PIPE-BLK-02c"]);
    }

    #[test]
    fn neg_pipe_blk_04_idle_with_start() {
        assert_eq!(run(&[PipeWord { elec_idle: true, start_block: true, sync_header: 2, ..Default::default() }]), vec!["PIPE-BLK-02d"]);
    }
}
