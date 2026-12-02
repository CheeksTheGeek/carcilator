// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 1 symbol stream: the transmit serializer (ordered sets, packets, link commands, idle, scrambling) and the receive parser that turns scrambled symbols
//! into events. Used by the MAC models and by the checker. Symbols are 8b/10b-decoded bytes plus the K flag (the PIPE view of the line).

use crate::code::*;
use crate::hdr::HpParse;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sym {
    pub d: u8,
    pub k: bool,
}

impl Sym {
    pub const fn d(d: u8) -> Sym {
        Sym { d, k: false }
    }
    pub const fn k(d: u8) -> Sym {
        Sym { d, k: true }
    }
}

/// TSEQ body, symbols 1..15 (Table 6-3).
pub const TSEQ_BODY: [u8; 15] = [0xff, 0x17, 0xc0, 0x14, 0xb2, 0xe7, 0x02, 0x82, 0x72, 0x6e, 0x28, 0xa6, 0xbe, 0x6d, 0xbf];
/// D10.2 (TS1 identifier, TSEQ tail) and D5.2 (TS2 identifier).
pub const D10_2: u8 = 0x4a;
pub const D5_2: u8 = 0x45;

/// Largest data packet payload (8.6) in symbols (data + CRC-32) plus a margin: longer is a babble.
pub const MAX_DPP: usize = 1024 + 4;

/// The transmit side: a queue of units, scrambled when popped.
#[derive(Default)]
pub struct SymTx {
    q: VecDeque<(Sym, bool)>,
    scr: Scr1,
}

impl SymTx {
    /// Gen 1: data scrambling disabled / enabled (Disable Scrambling, 6.3.1.3; the LFSR keeps running, a COM still reloads it).
    pub fn set_scr_off(&mut self, off: bool) {
        self.scr.off = off;
    }
    pub fn len(&self) -> usize {
        self.q.len()
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    pub fn clear(&mut self) {
        self.q.clear();
    }
    fn k(&mut self, d: u8) {
        self.q.push_back((Sym::k(d), false));
    }
    fn raw(&mut self, d: u8) {
        self.q.push_back((Sym::d(d), false));
    }
    fn data(&mut self, d: u8) {
        self.q.push_back((Sym::d(d), true));
    }
    /// A TS1 or TS2 ordered set (Tables 6-4, 6-5): COM x4, D0.0, link function, ten identifier symbols; none of the D codes is scrambled.
    pub fn ts(&mut self, two: bool, linkfn: u8) {
        for _ in 0..4 {
            self.k(COM);
        }
        self.raw(0);
        self.raw(linkfn);
        for _ in 0..10 {
            self.raw(if two { D5_2 } else { D10_2 });
        }
    }
    /// A TSEQ ordered set (Table 6-3), 32 symbols.
    pub fn tseq(&mut self) {
        self.k(COM);
        for b in TSEQ_BODY {
            self.raw(b);
        }
        for _ in 0..16 {
            self.raw(D10_2);
        }
    }
    /// A SKP ordered set (Table 6-12): two K28.1.
    pub fn skp(&mut self) {
        self.k(SKP);
        self.k(SKP);
    }
    /// One logical idle symbol (scrambled 00h, 7.2.3).
    pub fn idle(&mut self) {
        self.data(0);
    }
    fn framing(&mut self, s: u8) {
        for _ in 0..3 {
            self.k(s);
        }
        self.k(EPF);
    }
    /// A header packet: HPSTART + 16 scrambled bytes (7.2.1.1).
    pub fn hp(&mut self, b: &[u8; 16]) {
        self.framing(SHP);
        for &x in b {
            self.data(x);
        }
    }
    /// A link command: LCSTART + the 16-bit word twice (7.2.2.1).
    pub fn lc(&mut self, w: u16) {
        self.framing(SLC);
        for _ in 0..2 {
            self.data(w as u8);
            self.data((w >> 8) as u8);
        }
    }
    /// A data packet payload: DPPSTART, data, CRC-32 (little-endian), DPPEND or DPPABORT (7.2.1.2).
    pub fn dpp(&mut self, data: &[u8], crc: u32, abort: bool) {
        self.framing(SDP);
        for &x in data {
            self.data(x);
        }
        for x in crc.to_le_bytes() {
            self.data(x);
        }
        self.framing(if abort { EDB } else { END });
    }
    /// Push arbitrary (symbol, scramble) pairs (used by the checker's negative tests and by fault injection).
    pub fn push_raw(&mut self, s: Sym, scramble: bool) {
        self.q.push_back((s, scramble));
    }
    /// Take every queued (symbol, scramble) pair unscrambled (the lane layer scrambles per lane, `lanes.rs`).
    pub fn drain_raw(&mut self) -> Vec<(Sym, bool)> {
        self.q.drain(..).collect()
    }
    /// Take the next symbol, applying the scrambler.
    pub fn pop(&mut self) -> Option<Sym> {
        let (s, sc) = self.q.pop_front()?;
        let d = self.scr.step(s.d, s.k, sc && !s.k);
        Some(Sym { d, k: s.k })
    }
}

/// Receiver errors reported with an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RxErr {
    /// A framing ordered set that is not `Sx Sx Sx EPF` with matching `Sx`.
    Framing,
    /// A K symbol inside a header packet, link command or DPP body (other than SKP).
    PacketK,
    /// A D symbol outside any packet that is not scrambled-idle zero after descrambling.
    Data,
    /// An odd (single) SKP symbol.
    SkpSingle,
    /// A SKP symbol inside a packet.
    SkpInPacket,
    /// A DPP longer than the maximum.
    Babble,
    /// An unexpected K symbol outside a packet.
    UnknownK,
    /// Gen 2: a framing ordered set with one corrupt symbol of four (tolerated, 7.3.4; counts towards the Soft Error Count).
    FramingTolerated,
    /// Gen 2: the data symbols after an SDS are idle (5Ah) in the other scrambling mode than the Disable Scrambling bits of the TS2 ordered sets say (rule `U3-G10`); the receiver
    /// follows the line and switches mode.
    ScrMode,
    /// Gen 2: a control block symbol inside a data block or the reverse (the block alignment is lost).
    BlockAlign,
    /// Gen 2: a SKP ordered set that is not 4N SKP symbols, SKPEND and the three seed symbols of the LFSR state.
    SkpMalformed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RxEv {
    /// TS1 (`two` false) or TS2; `ok` = the whole 16-symbol pattern is correct for its type.
    /// `dc`: symbols 14 and 15 (Gen 2) are the identifier or the DC-balance symbols the balance calls for; receivers do not check them (6.4.1.2.2, ECN TSx Symbols 14 & 15 No Check), `ok` leaves them out.
    Ts { two: bool, linkfn: u8, ok: bool, dc: bool },
    /// TSEQ; `ok` = all 32 symbols correct.
    Tseq { ok: bool },
    Skp,
    /// Gen 2 SYNC / SDS ordered sets (`ok` = the pattern is correct).
    Sync { ok: bool },
    Sds { ok: bool },
    Idle,
    Hp(Box<HpBody>),
    /// A link command: the two received words.
    Lc { w0: u16, w1: u16 },
    /// A DPP: payload bytes, CRC-32 ok, ended by EDB (DPPABORT), payload shorter than the CRC.
    Dpp { data: Vec<u8>, crc_ok: bool, abort: bool, short: bool },
    Err(RxErr),
}

/// The 16 header packet bytes with their parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HpBody {
    pub bytes: [u8; 16],
    pub p: HpParse,
    /// Gen 2 non-deferred data packet header: the two copies of the data length that follow the link control word.
    pub rep: Option<(u16, u16)>,
}

/// An event with the time of its first and last symbol (caller units).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ev {
    pub t0: u64,
    pub t1: u64,
    pub ev: RxEv,
}

enum Ctx {
    Start,
    DppEnd { data: Vec<u8>, t0: u64 },
}

enum St {
    Hunt,
    SkpHalf(u64),
    Ts { buf: Vec<Sym>, t0: u64 },
    Fr { buf: Vec<Sym>, t0: u64, ctx: Ctx },
    Hp { buf: Vec<u8>, t0: u64 },
    Lcb { buf: Vec<u8>, t0: u64 },
    Dpp { buf: Vec<u8>, t0: u64 },
}

/// The receive parser.
pub struct SymRx {
    scr: Scr1,
    /// Gen 1: the data symbols after a TS2 are logical idle in the other scrambling mode than expected (checked on the first 16 data symbols, rule `U3-G10`).
    chk: u8,
    /// The value the current data symbol has in the other scrambling mode.
    alt: u8,
    st: St,
    pub out: VecDeque<Ev>,
    /// SuperSpeedPlus link layer on a Gen 1 line (Gen 1x2, USB 3.2 7.1.1): the Link Control Word carries a 4-bit header sequence number (7.2.2.1).
    pub ssp: bool,
}

impl Default for SymRx {
    fn default() -> Self {
        SymRx { scr: Scr1::default(), chk: 0, alt: 0, st: St::Hunt, out: VecDeque::new(), ssp: false }
    }
}

impl SymRx {
    /// Reset the descrambler and the parser (used when the link goes idle).
    pub fn reset(&mut self) {
        // the Disable Scrambling mode is decided by the TS2 bits, not by the line going idle
        self.scr = Scr1 { off: self.scr.off, ..Scr1::default() };
        self.st = St::Hunt;
        self.chk = 0;
    }

    /// Gen 1: the current data scrambling mode of the parser.
    pub fn scr_off(&self) -> bool {
        self.scr.off
    }

    /// Gen 1: data scrambling expected off / on from now on (the training sets are not scrambled, so the switch can be made while TS2 are on the line).
    pub fn set_scr_off(&mut self, off: bool) {
        self.scr.off = off;
    }

    fn emit(&mut self, t0: u64, t1: u64, ev: RxEv) {
        self.out.push_back(Ev { t0, t1, ev });
    }

    /// Feed a symbol with its descrambled value `dv` (the lane layer descrambles per lane, `lanes.rs`).
    pub fn push_descrambled(&mut self, s: Sym, dv: u8, now: u64) {
        self.step(s, dv, now);
    }

    /// The parser is inside a TS1 / TS2 / TSEQ or between the two symbols of a SKP ordered set.
    pub fn in_ordered_set(&self) -> bool {
        matches!(self.st, St::Ts { .. } | St::SkpHalf(_))
    }

    /// Feed one received symbol at time `now`.
    pub fn push(&mut self, s: Sym, now: u64) {
        let mut other = self.scr;
        other.off = !other.off;
        self.alt = other.step(s.d, s.k, true);
        let dv = self.scr.step(s.d, s.k, true);
        self.step(s, dv, now);
    }

    fn step(&mut self, s: Sym, dv: u8, now: u64) {
        match std::mem::replace(&mut self.st, St::Hunt) {
            St::Hunt => self.hunt(s, dv, now),
            St::SkpHalf(t0) => {
                if s.k && s.d == SKP {
                    self.emit(t0, now, RxEv::Skp);
                } else {
                    self.emit(t0, t0, RxEv::Err(RxErr::SkpSingle));
                    self.hunt(s, dv, now);
                }
            }
            St::Ts { mut buf, t0 } => {
                buf.push(s);
                if buf.len() == 2 {
                    let ok_ts = s.k && s.d == COM;
                    let ok_seq = !s.k && s.d == 0xff;
                    if !ok_ts && !ok_seq {
                        // COM followed by something else (e.g. BRST): not a training set
                        self.emit(t0, now, RxEv::Err(RxErr::UnknownK));
                        self.hunt(s, dv, now);
                        return;
                    }
                }
                let target = if buf.len() >= 2 && buf[1].k { 16 } else { 32 };
                if buf.len() < target {
                    self.st = St::Ts { buf, t0 };
                    return;
                }
                if target == 16 {
                    let two = buf[6].d == D5_2;
                    let id = if two { D5_2 } else { D10_2 };
                    let ok = buf[..4].iter().all(|x| x.k && x.d == COM) && !buf[4].k && buf[4].d == 0 && !buf[5].k && buf[6..].iter().all(|x| !x.k && x.d == id);
                    if two {
                        self.chk = 16;
                    }
                    self.emit(t0, now, RxEv::Ts { two, linkfn: buf[5].d, ok, dc: true });
                } else {
                    let ok = buf[0].k
                        && buf[0].d == COM
                        && buf[1..16].iter().zip(TSEQ_BODY).all(|(x, e)| !x.k && x.d == e)
                        && buf[16..].iter().all(|x| !x.k && x.d == D10_2);
                    self.emit(t0, now, RxEv::Tseq { ok });
                }
            }
            St::Fr { mut buf, t0, ctx } => {
                if !s.k {
                    self.emit(t0, now, RxEv::Err(RxErr::Framing));
                    self.hunt(s, dv, now);
                    return;
                }
                buf.push(s);
                if buf.len() < 4 {
                    self.st = St::Fr { buf, t0, ctx };
                    return;
                }
                let ok = buf[0] == buf[1] && buf[1] == buf[2] && buf[3].d == EPF;
                if !ok {
                    self.emit(t0, now, RxEv::Err(RxErr::Framing));
                    return;
                }
                match (ctx, buf[0].d) {
                    (Ctx::Start, SHP) => self.st = St::Hp { buf: Vec::new(), t0 },
                    (Ctx::Start, SLC) => self.st = St::Lcb { buf: Vec::new(), t0 },
                    (Ctx::Start, SDP) => self.st = St::Dpp { buf: Vec::new(), t0 },
                    (Ctx::Start, _) => self.emit(t0, now, RxEv::Err(RxErr::Framing)),
                    (Ctx::DppEnd { data, t0: dt0 }, e) if e == END || e == EDB => {
                        let n = data.len();
                        if n < 4 {
                            self.emit(dt0, now, RxEv::Dpp { data: Vec::new(), crc_ok: false, abort: e == EDB, short: true });
                        } else {
                            let pay = data[..n - 4].to_vec();
                            let crc = u32::from_le_bytes(data[n - 4..].try_into().unwrap());
                            let crc_ok = crc == crc32(&pay);
                            self.emit(dt0, now, RxEv::Dpp { data: pay, crc_ok, abort: e == EDB, short: false });
                        }
                    }
                    (Ctx::DppEnd { .. }, _) => self.emit(t0, now, RxEv::Err(RxErr::Framing)),
                }
            }
            St::Hp { mut buf, t0 } => {
                if s.k {
                    if s.d == SKP {
                        self.emit(now, now, RxEv::Err(RxErr::SkpInPacket));
                        self.st = St::Hp { buf, t0 };
                    } else {
                        self.emit(t0, now, RxEv::Err(RxErr::PacketK));
                        self.hunt(s, dv, now);
                    }
                    return;
                }
                buf.push(dv);
                if buf.len() < 16 {
                    self.st = St::Hp { buf, t0 };
                    return;
                }
                let bytes: [u8; 16] = buf.try_into().unwrap();
                let p = if self.ssp { crate::hdr::parse_hp_ssp(&bytes) } else { crate::hdr::parse_hp(&bytes) };
                self.emit(t0, now, RxEv::Hp(Box::new(HpBody { bytes, p, rep: None })));
            }
            St::Lcb { mut buf, t0 } => {
                if s.k {
                    if s.d == SKP {
                        self.emit(now, now, RxEv::Err(RxErr::SkpInPacket));
                        self.st = St::Lcb { buf, t0 };
                    } else {
                        self.emit(t0, now, RxEv::Err(RxErr::PacketK));
                        self.hunt(s, dv, now);
                    }
                    return;
                }
                buf.push(dv);
                if buf.len() < 4 {
                    self.st = St::Lcb { buf, t0 };
                    return;
                }
                self.emit(t0, now, RxEv::Lc { w0: u16::from_le_bytes([buf[0], buf[1]]), w1: u16::from_le_bytes([buf[2], buf[3]]) });
            }
            St::Dpp { mut buf, t0 } => {
                if s.k {
                    match s.d {
                        SKP => {
                            self.emit(now, now, RxEv::Err(RxErr::SkpInPacket));
                            self.st = St::Dpp { buf, t0 };
                        }
                        END | EDB => self.st = St::Fr { buf: vec![s], t0: now, ctx: Ctx::DppEnd { data: buf, t0 } },
                        _ => {
                            self.emit(t0, now, RxEv::Err(RxErr::PacketK));
                            self.hunt(s, dv, now);
                        }
                    }
                    return;
                }
                buf.push(dv);
                if buf.len() > MAX_DPP + 64 {
                    self.emit(t0, now, RxEv::Err(RxErr::Babble));
                    return;
                }
                self.st = St::Dpp { buf, t0 };
            }
        }
    }

    fn hunt(&mut self, s: Sym, dv: u8, now: u64) {
        if s.k {
            match s.d {
                COM => self.st = St::Ts { buf: vec![s], t0: now },
                SKP => self.st = St::SkpHalf(now),
                SHP | SDP | END | EDB | SLC => self.st = St::Fr { buf: vec![s], t0: now, ctx: Ctx::Start },
                EPF => self.emit(now, now, RxEv::Err(RxErr::Framing)),
                _ => self.emit(now, now, RxEv::Err(RxErr::UnknownK)),
            }
        } else if dv == 0 {
            self.chk = 0;
            self.emit(now, now, RxEv::Idle);
        } else if self.chk > 0 && self.alt == 0 && !self.ssp {
            // the first idle symbols after the TS2 are scrambled zero in one mode and plain zero in the other: the line is in the other mode than the TS2 bits say
            // (the receiver follows the line, as at Gen 2)
            self.chk = 0;
            self.scr.off = !self.scr.off;
            self.emit(now, now, RxEv::Err(RxErr::ScrMode));
            self.emit(now, now, RxEv::Idle);
        } else {
            self.chk = self.chk.saturating_sub(1);
            self.emit(now, now, RxEv::Err(RxErr::Data));
        }
    }
}
