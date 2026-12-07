// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 (128b/132b) symbol stream: the transmit serializer and the receive parser, one symbol per tick, with the same event interface as the Gen 1 [`crate::sym`]
//! so that the MAC and the checker share their upper halves. A symbol on the line is [`Sym`] `{ d, k }` where `k` is "this symbol belongs to a control block"
//! (block header 1100b; data blocks, header 0011b, have `k = false`), so the PIPE view (TxStartBlock / TxSyncHeader / TxData) is one symbol per tick plus the header
//! type. Blocks are 16 symbols (24 for the SKP ordered set, README section 8 item 9); a data block is any 16 consecutive data symbols; packets and link commands
//! start at any symbol position and cross block boundaries (7.2.1.3); ordered sets start on a block boundary, so a unit that ends mid-block is followed by idle symbols
//! up to the boundary before a SKP / SDS / SYNC / training set (defined here: the specification states only that ordered sets are blocks).
//!
//! Scrambler (6.3.2.3): [`Scr2`], seed 1DBFBCh, reseeded after each SYNC; training sets and SKP follow the bypass / advance rules of `gen2.rs`; every data-block symbol is
//! scrambled. Framing symbols are ordinary scrambled data bytes (Table 6-2: SHP 9Ah, DPHP 95h, SDP 96h, END 65h, EDB 69h, SLC 4Bh, EPF 36h), so the end of a data
//! packet payload is found by the data length field of its header (7.2.1.2.2), not by a K code.

use crate::code::crc32;
use crate::gen2::{SEED_LANE0, Scr2, dc_symbol15, dc_symbols};
use crate::sym::{Ev, HpBody, RxErr, RxEv, Sym};
use std::collections::VecDeque;

pub const G2_SHP: u8 = 0x9a;
pub const G2_DPHP: u8 = 0x95;
pub const G2_SDP: u8 = 0x96;
pub const G2_END: u8 = 0x65;
pub const G2_EDB: u8 = 0x69;
pub const G2_SLC: u8 = 0x4b;
pub const G2_EPF: u8 = 0x36;
pub const G2_IDLE: u8 = 0x5a;
pub const G2_SKP: u8 = 0xcc;
pub const G2_SKPEND: u8 = 0x33;
pub const BLOCK: usize = 16;
/// SKP symbols (N x 4) of a transmitted SKP ordered set (README section 8 item 9: 20 SKP, SKPEND, 3 seed symbols).
pub const SKP_SYMS: usize = 20;

fn omz(b: u8) -> i32 {
    2 * b.count_ones() as i32 - 8
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sc {
    /// scrambled, scrambler advances
    Data,
    /// bypass, no advance
    Raw,
    /// bypass, scrambler advances
    RawAdv,
    /// the last symbol of an SDS: bypass, scrambler advances, and data scrambling is switched off / on from here (`SymTx2::want_scr_off`)
    SdsEnd,
    /// training set symbol 14 / 15 (identifier `b` unless the DC-balance algorithm replaces it)
    Ts14,
    Ts15,
    /// last SYNC symbol: scrambler reseeded afterwards
    SyncLast,
    /// SKP seed symbols (state of the LFSR)
    Seed0,
    Seed1,
    Seed2,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ent {
    pub(crate) b: u8,
    pub(crate) ctl: bool,
    sc: Sc,
    /// counts towards the running DC balance
    cnt: bool,
    /// the running balance after this symbol decides symbols 14 / 15
    mark: bool,
    /// resets the running balance (SDS)
    dc_reset: bool,
    /// belongs to a SKP ordered set (not counted for the SKP interval)
    pub(crate) skp: bool,
    /// symbol 14 / 15 of a TS1 / TS2 sent by a transmitter that puts a re-timer's odd DC-balance pair there (`SymTx2::odd_dc`)
    odd: bool,
}

pub(crate) fn ent(b: u8, ctl: bool, sc: Sc) -> Ent {
    Ent { b, ctl, sc, cnt: false, mark: false, dc_reset: false, skp: false, odd: false }
}

/// The transmit side: a queue of units, scrambled when popped.
pub struct SymTx2 {
    q: VecDeque<Ent>,
    scr: Scr2,
    dc: i32,
    bal: i32,
    /// position in the data block after the last queued / last popped symbol
    qpos: usize,
    ppos: usize,
    pub last_skp: bool,
    /// Data-block symbols go out unscrambled (set at the end of an SDS from `want_off`).
    scr_off: bool,
    want_off: bool,
    /// Fault injection: do not invalidate / DC-balance etc. is done by the MAC; here only the lane seed.
    pub seed: u32,
    /// Send symbols 14 / 15 of every TS1 / TS2 as DFh / F7h whatever the balance calls for: what a SRIS re-timer's DC-balance insertion can produce (ECN TSx Symbols 14 & 15 No
    /// Check; the scrambler and the running balance stay in step, receivers do not check these symbols).
    pub odd_dc: bool,
}

impl Default for SymTx2 {
    fn default() -> Self {
        SymTx2 { q: VecDeque::new(), scr: Scr2::new(SEED_LANE0), dc: 0, bal: 0, qpos: 0, ppos: 0, last_skp: false, scr_off: false, want_off: false, seed: SEED_LANE0, odd_dc: false }
    }
}

impl SymTx2 {
    /// A serializer whose scrambler starts (and restarts after each SYNC) at `seed`: lane 1 of Gen 2x2 uses 0607BBh (6.13.5).
    pub fn with_seed(seed: u32) -> SymTx2 {
        SymTx2 { scr: Scr2::new(seed), seed, ..SymTx2::default() }
    }
    /// Scrambling is disabled from the end of the next SDS ordered set (and enabled again at the SDS after that if `off` is cleared) (6.3.1.3, 7.5.4.10.1: "disable the scrambling upon
    /// completion of SDS ordered set transmission"; **defined here**: the LFSR keeps advancing, so the SKP ordered sets still carry its state; training sets stay scrambled).
    pub fn want_scr_off(&mut self, off: bool) {
        self.want_off = off;
    }
    /// The units built since the last call, unscrambled (the lane layer stripes them and scrambles per lane with `wire`).
    pub(crate) fn take_units(&mut self) -> Vec<Ent> {
        self.q.drain(..).collect()
    }
    pub fn len(&self) -> usize {
        self.q.len()
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    pub fn clear(&mut self) {
        self.q.clear();
        self.qpos = self.ppos;
    }
    /// The LFSR state (what the next SKP ordered set carries as its seed).
    pub fn scrambler_state(&self) -> u32 {
        self.scr.s
    }
    /// The line was idle: block alignment starts afresh with the next symbol (queue empty).
    pub fn restart(&mut self) {
        self.ppos = 0;
        self.qpos = 0;
    }
    /// Position in the current data block of the next symbol to be sent (the last popped symbol's successor; 0 = block boundary).
    pub fn pop_pos(&self) -> usize {
        self.ppos
    }
    /// Position in the current data block of the next symbol to be queued (0 = block boundary).
    pub fn block_pos(&self) -> usize {
        self.qpos
    }
    fn data(&mut self, b: u8) {
        self.q.push_back(ent(b, false, Sc::Data));
        self.qpos = (self.qpos + 1) % BLOCK;
    }
    /// Pad with logical idle symbols to the next block boundary (control blocks start on one).
    fn align(&mut self) {
        while self.qpos != 0 {
            self.data(G2_IDLE);
        }
    }
    fn ctl(&mut self, e: Ent) {
        self.q.push_back(e);
    }
    /// One logical idle symbol (5Ah, scrambled, 7.2.3).
    pub fn idle(&mut self) {
        self.data(G2_IDLE);
    }
    /// A SYNC ordered set (Table 6-10): 00h FFh x 8, bypass; the scrambler is reseeded after it.
    pub fn sync(&mut self) {
        self.align();
        for i in 0..16 {
            self.ctl(ent(if i % 2 == 0 { 0x00 } else { 0xff }, true, if i == 15 { Sc::SyncLast } else { Sc::Raw }));
        }
    }
    /// An SDS ordered set (Table 6-11): E1h x 4 then 55h x 12, bypass but the scrambler advances; the DC balance restarts.
    pub fn sds(&mut self) {
        self.align();
        for i in 0..16 {
            let mut e = ent(if i < 4 { 0xe1 } else { 0x55 }, true, if i == 15 { Sc::SdsEnd } else { Sc::RawAdv });
            e.dc_reset = i == 0;
            self.ctl(e);
        }
    }
    /// TS1 / TS2 / TSEQ block: symbol 0 is the identifier (bypass, advances), 1..13 scrambled, 14 / 15 identifier or DC-balance symbols (6.4.1.2.2).
    fn ts_like(&mut self, id: u8, linkfn: u8, tseq: bool) {
        self.align();
        for i in 0..16usize {
            let b = match i {
                4 => 0,
                5 => {
                    if tseq {
                        0
                    } else {
                        linkfn
                    }
                }
                _ => id,
            };
            let sc = match i {
                0 => Sc::RawAdv,
                14 => Sc::Ts14,
                15 => Sc::Ts15,
                _ => Sc::Data,
            };
            let mut e = ent(b, true, sc);
            e.cnt = true;
            e.mark = i == 11;
            e.odd = !tseq && self.odd_dc;
            self.ctl(e);
        }
    }
    pub fn ts(&mut self, two: bool, linkfn: u8) {
        self.ts_like(if two { 0x2d } else { 0x1e }, linkfn, false);
    }
    pub fn tseq(&mut self) {
        self.ts_like(0x87, 0, true);
    }
    /// A SKP ordered set: 4N x CCh, SKPEND (33h), three seed symbols (the scrambler is not advanced).
    pub fn skp(&mut self) {
        self.align();
        for _ in 0..SKP_SYMS {
            let mut e = ent(G2_SKP, true, Sc::Raw);
            e.skp = true;
            self.ctl(e);
        }
        for (b, sc) in [(G2_SKPEND, Sc::Raw), (0, Sc::Seed0), (0, Sc::Seed1), (0, Sc::Seed2)] {
            let mut e = ent(b, true, sc);
            e.skp = true;
            self.ctl(e);
        }
    }
    fn framing(&mut self, s: u8) {
        for _ in 0..3 {
            self.data(s);
        }
        self.data(G2_EPF);
    }
    /// A header packet: HPSTART + 16 bytes (7.2.1.1).
    pub fn hp(&mut self, b: &[u8; 16]) {
        self.framing(G2_SHP);
        for &x in b {
            self.data(x);
        }
    }
    /// A non-deferred data packet header: DPHSTART, 16 bytes and two copies of the 16-bit data length (Figure 7-4).
    pub fn dph(&mut self, b: &[u8; 16], len: u16) {
        self.framing(G2_DPHP);
        for &x in b {
            self.data(x);
        }
        for _ in 0..2 {
            self.data(len as u8);
            self.data((len >> 8) as u8);
        }
    }
    /// A link command: LCSTART + the 16-bit word twice (7.2.2.1).
    pub fn lc(&mut self, w: u16) {
        self.framing(G2_SLC);
        for _ in 0..2 {
            self.data(w as u8);
            self.data((w >> 8) as u8);
        }
    }
    /// A data packet payload: DPPSTART, data, CRC-32, DPPEND (7.2.1.2). `abort`: DPPABORT instead of DPPEND (partially nullified when `data` is the full length).
    pub fn dpp(&mut self, data: &[u8], crc: u32, abort: bool) {
        self.framing(G2_SDP);
        for &x in data {
            self.data(x);
        }
        for x in crc.to_le_bytes() {
            self.data(x);
        }
        self.framing(if abort { G2_EDB } else { G2_END });
    }
    /// A nullified data packet payload: DPPABORT directly after the header (7.2.1.2.2).
    pub fn dpp_nullified(&mut self) {
        self.framing(G2_EDB);
    }
    /// Take the next symbol, applying the scrambler.
    pub fn pop(&mut self) -> Option<Sym> {
        let e = self.q.pop_front()?;
        Some(self.wire(e))
    }
    /// Scramble one entry with this serializer's scrambler and DC-balance state.
    pub(crate) fn wire(&mut self, e: Ent) -> Sym {
        if e.dc_reset {
            self.dc = 0;
        }
        let wire = match e.sc {
            Sc::Data => {
                let m = self.scr.byte(e.b);
                if self.scr_off && !e.ctl { e.b } else { m }
            }
            Sc::SdsEnd => {
                self.scr.skip();
                self.scr_off = self.want_off;
                e.b
            }
            Sc::Raw => e.b,
            Sc::RawAdv => {
                self.scr.skip();
                e.b
            }
            Sc::Ts14 => match dc_symbols(self.bal) {
                Some((a, _)) => {
                    self.scr.skip();
                    a
                }
                None => self.scr.byte(e.b),
            },
            Sc::Ts15 => match (dc_symbols(self.bal), dc_symbol15(self.bal)) {
                (Some((_, b)), _) | (None, Some(b)) => {
                    self.scr.skip();
                    b
                }
                _ => self.scr.byte(e.b),
            },
            Sc::SyncLast => {
                let b = e.b;
                self.scr = Scr2::new(self.seed);
                b
            }
            Sc::Seed0 => ((!(self.scr.s >> 22) & 1) << 7) as u8 | ((self.scr.s >> 16) & 0x7f) as u8,
            Sc::Seed1 => (self.scr.s >> 8) as u8,
            Sc::Seed2 => self.scr.s as u8,
        };
        let wire = match (e.odd, e.sc) {
            (true, Sc::Ts14) => 0xdf,
            (true, Sc::Ts15) => 0xf7,
            _ => wire,
        };
        if e.cnt {
            self.dc = (self.dc + omz(wire)).clamp(-511, 511);
        }
        if e.mark {
            self.bal = self.dc;
        }
        self.last_skp = e.skp;
        if e.ctl {
            self.ppos = 0;
        } else {
            self.ppos = (self.ppos + 1) % BLOCK;
        }
        Sym { d: wire, k: e.ctl }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
enum St2 {
    Hunt,
    /// collecting a framing ordered set (4 symbols)
    Fr { buf: Vec<u8>, t0: u64, ctx: Ctx2 },
    /// header bytes (16) of a header packet; `dph`: a non-deferred data packet header (24 bytes with the replica)
    Hp { buf: Vec<u8>, t0: u64, dph: bool },
    Lcb { buf: Vec<u8>, t0: u64 },
    /// right after a data packet header: the DPPSTART or DPPABORT framing is due; `len` from the header / replica (None: unknown)
    AfterDph { len: Option<u16>, t0: u64, buf: Vec<u8> },
    Body { buf: Vec<u8>, need: usize, t0: u64 },
}

enum Ctx2 {
    Start,
    DppEnd { data: Vec<u8>, t0: u64 },
}

/// The receive parser (one lane).
pub struct SymRx2 {
    scr: Scr2,
    st: St2,
    pub out: VecDeque<Ev>,
    pos: usize,
    in_ctl: bool,
    blk: Vec<u8>,
    dc: i32,
    bal: i32,
    t0: u64,
    /// A SYNC ordered set has been received (the descrambler is seeded).
    pub synced: bool,
    /// The LFSR seed of this lane (1DBFBCh lane 0, 0607BBh lane 1, 6.13.5).
    seed: u32,
    /// Data-block symbols arrive unscrambled (from the end of an SDS, per `want_off`), the scrambling the port was told to expect, and the data symbols after the last SDS still to be
    /// compared with idle (5Ah) in both modes (rule `U3-G10`).
    scr_off: bool,
    want_off: bool,
    chk: u8,
}

impl Default for SymRx2 {
    fn default() -> Self {
        SymRx2::with_seed(SEED_LANE0)
    }
}

impl SymRx2 {
    pub fn with_seed(seed: u32) -> SymRx2 {
        SymRx2 { scr: Scr2::new(seed), st: St2::Hunt, out: VecDeque::new(), pos: 0, in_ctl: false, blk: Vec::new(), dc: 0, bal: 0, t0: 0, synced: false, seed, scr_off: false, want_off: false, chk: 0 }
    }
    /// Reset the descrambler, the block alignment and the parser (the line went idle).
    pub fn reset(&mut self) {
        self.scr = Scr2::new(self.seed);
        self.st = St2::Hunt;
        self.pos = 0;
        self.in_ctl = false;
        self.blk.clear();
        self.dc = 0;
        self.bal = 0;
        self.scr_off = false;
        self.chk = 0;
    }

    /// The scrambling expected from the next SDS on (see `SymTx2::want_scr_off`).
    pub fn want_scr_off(&mut self, off: bool) {
        self.want_off = off;
    }

    fn emit(&mut self, t0: u64, t1: u64, ev: RxEv) {
        self.out.push_back(Ev { t0, t1, ev });
    }

    /// Feed one received symbol at time `now`.
    pub fn push(&mut self, s: Sym, now: u64) {
        if let Some(d) = self.push_layer(s, now) {
            self.step(d, now);
        }
    }

    /// The block layer of `push`: control blocks are handled completely (events, SYNC reseed, SKP seed check), a data-block symbol is descrambled and returned for the packet
    /// parser (`feed_data`). The dual-lane receiver runs one of these per lane and feeds the data bytes of both lanes, in striping order, to the parser of lane 0.
    pub fn push_layer(&mut self, s: Sym, now: u64) -> Option<u8> {
        if s.k {
            if self.pos == 0 || !self.in_ctl {
                if self.pos != 0 {
                    // a control block symbol in the middle of a data block: lost block alignment
                    self.emit(now, now, RxEv::Err(RxErr::BlockAlign));
                    self.st = St2::Hunt;
                }
                self.in_ctl = true;
                self.blk.clear();
                self.t0 = now;
                self.pos = 0;
            }
            self.blk.push(s.d);
            self.pos += 1;
            let want = if self.blk[0] == G2_SKP {
                // 4N SKP symbols, SKPEND, three seed symbols
                match self.blk.iter().position(|&b| b == G2_SKPEND) {
                    Some(i) if self.blk.len() == i + 4 => Some(self.blk.len()),
                    _ if self.blk.len() >= 40 => Some(self.blk.len()),
                    _ => None,
                }
            } else if self.blk.len() == BLOCK {
                Some(BLOCK)
            } else {
                None
            };
            if want.is_some() {
                let blk = std::mem::take(&mut self.blk);
                self.ctl_block(&blk, self.t0, now);
                self.pos = 0;
                self.in_ctl = false;
            }
            return None;
        }
        if self.in_ctl && self.pos != 0 {
            // a data symbol inside a control block
            self.emit(now, now, RxEv::Err(RxErr::BlockAlign));
            self.pos = 0;
            self.in_ctl = false;
            self.blk.clear();
        }
        let m = self.scr.byte(s.d);
        let mut d = if self.scr_off { s.d } else { m };
        if self.chk > 0 {
            // the first data symbols after an SDS are idle: the mode that makes them 5Ah is the one the transmitter is in (rule U3-G10 when it is not the expected one)
            self.chk -= 1;
            let alt = if self.scr_off { m } else { s.d };
            if d == G2_IDLE {
                self.chk = 0;
            } else if alt == G2_IDLE {
                self.chk = 0;
                self.scr_off = !self.scr_off;
                d = alt;
                self.emit(now, now, RxEv::Err(RxErr::ScrMode));
            }
        }
        self.pos = (self.pos + 1) % BLOCK;
        Some(d)
    }

    /// Hand one descrambled data-block byte to the packet parser.
    pub fn feed_data(&mut self, d: u8, now: u64) {
        self.step(d, now);
    }

    fn ctl_block(&mut self, b: &[u8], t0: u64, now: u64) {
        // an ordered set inside a header packet, link command or data packet payload; a SKP ordered set does not end the packet it interrupts
        let in_packet = !matches!(self.st, St2::Hunt);
        let keep = in_packet && b[0] == G2_SKP;
        if in_packet {
            self.emit(t0, t0, RxEv::Err(if b[0] == G2_SKP { RxErr::SkpInPacket } else { RxErr::PacketK }));
        }
        match b[0] {
            G2_SKP => {
                let n = b.iter().take_while(|&&x| x == G2_SKP).count();
                let seed_ok = b.len() == n + 4 && {
                    let s = self.scr.s;
                    b[n + 1] == (((!(s >> 22) & 1) << 7) as u8 | ((s >> 16) & 0x7f) as u8) && b[n + 2] == (s >> 8) as u8 && b[n + 3] == s as u8
                };
                if b.len() == n + 4 && n % 4 == 0 && b[n] == G2_SKPEND && seed_ok {
                    self.emit(t0, now, RxEv::Skp);
                } else {
                    self.emit(t0, now, RxEv::Err(RxErr::SkpMalformed));
                }
            }
            0x00 => {
                let ok = b.len() == 16 && b.iter().enumerate().all(|(i, &x)| x == if i % 2 == 0 { 0x00 } else { 0xff });
                self.scr = Scr2::new(self.seed);
                self.synced = true;
                self.emit(t0, now, RxEv::Sync { ok });
            }
            0xe1 => {
                let ok = b.len() == 16 && b[..4].iter().all(|&x| x == 0xe1) && b[4..].iter().all(|&x| x == 0x55);
                for _ in 0..16 {
                    self.scr.skip();
                }
                self.dc = 0;
                self.st = St2::Hunt;
                self.scr_off = self.want_off;
                self.chk = 16;
                self.emit(t0, now, RxEv::Sds { ok });
            }
            id @ (0x1e | 0x2d | 0x87) => {
                // symbol 0 bypass+advance, 1..13 scrambled, 14 / 15 identifier or DC-balance symbols
                let tseq = id == 0x87;
                let mut plain = [0u8; 16];
                plain[0] = b[0];
                self.scr.skip();
                self.dc = (self.dc + omz(b[0])).clamp(-511, 511);
                for i in 1..14 {
                    plain[i] = self.scr.byte(b[i]);
                    self.dc = (self.dc + omz(b[i])).clamp(-511, 511);
                    if i == 11 {
                        self.bal = self.dc;
                    }
                }
                let bal = self.bal;
                let (e14, e15) = match (dc_symbols(bal), dc_symbol15(bal)) {
                    (Some((a, c)), _) => (Some(a), Some(c)),
                    (None, Some(c)) => (None, Some(c)),
                    _ => (None, None),
                };
                let mut dc = true;
                for (i, e) in [(14usize, e14), (15, e15)] {
                    match e {
                        Some(v) => {
                            plain[i] = b[i];
                            self.scr.skip();
                            dc &= b[i] == v;
                        }
                        None => {
                            plain[i] = self.scr.byte(b[i]);
                            dc &= plain[i] == id;
                        }
                    }
                    self.dc = (self.dc + omz(b[i])).clamp(-511, 511);
                }
                // symbols 14 and 15 are not checked (ECN TSx Symbols14_15 No_Check): `ok` leaves them out, `dc` reports them
                let ok = b.len() == 16 && plain[..4].iter().all(|&x| x == id) && plain[6..14].iter().all(|&x| x == id) && plain[4] == 0 && (!tseq || plain[5] == 0);
                if tseq {
                    self.emit(t0, now, RxEv::Tseq { ok });
                } else {
                    self.emit(t0, now, RxEv::Ts { two: id == 0x2d, linkfn: plain[5], ok, dc });
                }
            }
            _ => self.emit(t0, now, RxEv::Err(RxErr::UnknownK)),
        }
        if !keep {
            self.st = St2::Hunt;
        }
    }

    fn fr_start(&mut self, d: u8, now: u64, ctx: Ctx2) {
        self.st = St2::Fr { buf: vec![d], t0: now, ctx };
    }

    fn step(&mut self, d: u8, now: u64) {
        match std::mem::replace(&mut self.st, St2::Hunt) {
            St2::Hunt => self.hunt(d, now),
            St2::Fr { mut buf, t0, ctx } => {
                buf.push(d);
                if buf.len() < 4 {
                    self.st = St2::Fr { buf, t0, ctx };
                    return;
                }
                // one corrupt symbol of the four is tolerated (7.3.4, Tables 7-9, 7-10)
                let s = buf[0];
                let good = (buf[..3].iter().filter(|&&x| x == s).count() + (buf[3] == G2_EPF) as usize) >= 3;
                if !good {
                    self.emit(t0, now, RxEv::Err(RxErr::Framing));
                    return;
                }
                let exact = buf[..3].iter().all(|&x| x == s) && buf[3] == G2_EPF;
                if !exact {
                    self.emit(t0, now, RxEv::Err(RxErr::FramingTolerated));
                }
                match (ctx, s) {
                    (Ctx2::Start, G2_SHP) => self.st = St2::Hp { buf: Vec::new(), t0, dph: false },
                    (Ctx2::Start, G2_DPHP) => self.st = St2::Hp { buf: Vec::new(), t0, dph: true },
                    (Ctx2::Start, G2_SLC) => self.st = St2::Lcb { buf: Vec::new(), t0 },
                    (Ctx2::Start, _) => self.emit(t0, now, RxEv::Err(RxErr::Framing)),
                    (Ctx2::DppEnd { data, t0: dt0 }, e) if e == G2_END || e == G2_EDB => {
                        let n = data.len();
                        let pay = data[..n - 4].to_vec();
                        let crc = u32::from_le_bytes(data[n - 4..].try_into().unwrap());
                        let crc_ok = crc == crc32(&pay);
                        self.emit(dt0, now, RxEv::Dpp { data: pay, crc_ok, abort: e == G2_EDB, short: false });
                    }
                    (Ctx2::DppEnd { .. }, _) => self.emit(t0, now, RxEv::Err(RxErr::Framing)),
                }
            }
            St2::Hp { mut buf, t0, dph } => {
                buf.push(d);
                let total = if dph { 20 } else { 16 };
                if buf.len() < total {
                    self.st = St2::Hp { buf, t0, dph };
                    return;
                }
                let bytes: [u8; 16] = buf[..16].try_into().unwrap();
                let p = crate::hdr::parse_hp_ssp(&bytes);
                let rep = if dph { Some((u16::from_le_bytes([buf[16], buf[17]]), u16::from_le_bytes([buf[18], buf[19]]))) } else { None };
                let is_dp = p.dw[0] & 31 == crate::hdr::TYPE_DP;
                let good = p.crc16_ok && p.crc5_ok;
                self.emit(t0, now, RxEv::Hp(Box::new(HpBody { bytes, p, rep })));
                if is_dp {
                    // the length comes from the header when it is good, otherwise from the replica when both copies agree (7.2.4.1.6)
                    let hl = (p.dw[1] >> 16) as u16;
                    let len = if good && hl <= 1024 {
                        Some(hl)
                    } else {
                        match rep {
                            Some((a, b)) if a == b && a <= 1024 => Some(a),
                            _ => None,
                        }
                    };
                    self.st = St2::AfterDph { len, t0: now + 1, buf: Vec::new() };
                }
            }
            St2::AfterDph { len, t0, mut buf } => {
                buf.push(d);
                if buf.len() == 1 {
                    // a symbol that cannot start the DPPSTART / DPPABORT framing: the payload is missing
                    if d != G2_SDP && d != G2_EDB {
                        self.hunt(d, now);
                        return;
                    }
                }
                if buf.len() < 4 {
                    self.st = St2::AfterDph { len, t0, buf };
                    return;
                }
                let s = buf[0];
                let good = (buf[..3].iter().filter(|&&x| x == s).count() + (buf[3] == G2_EPF) as usize) >= 3;
                if !good {
                    self.emit(t0, now, RxEv::Err(RxErr::Framing));
                    return;
                }
                match s {
                    G2_SDP => match len {
                        Some(l) => self.st = St2::Body { buf: Vec::new(), need: l as usize + 4, t0 },
                        None => self.emit(t0, now, RxEv::Err(RxErr::Framing)),
                    },
                    _ => self.emit(t0, now, RxEv::Dpp { data: Vec::new(), crc_ok: false, abort: true, short: false }),
                }
            }
            St2::Body { mut buf, need, t0 } => {
                buf.push(d);
                if buf.len() < need {
                    self.st = St2::Body { buf, need, t0 };
                    return;
                }
                self.st = St2::Fr { buf: Vec::new(), t0: now + 1, ctx: Ctx2::DppEnd { data: buf, t0 } };
            }
            St2::Lcb { mut buf, t0 } => {
                buf.push(d);
                if buf.len() < 4 {
                    self.st = St2::Lcb { buf, t0 };
                    return;
                }
                self.emit(t0, now, RxEv::Lc { w0: u16::from_le_bytes([buf[0], buf[1]]), w1: u16::from_le_bytes([buf[2], buf[3]]) });
            }
        }
    }

    fn hunt(&mut self, d: u8, now: u64) {
        match d {
            G2_IDLE => self.emit(now, now, RxEv::Idle),
            G2_SHP | G2_DPHP | G2_SLC => self.fr_start(d, now, Ctx2::Start),
            G2_SDP | G2_END | G2_EDB | G2_EPF => self.emit(now, now, RxEv::Err(RxErr::Framing)),
            _ => self.emit(now, now, RxEv::Err(RxErr::Data)),
        }
    }
}

