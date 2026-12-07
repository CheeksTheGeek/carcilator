// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The per-lane transmit and receive engines of the Logical Layer: Gen 2 / Gen 3 symbol encoding with scrambling, SKIP, RS-FEC and pre-coding, and the
//! Gen 4 Training Sequence / RS-FEC / scrambling datapath. `LaneTx` turns Ordered Sets and Transport Layer bytes into line units, `LaneRx` the reverse.

use crate::enc23::{self, Os, Precode23, Ts};
use crate::gen4::{self, Ctl, Precode, Scr4, SetTrits, TsGen, TsKind, Trit};
use crate::line::{Gen, Kind, Word};
use crate::scr23::{self, Scr23};
use std::collections::VecDeque;

/// One decoded item of a Gen 2 / Gen 3 lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rx23 {
    /// A Symbol of SLOS1 / SLOS2 (index in the Ordered Set).
    Slos { two: bool, n: usize },
    /// A CL_WAKE1.X / CL_WAKE2.X Symbol.
    Wake { two: bool, index: u8, even: bool },
    Ts(Ts),
    Os(Os),
    /// An Ordered Set Symbol whose contents are not defined (an OSE, 4.4.2) or whose SCR field is uncorrectable.
    BadOs,
    /// Transport Layer bytes (a Data Symbol), in transmission order.
    Data(Vec<u8>),
    /// A block / Symbol with an illegal sync header (an ALE, 4.4.2).
    BadSync,
    /// The START_RS_FEC sequence.
    StartFec,
    /// An RS-FEC block the decoder could not correct (an RDE).
    FecUncorrectable,
    /// An RS-FEC block that was corrected (count of byte errors).
    FecCorrected(usize),
}

// ============================================================================================================================================================
// Gen 2 / Gen 3 transmit
// ============================================================================================================================================================

#[derive(Clone, Debug)]
pub struct LaneTx23 {
    pub gn: Gen,
    pub scr: Scr23,
    pub fec: bool,
    pre: Precode23,
    syms: Vec<(u128, bool)>,
    pub q: VecDeque<Word>,
    /// Number of SKIP / idle payload symbols used to pad an RS-FEC block that must be flushed.
    pub blocks_sent: u64,
}

impl LaneTx23 {
    pub fn new(gn: Gen) -> LaneTx23 {
        LaneTx23 { gn, scr: Scr23::new(scr23::SEED_TRAIN), fec: false, pre: Precode23::default(), syms: Vec::new(), q: VecDeque::new(), blocks_sent: 0 }
    }

    pub fn bits(&self) -> usize {
        if self.gn == Gen::G2 { 64 } else { 128 }
    }

    pub fn load_seed(&mut self, seed: u32) {
        self.scr = Scr23::new(seed);
    }

    fn emit_sym(&mut self, p: u128, os: bool) {
        if self.fec {
            self.syms.push((p, os));
            if self.syms.len() == enc23::FEC_SYMS {
                let mut pl = [0u128; 12];
                let mut o = [false; 12];
                for (i, &(v, f)) in self.syms.iter().enumerate() {
                    pl[i] = v;
                    o[i] = f;
                }
                self.syms.clear();
                let bytes = enc23::fec_encode(&pl, &o);
                let ch = enc23::block_to_chunks(&bytes);
                let n = ch.len();
                for (i, (w, nb)) in ch.into_iter().enumerate() {
                    let w = self.pre.encode(w, nb);
                    self.q.push_back(Word::fec(w, i + 1 == n, i == 0));
                }
                self.blocks_sent += 1;
            }
        } else {
            self.q.push_back(Word::blk(self.gn, p, os));
        }
    }

    /// Start RS-FEC encoding: the START_RS_FEC bit sequence is sent first (not scrambled, no LFSR advance, Table 4-58).
    pub fn start_fec(&mut self) {
        if !self.fec {
            self.q.push_back(Word { kind: Kind::Raw, s: 0, d: enc23::START_RS_FEC as u128, first: false, unk: false });
            self.fec = true;
            self.syms.clear();
            self.pre = Precode23::default();
        }
    }

    /// Deactivate RS-FEC (the Port flushes a partial block with SKIP before, see `pad_fec`).
    pub fn stop_fec(&mut self) {
        self.fec = false;
        self.syms.clear();
    }

    /// Whether a partial RS-FEC block is pending.
    pub fn fec_partial(&self) -> bool {
        self.fec && !self.syms.is_empty()
    }

    /// Symbols of the RS-FEC block being assembled (0 .. 11).
    pub fn fec_pending(&self) -> usize {
        if self.fec { self.syms.len() } else { 0 }
    }

    /// Pad the current RS-FEC block with SKIP Ordered Sets (two per Symbol at Gen 2, two copies at Gen 3) so that it can be sent.
    pub fn pad_fec(&mut self) {
        while self.fec_partial() {
            self.os(Os::Skip);
        }
    }

    /// One SLOS (32 / 16 Symbols), never scrambled, the scrambler does not advance (4.2.1.3.4.1).
    pub fn slos(&mut self, two: bool) {
        if self.gn == Gen::G2 && !self.fec {
            for w in scr23::slos_words(two) {
                self.q.push_back(Word::blk(Gen::G2, w as u128, true));
            }
        } else {
            for s in scr23::slos_symbols128(two) {
                self.emit_sym(s, true);
            }
        }
    }

    /// Send CL_WAKE1.X / CL_WAKE2.X Symbols (`count` of them starting at Symbol `from`); never RS-FEC encoded for WAKE1 (4.3.1.6).
    pub fn wake(&mut self, two: bool, index: u8, from: usize, count: usize, g2_fec: bool) {
        for k in 0..count {
            let n = (from + k) % if self.gn == Gen::G2 && !g2_fec { 32 } else { 16 };
            let mode = if self.gn == Gen::G3 { 2 } else if g2_fec { 1 } else { 0 };
            let sym = enc23::cl_wake_symbol(two, index, n, mode);
            if self.gn == Gen::G2 && !g2_fec {
                self.q.push_back(Word::blk(Gen::G2, sym & u64::MAX as u128, true));
            } else if self.fec && two {
                self.emit_sym(sym, true);
            } else {
                self.q.push_back(Word::blk(self.gn, sym, true));
            }
        }
    }

    /// One 64-bit Ordered Set (scrambled when its SCR says so). At Gen 3 the Ordered Set is sent twice in one Symbol; with RS-FEC at Gen 2 a SKIP is the second one.
    pub fn os64(&mut self, w: u64) {
        let scrambled = scr23::scr_of(w) == Some(true);
        let a = self.scr.os64(w, scrambled);
        match (self.gn, self.fec) {
            (Gen::G2, false) => self.q.push_back(Word::blk(Gen::G2, a as u128, true)),
            (Gen::G2, true) => self.emit_sym(a as u128 | ((Os::Skip.wire() as u128) << 64), true),
            (Gen::G3, _) => {
                let b = self.scr.os64(w, scrambled);
                self.emit_sym(a as u128 | ((b as u128) << 64), true)
            }
            _ => unreachable!(),
        }
    }

    pub fn os(&mut self, o: Os) {
        self.os64(o.wire());
    }

    pub fn ts(&mut self, t: Ts) {
        self.os64(t.wire());
    }

    /// Data Symbol: `bits()/8` bytes of Transport Layer data, scrambled.
    pub fn data(&mut self, bytes: &[u8]) {
        let n = self.bits() / 8;
        assert_eq!(bytes.len(), n);
        let mut v = 0u128;
        for (i, &b) in bytes.iter().enumerate() {
            v |= (b as u128) << (8 * i);
        }
        let s = self.scr.data(v, self.bits());
        self.emit_sym(s, false);
    }

    /// Symbols needed to fill what `data` takes in one call (8 bytes Gen 2, 16 bytes Gen 3 and Gen 2 with RS-FEC uses 16 per Symbol).
    pub fn data_bytes(&self) -> usize {
        if self.gn == Gen::G2 && !self.fec { 8 } else { 16 }
    }

    /// Gen 2 with RS-FEC carries 128-bit Symbols (16 bytes); the data path of Gen 2 without RS-FEC is 64-bit.
    pub fn data_sym(&mut self, bytes: &[u8]) {
        if self.gn == Gen::G2 && self.fec {
            let mut v = 0u128;
            for (i, &b) in bytes.iter().enumerate() {
                v |= (b as u128) << (8 * i);
            }
            let s = self.scr.data(v, 128);
            self.emit_sym(s, false);
        } else {
            self.data(bytes);
        }
    }

    pub fn lfps(&mut self, level: bool) {
        self.q.push_back(Word::lfps(level));
    }
}

// ============================================================================================================================================================
// Gen 2 / Gen 3 receive
// ============================================================================================================================================================

#[derive(Clone, Debug)]
pub struct LaneRx23 {
    pub gn: Gen,
    pub scr: Scr23,
    /// Whether the receiver scrambler holds a loaded seed (loaded by the first scrambled Ordered Set after Training / CL0s exit, 4.3.1.5 note).
    pub seeded: bool,
    pub fec: bool,
    pre: Precode23,
    chunks: Vec<(u64, usize)>,
    slos: [Vec<u128>; 2],
    slos64: [Vec<u64>; 2],
    /// Armed at the start of Lane Bonding: after `deskew_need` De-skew Ordered Set Symbols the lane's seed is loaded (4.3.1.5 item 3).
    pub deskew_seed: Option<u32>,
    pub deskew_need: u32,
    pub deskew_cnt: u32,
    /// The last Ordered Set copy classified (descrambled), wire order, for diagnostics.
    pub last_raw: u64,
    pub last_scr_ok: bool,
    pub last_ts_raw: u64,
}

impl LaneRx23 {
    pub fn new(gn: Gen) -> LaneRx23 {
        LaneRx23 {
            gn,
            scr: Scr23::new(scr23::SEED_TRAIN),
            seeded: false,
            fec: false,
            pre: Precode23::default(),
            chunks: Vec::new(),
            slos: [scr23::slos_symbols128(false), scr23::slos_symbols128(true)],
            slos64: [scr23::slos_words(false), scr23::slos_words(true)],
            deskew_seed: None,
            deskew_need: 1,
            deskew_cnt: 0,
            last_raw: 0,
            last_scr_ok: true,
            last_ts_raw: 0,
        }
    }

    pub fn load_seed(&mut self, seed: u32) {
        self.scr = Scr23::new(seed);
        self.seeded = true;
    }

    fn classify64(&mut self, w: u64) -> Rx23 {
        for (k, tab) in self.slos64.iter().enumerate() {
            if let Some(n) = tab.iter().position(|&x| x == w) {
                self.seeded = false; // the transmitter is in a LOCK sub-state: it reloads the seed when it starts TS1 (4.3.1.5)
                return Rx23::Slos { two: k == 1, n };
            }
            // CL_WAKE: the first 8 wire bits replaced
            if let Some(n) = tab.iter().position(|&x| (x ^ w) & !0xFF == 0) {
                if let Some((even, index)) = enc23::cl_wake_tag(w) {
                    if even == (n % 2 == 0) {
                        return Rx23::Wake { two: k == 1, index, even };
                    }
                }
            }
        }
        self.last_scr_ok = scr23::scr_of(w).is_some();
        match scr23::scr_of(w) {
            None => {
                self.last_raw = w;
                Rx23::BadOs
            }
            Some(scrambled) => {
                let v = if scrambled {
                    if !self.seeded {
                        self.load_seed(scr23::SEED_TRAIN);
                    }
                    self.scr.os64(w, true)
                } else {
                    w
                };
                self.last_raw = v;
                if let Some(t) = Ts::parse(v) {
                    self.last_ts_raw = v;
                    Rx23::Ts(t)
                } else if let Some(o) = Os::from_wire(v) {
                    Rx23::Os(o)
                } else {
                    Rx23::BadOs
                }
            }
        }
    }

    fn classify128(&mut self, p: u128) -> Vec<Rx23> {
        let lo = p as u64;
        let hi = (p >> 64) as u64;
        // SLOS Symbol or CL_WAKE Symbol of 128 bits
        for (k, tab) in self.slos.iter().enumerate() {
            if let Some(n) = tab.iter().position(|&x| x == p) {
                self.seeded = false;
                return vec![Rx23::Slos { two: k == 1, n }];
            }
            if let Some(n) = tab.iter().position(|&x| (x ^ p) & !(0xFFu128 << 64) == 0 || (x ^ p) & !(0xFFu128 | (0xFFu128 << 64)) == 0) {
                if let Some((even, index)) = enc23::cl_wake_tag(hi) {
                    if even == (n % 2 == 0) {
                        return vec![Rx23::Wake { two: k == 1, index, even }];
                    }
                }
            }
        }
        // two copies of an Ordered Set (Gen 3) or two different 64-bit Ordered Sets (Gen 2 with RS-FEC)
        let a = self.classify64(lo);
        let b = self.classify64(hi);
        if self.gn == Gen::G3 && a == b { vec![a] } else { vec![a, b] }
    }

    /// Feed one line unit; returns the decoded items.
    pub fn push(&mut self, w: &Word) -> Vec<Rx23> {
        match w.kind {
            Kind::Blk => {
                let (nsync, is_os) = match (self.gn, w.s) {
                    (Gen::G2, 0b01) => (2, false),
                    (Gen::G2, 0b10) => (2, true),
                    (Gen::G3, 0b0101) => (4, false),
                    (Gen::G3, 0b1010) => (4, true),
                    _ => return vec![Rx23::BadSync],
                };
                let _ = nsync;
                if is_os {
                    let items = if self.gn == Gen::G2 { vec![self.classify64(w.d as u64)] } else { self.classify128(w.d) };
                    self.count_deskew(&items);
                    items
                } else {
                    let bits = if self.gn == Gen::G2 { 64 } else { 128 };
                    let s = self.scr.data(w.d, bits);
                    vec![Rx23::Data((0..bits / 8).map(|i| (s >> (8 * i)) as u8).collect())]
                }
            }
            Kind::Raw if w.d == enc23::START_RS_FEC as u128 => {
                self.fec = true;
                self.chunks.clear();
                self.pre = Precode23::default();
                vec![Rx23::StartFec]
            }
            Kind::Fec => {
                let nb = if w.s & 1 == 1 { 48 } else { 64 };
                let c = self.pre.decode(w.d as u64, nb);
                self.chunks.push((c, nb));
                if w.s & 1 == 0 {
                    return vec![];
                }
                let bytes = enc23::chunks_to_block(&self.chunks);
                self.chunks.clear();
                if bytes.len() != enc23::FEC_BYTES {
                    return vec![Rx23::BadSync];
                }
                let (r, pl, os) = enc23::fec_decode(&bytes);
                let mut out = Vec::new();
                match r {
                    crate::rs::Decode::Uncorrectable => return vec![Rx23::FecUncorrectable],
                    crate::rs::Decode::Corrected(n) => out.push(Rx23::FecCorrected(n)),
                    crate::rs::Decode::Clean => {}
                }
                for i in 0..12 {
                    if os[i] {
                        let items = self.classify128(pl[i]);
                        self.count_deskew(&items);
                        out.extend(items.into_iter().filter(|x| !(self.gn == Gen::G2 && matches!(x, Rx23::Os(Os::Skip)))));
                    } else {
                        let s = self.scr.data(pl[i], 128);
                        out.push(Rx23::Data((0..16).map(|j| (s >> (8 * j)) as u8).collect()));
                    }
                }
                out
            }
            _ => vec![],
        }
    }

    pub fn stop_fec(&mut self) {
        self.fec = false;
        self.chunks.clear();
    }

    fn count_deskew(&mut self, items: &[Rx23]) {
        if let Some(seed) = self.deskew_seed {
            for it in items {
                if *it == Rx23::Os(Os::Deskew) {
                    self.deskew_cnt += 1;
                    if self.deskew_cnt == self.deskew_need {
                        self.load_seed(seed);
                        self.deskew_seed = None;
                    }
                }
            }
        }
    }
}

// ============================================================================================================================================================
// Gen 4 transmit / receive
// ============================================================================================================================================================

#[derive(Clone, Debug)]
pub struct LaneTx4 {
    pub tx: usize,
    pub ts: TsGen,
    scr: Option<Scr4>,
    pre: Precode,
    pub q: VecDeque<Word>,
    pub blocks_sent: u64,
}

impl LaneTx4 {
    pub fn new(tx: usize) -> LaneTx4 {
        LaneTx4 { tx, ts: TsGen::new(tx), scr: None, pre: Precode::default(), q: VecDeque::new(), blocks_sent: 0 }
    }

    pub fn scrambling(&self) -> bool {
        self.scr.is_some()
    }

    /// Activate the scrambler and the pre-coder (on the first trit after TS4 with Counter Fh, 4.3.2.7 / 4.3.2.8).
    pub fn activate(&mut self) {
        self.scr = Some(Scr4::new(self.tx));
        self.pre = Precode::default();
    }

    pub fn deactivate(&mut self) {
        self.scr = None;
    }

    fn push_set(&mut self, mut s: SetTrits, first: bool) {
        if let Some(sc) = self.scr.as_mut() {
            for t in s.iter_mut() {
                let x = sc.scramble(*t);
                *t = self.pre.encode(x);
            }
        }
        self.q.push_back(Word::set(&s, first));
    }

    /// One Training Sequence of 16 Sets (448 trits, never scrambled).
    pub fn ts(&mut self, kind: TsKind, value: u8) {
        let t = self.ts.ts(kind, value);
        for (i, s) in gen4::sets_of(&t).into_iter().enumerate() {
            self.q.push_back(Word::set(&s, i == 0));
        }
    }

    /// An RS-FEC block assembled by the Port, as this transmitter's share of `n` transmitters (Sets already selected).
    pub fn block(&mut self, sets: &[[(u16, bool); 4]]) {
        for (i, s) in sets.iter().enumerate() {
            self.push_set(gen4::set_from_syms(s), i == 0);
        }
        self.blocks_sent += 1;
    }

    /// `count` Sets of the Ordered Set `c` outside block structure (CL_OFF, TS2.clksw filler), never scrambled when `scr` is not active.
    pub fn os_sets(&mut self, c: Ctl, count: usize) {
        for _ in 0..count {
            self.push_set(gen4::os_set(c), false);
        }
    }

    pub fn raw_set(&mut self, s: SetTrits, first: bool) {
        self.push_set(s, first);
    }

    pub fn lfps(&mut self, level: bool) {
        self.q.push_back(Word::lfps(level));
    }
}

/// One decoded Gen 4 item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rx4 {
    Ts { kind: TsKind, value: u8, body_ok: bool },
    /// An RS-FEC block: per-Symbol (binary, is_control), RS result.
    Block { syms: Vec<(u16, bool)>, corrected: usize },
    BlockUncorrectable,
    /// A Set with an illegal trit value (11b) / unparsable.
    BadSet,
    /// A CL_OFF Ordered Set (four identical control Symbols) with its CLx State and Index fields (4.3.2.6.1); it is never part of an RS-FEC block.
    ClOff { state: u8, index: u8 },
    /// A Training Sequence whose header is not one of the defined ones.
    Other,
    /// The first Set of an RS-FEC block is an Ordered Set (four identical control Symbols): UNBOND or DESKEW.0 tell the receiver how many lanes the block is distributed over,
    /// before the block is complete (4.2.2.5, 4.4.4).
    FirstOs(Ctl),
}

#[derive(Clone, Debug)]
pub struct LaneRx4 {
    pub rx: usize,
    scr: Option<Scr4>,
    pre: Precode,
    ts_sets: Vec<SetTrits>,
    blk_sets: Vec<SetTrits>,
    trk_prbs: gen4::PnTrack,
    trk_prts: gen4::PnTrack,
    pub sets_per_block: usize,
    pub last_hdr: [Trit; 28],
    /// Number of lanes the next block is distributed over (applied at the next first Set), and: ignore Sets until a block starts (a new lane after its TS4(Fh)).
    pending_lanes: Option<usize>,
    wait_first: bool,
}

impl LaneRx4 {
    pub fn new(rx: usize) -> LaneRx4 {
        LaneRx4 { rx, scr: None, pre: Precode::default(), ts_sets: Vec::new(), blk_sets: Vec::new(), trk_prbs: gen4::PnTrack::new(true, rx), trk_prts: gen4::PnTrack::new(false, rx), sets_per_block: gen4::BLOCK_SETS, last_hdr: [0; 28], pending_lanes: None, wait_first: false }
    }

    pub fn activate(&mut self, lanes: usize) {
        self.scr = Some(Scr4::new(self.rx));
        self.pre = Precode::default();
        self.sets_per_block = gen4::BLOCK_SETS / lanes;
        self.blk_sets.clear();
    }

    pub fn deactivate(&mut self) {
        self.scr = None;
        self.blk_sets.clear();
        self.ts_sets.clear();
        self.pending_lanes = None;
        self.wait_first = false;
    }

    /// Activate the descrambler after TS4(Fh) of a lane that joins a running Link: Sets that are no part of an RS-FEC block (DESKEW.0 filler) are ignored until a block starts.
    pub fn activate_at_block(&mut self, lanes: usize) {
        self.activate(lanes);
        self.wait_first = true;
    }

    /// The blocks that follow (from the next first Set on) are distributed over `lanes` lanes.
    pub fn set_next_lanes(&mut self, lanes: usize) {
        self.pending_lanes = Some(lanes);
    }

    /// The block in progress is distributed over `lanes` lanes.
    pub fn set_lanes_now(&mut self, lanes: usize) {
        self.sets_per_block = gen4::BLOCK_SETS / lanes;
    }

    pub fn scrambling(&self) -> bool {
        self.scr.is_some()
    }

    /// Reset the receive-side TS body checker to the seeds of Table 4-66 (a new Training sub-state).
    pub fn reset_ts_checker(&mut self) {
        self.trk_prbs.reset();
        self.trk_prts.reset();
    }

    pub fn push(&mut self, w: &Word) -> Option<Rx4> {
        if w.kind != Kind::Set {
            return None;
        }
        let Some(mut s) = w.trits() else { return Some(Rx4::BadSet) };
        if let Some(sc) = self.scr.as_mut() {
            for t in s.iter_mut() {
                let x = self.pre.decode(*t);
                *t = sc.descramble(x);
            }
            if let Some((state, index)) = cl_off_of(&s) {
                self.blk_sets.clear();
                return Some(Rx4::ClOff { state, index });
            }
            if w.first {
                self.blk_sets.clear();
                self.wait_first = false;
                if let Some(n) = self.pending_lanes.take() {
                    self.sets_per_block = gen4::BLOCK_SETS / n;
                }
            }
            if self.wait_first {
                return None;
            }
            self.blk_sets.push(s);
            if self.blk_sets.len() == self.sets_per_block {
                let sets = std::mem::take(&mut self.blk_sets);
                return Some(self.finish_block(sets));
            }
            if w.first {
                if let Some(c) = first_os_of(&s) {
                    return Some(Rx4::FirstOs(c));
                }
            }
            return None;
        }
        // Training Sequence: aligned by the first-Set marker
        if w.first {
            self.ts_sets.clear();
        }
        self.ts_sets.push(s);
        if self.ts_sets.len() == 16 {
            let t: Vec<Trit> = self.ts_sets.iter().flat_map(|x| x.iter().copied()).collect();
            self.ts_sets.clear();
            let mut hdr = [0u8; 28];
            hdr.copy_from_slice(&t[..28]);
            self.last_hdr = hdr;
            return match gen4::parse_ts_header(&hdr) {
                Some((kind, value)) => {
                    let body_ok = self.check_body(kind, &t);
                    Some(Rx4::Ts { kind, value, body_ok })
                }
                None => Some(Rx4::Other),
            };
        }
        None
    }

    fn check_body(&mut self, kind: TsKind, t: &[Trit]) -> bool {
        if kind == TsKind::Ts1 { self.trk_prbs.check(&t[28..]) } else { self.trk_prts.check(&t[28..]) }
    }

    fn finish_block(&mut self, sets: Vec<SetTrits>) -> Rx4 {
        // reorder not needed here: the Port merges lanes. This single-lane view assumes `sets_per_block` Sets are this lane's share.
        let mut syms: Vec<(u16, bool)> = Vec::new();
        for s in &sets {
            match gen4::syms_from_set(s) {
                Some(x) => syms.extend(x),
                None => return Rx4::BadSet,
            }
        }
        Rx4::Block { syms, corrected: 0 }
    }
}

/// The Ordered Set a Set holds when it is four identical control Symbols (UNBOND, DESKEW.X, CL0s_EXIT); `None` for anything else.
fn first_os_of(s: &SetTrits) -> Option<Ctl> {
    let h: [u8; 7] = s[0..7].try_into().ok()?;
    if (1..4).any(|k| s[7 * k..7 * k + 7] != h) {
        return None;
    }
    match Ctl::from_trits(h)? {
        c @ (Ctl::Unbond | Ctl::Deskew(_) | Ctl::Cl0sExit(_)) => Some(c),
        _ => None,
    }
}

/// A Set of four identical CL_OFF control Symbols: `(CLx State, Index)`.
fn cl_off_of(s: &SetTrits) -> Option<(u8, u8)> {
    let h = &s[0..7];
    if h[0..4] != [1, 1, 1, 2] || !(1..=2).contains(&h[4]) || h[5] * 3 + h[6] > 6 {
        return None;
    }
    if (1..4).any(|k| s[7 * k..7 * k + 7] != *h) {
        return None;
    }
    Some((h[4], h[5] * 3 + h[6]))
}

/// Merge the per-lane shares of a block (Set `j` of the block came from lane `j % n`) and run the RS decoder; `Err` when the decoder reports an
/// uncorrectable block. Control flags travel with the Symbols and are not protected (the receiver uses the majority rule, 4.3.2.5 note); here they are
/// taken from the Symbols as received.
#[allow(clippy::result_unit_err)]
pub fn merge_block(shares: &[Vec<(u16, bool)>]) -> Result<(Vec<(u16, bool)>, usize), ()> {
    let n = shares.len();
    let per = shares[0].len() / 4;
    let mut syms: Vec<(u16, bool)> = Vec::with_capacity(gen4::BLOCK_SYMS);
    for j in 0..gen4::BLOCK_SETS {
        let lane = j % n;
        let k = j / n;
        syms.extend_from_slice(&shares[lane][4 * k..4 * k + 4]);
    }
    let _ = per;
    let mut cw: Vec<u32> = syms.iter().map(|&(v, _)| v as u32).collect();
    let r = crate::rs::Rs::gen4().decode(&mut cw);
    match r {
        crate::rs::Decode::Uncorrectable => Err(()),
        crate::rs::Decode::Clean => Ok((syms, 0)),
        crate::rs::Decode::Corrected(c) => {
            for (s, v) in syms.iter_mut().zip(cw) {
                s.0 = v as u16;
            }
            Ok((syms, c))
        }
    }
}
