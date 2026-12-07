// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Dual-lane Gen 2 (Gen 2x2) lane layer (USB 3.2 6.13, 6.3.2, 7.3.13): block striping with per-lane scramblers, control blocks duplicated on both lanes, lane-to-lane de-skew on
//! the first control block, the BH0 / BH1 header comparison, and the lane rules `U3-W1..W5` in their Gen 2 form (`lanes.rs` is the Gen 1x2 counterpart).
//!
//! Layout (Figure 6-40 is a picture; read from the rendered page 111, **defined here** where the page leaves a choice):
//! * a data block is 16 symbols on each lane, both lanes' block headers are sent at the same time; the logical data stream alternates lanes symbol by symbol (symbol 2n on lane 0,
//!   2n + 1 on lane 1), so one pair of blocks carries 32 logical symbols. Packets and idle symbols start on either lane; a unit that ends on lane 0 is followed by the next unit's
//!   first symbol on lane 1 when it is queued back to back, and by an idle symbol (5Ah) when nothing follows (6.13.4);
//! * a control block (TS1, TS2, TSEQ, SDS, SKP, SYNC) is sent on both lanes at the same time and starts on a pair-of-blocks boundary: idle symbols pad the logical stream to a multiple
//!   of 32 before one (6.13.6: "transmitted simultaneously on each lane");
//! * every lane has its own scrambler (seed 1DBFBCh lane 0, 0607BBh lane 1, 6.13.5), reseeded after each SYNC, and its own DC-balance state, so the scrambled bytes of a duplicated
//!   training set, its symbols 14 / 15 and the LFSR-state symbols of a SKP ordered set differ per lane; the descrambled content is the same;
//! * the receiver aligns the lanes on the first control symbol of each lane, descrambles per lane, destripes and compares the control-block events of the two lanes. BH0 and BH1 are
//!   compared symbol by symbol; the receiver does not associate (7.3.13: optional): two valid but different headers are reported (`U3-W5`, Recovery in the MAC), and the block
//!   type of lane 0 is then used for both lanes so that one defect does not cascade through the descramblers.

use crate::gen2::{SEED_LANE0, SEED_LANE1};
use crate::lanes::LaneEv;
use crate::sym::{Ev, RxErr, RxEv, Sym};
use crate::sym2::{Ent, G2_IDLE, Sc, SymRx2, SymTx2, ent};
use std::collections::VecDeque;

/// Gen 2 LFSR seeds of lane 0 and lane 1 (6.13.5).
pub const SEEDS: [u32; 2] = [SEED_LANE0, SEED_LANE1];
/// Logical data symbols of one pair of blocks (16 per lane).
pub const STRIPE: usize = 32;

fn idle_ent() -> Ent {
    ent(G2_IDLE, false, Sc::Data)
}

/// The transmit side: units are built with a scratch `SymTx2`, queued as striped data or duplicated control symbols and scrambled per lane when popped.
pub struct LaneTx2 {
    b: SymTx2,
    lane: [SymTx2; 2],
    q: VecDeque<(Ent, bool)>,
    /// Logical data symbols queued, modulo 32 (the position in the pair of blocks the next queued symbol takes), and popped (the position the next symbol on the line takes).
    qn: usize,
    pn: usize,
    /// The symbol popped last belongs to a SKP ordered set.
    pub last_skp: bool,
    pub ticks: u64,
    /// Fault injection (live fault runs, the lane rules): in the `n`th SKP ordered set lane 1 carries CDh where lane 0 has the third SKP symbol CCh (`U3-W2`; the lane's LFSR is not
    /// disturbed and the block structure is not, so the PHY's block framing, which keys on the first SKP symbol and SKPEND, still sees a well formed ordered set), one bit of the lane 1 symbol of the `n`th all-idle tick is flipped after scrambling (`U3-W3`; the LFSR stays in step), the header of the lane 1 block that starts the
    /// `n`th data block of lane 1 reads "control" (`U3-W5`; the payload is untouched).
    pub skp_lane1: Option<u32>,
    pub idle_flip: Option<u32>,
    pub hdr_lane1: Option<u32>,
    skp_n: u32,
    skp_idx: usize,
    idle_n: u32,
    l1_dpos: usize,
    l1_blocks: u32,
    flip_left: usize,
}

impl Default for LaneTx2 {
    fn default() -> Self {
        LaneTx2::new()
    }
}

impl LaneTx2 {
    pub fn new() -> LaneTx2 {
        LaneTx2 {
            b: SymTx2::default(),
            lane: [SymTx2::with_seed(SEEDS[0]), SymTx2::with_seed(SEEDS[1])],
            q: VecDeque::new(),
            qn: 0,
            pn: 0,
            last_skp: false,
            ticks: 0,
            skp_lane1: None,
            idle_flip: None,
            hdr_lane1: None,
            skp_n: 0,
            skp_idx: 0,
            idle_n: 0,
            l1_dpos: 0,
            l1_blocks: 0,
            flip_left: 0,
        }
    }
    /// Scrambling off / on from the end of the next SDS, on both lanes (see `SymTx2::want_scr_off`).
    pub fn want_scr_off(&mut self, off: bool) {
        for l in &mut self.lane {
            l.want_scr_off(off);
        }
    }
    /// Replace the scrambler seed of `lane` (a negative test: a wrong seed).
    pub fn set_seed(&mut self, lane: usize, seed: u32) {
        self.lane[lane] = SymTx2::with_seed(seed);
    }
    fn pad_to_pair(&mut self) {
        while self.qn % STRIPE != 0 {
            self.q.push_back((idle_ent(), false));
            self.qn = (self.qn + 1) % STRIPE;
        }
    }
    fn flush(&mut self, dup: bool) {
        if dup {
            self.pad_to_pair();
        }
        for e in self.b.take_units() {
            if !dup {
                self.qn = (self.qn + 1) % STRIPE;
            }
            self.q.push_back((e, dup));
        }
        self.b.restart();
    }
    pub fn ts(&mut self, two: bool, linkfn: u8) {
        self.b.ts(two, linkfn);
        self.flush(true);
    }
    pub fn tseq(&mut self) {
        self.b.tseq();
        self.flush(true);
    }
    pub fn skp(&mut self) {
        self.b.skp();
        self.flush(true);
    }
    pub fn sync(&mut self) {
        self.b.sync();
        self.flush(true);
    }
    pub fn sds(&mut self) {
        self.b.sds();
        self.flush(true);
    }
    pub fn idle(&mut self) {
        self.b.idle();
        self.flush(false);
    }
    pub fn hp(&mut self, b: &[u8; 16]) {
        self.b.hp(b);
        self.flush(false);
    }
    pub fn dph(&mut self, b: &[u8; 16], len: u16) {
        self.b.dph(b, len);
        self.flush(false);
    }
    pub fn lc(&mut self, w: u16) {
        self.b.lc(w);
        self.flush(false);
    }
    pub fn dpp(&mut self, data: &[u8], crc: u32, abort: bool) {
        self.b.dpp(data, crc, abort);
        self.flush(false);
    }
    pub fn dpp_nullified(&mut self) {
        self.b.dpp_nullified();
        self.flush(false);
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    pub fn len(&self) -> usize {
        self.q.len()
    }
    /// Drop the queued symbols (the scramblers keep their state).
    pub fn clear(&mut self) {
        self.q.clear();
        self.b.take_units();
        self.qn = self.pn;
    }
    /// Position in the current data block of each lane of the next lane tick (0 = block boundary): half the logical position in the pair of blocks.
    pub fn pop_lane_pos(&self) -> usize {
        self.pn / 2
    }
    /// The line was idle: the next symbol starts a fresh block pair.
    pub fn restart(&mut self) {
        self.qn = 0;
        self.pn = 0;
        self.l1_dpos = 0;
        for l in &mut self.lane {
            l.restart();
        }
    }
    /// The LFSR state of lane `l` (what its next SKP ordered set carries).
    pub fn scrambler_state(&self, l: usize) -> u32 {
        self.lane[l].scrambler_state()
    }
    /// `pop` when something is queued.
    pub fn pop2(&mut self) -> Option<[Sym; 2]> {
        if self.q.is_empty() { None } else { Some(self.pop()) }
    }
    /// The two lane symbols of the next lane tick.
    pub fn pop(&mut self) -> [Sym; 2] {
        let r = self.pop_inner();
        if self.q.is_empty() {
            self.qn = self.pn;
        }
        r
    }
    fn pop_inner(&mut self) -> [Sym; 2] {
        self.ticks += 1;
        match self.q.pop_front() {
            Some((e, true)) => {
                let s0 = self.lane[0].wire(e);
                let mut s1 = self.lane[1].wire(e);
                self.last_skp = e.skp;
                if e.skp {
                    if self.skp_idx == 0 {
                        self.skp_n += 1;
                    }
                    if self.skp_lane1 == Some(self.skp_n) && self.skp_idx == 2 {
                        s1.d = 0xcd;
                    }
                    self.skp_idx = (self.skp_idx + 1) % 24;
                } else {
                    self.skp_idx = 0;
                }
                self.l1_dpos = 0;
                self.flip_left = 0;
                self.pn = 0;
                [s0, s1]
            }
            Some((e0, false)) => {
                let e1 = match self.q.front() {
                    Some(&(x, false)) => {
                        self.q.pop_front();
                        x
                    }
                    _ => {
                        self.qn = (self.qn + 1) % STRIPE;
                        idle_ent()
                    }
                };
                self.last_skp = false;
                self.skp_idx = 0;
                self.striped(e0, e1)
            }
            None => {
                self.qn = (self.qn + 2) % STRIPE;
                self.last_skp = false;
                self.skp_idx = 0;
                self.striped(idle_ent(), idle_ent())
            }
        }
    }
    fn striped(&mut self, e0: Ent, e1: Ent) -> [Sym; 2] {
        self.pn = (self.pn + 2) % STRIPE;
        let s0 = self.lane[0].wire(e0);
        let mut s1 = self.lane[1].wire(e1);
        if e0.b == G2_IDLE && e1.b == G2_IDLE && !e0.ctl && !e1.ctl {
            self.idle_n += 1;
            if self.idle_flip == Some(self.idle_n) {
                s1.d ^= 0x20;
            }
        }
        if self.l1_dpos % 16 == 0 {
            self.l1_blocks += 1;
            if self.hdr_lane1 == Some(self.l1_blocks) {
                self.flip_left = 16;
            }
        }
        self.l1_dpos += 1;
        if self.flip_left > 0 {
            self.flip_left -= 1;
            s1.k = true;
        }
        [s0, s1]
    }
}

/// The receive side: per-lane block layer (`SymRx2::push_layer`), de-skew, BH0 / BH1 comparison, merge of the two lanes' data bytes into the packet parser of lane 0.
pub struct LaneRx2 {
    lane: [SymRx2; 2],
    fifo: [VecDeque<(Sym, u64)>; 2],
    aligned: bool,
    prev_k0: bool,
    hdr_bad: bool,
    solo_on: bool,
    pub lane_ev: Vec<LaneEv>,
    /// Symbol pairs merged.
    pub merged: u64,
}

impl Default for LaneRx2 {
    fn default() -> Self {
        LaneRx2::new()
    }
}

fn ctl_kind(e: &RxEv) -> Option<String> {
    match e {
        RxEv::Skp | RxEv::Ts { .. } | RxEv::Tseq { .. } | RxEv::Sync { .. } | RxEv::Sds { .. } => Some(format!("{e:?}")),
        RxEv::Err(RxErr::SkpMalformed) | RxEv::Err(RxErr::UnknownK) | RxEv::Err(RxErr::BlockAlign) => Some(format!("{e:?}")),
        _ => None,
    }
}

impl LaneRx2 {
    pub fn new() -> LaneRx2 {
        LaneRx2 {
            lane: [SymRx2::with_seed(SEEDS[0]), SymRx2::with_seed(SEEDS[1])],
            fifo: [VecDeque::new(), VecDeque::new()],
            aligned: false,
            prev_k0: false,
            hdr_bad: false,
            solo_on: false,
            lane_ev: Vec::new(),
            merged: 0,
        }
    }
    /// Forget the alignment and the descramblers (link down, Recovery).
    pub fn reset(&mut self) {
        let ev = std::mem::take(&mut self.lane_ev);
        *self = LaneRx2::new();
        self.lane_ev = ev;
    }
    /// The scrambling expected from the next SDS on, on both lanes.
    pub fn want_scr_off(&mut self, off: bool) {
        for l in &mut self.lane {
            l.want_scr_off(off);
        }
    }
    pub fn aligned(&self) -> bool {
        self.aligned
    }
    /// One symbol of `lane` arriving at time `t` (the lane's own time base).
    pub fn push(&mut self, lane: usize, s: Sym, t: u64) {
        self.fifo[lane].push_back((s, t));
    }
    pub fn pop_ev(&mut self) -> Option<Ev> {
        self.lane[0].out.pop_front()
    }
    /// A symbol of lane 0 while lane 1 is silent and the lanes are not aligned (the line checker watching a port whose lane 1 failed): the control blocks are still decoded on lane 0
    /// (SYNC, training sets, SKP), data symbols are descrambled in step and dropped (lane 1 carries half of them).
    pub fn solo(&mut self, s: Sym, t: u64) {
        if self.aligned {
            return;
        }
        if !self.solo_on {
            // the lone symbols queued so far are the start of the stream: decode them first so that the block grid is the stream's own
            self.solo_on = true;
            while let Some((q, tq)) = self.fifo[0].pop_front() {
                let _ = self.lane[0].push_layer(q, tq);
            }
        }
        let _ = self.lane[0].push_layer(s, t);
    }
    pub fn pending_events(&self) -> usize {
        self.lane[0].out.len()
    }
    /// Merge what both lanes have delivered.
    pub fn step(&mut self) {
        if !self.aligned && !self.try_align() {
            return;
        }
        while !self.fifo[0].is_empty() && !self.fifo[1].is_empty() {
            let (a, ta) = self.fifo[0].pop_front().unwrap();
            let (mut b, tb) = self.fifo[1].pop_front().unwrap();
            if a.k && !self.prev_k0 && b.k {
                self.lane_ev.push(LaneEv::Skew(tb as i64 - ta as i64));
            }
            self.prev_k0 = a.k;
            if a.k != b.k {
                if !self.hdr_bad {
                    self.lane_ev.push(LaneEv::HeaderMismatch);
                }
                self.hdr_bad = true;
                b.k = a.k;
            } else {
                self.hdr_bad = false;
            }
            let n0 = self.lane[0].out.len();
            let d0 = self.lane[0].push_layer(a, ta);
            let d1 = self.lane[1].push_layer(b, tb);
            let c0: Vec<String> = self.lane[0].out.iter().skip(n0).filter_map(|e| ctl_kind(&e.ev)).collect();
            let c1: Vec<String> = self.lane[1].out.drain(..).filter_map(|e| ctl_kind(&e.ev)).collect();
            if c0 != c1 {
                self.lane_ev.push(LaneEv::OsDiffers(format!("lane 0 {c0:?}, lane 1 {c1:?}")));
            }
            self.merged += 1;
            for (lane, d) in [(0usize, d0), (1, d1)] {
                if let Some(d) = d {
                    let n = self.lane[0].out.len();
                    self.lane[0].feed_data(d, ta);
                    if self.lane[0].out.iter().skip(n).any(|e| matches!(e.ev, RxEv::Err(RxErr::Data))) {
                        self.lane_ev.push(LaneEv::BadData { lane });
                    }
                }
            }
        }
    }
    /// Align on the first control symbol of each lane: the symbols before it are dropped (data symbols before the first block of a stream carry nothing the models need).
    fn try_align(&mut self) -> bool {
        let pos = |f: &VecDeque<(Sym, u64)>| f.iter().position(|(s, _)| s.k);
        let (Some(p0), Some(p1)) = (pos(&self.fifo[0]), pos(&self.fifo[1])) else {
            // a lane that never delivers a control block (a failed lane): keep a window longer than any legal skew instead of growing without bound
            for f in &mut self.fifo {
                while f.len() > 256 {
                    f.pop_front();
                }
            }
            return false;
        };
        for _ in 0..p0 {
            self.fifo[0].pop_front();
        }
        for _ in 0..p1 {
            self.fifo[1].pop_front();
        }
        self.aligned = true;
        self.prev_k0 = false;
        true
    }
}

/// The lane rules `U3-W1..W5` on a destriped pair of Gen 2 lanes (the lane view of the checker; the negatives of `tests/lanesneg`). Times are lane ticks of 825 ps.
#[derive(Default)]
pub struct LaneCheck2 {
    pub rx: LaneRx2,
    pub v: Vec<periph::Violation<crate::Rule>>,
    seen: usize,
    last_t: u64,
}

impl LaneCheck2 {
    pub fn new() -> LaneCheck2 {
        LaneCheck2::default()
    }
    pub fn sym(&mut self, lane: usize, s: Sym, t: u64) {
        self.last_t = t;
        self.rx.push(lane, s, t);
        self.rx.step();
        while self.seen < self.rx.lane_ev.len() {
            let e = self.rx.lane_ev[self.seen].clone();
            self.seen += 1;
            if let Some((rule, msg)) = crate::lanes::lane_violation(&e, crate::mac::G2_TICK_PS) {
                self.v.push(periph::Violation { rule, t: self.last_t, msg });
            }
        }
    }
    /// An LFPS burst on `lane` (the Configuration Lane is lane 0, 6.13.1).
    pub fn lfps(&mut self, lane: usize, t: u64) {
        if lane != 0 {
            self.v.push(periph::Violation { rule: crate::Rule::ConfigLane, t, msg: format!("LFPS on lane {lane}: the Configuration Lane is lane 0") });
        }
    }
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut ids: Vec<&'static str> = self.v.iter().map(|v| v.rule.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdr::*;
    use crate::sym::RxEv;

    fn frame_bytes() -> [u8; 16] {
        hp_bytes_ssp(Pkt::Tp(Tp { sub: SUB_ACK, ep: 1, dir_in: true, nump: 1, ..Default::default() }).to_dw(), Lcw::default())
    }

    /// Run `n` ticks through the lanes with lane 1 delayed by `skew` ticks (lane 1 is silent during the delay).
    fn run(tx: &mut LaneTx2, n: usize, skew: usize) -> LaneRx2 {
        let mut rx = LaneRx2::new();
        let mut l1: std::collections::VecDeque<Sym> = std::collections::VecDeque::new();
        for i in 0..n + skew {
            if i < n {
                let [a, b] = tx.pop();
                rx.push(0, a, i as u64);
                l1.push_back(b);
            }
            if i >= skew {
                if let Some(b) = l1.pop_front() {
                    rx.push(1, b, i as u64);
                }
            }
            rx.step();
        }
        rx
    }

    fn stream() -> LaneTx2 {
        let mut tx = LaneTx2::new();
        tx.sync();
        tx.ts(false, 0);
        tx.ts(false, 0);
        tx.sds();
        tx.idle();
        tx.hp(&frame_bytes());
        tx.dph(&hp_bytes_ssp(Pkt::Dp(Dph { ep: 1, len: 3, ..Default::default() }).to_dw(), Lcw::default()), 3);
        tx.dpp(&[9, 8, 7], crate::code::crc32(&[9, 8, 7]), false);
        tx.lc(0xabcd);
        tx.skp();
        tx.idle();
        tx.tseq();
        tx
    }

    #[test]
    fn clean_gen2_x2_stream_destripes_at_every_legal_skew() {
        for skew in 0..=7usize {
            let mut tx = stream();
            let n = tx.len() + 40;
            let mut rx = run(&mut tx, n, skew);
            assert!(rx.lane_ev.iter().all(|e| matches!(e, LaneEv::Skew(_))), "skew {skew}: {:?}", rx.lane_ev);
            let mut evs = Vec::new();
            while let Some(e) = rx.pop_ev() {
                evs.push(e.ev);
            }
            assert_eq!(evs.iter().filter(|e| matches!(e, RxEv::Ts { ok: true, .. })).count(), 2, "skew {skew}: {evs:?}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Hp(_))), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Dpp { crc_ok: true, data, .. } if data == &vec![9, 8, 7])), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Lc { w0: 0xabcd, w1: 0xabcd })), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Skp)), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Tseq { ok: true })), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Sds { ok: true })), "skew {skew}");
        }
    }

    #[test]
    fn control_blocks_start_on_a_pair_boundary_and_lanes_have_their_own_seeds() {
        let mut tx = LaneTx2::new();
        tx.idle();
        tx.ts(false, 0);
        let mut lanes: [Vec<Sym>; 2] = [Vec::new(), Vec::new()];
        while !tx.is_empty() {
            let p = tx.pop();
            lanes[0].push(p[0]);
            lanes[1].push(p[1]);
        }
        // one idle symbol, 31 idle pad symbols (16 ticks), then the 16 symbols of the training set on both lanes
        assert_eq!(lanes[0].len(), 16 + 16);
        assert!(lanes[0][..16].iter().all(|s| !s.k));
        assert!(lanes[0][16..].iter().all(|s| s.k));
        assert!(lanes[1][16..].iter().all(|s| s.k));
        // symbol 1 of the training set is scrambled: it differs between the lanes (different seeds); symbol 0 is the identifier on both
        assert_eq!(lanes[0][16].d, lanes[1][16].d);
        assert_ne!(lanes[0][17].d, lanes[1][17].d);
        assert_ne!(lanes[0][0].d, lanes[1][0].d);
    }

    #[test]
    fn a_silent_lane_1_leaves_the_control_blocks_of_lane_0_decodable() {
        let mut tx = LaneTx2::new();
        tx.sync();
        for _ in 0..5 {
            tx.tseq();
        }
        tx.ts(false, 0);
        tx.skp();
        tx.ts(true, 0);
        let mut rx = LaneRx2::new();
        let mut lone = 0;
        let mut evs = Vec::new();
        for i in 0..tx.len() + 4 {
            let [a, _] = tx.pop();
            lone += 1;
            if lone > 16 {
                rx.solo(a, i as u64);
            } else {
                rx.push(0, a, i as u64);
                rx.step();
            }
            while let Some(e) = rx.pop_ev() {
                evs.push(e.ev);
            }
        }
        assert_eq!(evs.iter().filter(|e| matches!(e, RxEv::Tseq { ok: true })).count(), 5, "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, RxEv::Ts { two: false, ok: true, .. })), "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, RxEv::Ts { two: true, ok: true, .. })), "{evs:?}");
        assert!(evs.iter().any(|e| matches!(e, RxEv::Skp)), "{evs:?}");
    }

    #[test]
    fn w2_w3_w5_faults_are_reported_alone() {
        for (which, want) in [("skp", "OsDiffers"), ("idle", "BadData"), ("hdr", "HeaderMismatch")] {
            let mut tx = LaneTx2::new();
            match which {
                "skp" => tx.skp_lane1 = Some(1),
                "idle" => tx.idle_flip = Some(5),
                _ => tx.hdr_lane1 = Some(2),
            }
            tx.sync();
            tx.skp();
            for _ in 0..100 {
                tx.idle();
            }
            let n = tx.len() / 2 + 8;
            let rx = run(&mut tx, n, 0);
            let kinds: std::collections::BTreeSet<&str> = rx
                .lane_ev
                .iter()
                .map(|e| match e {
                    LaneEv::Skew(_) => "Skew",
                    LaneEv::OsDiffers(_) => "OsDiffers",
                    LaneEv::BadData { .. } => "BadData",
                    LaneEv::HeaderMismatch => "HeaderMismatch",
                    _ => "other",
                })
                .filter(|k| *k != "Skew")
                .collect();
            assert_eq!(kinds, std::collections::BTreeSet::from([want]), "{which}: {:?}", rx.lane_ev);
        }
    }
}
