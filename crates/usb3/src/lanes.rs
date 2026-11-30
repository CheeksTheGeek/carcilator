// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Dual-lane (x2) lane layer, Gen 1x2 (USB 3.2 6.13, 6.4.3.2): symbol striping with per-lane scramblers, ordered sets on both lanes, lane-to-lane de-skew on COM / SKP,
//! per-lane polarity detection, and the lane rules `U3-W1`..`U3-W4` (`LaneCheck`). It sits between a symbol serializer / parser (`sym`) and the two lanes of the line; the
//! MAC, the PHY and the checker do not use it yet (README section 9).
//!
//! Layout (**defined here** where the specification text is a figure only; 6.13.4 describes Gen 2 blocks, Gen 1x2 is read from 6.4.3.2 and 6.13.5..6.13.7):
//! * packets (framing, header, link command, data payload) and idle symbols are striped one symbol per lane in turn, lane 0 first; a unit that ends on lane 0 is followed
//!   by the next unit's first symbol on lane 1 (6.13.4: "transmission of the last byte of a data packet on Lane 0, and the first byte of a subsequent packet on Lane 1");
//! * ordered sets (TS1, TS2, TSEQ, SKP) are sent simultaneously on both lanes (6.13.6) and start on lane-aligned positions: idle symbols pad an odd striped run before one
//!   (6.4.3.2: "transmitter shall pad idle symbols to keep SKP Ordered Set insertion aligned on both lanes");
//! * every lane has its own LFSR, seed FFFFh (lane 0) and 8000h (lane 1), reloaded by COM and unchanged by SKP (6.13.5);
//! * the receiver aligns the two lanes on the first COM / SKP of an ordered set and tolerates the skew of Table 6-34 (6400 ps at the receiver input).

use crate::code::*;
use crate::sym::*;
use crate::Rule;
use periph::Violation;
use std::collections::VecDeque;

/// Gen 1 LFSR seeds of lane 0 and lane 1 (6.13.5).
pub const SEED: [u16; 2] = [0xffff, 0x8000];
/// Table 6-34, TP4: the largest lane-to-lane skew at the receiver input (ps).
pub const MAX_SKEW_PS: u64 = 6400;

/// The Gen 1 scrambler of one lane: `Scr1` with the lane's seed (a COM reloads the seed).
#[derive(Clone, Copy, Debug)]
pub struct LaneScr {
    s: Scr1,
    seed: u16,
}

impl LaneScr {
    pub fn new(lane: usize) -> LaneScr {
        LaneScr { s: Scr1 { lfsr: SEED[lane], off: false }, seed: SEED[lane] }
    }
    /// One symbol; `apply` = scramble / descramble a D code.
    pub fn step(&mut self, d: u8, k: bool, apply: bool) -> u8 {
        let o = self.s.step(d, k, apply);
        if k && d == COM {
            self.s.lfsr = self.seed;
        }
        o
    }
    pub fn lfsr(&self) -> u16 {
        self.s.lfsr
    }
}

/// The transmit side: units are built with a `SymTx` and queued as striped or duplicated; `pop` returns the two lane symbols of one lane tick.
#[derive(Default)]
pub struct LaneTx {
    b: SymTx,
    q: VecDeque<(Sym, bool, bool)>,
    scr: Option<[LaneScr; 2]>,
    /// Lane ticks produced.
    pub ticks: u64,
    /// Fault injection (the live fault runs): the `n`th SKP ordered set is sent one lane tick later on lane 1 than on lane 0 (rule `U3-W2`; both lanes still carry legal symbol streams, so no LFSR is disturbed), and the
    /// lane 1 symbol of the `n`th all-idle lane tick has a bit flipped after scrambling, so the lane's LFSR stays in step but one idle symbol is not scrambled zero (rule `U3-W3`).
    pub skp_lane1: Option<u32>,
    pub idle_flip: Option<u32>,
    skp_syms: u32,
    idle_ticks: u32,
    skew_os: u8,
}

impl LaneTx {
    /// Gen 1: data scrambling disabled / enabled on both lanes (Disable Scrambling).
    pub fn set_scr_off(&mut self, off: bool) {
        if let Some(s) = self.scr.as_mut() {
            for l in s {
                l.s.off = off;
            }
        }
    }
    pub fn new() -> LaneTx {
        LaneTx { b: SymTx::default(), q: VecDeque::new(), scr: Some([LaneScr::new(0), LaneScr::new(1)]), ticks: 0, skp_lane1: None, idle_flip: None, skp_syms: 0, idle_ticks: 0, skew_os: 0 }
    }
    fn flush(&mut self, dup: bool) {
        for (s, sc) in self.b.drain_raw() {
            self.q.push_back((s, sc, dup));
        }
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
    pub fn idle(&mut self) {
        self.b.idle();
        self.flush(false);
    }
    pub fn hp(&mut self, b: &[u8; 16]) {
        self.b.hp(b);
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
    /// A symbol on the striped path (the checker's negative tests and fault injection).
    pub fn push_striped(&mut self, s: Sym, scramble: bool) {
        self.q.push_back((s, scramble, false));
    }
    /// A symbol duplicated on both lanes.
    pub fn push_dup(&mut self, s: Sym, scramble: bool) {
        self.q.push_back((s, scramble, true));
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    /// Drop the queued symbols (the scramblers keep their state, as `SymTx::clear`).
    pub fn clear(&mut self) {
        self.q.clear();
    }
    /// `pop` when something is queued.
    pub fn pop2(&mut self) -> Option<[Sym; 2]> {
        if self.q.is_empty() { None } else { Some(self.pop()) }
    }
    /// Symbols (striped or duplicated) still queued.
    pub fn len(&self) -> usize {
        self.q.len()
    }
    /// Replace the lane scrambler of `lane` (fault injection: a wrong seed).
    pub fn set_seed(&mut self, lane: usize, seed: u16) {
        if let Some(s) = self.scr.as_mut() {
            s[lane] = LaneScr { s: Scr1 { lfsr: seed, off: false }, seed };
        }
    }
    /// The two lane symbols of the next lane tick: one duplicated symbol, or two striped ones (an idle symbol pads a single striped symbol that has no partner before an ordered
    /// set, and an empty queue sends logical idle on both lanes).
    pub fn pop(&mut self) -> [Sym; 2] {
        self.ticks += 1;
        let idle = (Sym::d(0), true);
        let scr = self.scr.as_mut().expect("lane scramblers");
        if self.skew_os == 1 {
            // second symbol of the faulted SKP ordered set: still taken from the queue, lane 1 sends its first one now
            self.skew_os = 2;
            self.q.pop_front();
            self.skp_syms += 1;
            return [Sym::k(SKP), Sym::k(SKP)];
        }
        if self.skew_os == 2 {
            self.skew_os = 0;
            let o0 = scr[0].step(0, false, true);
            return [Sym::d(o0), Sym::k(SKP)];
        }
        match self.q.pop_front() {
            Some((s, sc, true)) => {
                if s.k && s.d == SKP {
                    self.skp_syms += 1;
                    // the faulted ordered set: lane 1 sends it one lane tick late (idle, SKP, SKP against SKP, SKP, idle on lane 0), three lane ticks instead of two
                    if self.skp_lane1.is_some_and(|n| self.skp_syms == 2 * n - 1) {
                        let o1 = scr[1].step(0, false, true);
                        self.skew_os = 1;
                        return [Sym::k(SKP), Sym::d(o1)];
                    }
                }
                let o0 = scr[0].step(s.d, s.k, sc && !s.k);
                let o1 = scr[1].step(s.d, s.k, sc && !s.k);
                [Sym { d: o0, k: s.k }, Sym { d: o1, k: s.k }]
            }
            Some((a, sa, false)) => {
                let (b, sb) = match self.q.front() {
                    Some(&(b, sb, false)) => {
                        self.q.pop_front();
                        (b, sb)
                    }
                    _ => idle,
                };
                let o0 = scr[0].step(a.d, a.k, sa && !a.k);
                let mut o1 = scr[1].step(b.d, b.k, sb && !b.k);
                if !a.k && a.d == 0 && sa && !b.k && b.d == 0 && sb {
                    self.idle_ticks += 1;
                    if self.idle_flip == Some(self.idle_ticks) {
                        o1 ^= 0x20;
                    }
                }
                [Sym { d: o0, k: a.k }, Sym { d: o1, k: b.k }]
            }
            None => {
                let o0 = scr[0].step(0, false, true);
                let o1 = scr[1].step(0, false, true);
                [Sym::d(o0), Sym::d(o1)]
            }
        }
    }
}

/// What the lane receiver found besides the parser's events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaneEv {
    /// The lanes were aligned (or an ordered set started on both lanes) with this skew, lane 1 minus lane 0, in ps.
    Skew(i64),
    /// An ordered-set symbol differs between the lanes (`a` on lane 0, `b` on lane 1).
    OsMismatch { a: Sym, b: Sym },
    /// A lane carried a COM / SKP at an ordered-set start while the other lane did not: the lanes are out of alignment.
    Misaligned,
    /// The parser found a data symbol that is not scrambled idle (per lane descrambling, `lane` is the lane of the symbol).
    BadData { lane: usize },
    /// A lane's polarity was found inverted by its TSEQ ordered set.
    Polarity { lane: usize },
    /// Gen 2x2: the control block of lane 0 and lane 1 differ in their descrambled content (the text says how).
    OsDiffers(String),
    /// Gen 2x2: BH0 and BH1 are valid but different (7.3.13: the port goes to Recovery).
    HeaderMismatch,
}

/// The receive side: per-lane descrambling, de-skew on COM / SKP, merge into one logical symbol stream for `SymRx`.
pub struct LaneRx {
    fifo: [VecDeque<(Sym, u8, u64)>; 2],
    scr: [LaneScr; 2],
    aligned: bool,
    in_os: bool,
    pub rx: SymRx,
    pub lane_ev: Vec<LaneEv>,
    /// Symbols fed to the parser.
    pub merged: u64,
    /// Divisor from the time base of `push` to the parser's: the parser sees `t / div + lane`, so a striped pair of one lane tick lands on two consecutive parser times when
    /// `push` takes picoseconds and `div` is half a lane tick (the checker), and plain lane ticks keep their value (the MAC, `div` 1).
    pub div: u64,
}

impl Default for LaneRx {
    fn default() -> Self {
        LaneRx { fifo: [VecDeque::new(), VecDeque::new()], scr: [LaneScr::new(0), LaneScr::new(1)], aligned: false, in_os: false, rx: SymRx::default(), lane_ev: Vec::new(), merged: 0, div: 1 }
    }
}

fn os_start(s: Sym) -> bool {
    s.k && (s.d == COM || s.d == SKP)
}

impl LaneRx {
    /// Forget the alignment and the descramblers (link down, Recovery).
    pub fn reset(&mut self) {
        let (div, ssp, off) = (self.div, self.rx.ssp, self.scr[0].s.off);
        *self = LaneRx { div, ..LaneRx::default() };
        self.rx.ssp = ssp;
        self.set_scr_off(off);
    }
    pub fn aligned(&self) -> bool {
        self.aligned
    }
    /// Gen 1: data scrambling disabled / enabled on both lanes (Disable Scrambling).
    pub fn set_scr_off(&mut self, off: bool) {
        for l in &mut self.scr {
            l.s.off = off;
        }
    }
    /// One symbol of `lane` arriving at `t_ps` (the lane's own time base; the skew is the difference of the arrival times of the two lanes' COM).
    pub fn push(&mut self, lane: usize, s: Sym, t_ps: u64) {
        // the receive parser looks at the symbol as received for ordered sets and at the descrambled value for packet data (`SymRx::push`)
        let dv = self.scr[lane].step(s.d, s.k, true);
        self.fifo[lane].push_back((s, dv, t_ps));
    }
    /// Merge what both lanes have delivered.
    pub fn step(&mut self) {
        if !self.aligned && !self.try_align() {
            return;
        }
        while !self.fifo[0].is_empty() && !self.fifo[1].is_empty() {
            let (a, da, ta) = self.fifo[0].pop_front().unwrap();
            let (b, db, tb) = self.fifo[1].pop_front().unwrap();
            if self.in_os {
                if a != b {
                    self.lane_ev.push(LaneEv::OsMismatch { a, b });
                }
                self.feed(a, da, ta, 0);
            } else if os_start(a) || os_start(b) {
                if a.k && b.k && a.d == b.d {
                    self.lane_ev.push(LaneEv::Skew(tb as i64 - ta as i64));
                } else if !(os_start(a) && os_start(b)) {
                    self.lane_ev.push(LaneEv::Misaligned);
                } else {
                    self.lane_ev.push(LaneEv::OsMismatch { a, b });
                }
                self.feed(a, da, ta, 0);
                self.in_os = self.rx.in_ordered_set();
            } else {
                self.feed(a, da, ta, 0);
                self.feed(b, db, ta, 1);
            }
            self.in_os = self.in_os && self.rx.in_ordered_set();
        }
    }
    fn feed(&mut self, s: Sym, dv: u8, t: u64, lane: usize) {
        self.merged += 1;
        let n = self.rx.out.len();
        self.rx.push_descrambled(s, dv, t / self.div + lane as u64);
        if self.rx.out.iter().skip(n).any(|e| matches!(e.ev, RxEv::Err(RxErr::Data))) {
            self.lane_ev.push(LaneEv::BadData { lane });
        }
        if self.rx.in_ordered_set() {
            self.in_os = true;
        }
    }
    /// Align on the first COM / SKP of each lane: the symbols before it are dropped (idle on an unaligned link carries no information the models need).
    fn try_align(&mut self) -> bool {
        let pos = |f: &VecDeque<(Sym, u8, u64)>| f.iter().position(|(s, _, _)| os_start(*s));
        let (Some(p0), Some(p1)) = (pos(&self.fifo[0]), pos(&self.fifo[1])) else {
            // a lane that never delivers a COM / SKP (a failed lane): keep a window longer than any legal skew instead of growing without bound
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
        self.in_os = false;
        true
    }
}

/// The rule a lane-layer finding is, with its message; `unit_ps` converts the finding's time units (the parser's ticks) to picoseconds.
pub fn lane_violation(e: &LaneEv, unit_ps: u64) -> Option<(Rule, String)> {
    match e {
        LaneEv::Skew(d) if d.unsigned_abs() * unit_ps > MAX_SKEW_PS => {
            Some((Rule::LaneSkew, format!("lane-to-lane skew {} ps (limit {MAX_SKEW_PS} ps at the receiver input)", d * unit_ps as i64)))
        }
        LaneEv::Skew(_) | LaneEv::Polarity { .. } => None,
        LaneEv::OsMismatch { a, b } => Some((Rule::OsLanes, format!("ordered set symbol {a:?} on lane 0, {b:?} on lane 1"))),
        LaneEv::Misaligned => Some((Rule::OsLanes, "an ordered set starts on one lane only".into())),
        LaneEv::BadData { lane } => Some((Rule::LaneSeed, format!("lane {lane}: a data symbol that is not scrambled idle (seed {:04X}h / {:06X}h)", SEED[*lane], crate::lanes2::SEEDS[*lane]))),
        LaneEv::OsDiffers(m) => Some((Rule::OsLanes, format!("ordered sets differ between the lanes: {m}"))),
        LaneEv::HeaderMismatch => Some((Rule::LaneHeader, "block header BH0 differs from BH1".into())),
    }
}

/// The lane rules on a destriped pair of lanes.
#[derive(Default)]
pub struct LaneCheck {
    pub rx: LaneRx,
    pub v: Vec<Violation<Rule>>,
    seen: usize,
    last_t: u64,
}

impl LaneCheck {
    pub fn new() -> LaneCheck {
        LaneCheck::default()
    }
    pub fn sym(&mut self, lane: usize, s: Sym, t_ps: u64) {
        self.last_t = t_ps;
        self.rx.push(lane, s, t_ps);
        self.rx.step();
        self.collect();
    }
    /// An LFPS burst on `lane` (Polling.LFPS, SCD, LBPM, Ping.LFPS and the Warm Reset exist on the Configuration Lane only, 6.13.1, 6.13.3).
    pub fn lfps(&mut self, lane: usize, t_ps: u64) {
        if lane != 0 {
            self.v.push(Violation { rule: Rule::ConfigLane, t: t_ps, msg: format!("LFPS on lane {lane}: the Configuration Lane is lane 0") });
        }
    }
    fn collect(&mut self) {
        while self.seen < self.rx.lane_ev.len() {
            let e = self.rx.lane_ev[self.seen].clone();
            self.seen += 1;
            let t = self.last_t;
            if let Some((rule, msg)) = lane_violation(&e, 1) {
                self.v.push(Violation { rule, t, msg });
            }
        }
    }
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut ids: Vec<&'static str> = self.v.iter().map(|v| v.rule.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

/// Per-lane polarity (6.13.7): a lane whose 10-bit code groups arrive complemented. `detect` takes the first sixteen decoded symbols after a COM of a TSEQ ordered set
/// and says whether the complement of the groups decodes to the TSEQ pattern (Table 6-3) while the groups as received do not.
pub fn detect_inverted(groups: &[u16]) -> bool {
    let want: Vec<Sym> = std::iter::once(Sym::k(COM)).chain(TSEQ_BODY.iter().map(|&b| Sym::d(b))).collect();
    let dec = |inv: bool| -> bool {
        let mut rd = Rd::Minus;
        let mut free = true;
        for (g, w) in groups.iter().zip(&want) {
            let g = if inv { !*g & 0x3ff } else { *g };
            let (mut d, mut r) = decode(g, rd);
            if free && !matches!(d, Dec::Ok { .. }) {
                let (d2, r2) = decode(g, rd.flip());
                if matches!(d2, Dec::Ok { .. }) {
                    d = d2;
                    r = r2;
                }
            }
            free = false;
            rd = r;
            match d {
                Dec::Ok { d, k } if Sym { d, k } == *w => {}
                _ => return false,
            }
        }
        true
    };
    groups.len() >= want.len() && !dec(false) && dec(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdr::*;

    /// Send `n` lane ticks through the two lanes with lane 1 delayed by `skew` ticks (lane time 2000 ps).
    fn run(tx: &mut LaneTx, n: usize, skew: usize, chk: &mut LaneCheck) {
        let mut l1: Vec<Sym> = vec![Sym::d(0); skew];
        for i in 0..n {
            let [a, b] = tx.pop();
            chk.sym(0, a, i as u64 * 2000);
            l1.push(b);
        }
        for (j, b) in l1.into_iter().enumerate() {
            chk.sym(1, b, j as u64 * 2000);
        }
    }

    fn frame_bytes() -> [u8; 16] {
        hp_bytes(Pkt::Tp(Tp { sub: SUB_ACK, ep: 1, dir_in: true, nump: 1, ..Default::default() }).to_dw(), Lcw::default())
    }

    #[test]
    fn striping_alternates_lanes_and_an_odd_unit_leaves_the_next_on_lane_1() {
        let mut tx = LaneTx::new();
        tx.lc(0x1234); // 8 symbols
        tx.dpp(&[1, 2, 3], crc32(&[1, 2, 3]), false); // 4 + 3 + 4 + 4 = 15 symbols
        tx.lc(0x4321);
        let mut lanes: [Vec<Sym>; 2] = [Vec::new(), Vec::new()];
        while !tx.is_empty() {
            let p = tx.pop();
            lanes[0].push(p[0]);
            lanes[1].push(p[1]);
        }
        // 8 + 15 + 8 = 31 symbols: 16 on lane 0, 15 on lane 1 and one idle pad
        assert_eq!(lanes[0].len(), 16);
        // the second unit starts on lane 0 (8 symbols before it); the third starts on lane 1 (23 symbols before it)
        assert!(lanes[0][4].k && lanes[0][4].d == SDP);
        assert!(lanes[1][11].k && lanes[1][11].d == SLC);
    }

    #[test]
    fn a_clean_x2_stream_destripes_to_the_units_that_were_sent() {
        for skew in [0usize, 1, 2, 3] {
            let mut tx = LaneTx::new();
            let mut chk = LaneCheck::new();
            tx.ts(false, 0);
            tx.ts(false, 0);
            tx.skp();
            tx.hp(&frame_bytes());
            tx.dpp(&[9, 8, 7], crc32(&[9, 8, 7]), false);
            tx.lc(0xabcd);
            tx.idle();
            tx.skp();
            tx.tseq();
            run(&mut tx, 120, skew, &mut chk);
            assert_eq!(chk.rule_set(), Vec::<&str>::new(), "skew {skew}: {:?}", chk.v);
            let evs: Vec<RxEv> = chk.rx.rx.out.iter().map(|e| e.ev.clone()).collect();
            assert!(evs.iter().filter(|e| matches!(e, RxEv::Ts { ok: true, .. })).count() >= 2, "skew {skew}: {evs:?}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Hp(_))), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Dpp { crc_ok: true, data, .. } if data == &vec![9, 8, 7])), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Lc { w0: 0xabcd, w1: 0xabcd })), "skew {skew}");
            assert!(evs.iter().any(|e| matches!(e, RxEv::Tseq { ok: true })), "skew {skew}");
            assert_eq!(evs.iter().filter(|e| matches!(e, RxEv::Skp)).count(), 2, "skew {skew}");
        }
    }

    #[test]
    fn lane_1_scrambles_with_its_own_seed() {
        // the first scrambled symbol after COM on each lane is 00h xor the top byte of that lane's LFSR (bit reversed)
        let mut s0 = LaneScr::new(0);
        let mut s1 = LaneScr::new(1);
        let a = s0.step(0, false, true);
        let b = s1.step(0, false, true);
        assert_eq!(a, 0xff);
        assert_eq!(b, 0x01);
        // COM reloads the lane's own seed
        s1.step(COM, true, true);
        assert_eq!(s1.lfsr(), 0x8000);
        s0.step(COM, true, true);
        assert_eq!(s0.lfsr(), 0xffff);
    }

    #[test]
    fn inverted_lane_is_detected_from_its_tseq() {
        let mut tx = SymTx::default();
        tx.tseq();
        let mut rd = Rd::Minus;
        let mut groups = Vec::new();
        while let Some(s) = tx.pop() {
            let (g, r) = encode(s.d, s.k, rd).unwrap();
            groups.push(g);
            rd = r;
        }
        assert!(!detect_inverted(&groups));
        let inv: Vec<u16> = groups.iter().map(|g| !g & 0x3ff).collect();
        assert!(detect_inverted(&inv));
    }
}
