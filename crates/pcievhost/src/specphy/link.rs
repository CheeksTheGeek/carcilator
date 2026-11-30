// SPDX-License-Identifier: GPL-3.0-or-later
//! The spec-mode lane shim for 8.0 / 16.0 / 32.0 GT/s (128b/130b): between the engine's symbol rows (one symbol per lane and clock,
//! the legacy framing of `crate::pcie`) and the lane pins of the wire (10 bits per lane and symbol time: bits 7:0 the byte, bits 9:8
//! the sync header on the first symbol of a block, see [`super::pins`]).
//!
//! Transmit: engine rows -> data stream ([`TxPacker`]) and ordered-set requests -> blocks with the spec scrambler, Data Parity, EDS,
//! SKP scheduling, SDS, and (32 GT/s) precoding. Receive: block alignment hunt on EIEOS, per-lane descrambling, token parsing ->
//! engine rows. The wire pipeline is elastic (idle rows are dropped on transmit when the queue runs high), so latency is not constant.
//!
//! Coding switch: until the engine publishes 128b/130b ([`super::PhyMode::block`]) both directions pass straight through (the engine
//! runs 8b/10b itself). The transmitter opens the new coding with an EIEOS block and an SDS, and the receiver finds block alignment
//! by hunting for the EIEOS pattern (4.2.2.1 Unaligned -> Aligned -> Locked), so the two ends do not have to switch on the same clock.

use super::block::{LaneCfg, LaneRx, LaneTx, SYNC_DATA, SYNC_OS};
use super::os::{self, OsKind, Rate, Ts};
use super::pins;
use super::stream::{legacy, RxUnpacker, Sym, TxPacker};
use super::tokens;
use super::PhyMode;
use std::collections::VecDeque;

/// Blocks between two SKP Ordered Sets (the schedule of 4.2.8.4 asks for one every 370 to 375 blocks; 372 here).
pub const SKP_INTERVAL: u32 = 372;

/// One engine row (16 lanes of 10 bits).
pub type Row = [u16; 16];

const K_PAD: u16 = legacy::PAD;

/// An ordered-set request from the engine (or the shim's own SKP schedule).
#[derive(Clone, Debug)]
enum TxOs {
    Eieos,
    Eios,
    Fts,
    Skp,
    /// A TS1/TS2 on every lane.
    Ts(Vec<Ts>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TxPhase {
    /// Coding is 8b/10b (or off): rows pass through.
    Off,
    Start,
    Sds,
    Ctl,
    Data,
    /// After an EIOS: nothing but zeros until the engine drives more.
    Ended,
}

/// The engine's legacy ordered set being collected from rows.
#[derive(Clone, Debug, Default)]
struct OsAcc {
    rows: Vec<Row>,
    need: usize,
}

/// Framing problems the receiver found (the lane checker has its own, independent, copy of these rules).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkErr {
    /// A symbol without a sync header where a block must start, or a block that is not 16 symbols.
    BadBlock,
    /// An Ordered Set block that did not follow an EDS in the stream (while Locked).
    OsWithoutEds,
    /// A Data Block after an EDS.
    DataAfterEds,
    /// Token / stream problem.
    Stream(super::stream::RxError),
    /// A SKP OS whose Data Parity bit disagreed.
    SkpParity,
    /// A TS1/TS2 with a bad parity / identifier.
    Ts,
    /// An Ordered Set block of an unknown class.
    UnknownOs,
}

/// The shim.
pub struct SpecLink {
    w: usize,
    mode: PhyMode,
    // ---- transmit
    ph: TxPhase,
    rate: Rate,
    ltx: Vec<LaneTx>,
    pk: TxPacker,
    popped: u64,
    os_q: VecDeque<(u64, TxOs)>,
    fifo: Vec<VecDeque<u16>>,
    since_skp: u32,
    /// Blocks between SKP Ordered Sets (default [`SKP_INTERVAL`]; tests lower it).
    pub skp_interval: u32,
    /// Idle rows are dropped on transmit while the packet queue holds more than this many symbols (`usize::MAX`: never).
    pub drop_limit: Option<usize>,
    skp_n: u32,
    eds_prev: bool,
    acc: Option<OsAcc>,
    ei_req: bool,
    // ---- receive
    rx: RxState,
    lrx: Vec<LaneRx>,
    cur: Vec<Option<(u8, Vec<u8>)>>,
    done: Vec<Option<(u8, Vec<u8>)>>,
    hist: VecDeque<Row>,
    unp: RxUnpacker,
    rows: VecDeque<Row>,
    expect_os: bool,
    prev_sds: bool,
    pub errors: Vec<LinkErr>,
    /// The 64 GT/s flit-mode shim (active when the engine publishes rate 6 with Flit Mode).
    pub f6: super::link6::Flit6Link,
    /// Counters for the harness.
    pub stats: Stats,
}

/// Counters.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub tx_blocks: u64,
    pub tx_data_blocks: u64,
    pub tx_skp: u64,
    pub tx_eds: u64,
    pub rx_blocks: u64,
    pub rx_data_blocks: u64,
    pub rx_skp: u64,
    pub rx_locked: u64,
    pub dropped_idle_rows: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RxState {
    /// 8b/10b: rows pass through (after a delay line that watches for the EIEOS pattern).
    Legacy,
    /// Blocks are being received, alignment not yet proven by an EIEOS.
    Hunt,
    /// EIEOS seen.
    Aligned,
    /// SDS seen: the data stream is on.
    Locked,
}

fn rate_of(g: u8) -> Option<Rate> {
    Rate::from_gen(g as u32)
}

impl SpecLink {
    pub fn new(w: usize) -> Self {
        assert!((1..=16).contains(&w));
        let mut s = SpecLink {
            w,
            mode: PhyMode::default(),
            ph: TxPhase::Off,
            rate: Rate::G3,
            ltx: vec![],
            pk: TxPacker::new(w),
            popped: 0,
            os_q: VecDeque::new(),
            fifo: vec![VecDeque::new(); w],
            since_skp: 0,
            skp_interval: SKP_INTERVAL,
            drop_limit: None,
            skp_n: 0,
            eds_prev: false,
            acc: None,
            ei_req: false,
            rx: RxState::Legacy,
            lrx: vec![],
            cur: vec![None; w],
            done: vec![None; w],
            hist: VecDeque::new(),
            unp: RxUnpacker::new(w),
            rows: VecDeque::new(),
            expect_os: false,
            prev_sds: false,
            errors: vec![],
            f6: super::link6::Flit6Link::new(if matches!(w, 1 | 2 | 4 | 8 | 16) { w } else { 16 }),
            stats: Stats::default(),
        };
        s.rebuild_lanes(Rate::G3, false, false);
        s
    }

    fn rebuild_lanes(&mut self, rate: Rate, txp: bool, rxp: bool) {
        self.ltx = (0..self.w).map(|l| LaneTx::new(l, LaneCfg { rate, flit: false, precode: txp })).collect();
        self.lrx = (0..self.w).map(|l| LaneRx::new(l, LaneCfg { rate, flit: false, precode: rxp })).collect();
    }

    /// The coding mode the engine published (call every clock; changes are acted on).
    pub fn set_mode(&mut self, m: PhyMode) {
        self.f6.set_mode(m);
        let rate = rate_of(m.rate_gen);
        let on = m.block && rate.is_some();
        let was = self.mode.block && rate_of(self.mode.rate_gen).is_some();
        if on {
            let r = rate.unwrap();
            let txp = m.tx_precode && r == Rate::G5;
            let rxp = m.rx_precode && r == Rate::G5;
            if !was || r != self.rate {
                self.rate = r;
                self.rebuild_lanes(r, txp, rxp);
                if self.ph == TxPhase::Off || self.ph == TxPhase::Ended {
                    self.ph = TxPhase::Start;
                }
            } else {
                for l in &mut self.ltx {
                    l.cfg.precode = txp;
                }
                for l in &mut self.lrx {
                    l.cfg.precode = rxp;
                }
            }
        } else if was {
            self.tx_reset();
            self.rx_reset();
        }
        self.mode = m;
    }

    pub fn mode(&self) -> PhyMode {
        self.mode
    }

    fn block_on(&self) -> bool {
        self.mode.block && rate_of(self.mode.rate_gen).is_some()
    }

    fn tx_reset(&mut self) {
        self.ph = TxPhase::Off;
        self.pk = TxPacker::new(self.w);
        self.popped = 0;
        self.os_q.clear();
        for f in &mut self.fifo {
            f.clear();
        }
        self.since_skp = 0;
        self.skp_n = 0;
        self.eds_prev = false;
        self.acc = None;
        self.ei_req = false;
    }

    fn rx_reset(&mut self) {
        self.rx = RxState::Legacy;
        self.cur = vec![None; self.w];
        self.done = vec![None; self.w];
        self.hist.clear();
        self.unp = RxUnpacker::new(self.w);
        self.rows.clear();
        self.expect_os = false;
    }

    // =============================================================================================================
    // Transmit
    // =============================================================================================================

    /// The engine drove `row` this clock (`ei`: its electrical idle request). Returns the wire pins and the wire electrical idle.
    pub fn tx_clock(&mut self, row: &Row, ei: bool) -> (Row, bool) {
        if self.f6.on() {
            return self.f6.tx_clock(row, ei);
        }
        if !self.block_on() {
            return (*row, ei);
        }
        if self.ph == TxPhase::Off {
            self.ph = TxPhase::Start;
        }
        if ei && !self.ei_req {
            // electrical idle after an EIOS: finish the stream first
            self.ei_req = true;
            if !self.os_q.iter().any(|(_, o)| matches!(o, TxOs::Eios)) && self.ph != TxPhase::Ended {
                let at = self.popped + self.pk.q.len() as u64;
                self.os_q.push_back((at, TxOs::Eios));
            }
        }
        if !ei && self.ei_req {
            // coming out of electrical idle: a new data stream starts with an EIEOS
            self.ei_req = false;
            self.ph = TxPhase::Start;
            self.eds_prev = false;
        }
        if !ei {
            self.feed(row);
        }
        let mut out = [0u16; 16];
        let mut wire_ei = false;
        if self.ph == TxPhase::Ended && self.ei_req {
            wire_ei = true;
        } else {
            if self.fifo[0].is_empty() {
                self.gen_block();
            }
            for l in 0..self.w {
                out[l] = self.fifo[l].pop_front().unwrap_or(0);
            }
        }
        (out, wire_ei)
    }

    /// One engine row: collect legacy ordered sets, hand packets to the packer.
    fn feed(&mut self, row: &Row) {
        let w = self.w;
        if let Some(acc) = &mut self.acc {
            acc.rows.push(*row);
            if acc.need == 0 {
                // the second row decides: SKP / IDL(EIOS) / FTS / EIE rows have the same K-code on every lane, a TS row has the link number
                let s = row[0];
                acc.need = if matches!(s, legacy::SKP | legacy::IDL | 0x13c | 0x1fc) { 4 } else { 16 };
            }
            if acc.rows.len() == acc.need {
                let acc = self.acc.take().unwrap();
                self.finish_os(acc);
            }
            return;
        }
        if self.pk.idle() && row[0] == legacy::COM {
            self.acc = Some(OsAcc { rows: vec![*row], need: 0 });
            return;
        }
        let backlog = self.pk.q.len() > self.drop_limit.unwrap_or(32 * w);
        let before = self.pk.q.len();
        self.pk.push_row(&row[..w], backlog);
        if backlog && self.pk.q.len() == before {
            self.stats.dropped_idle_rows += 1;
        }
    }

    fn finish_os(&mut self, acc: OsAcc) {
        let at = self.popped + self.pk.q.len() as u64;
        let r1 = acc.rows[1][0];
        let os = if acc.need == 16 {
            let ts2 = acc.rows[14][0] == legacy_ts_id(true);
            let mut v = Vec::with_capacity(self.w);
            for l in 0..self.w {
                let col: Vec<u16> = acc.rows.iter().map(|r| r[l]).collect();
                v.push(ts_from_legacy(&col, ts2));
            }
            TxOs::Ts(v)
        } else {
            match r1 {
                legacy::SKP => return, // the shim schedules its own SKP Ordered Sets
                legacy::IDL => TxOs::Eios,
                0x13c => TxOs::Fts,
                _ => TxOs::Eieos,
            }
        };
        self.os_q.push_back((at, os));
    }

    /// Generate the next block of every lane into the lane FIFOs.
    fn gen_block(&mut self) {
        self.stats.tx_blocks += 1;
        match self.ph {
            TxPhase::Off | TxPhase::Ended => {
                // a stream that ended (EIOS) idles on the wire; new traffic opens a new stream
                if self.ph == TxPhase::Ended && (self.pk.q.iter().any(|s| !s.idl) || !self.os_q.is_empty()) {
                    self.ph = TxPhase::Start;
                    return self.gen_block();
                }
                for f in &mut self.fifo {
                    f.extend([0u16; 16]);
                }
            }
            TxPhase::Start => {
                self.os_all(&os::eieos(self.rate));
                self.eds_prev = false;
                // non-flit mode at 16.0 GT/s and above: a Control SKP OS and then the SDS start the Data Stream (4.2.7.3.6 / 4.2.7.4.5)
                self.ph = if self.rate >= Rate::G4 { TxPhase::Ctl } else { TxPhase::Sds };
            }
            TxPhase::Ctl => {
                self.skp_block(true);
                self.ph = TxPhase::Sds;
            }
            TxPhase::Sds => {
                self.os_all(&os::sds(self.rate));
                self.ph = TxPhase::Data;
            }
            TxPhase::Data => self.gen_data(),
        }
    }

    fn os_all(&mut self, s: &[u8]) {
        for l in 0..self.w {
            let b = self.ltx[l].os_block(s);
            self.push_block(l, SYNC_OS, &b);
        }
    }

    fn push_block(&mut self, l: usize, sync: u8, b: &[u8]) {
        for (i, &x) in b.iter().enumerate() {
            self.fifo[l].push_back(pins::pack(if i == 0 { sync } else { 0 }, x));
        }
    }

    fn skp_block(&mut self, control: bool) {
        self.stats.tx_skp += 1;
        let after = self.eds_prev_data();
        for l in 0..self.w {
            let b = if control { self.ltx[l].skp_ctl(3, 0) } else { self.ltx[l].skp_std(3, after) };
            self.push_block(l, SYNC_OS, &b);
        }
    }

    /// Was the previous block a Data Block (the SKP's Data Parity rule)? An EDS ends the data stream's last Data Block.
    fn eds_prev_data(&self) -> bool {
        self.eds_prev
    }

    fn gen_data(&mut self) {
        let n = 16 * self.w;
        if self.since_skp >= self.skp_interval && !self.os_q.iter().any(|(_, o)| matches!(o, TxOs::Skp)) {
            // an Ordered Set cannot cut a packet: it goes after the packet in flight (the first IDL of the queue)
            let gap = self.pk.q.iter().position(|s| s.idl).unwrap_or(self.pk.q.len()) as u64;
            let at = self.popped + gap;
            let pos = self.os_q.iter().position(|(a, _)| *a > at).unwrap_or(self.os_q.len());
            self.os_q.insert(pos, (at, TxOs::Skp));
            self.since_skp = 0;
        }
        match self.os_q.front().map(|(a, _)| *a) {
            Some(at) if at <= self.popped => {
                if !self.eds_prev {
                    // the Data Block before an Ordered Set must end in an EDS: send an idle block that does
                    self.data_block(0, true);
                } else {
                    let (_, os) = self.os_q.pop_front().unwrap();
                    self.emit_os(os);
                }
            }
            Some(at) => {
                let left = (at - self.popped) as usize;
                self.data_block(left.min(n), left <= n);
            }
            None => self.data_block(n, false),
        }
    }

    fn emit_os(&mut self, os: TxOs) {
        self.eds_prev = false;
        match os {
            TxOs::Eieos => self.os_all(&os::eieos(self.rate)),
            TxOs::Eios => {
                self.os_all(&os::EIOS);
                self.ph = TxPhase::Ended;
                // any rows queued behind the EIOS belong to a later stream
            }
            TxOs::Fts => self.os_all(&os::FTS),
            TxOs::Skp => {
                // the SKP follows an EDS: its parity bit is the Data Parity (eds_prev was true on entry)
                self.eds_prev = true;
                let control = self.rate >= Rate::G4 && self.skp_n % 2 == 1;
                self.skp_n += 1;
                self.skp_block(control);
                self.eds_prev = false;
            }
            TxOs::Ts(v) => {
                for l in 0..self.w {
                    let b = self.ltx[l].os_block(&v[l].symbols((None, None)));
                    self.push_block(l, SYNC_OS, &b);
                }
            }
        }
    }

    /// One Data Block with at most `take` stream symbols from the queue (idle padded), `eds`: try to put an EDS in the last DW.
    fn data_block(&mut self, take: usize, eds: bool) {
        let n = 16 * self.w;
        let mut blk: Vec<Sym> = Vec::with_capacity(n);
        let k = take.min(self.pk.q.len());
        blk.extend(self.pk.q.drain(..k));
        self.popped += k as u64;
        while blk.len() < n {
            blk.push(Sym { b: 0, idl: true });
        }
        let mut placed = false;
        if eds && blk[n - 4..].iter().all(|s| s.idl) {
            for (i, b) in tokens::EDS.iter().enumerate() {
                blk[n - 4 + i] = Sym { b: *b, idl: false };
            }
            placed = true;
            self.stats.tx_eds += 1;
        }
        self.eds_prev = placed;
        self.since_skp += 1;
        self.stats.tx_data_blocks += 1;
        for l in 0..self.w {
            let mut p = [0u8; 16];
            for (t, x) in p.iter_mut().enumerate() {
                *x = blk[t * self.w + l].b;
            }
            let b = self.ltx[l].data_block(&p);
            self.push_block(l, SYNC_DATA, &b);
        }
    }

    // =============================================================================================================
    // Receive
    // =============================================================================================================

    /// The wire pins of this clock. Returns the row the engine sees and the electrical idle the engine sees.
    pub fn rx_clock(&mut self, pins_in: &Row, wire_ei: bool) -> (Row, bool) {
        if self.f6.on() {
            return self.f6.rx_clock(pins_in, wire_ei);
        }
        if !self.block_on() {
            return (*pins_in, wire_ei);
        }
        if self.rx == RxState::Legacy {
            return self.rx_legacy(pins_in, wire_ei);
        }
        if !wire_ei {
            self.rx_pins(pins_in);
        }
        let row = self.rows.pop_front().unwrap_or([0; 16]);
        // electrical idle reaches the engine only after the rows before it
        let ei = wire_ei && self.rows.is_empty();
        if wire_ei && self.rows.is_empty() && self.rx != RxState::Hunt {
            // the stream ended: the next stream must be aligned again
            self.cur = vec![None; self.w];
            self.done = vec![None; self.w];
            self.rx = RxState::Hunt;
            self.unp.reset();
        }
        (row, ei)
    }

    /// 8b/10b to 128b/130b: pass rows through a short delay line and watch lane 0 and all lanes for the EIEOS head.
    fn rx_legacy(&mut self, pins_in: &Row, wire_ei: bool) -> (Row, bool) {
        let run = match self.rate {
            Rate::G3 => 1,
            Rate::G4 => 2,
            Rate::G5 => 4,
        };
        let depth = run + 1;
        self.hist.push_back(*pins_in);
        if self.hist.len() >= depth {
            let head = self.hist[0];
            let w = self.w;
            let m = |r: &Row, v: u16| (0..w).all(|l| r[l] == v);
            let hit = m(&head, pins::pack(SYNC_OS, 0x00)) && (1..run).all(|i| m(&self.hist[i], 0x000)) && m(&self.hist[run], 0x0FF);
            if hit {
                let rows: Vec<Row> = self.hist.drain(..).collect();
                self.rx = RxState::Hunt;
                self.cur = vec![None; self.w];
                self.done = vec![None; self.w];
                for r in rows {
                    self.rx_pins(&r);
                }
                return (self.rows.pop_front().unwrap_or([0; 16]), wire_ei);
            }
        }
        let out = if self.hist.len() >= depth { self.hist.pop_front().unwrap() } else { [0; 16] };
        (out, wire_ei)
    }

    /// Feed one wire row to the per-lane block assemblers.
    fn rx_pins(&mut self, row: &Row) {
        let skp_sym = self.rate.skp_symbol();
        for l in 0..self.w {
            let (sync, byte) = pins::unpack(row[l]);
            if sync != 0 {
                if let Some(c) = self.cur[l].take() {
                    // a previous block that is still open: only a SKP OS may end this way
                    if c.0 == SYNC_OS && c.1.first() == Some(&skp_sym) {
                        self.done[l] = Some(c);
                    } else {
                        self.errors.push(LinkErr::BadBlock);
                    }
                }
                self.cur[l] = Some((sync, vec![byte]));
            } else if let Some(c) = self.cur[l].as_mut() {
                c.1.push(byte);
            } else {
                continue; // between streams: nothing to assemble
            }
            if let Some(c) = &self.cur[l] {
                let skp = c.0 == SYNC_OS && c.1.first() == Some(&skp_sym);
                if (c.1.len() == 16 && !skp) || (skp && c.1.len() >= 24) {
                    self.done[l] = self.cur[l].take();
                }
            }
        }
        if (0..self.w).all(|l| self.done[l].is_some()) {
            let blks: Vec<(u8, Vec<u8>)> = (0..self.w).map(|l| self.done[l].take().unwrap()).collect();
            self.deliver(blks);
        }
    }

    fn deliver(&mut self, blks: Vec<(u8, Vec<u8>)>) {
        self.stats.rx_blocks += 1;
        let w = self.w;
        let sync = blks[0].0;
        if blks.iter().any(|b| b.0 != sync) {
            self.errors.push(LinkErr::BadBlock);
        }
        let r: Vec<_> = (0..w).map(|l| self.lrx[l].block(blks[l].0, &blks[l].1)).collect();
        if sync == SYNC_DATA {
            if blks.iter().any(|b| b.1.len() != 16) {
                self.errors.push(LinkErr::BadBlock);
                return;
            }
            self.prev_sds = false;
            if self.rx != RxState::Locked {
                return;
            }
            self.stats.rx_data_blocks += 1;
            if self.expect_os {
                self.errors.push(LinkErr::DataAfterEds);
                self.expect_os = false;
            }
            let mut flat = vec![0u8; 16 * w];
            for l in 0..w {
                for t in 0..16 {
                    flat[t * w + l] = r[l].symbols[t];
                }
            }
            let e0 = self.unp.errors.len();
            self.unp.data_block(&flat);
            for e in self.unp.errors.drain(e0..).collect::<Vec<_>>() {
                self.errors.push(LinkErr::Stream(e));
            }
            self.expect_os = self.unp.eds_seen;
            self.drain_rows(false);
            return;
        }
        let kind = r[0].kind.unwrap_or(OsKind::Unknown);
        // the Control SKP that follows an SDS (16.0 GT/s and up) starts the data stream: no EDS before it
        let after_sds = std::mem::replace(&mut self.prev_sds, kind == OsKind::Sds);
        if self.rx == RxState::Locked && !self.expect_os && !after_sds {
            self.errors.push(LinkErr::OsWithoutEds);
        }
        self.expect_os = false;
        match kind {
            OsKind::Eieos => {
                let locked = self.rx == RxState::Locked;
                if !locked {
                    self.rx = RxState::Aligned;
                } else {
                    self.drain_rows(true);
                    for sym in [legacy::COM, 0x1fc, 0x1fc, 0x4a] {
                        self.rows.push_back(os_row_all(sym, w));
                    }
                }
            }
            OsKind::Sds => {
                if self.rx == RxState::Aligned || self.rx == RxState::Locked {
                    self.rx = RxState::Locked;
                    self.stats.rx_locked += 1;
                    self.unp.reset();
                }
            }
            OsKind::Skp => {
                self.stats.rx_skp += 1;
                if r.iter().any(|b| b.parity_mismatch) {
                    self.errors.push(LinkErr::SkpParity);
                }
            }
            OsKind::Eios => {
                if self.rx == RxState::Locked {
                    self.drain_rows(true);
                    for s in [legacy::COM, legacy::IDL, legacy::IDL, legacy::IDL] {
                        self.rows.push_back(os_row_all(s, w));
                    }
                }
            }
            OsKind::Fts => {
                if self.rx == RxState::Locked {
                    self.drain_rows(true);
                    for s in [legacy::COM, 0x13c, 0x13c, 0x13c] {
                        self.rows.push_back(os_row_all(s, w));
                    }
                }
            }
            OsKind::Ts1 | OsKind::Ts2 => {
                if self.rx == RxState::Locked || self.rx == RxState::Aligned {
                    self.drain_rows(true);
                    let mut cols: Vec<[u16; 16]> = vec![];
                    for l in 0..w {
                        let sy: [u8; 16] = r[l].symbols.clone().try_into().unwrap();
                        match os::parse_ts(&sy) {
                            Ok(ts) => cols.push(ts_to_legacy(&ts)),
                            Err(_) => {
                                self.errors.push(LinkErr::Ts);
                                cols.push([0; 16]);
                            }
                        }
                    }
                    for k in 0..16 {
                        let mut row = [0u16; 16];
                        for l in 0..w {
                            row[l] = cols[l][k];
                        }
                        self.rows.push_back(row);
                    }
                }
            }
            OsKind::Unknown => self.errors.push(LinkErr::UnknownOs),
        }
    }

    /// Move whole rows from the unpacker's symbol queue to the row queue (`force`: pad a partial row with idle).
    fn drain_rows(&mut self, force: bool) {
        let w = self.w;
        while self.unp.out.len() >= w || (force && !self.unp.out.is_empty()) {
            let mut r = [0u16; 16];
            for l in 0..w {
                r[l] = self.unp.out.pop_front().unwrap_or(0);
            }
            self.rows.push_back(r);
        }
    }

    /// Ordered sets are not on the data stream any more than the receiver found: pending rows (for the harness).
    pub fn pending_rows(&self) -> usize {
        self.rows.len()
    }
}

fn os_row_all(s: u16, w: usize) -> Row {
    let mut r = [0u16; 16];
    for x in r.iter_mut().take(w) {
        *x = s;
    }
    r
}

fn legacy_ts_id(ts2: bool) -> u16 {
    if ts2 { 0x45 } else { 0x4a }
}

/// Engine TS column of one lane (16 symbols, symbol 0 = COM) to the spec TS. PAD is `1F7h` on the engine side, `F7h` on the wire.
pub fn ts_from_legacy(col: &[u16], ts2: bool) -> Ts {
    let pad = |x: u16| if x == K_PAD { os::PAD } else { x as u8 };
    let mut t = Ts::new(ts2, col[4] as u8);
    t.link = pad(col[1]);
    t.lane = pad(col[2]);
    t.n_fts = col[3] as u8;
    t.rate_id = col[4] as u8;
    t.ctl = col[5] as u8;
    let id = legacy_ts_id(ts2);
    // The engine's Recovery.Equalization payload (symbols 7..13) replaces the identifier in symbol 7: map it onto the spec fields
    // of symbols 6..9 (Table 4-25): EC and preset in symbol 6, FS / Pre-cursor, LF / Cursor and Post-cursor in 7..9 by EC.
    if col[7] != id && !ts2 {
        let preset = (col[7] & 0xF) as u8;
        let cm1 = (col[8] & 0x3F) as u8;
        let c0 = (col[9] & 0x3F) as u8;
        let cp1 = (col[10] & 0x3F) as u8;
        let fs = (col[11] & 0x3F) as u8;
        let lf = (col[12] & 0x3F) as u8;
        let ec = (col[13] & 0x3) as u8;
        let precode = ((col[13] >> 2) & 1) as u8;
        let (a, b) = if ec == 1 { (fs, lf) } else { (cm1, c0) };
        t.eq = [ec | (preset << 3) | 0x80, a | (precode << 6), b, cp1];
    }
    t
}

/// The inverse: the 16 engine symbols of a received spec TS.
pub fn ts_to_legacy(t: &Ts) -> [u16; 16] {
    let id = legacy_ts_id(t.ts2);
    let unpad = |x: u8| if x == os::PAD { K_PAD } else { x as u16 };
    let mut c = [id; 16];
    c[0] = legacy::COM;
    c[1] = unpad(t.link);
    c[2] = unpad(t.lane);
    c[3] = t.n_fts as u16;
    c[4] = t.rate_id as u16;
    c[5] = t.ctl as u16;
    let eq = t.eq;
    if !t.ts2 && eq[0] & 0x80 != 0 {
        let ec = eq[0] & 3;
        let preset = (eq[0] >> 3) & 0xF;
        let precode = (eq[1] >> 6) & 1;
        let (a, b) = (eq[1] & 0x3F, eq[2] & 0x3F);
        let (cm1, c0, fs, lf) = if ec == 1 { (0, 0, a, b) } else { (a, b, 0x3F, 0) };
        c[7] = preset as u16;
        c[8] = cm1 as u16;
        c[9] = c0 as u16;
        c[10] = (eq[3] & 0x3F) as u16;
        c[11] = fs as u16;
        c[12] = lf as u16;
        c[13] = (ec | (precode << 2)) as u16;
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(g: u8, precode: bool) -> PhyMode {
        PhyMode { block: true, rate_gen: g, flit: false, tx_precode: precode, rx_precode: precode }
    }

    fn tlp(seq: u16, dw: usize, fill: u8) -> Vec<u16> {
        let mut v = vec![legacy::STP, (seq >> 8) & 0xF, seq & 0xFF];
        v.extend((0..dw * 4).map(|i| fill.wrapping_add(i as u8) as u16));
        v.push(legacy::END);
        v
    }

    fn dllp(fill: u8) -> Vec<u16> {
        let mut v = vec![legacy::SDP];
        v.extend((0..6).map(|i| (fill + i) as u16));
        v.push(legacy::END);
        v
    }

    /// Drive A -> B with the engine stream `syms` (cut into rows of `w`, idle afterwards); return B's output symbols.
    fn run(g: u8, precode: bool, w: usize, syms: &[u16], extra_os: bool, skp: u32) -> (Vec<u16>, SpecLink, SpecLink) {
        let mut a = SpecLink::new(w);
        let mut b = SpecLink::new(w);
        a.skp_interval = skp;
        let m = mode(g, precode);
        let mut rows: Vec<Row> = syms
            .chunks(w)
            .map(|c| {
                let mut r = [0u16; 16];
                r[..c.len()].copy_from_slice(c);
                r
            })
            .collect();
        if extra_os {
            // a legacy EIE ordered set (COM EIE EIE TS1_ID) in the middle of the traffic
            let at = rows.len() / 2;
            for (k, s) in [legacy::COM, 0x1fc, 0x1fc, 0x4a].iter().enumerate() {
                let mut r = [0u16; 16];
                r[..w].fill(*s);
                rows.insert(at + k, r);
            }
        }
        let mut got = vec![];
        let total = rows.len() + 2000;
        for t in 0..total {
            a.set_mode(m);
            b.set_mode(m);
            let row = rows.get(t).copied().unwrap_or([0; 16]);
            let (wire, _) = a.tx_clock(&row, false);
            let (out, _) = b.rx_clock(&wire, false);
            got.extend_from_slice(&out[..w]);
        }
        (got, a, b)
    }

    fn strip(v: &[u16]) -> Vec<u16> {
        v.iter().copied().filter(|&x| x != legacy::PAD && x != 0).collect()
    }

    #[test]
    fn packets_cross_the_spec_wire_for_every_rate_and_width() {
        for (g, p) in [(3u8, false), (4, false), (5, false), (5, true)] {
            for w in [1usize, 2, 4, 8, 16] {
                let mut s: Vec<u16> = vec![];
                for k in 0..7u8 {
                    s.extend(tlp(k as u16 * 91 + 3, 3 + k as usize, k * 13));
                    s.extend(dllp(k));
                    while !s.len().is_multiple_of(4) {
                        s.push(legacy::PAD);
                    }
                }
                let skp = std::env::var("T_SKP").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
                let (got, a, b) = run(g, p, w, &s, false, skp);
                assert!(b.errors.is_empty(), "gen {g} precode {p} w {w}: {:?}", b.errors);
                assert!(a.stats.tx_skp > 0 && b.stats.rx_skp + 1 >= a.stats.tx_skp, "skp {} {}", a.stats.tx_skp, b.stats.rx_skp);
                assert_eq!(strip(&got), strip(&s), "gen {g} precode {p} w {w}");
            }
        }
    }

    #[test]
    fn eie_ordered_set_travels_as_eieos_and_comes_back() {
        let mut s = vec![];
        for k in 0..4u8 {
            s.extend(tlp(k as u16, 4, k));
        }
        let (got, _, b) = run(3, false, 8, &s, true, 372);
        assert!(b.errors.is_empty(), "{:?}", b.errors);
        // the engine's 4-row EIE set (COM, EIE, EIE, TS1_ID on every lane) is in the output
        let k = got.windows(8 * 4).position(|w| w[0] == legacy::COM && w[8] == 0x1fc && w[16] == 0x1fc && w[24] == 0x4a);
        assert!(k.is_some());
    }

    #[test]
    fn ts_mapping_round_trips() {
        let mut col = [0x4au16; 16];
        col[0] = legacy::COM;
        col[1] = 5;
        col[2] = legacy::PAD;
        col[3] = 0x40;
        col[4] = 0x0e;
        col[5] = 0;
        let t = ts_from_legacy(&col, false);
        assert_eq!((t.link, t.lane), (5, os::PAD));
        assert_eq!(ts_to_legacy(&t), col);
        // an EQ TS1: phase 2, precode request, preset 5, coefficients
        col[7] = 5;
        col[11] = 0x3f;
        col[13] = 2 | 4;
        let t = ts_from_legacy(&col, false);
        let parsed = os::parse_ts(&t.symbols((None, None))).unwrap();
        let back = ts_to_legacy(&parsed);
        assert_eq!(back[13], col[13]);
        assert_eq!(back[7], 5);
    }
}
