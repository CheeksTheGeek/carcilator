// SPDX-License-Identifier: GPL-3.0-or-later
//! The data-stream layer between the engine's symbol rows and the spec's non-flit Data Stream (PCIe Base 6.0 4.2.2.3).
//!
//! The engine writes one row (one symbol per lane) per clock in the Gen1/2 packet framing: `STP seq(2) body END` for a TLP,
//! `SDP body(6) END` for a DLLP, `EDB` instead of `END` for a nullified TLP, `PAD`, idle (0) and legacy ordered-set symbols between
//! packets. With 128b/130b the specification has no END: the 4-symbol STP token carries the length and the sequence number, the
//! SDP token has 2 symbols. The two framings have the same length for a TLP (`1+2+n+1` vs `4+n`) and a DLLP (`1+6+1` vs `2+6`), so
//! the translation is a local rewrite of each packet span; only the nullified TLP (EDB token of 4 symbols) and the EDS token / SKP
//! OS insertion need slack, which comes from the elastic queue (idle rows are dropped when it runs high).

use super::tokens;
use std::collections::VecDeque;

/// Engine framing symbols (`consts.rs`).
pub mod legacy {
    pub const COM: u16 = 0x1bc;
    pub const STP: u16 = 0x1fb;
    pub const SDP: u16 = 0x15c;
    pub const END: u16 = 0x1fd;
    pub const EDB: u16 = 0x1fe;
    pub const PAD: u16 = 0x1f7;
    pub const SKP: u16 = 0x11c;
    pub const IDL: u16 = 0x17c;
}

/// One symbol of the spec Data Stream and whether it is an IDL token (so an EDS may replace it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sym {
    pub b: u8,
    pub idl: bool,
}

const IDL_SYM: Sym = Sym { b: 0, idl: true };

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tx {
    Idle,
    Tlp(Vec<u8>),
    Dllp(Vec<u8>),
}

/// Transmit side: rows in, spec Data Stream symbols out.
#[derive(Clone, Debug)]
pub struct TxPacker {
    pub w: usize,
    st: Tx,
    /// Finalised stream symbols, row-major (`index = time * w + lane`).
    pub q: VecDeque<Sym>,
    /// Legacy EIOS (COM IDL IDL IDL rows) seen: the stream must end with an EDS + EIOS block.
    pub eios: bool,
    os: Option<(u8, bool)>,
    /// Statistics.
    pub tlps: u64,
    pub dllps: u64,
    pub nullified: u64,
    /// Packets dropped because the engine framing was malformed.
    pub bad: u64,
}

impl TxPacker {
    pub fn new(w: usize) -> Self {
        TxPacker { w, st: Tx::Idle, q: VecDeque::new(), eios: false, os: None, tlps: 0, dllps: 0, nullified: 0, bad: 0 }
    }

    /// True while no packet is half assembled.
    pub fn idle(&self) -> bool {
        self.st == Tx::Idle
    }

    fn finish_tlp(&mut self, body: &[u8], nullified: bool) {
        // body = seq(2) + header + payload + LCRC
        if body.len() < 2 + 4 || (body.len() - 2) % 4 != 0 {
            self.bad += 1;
            return;
        }
        let n = body.len() - 2;
        let len_dw = (4 + n) / 4;
        let seq = (((body[0] & 0xF) as u16) << 8) | body[1] as u16;
        for b in tokens::stp(len_dw as u16, seq) {
            self.q.push_back(Sym { b, idl: false });
        }
        for &b in &body[2..] {
            self.q.push_back(Sym { b, idl: false });
        }
        if nullified {
            for b in tokens::EDB {
                self.q.push_back(Sym { b, idl: false });
            }
            self.nullified += 1;
        }
        self.tlps += 1;
    }

    /// One engine row. Idle rows (nothing in a packet) are dropped when `drop_idle` is true and the row is entirely idle.
    pub fn push_row(&mut self, row: &[u16], drop_idle: bool) {
        use legacy::*;
        let start_len = self.q.len();
        let was_idle = self.st == Tx::Idle;
        // legacy ordered sets travel replicated on all lanes: recognise them by lane 0 (rows COM, x, x, x)
        if was_idle {
            if let Some((left, all_idl)) = self.os {
                let all_idl = all_idl && row[0] == IDL;
                if left == 1 {
                    self.os = None;
                    self.eios |= all_idl;
                } else {
                    self.os = Some((left - 1, all_idl));
                }
                self.push_idle_row();
                return;
            }
            if row[0] == COM {
                self.os = Some((3, true));
                self.push_idle_row();
                return;
            }
        }
        for &e in row {
            match &mut self.st {
                Tx::Idle => match e {
                    STP => self.st = Tx::Tlp(Vec::new()),
                    SDP => self.st = Tx::Dllp(Vec::new()),
                    _ => self.q.push_back(IDL_SYM),
                },
                Tx::Tlp(v) => match e {
                    END | EDB => {
                        let b = std::mem::take(v);
                        self.st = Tx::Idle;
                        self.finish_tlp(&b, e == EDB);
                    }
                    0..=0xFF => v.push(e as u8),
                    _ => {
                        self.bad += 1;
                        self.st = Tx::Idle;
                    }
                },
                Tx::Dllp(v) => match e {
                    END => {
                        let b = std::mem::take(v);
                        self.st = Tx::Idle;
                        if b.len() == 6 {
                            for s in tokens::SDP {
                                self.q.push_back(Sym { b: s, idl: false });
                            }
                            for x in b {
                                self.q.push_back(Sym { b: x, idl: false });
                            }
                            self.dllps += 1;
                        } else {
                            self.bad += 1;
                        }
                    }
                    0..=0xFF => v.push(e as u8),
                    _ => {
                        self.bad += 1;
                        self.st = Tx::Idle;
                    }
                },
            }
        }
        if drop_idle && was_idle && self.st == Tx::Idle && self.q.len() - start_len == row.len() && self.q.iter().skip(start_len).all(|s| s.idl) {
            self.q.truncate(start_len);
        }
    }

    fn push_idle_row(&mut self) {
        for _ in 0..self.w {
            self.q.push_back(IDL_SYM);
        }
    }

    /// Take one Data Block worth of symbols (`16 * w`). With `eds`, the last four symbols become an EDS token when they are all IDL
    /// (returns `(block, eds_placed)`); `force` pads with IDL when the queue is short.
    pub fn take_block(&mut self, eds: bool, force: bool) -> Option<(Vec<u8>, bool)> {
        let n = 16 * self.w;
        if self.q.len() < n {
            if !force {
                return None;
            }
            while self.q.len() < n {
                self.q.push_back(IDL_SYM);
            }
        }
        let mut blk: Vec<Sym> = self.q.drain(..n).collect();
        let mut placed = false;
        if eds && blk[n - 4..].iter().all(|s| s.idl) {
            for (i, b) in tokens::EDS.iter().enumerate() {
                blk[n - 4 + i] = Sym { b: *b, idl: false };
            }
            placed = true;
        }
        Some((blk.into_iter().map(|s| s.b).collect(), placed))
    }
}

/// Receive side: Data Block symbols in, engine rows out.
#[derive(Clone, Debug)]
pub struct RxUnpacker {
    pub w: usize,
    st: Rx,
    /// Legacy symbols in stream order; rows are cut from the front.
    pub out: VecDeque<u16>,
    /// An EDS was the last token of the previous block (the next block must be an OS block).
    pub eds_seen: bool,
    pub tlps: u64,
    pub dllps: u64,
    pub errors: Vec<RxError>,
}

/// Framing problems the receiver found (the checker reports them with rule ids).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RxError {
    Token(tokens::TokenError),
    /// An EDB that does not directly follow a TLP.
    EdbNotAfterTlp,
    /// A token that is not an IDL, EDS (or EDB / STP / SDP start) where one is expected, or an EDS not in the last DW.
    EdsPosition,
    /// An EDS inside a packet (a TLP / DLLP must complete before EDS).
    EdsInPacket,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Rx {
    Token(Vec<u8>),
    Tlp { left: usize },
    Dllp { left: usize },
    /// After a TLP: an EDB may follow.
    AfterTlp(Vec<u8>),
}

impl RxUnpacker {
    pub fn new(w: usize) -> Self {
        RxUnpacker { w, st: Rx::Token(Vec::new()), out: VecDeque::new(), eds_seen: false, tlps: 0, dllps: 0, errors: vec![] }
    }

    /// Restart framing (a new Data Stream after SDS / a framing error).
    pub fn reset(&mut self) {
        self.st = Rx::Token(Vec::new());
        self.eds_seen = false;
        self.out.clear();
    }

    /// Process one Data Block (`16 * w` symbols, `index = time * w + lane`).
    pub fn data_block(&mut self, blk: &[u8]) {
        let n = blk.len();
        self.eds_seen = false;
        for (pos, &b) in blk.iter().enumerate() {
            let st = std::mem::replace(&mut self.st, Rx::Token(Vec::new()));
            match st {
                Rx::Token(mut v) => {
                    v.push(b);
                    self.token(v, false, pos + 1 == n);
                }
                Rx::AfterTlp(mut v) => {
                    if v.is_empty() && b != tokens::EDB[0] {
                        // the TLP ended normally: the END the engine framing needs goes out now
                        self.out.push_back(legacy::END);
                        self.token(vec![b], false, pos + 1 == n);
                    } else {
                        v.push(b);
                        self.token(v, true, pos + 1 == n);
                    }
                }
                Rx::Tlp { left } => {
                    self.out.push_back(b as u16);
                    if left == 1 {
                        self.tlps += 1;
                        self.st = Rx::AfterTlp(Vec::new());
                    } else {
                        self.st = Rx::Tlp { left: left - 1 };
                    }
                }
                Rx::Dllp { left } => {
                    if left == 1 {
                        self.out.extend([b as u16, legacy::END]);
                        self.dllps += 1;
                        self.st = Rx::Token(Vec::new());
                    } else {
                        self.out.push_back(b as u16);
                        self.st = Rx::Dllp { left: left - 1 };
                    }
                }
            }
        }
    }

    /// Decode the token candidate `v` (`after_tlp`: an EDB is legal here); `last`: this symbol is the last of the block.
    fn token(&mut self, v: Vec<u8>, after_tlp: bool, last: bool) {
        match tokens::parse(&v) {
            Err(tokens::TokenError::Short) => {
                self.st = if after_tlp { Rx::AfterTlp(v) } else { Rx::Token(v) };
            }
            Ok(tokens::Token::Idl) => self.out.push_back(0),
            Ok(tokens::Token::Sdp) => {
                self.out.push_back(legacy::SDP);
                self.st = Rx::Dllp { left: 6 };
            }
            Ok(tokens::Token::Stp { len_dw, seq }) => {
                self.out.extend([legacy::STP, (seq >> 8) as u16 & 0xF, seq & 0xFF]);
                self.st = Rx::Tlp { left: len_dw as usize * 4 - 4 };
            }
            Ok(tokens::Token::Edb) => {
                // the nullified TLP ends with the engine's EDB symbol instead of END
                if !after_tlp {
                    self.errors.push(RxError::EdbNotAfterTlp);
                }
                self.out.push_back(legacy::EDB);
            }
            Ok(tokens::Token::Eds) => {
                // only legal in the last DW of the block
                if !last {
                    self.errors.push(RxError::EdsPosition);
                }
                self.eds_seen = true;
                self.out.extend([0u16; 4]);
            }
            Err(e) => {
                self.errors.push(RxError::Token(e));
                self.out.push_back(0);
            }
        }
    }

    /// Cut one row of `w` symbols (idle when the stream has nothing).
    pub fn row(&mut self) -> Vec<u16> {
        (0..self.w).map(|_| self.out.pop_front().unwrap_or(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::legacy::*;
    use super::*;

    /// A legacy TLP (STP seq body END) of `dw` DW of body incl. LCRC, as the engine drives it.
    fn tlp(seq: u16, dw: usize, fill: u8) -> Vec<u16> {
        let mut v = vec![STP, (seq >> 8) as u16 & 0xF, seq & 0xFF];
        v.extend((0..dw * 4).map(|i| (fill.wrapping_add(i as u8)) as u16));
        v.push(END);
        v
    }

    fn dllp(fill: u8) -> Vec<u16> {
        let mut v = vec![SDP];
        v.extend((0..6).map(|i| (fill + i) as u16));
        v.push(END);
        v
    }

    /// Cut a symbol list into rows of `w`, padding with idle.
    fn rows(syms: &[u16], w: usize) -> Vec<Vec<u16>> {
        let mut s = syms.to_vec();
        while s.len() % w != 0 {
            s.push(0);
        }
        s.chunks(w).map(|c| c.to_vec()).collect()
    }

    #[test]
    fn packets_round_trip_through_the_spec_framing_for_all_widths() {
        for w in [4usize, 8, 16] {
            let mut legacy_stream: Vec<u16> = vec![];
            for k in 0..9u8 {
                legacy_stream.extend(tlp(k as u16 * 37, 3 + k as usize, k * 11));
                if w >= 8 {
                    // DLLPs follow back to back or PAD-filled to the next DW boundary
                }
                legacy_stream.extend(dllp(k));
                while legacy_stream.len() % w != 0 {
                    legacy_stream.push(PAD);
                }
            }
            for _ in 0..(16 * w) {
                legacy_stream.push(0);
            }
            let mut tx = TxPacker::new(w);
            for r in rows(&legacy_stream, w) {
                tx.push_row(&r, false);
            }
            assert_eq!((tx.tlps, tx.dllps, tx.bad), (9, 9, 0), "w {w}");
            let mut rx = RxUnpacker::new(w);
            let mut blocks = 0;
            while let Some((b, _)) = tx.take_block(false, false) {
                rx.data_block(&b);
                blocks += 1;
            }
            assert!(blocks >= 2);
            assert!(rx.errors.is_empty(), "{:?}", rx.errors);
            assert_eq!((rx.tlps, rx.dllps), (9, 9), "w {w}");
            // the legacy packets come back symbol for symbol (PAD and idle become idle)
            let got: Vec<u16> = rx.out.iter().copied().collect();
            let keep = |v: &[u16]| v.iter().copied().filter(|&x| x != PAD && x != 0).collect::<Vec<_>>();
            assert_eq!(keep(&got), keep(&legacy_stream[..got.len().min(legacy_stream.len())]), "w {w}");
        }
    }

    #[test]
    fn eds_goes_in_the_last_dw_only_over_idle() {
        let w = 8;
        let mut tx = TxPacker::new(w);
        for _ in 0..16 {
            tx.push_row(&vec![0; w], false);
        }
        let (b, placed) = tx.take_block(true, false).unwrap();
        assert!(placed);
        assert_eq!(b[b.len() - 4..], tokens::EDS);
        // a TLP ending inside the last DW blocks the EDS
        let mut tx = TxPacker::new(w);
        let mut s = vec![0u16; 16 * w - 8];
        s.extend(tlp(1, 1, 5)); // 3 + 4 + 1 = 8 symbols: the last two DW of the block
        let n = s.len();
        s.resize(((n + w - 1) / w) * w + 16 * w, 0);
        for r in rows(&s, w) {
            tx.push_row(&r, false);
        }
        let (_, placed) = tx.take_block(true, false).unwrap();
        assert!(!placed);
    }

    #[test]
    fn nullified_tlp_gets_the_edb_token() {
        let w = 8;
        let mut tx = TxPacker::new(w);
        let mut s = vec![STP, 0, 7];
        s.extend((0..8).map(|i| i as u16));
        s.push(EDB);
        while s.len() < 16 * w {
            s.push(0);
        }
        for r in rows(&s, w) {
            tx.push_row(&r, false);
        }
        assert_eq!(tx.nullified, 1);
        let (b, _) = tx.take_block(false, true).unwrap();
        assert_eq!(b[..4], tokens::stp(3, 7));
        assert_eq!(b[12..16], tokens::EDB);
        let mut rx = RxUnpacker::new(w);
        rx.data_block(&b);
        assert!(rx.errors.is_empty());
        assert!(rx.out.contains(&legacy::EDB));
    }

    #[test]
    fn idle_rows_are_dropped_only_when_asked() {
        let mut tx = TxPacker::new(4);
        tx.push_row(&[0; 4], true);
        assert!(tx.q.is_empty());
        tx.push_row(&[0; 4], false);
        assert_eq!(tx.q.len(), 4);
    }
}
