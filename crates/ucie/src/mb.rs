// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mainband signalling at the pins (UCIe 4.0 4.1, 4.4, 5.11, 5.12): the Transmitter that plays training patterns and flit data over the lanes with Valid framing, forwarded clock,
//! postamble and parking, and the Receiver that detects the patterns and recovers the data. Both work on the tick grid of `pins.rs` and are edge based: a UI is one forwarded
//! clock edge, 2 ticks at 4 GT/s and 1 tick at 8 GT/s (the data rate does not have to be told to the Receiver).

use crate::lane::{Lfsr, LaneMap, id_pattern};
use crate::pins::{Dir, Geometry, Level, Lv};

/// Clock postamble after Valid falls: 16 UI = 8 clock cycles (4.1.3, half-rate clocking).
pub const POSTAMBLE_UI: u32 = 16;
/// Differential-low preamble the model drives before the first clock edge (5.11 allows 1 to 8 UI; defined here: 2 UI).
pub const PREAMBLE_UI: u32 = 2;
/// Iterations of a training pattern in the MBINIT states (4.5.3.3.3 .. 4.5.3.3.6).
pub const ITER: u32 = 128;
/// Consecutive iterations a Receiver needs to call a pattern detected (4.5.3.3.3 step 3, 4.5.3.3.5 step 3).
pub const DETECT_ITER: u32 = 16;
/// UI of the LFSR pattern in the MBTRAIN D2C tests (4.5.3.4.8: 4K UI).
pub const LFSR_UI: u32 = 4096;
/// UI of a clock repair pattern iteration: 16 clock cycles and 8 cycles low, 2 UI per cycle (4.5.3.3.3 step 2).
pub const CLK_ITER_UI: u32 = 48;

/// What the Transmitter plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// 128 iterations of the clock repair pattern on the clock and track lanes.
    Clk,
    /// 128 iterations of VALTRAIN (four 1s, four 0s) on Valid with the forwarded clock, data low.
    Val,
    /// 128 iterations of the 16-UI Per Lane ID pattern on every lane, Valid framed.
    Id,
    /// `LFSR_UI` UI of the LFSR pattern on every functional lane, Valid framed.
    Lfsr,
}

impl Job {
    pub fn ui(self) -> u32 {
        match self {
            Job::Clk => ITER * CLK_ITER_UI,
            Job::Val => ITER * 8,
            Job::Id => ITER * 16,
            Job::Lfsr => LFSR_UI,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clk {
    Parked(bool),
    Pre(u32),
    Run,
}

/// Which pins the Transmitter drives when it plays nothing (the idle table of 4.5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    /// Everything tri-stated (RESET .. MBINIT.CAL, TRAINERROR, L1, L2).
    Tri,
    /// Clock and track enabled, Valid and data tri-stated (MBINIT.REPAIRCLK).
    ClkOnly,
    /// Valid tri-stated, data low, clock differential low (MBINIT.REPAIRVAL).
    ValTri,
    /// Data, Valid, track low, clock differential low (REVERSALMB, REPAIRMB, MBTRAIN, LINKINIT, PHYRETRAIN, ACTIVE).
    Low,
}

/// The mainband Transmitter of one module.
#[derive(Clone, Debug)]
pub struct MbTx {
    pub g: Geometry,
    /// UI in ticks: 2 at 4 GT/s, 1 at 8 GT/s.
    pub ui_ticks: u64,
    pub map: LaneMap,
    /// Functional lanes in byte order are `map.functional`.
    pub idle: Idle,
    /// Free-running forwarded clock (continuous mode after MBTRAIN.RXCLKCAL, 4.5.3.3.1).
    pub cont: bool,
    /// Alternate the parking level of the gated clock (ACTIVE, 5.11).
    pub alt_park: bool,
    pub lfsr: Vec<Lfsr>,
    clk: Clk,
    park_next: bool,
    post: u32,
    ckp: bool,
    job: Option<(Job, u32, u32)>,
    pending: std::collections::VecDeque<Vec<u8>>,
    blk: Option<(Vec<u8>, u32)>,
    last_bits: Lv,
    tick_in_ui: u64,
    out: Dir,
    /// UI numbers (counted from reset) at which a block of data starts; the lclk of the adapter is derived from the same UI counter.
    pub ui_count: u64,
    /// Number of finished Jobs, to find out when a pattern has been played.
    pub jobs_done: u64,
    /// Lanes forced stuck (defect injection: physical lane -> level).
    pub stuck: Vec<(usize, Level)>,
}

impl MbTx {
    pub fn new(g: Geometry) -> MbTx {
        MbTx {
            g,
            ui_ticks: 2,
            map: LaneMap::new(g),
            idle: Idle::Tri,
            cont: false,
            alt_park: false,
            lfsr: (0..68).map(Lfsr::seeded).collect(),
            clk: Clk::Parked(false),
            park_next: true,
            post: 0,
            ckp: false,
            job: None,
            pending: Default::default(),
            blk: None,
            last_bits: Lv::default(),
            tick_in_ui: 0,
            out: Dir::reset(g),
            ui_count: 0,
            jobs_done: 0,
            stuck: Vec::new(),
        }
    }

    pub fn reset_lfsr(&mut self) {
        self.lfsr = (0..68).map(Lfsr::seeded).collect();
    }

    pub fn play(&mut self, j: Job) {
        self.job = Some((j, j.ui(), 0));
    }

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.blk.is_some() || !self.pending.is_empty()
    }

    /// Queue one block of bytes (one byte per functional lane) for the 8 UI after the next block boundary (ACTIVE).
    pub fn queue_block(&mut self, bytes: Vec<u8>) {
        self.pending.push_back(bytes);
    }

    pub fn queued(&self) -> usize {
        self.pending.len()
    }

    /// Is the Transmitter at the start of a UI whose block boundary is free (no block in progress)?
    pub fn block_free(&self) -> bool {
        self.blk.is_none() && self.job.is_none()
    }

    /// Physical lane -> logical lane being driven, with the lanes outside the functional set (width degrade) not driven.
    fn drive_map(&self) -> Vec<Option<usize>> {
        let n = self.g.n;
        self.map.tx_logical().into_iter().map(|l| l.filter(|x| *x >= n || self.map.functional.contains(x))).collect()
    }

    /// The Per Lane ID a lane carries in a Per Lane ID pattern, with lanes outside the functional set not driven.
    fn test_drive(&self, p: usize) -> Option<usize> {
        let n = self.g.n;
        self.map.test_id(p).filter(|x| *x >= n || self.map.functional.contains(x))
    }

    fn idle_dir(&self, o: &mut Dir) {
        let g = self.g;
        match self.idle {
            Idle::Tri => *o = Dir { sb_d: o.sb_d, sb_ck: o.sb_ck, sb_drd: o.sb_drd, sb_ckrd: o.sb_ckrd, ..Dir::reset(g) },
            Idle::ClkOnly => {
                o.data = Lv::all_z(g.lanes());
                o.vld = Level::Z;
                o.rdvld = Level::Z;
                o.ckp = Level::Lo;
                o.ckn = Level::Lo;
                o.trk = Level::Lo;
                o.rdck = if g.adv() { Level::Lo } else { Level::Z };
            }
            Idle::ValTri => {
                o.data = Lv::bits(0);
                o.vld = Level::Z;
                o.rdvld = Level::Z;
                o.trk = Level::Z;
                o.rdck = Level::Z;
            }
            Idle::Low => {
                o.data = Lv { v: self.last_bits.v, u: 0 };
                for (p, l) in self.drive_map().iter().enumerate() {
                    if l.is_none() && !(p >= self.g.n && self.map.bad.is_empty()) {
                        o.data.set(p, Level::Z);
                    }
                }
                o.vld = Level::Lo;
                o.rdvld = if g.adv() { Level::Lo } else { Level::Z };
                o.trk = Level::Lo;
                o.rdck = if g.adv() { Level::Lo } else { Level::Z };
            }
        }
    }

    /// One tick: the pins to drive.
    pub fn tick(&mut self) -> Dir {
        let first = self.tick_in_ui == 0;
        self.tick_in_ui = (self.tick_in_ui + 1) % self.ui_ticks;
        if first {
            self.ui();
        }
        let mut o = self.out;
        for &(p, l) in &self.stuck {
            if p < self.g.lanes() {
                o.data.set(p, l);
            }
        }
        o
    }

    fn set_clock(o: &mut Dir, p: bool, g: Geometry) {
        o.ckp = Level::from_bool(p);
        o.ckn = Level::from_bool(!p);
        o.trk = Level::Lo;
        o.rdck = if g.adv() { Level::Lo } else { Level::Z };
    }

    fn ui(&mut self) {
        let g = self.g;
        let sb = (self.out.sb_d, self.out.sb_ck, self.out.sb_drd, self.out.sb_ckrd);
        let mut o = Dir::reset(g);
        (o.sb_d, o.sb_ck, o.sb_drd, o.sb_ckrd) = sb;
        self.ui_count += 1;
        if self.idle == Idle::Tri && self.job.is_none() {
            self.clk = Clk::Parked(false);
            self.out = o;
            return;
        }
        self.idle_dir(&mut o);
        let flit_active = self.blk.is_some() || !self.pending.is_empty();
        let has_job = self.job.is_some() || flit_active;
        // the Clk job drives the clock and track pins by itself
        if let Some((Job::Clk, ref mut left, ref mut pos)) = self.job {
            let on = *pos % CLK_ITER_UI < 32;
            let lvl = Level::from_bool(on && (*pos % 2 == 0));
            o.ckp = lvl;
            o.trk = lvl;
            o.ckn = lvl;
            o.rdck = Level::Z;
            *pos += 1;
            *left -= 1;
            if *left == 0 {
                self.job = None;
                self.jobs_done += 1;
            }
            self.out = o;
            return;
        }
        // forwarded clock
        match self.clk {
            Clk::Parked(l) => {
                o.ckp = Level::from_bool(l);
                o.ckn = Level::from_bool(!l);
                if has_job || self.cont {
                    self.clk = Clk::Pre(PREAMBLE_UI);
                    o.ckp = Level::Lo;
                    o.ckn = Level::Hi;
                    self.ckp = false;
                }
            }
            Clk::Pre(k) => {
                o.ckp = Level::Lo;
                o.ckn = Level::Hi;
                self.ckp = false;
                self.clk = if k <= 1 { Clk::Run } else { Clk::Pre(k - 1) };
            }
            Clk::Run => {}
        }
        if self.clk == Clk::Run {
            // a UI with a clock edge; the data of this UI is produced below
            self.ckp = !self.ckp;
            Self::set_clock(&mut o, self.ckp, g);
            let mut data = Lv::bits(0);
            let mut vld = false;
            let mut produced = false;
            if let Some((j, left0, pos0)) = self.job {
                produced = true;
                let (mut left, mut pos) = (left0, pos0);
                let blockpos = pos % 8;
                match j {
                    Job::Val => vld = blockpos < 4,
                    Job::Id => {
                        vld = blockpos < 4;
                        let bit = pos % 16;
                        for p in 0..g.lanes() {
                            let b = self.test_drive(p).map(|id| (id_pattern(id as u8) >> bit) & 1 != 0);
                            match b {
                                Some(b) => data.set(p, Level::from_bool(b)),
                                None => data.set(p, Level::Z),
                            }
                        }
                    }
                    Job::Lfsr => {
                        vld = blockpos < 4;
                        let tl = self.drive_map();
                        for (p, l) in tl.iter().enumerate() {
                            match l {
                                Some(l) => {
                                    let b = self.lfsr[*l].scramble(false);
                                    data.set(p, Level::from_bool(b));
                                }
                                None => data.set(p, Level::Z),
                            }
                        }
                    }
                    Job::Clk => {}
                }
                pos += 1;
                left -= 1;
                if left == 0 {
                    self.job = None;
                    self.jobs_done += 1;
                } else {
                    self.job = Some((j, left, pos));
                }
            } else if flit_active {
                produced = true;
                if self.blk.is_none() {
                    let b = self.pending.pop_front().unwrap_or_default();
                    self.blk = Some((b, 0));
                }
                let (bytes, pos) = self.blk.as_mut().map(|(b, p)| (b.clone(), *p)).unwrap_or_default();
                vld = pos < 4;
                let tl = self.drive_map();
                for (p, l) in tl.iter().enumerate() {
                    match l {
                        Some(l) => {
                            let bi = self.map.functional.iter().position(|x| x == l);
                            let byte = bi.and_then(|i| bytes.get(i)).copied().unwrap_or(0);
                            let b = self.lfsr[*l].scramble((byte >> pos) & 1 != 0);
                            data.set(p, Level::from_bool(b));
                        }
                        None => data.set(p, Level::Z),
                    }
                }
                if let Some((_, p)) = self.blk.as_mut() {
                    *p += 1;
                    if *p == 8 {
                        self.blk = None;
                    }
                }
            }
            if produced {
                self.post = POSTAMBLE_UI;
                o.data = data;
                if o.data.z_in(Lv::mask(g.lanes())) == 0 || self.idle != Idle::Tri {
                    // unmapped lanes stay Z (tri-stated), mapped lanes known
                }
                o.vld = Level::from_bool(vld);
                o.rdvld = if g.adv() { Level::Lo } else { Level::Z };
                self.last_bits = Lv { v: data.v & !data.u, u: 0 };
            } else if self.cont {
                // free-running: keep toggling, valid low
            } else if self.post > 0 {
                self.post -= 1;
            } else {
                // clock gating after the postamble: park at the next level
                let l = if self.alt_park { self.park_next } else { false };
                self.park_next = !self.park_next;
                self.clk = Clk::Parked(l);
                o.ckp = Level::from_bool(l);
                o.ckn = Level::from_bool(!l);
                self.ckp = l;
            }
        }
        self.out = o;
    }

    /// Sideband pins are owned by the sideband engine; the PHY copies them in each tick.
    pub fn set_sb(&mut self, d: Level, ck: Level, drd: Level, ckrd: Level) {
        self.out.sb_d = d;
        self.out.sb_ck = ck;
        self.out.sb_drd = drd;
        self.out.sb_ckrd = ckrd;
    }

    pub fn dir(&self) -> Dir {
        self.out
    }
}

/// Receiver side detection state of one pattern kind.
#[derive(Clone, Debug, Default)]
struct Streak {
    run: u32,
    best: u32,
}

impl Streak {
    fn hit(&mut self) {
        self.run += 1;
        self.best = self.best.max(self.run);
    }
    fn miss(&mut self) {
        self.run = 0;
    }
}

/// The mainband Receiver of one module: pattern detectors (armed by the LTSM), error compare of the LFSR pattern, data recovery.
#[derive(Clone, Debug)]
pub struct MbRx {
    pub g: Geometry,
    pub map_rx: Vec<usize>,
    prev_ckp: Level,
    last_edge_tick: u64,
    t: u64,
    // clock repair pattern: per pin (ckp, ckn, trk) edges in the current burst, iterations in a row
    clk_edges: [u32; 3],
    clk_quiet: [u32; 3],
    clk_prev: [Level; 3],
    clk_streak: [Streak; 3],
    // valid pattern
    val_hist: u8,
    val_n: u32,
    val_streak: Streak,
    // id pattern per physical lane
    id_hist: Vec<u16>,
    id_since: Vec<u32>,
    id_streak: Vec<Streak>,
    ui_n: u64,
    // LFSR compare
    pub lfsr: Vec<Lfsr>,
    pub lane_err: Vec<u32>,
    pub lfsr_ui: u64,
    blk: Option<u32>,
    blk_bytes: Vec<u8>,
    /// Number of UI sampled with valid framing that was not 1111 0000.
    pub framing_err: u64,
    pub clk_edges_seen: u64,
    /// Recovered blocks (bytes in functional lane order).
    pub blocks: std::collections::VecDeque<Vec<u8>>,
    /// Functional lanes (logical) in byte order, as the Receiver understands them.
    pub functional: Vec<usize>,
    /// Which logical lane each physical Receiver lane carries (set after repair / reversal); default identity, redundant lanes carry nothing.
    pub rx_logical: Vec<Option<usize>>,
    pub compare_lfsr: bool,
    pub unknown_on_lane: u64,
    /// Per Lane ID each physical Receiver lane expects in the Per Lane ID pattern (`None`: the lane is disabled and counts as passing).
    pub expect_id: Vec<Option<u8>>,
}

impl MbRx {
    pub fn new(g: Geometry) -> MbRx {
        MbRx {
            g,
            map_rx: (0..g.lanes()).collect(),
            prev_ckp: Level::Z,
            last_edge_tick: 0,
            t: 0,
            clk_edges: [0; 3],
            clk_quiet: [0; 3],
            clk_prev: [Level::Z; 3],
            clk_streak: Default::default(),
            val_hist: 0,
            val_n: 0,
            val_streak: Streak::default(),
            id_hist: vec![0; g.lanes()],
            id_since: vec![0; g.lanes()],
            id_streak: vec![Streak::default(); g.lanes()],
            ui_n: 0,
            lfsr: (0..68).map(Lfsr::seeded).collect(),
            lane_err: vec![0; g.lanes()],
            lfsr_ui: 0,
            blk: None,
            blk_bytes: Vec::new(),
            framing_err: 0,
            clk_edges_seen: 0,
            blocks: Default::default(),
            functional: (0..g.n).collect(),
            rx_logical: (0..g.lanes()).map(|p| if p < g.n { Some(p) } else { None }).collect(),
            compare_lfsr: false,
            unknown_on_lane: 0,
            expect_id: (0..g.lanes()).map(|p| Some(if p < g.n { p as u8 } else { 64 + (p - g.n) as u8 })).collect(),
        }
    }

    pub fn clear(&mut self) {
        self.clk_streak = Default::default();
        self.val_streak = Streak::default();
        self.id_streak = vec![Streak::default(); self.g.lanes()];
        self.id_since = vec![0; self.g.lanes()];
        self.lane_err = vec![0; self.g.lanes()];
        self.lfsr = (0..68).map(Lfsr::seeded).collect();
        self.lfsr_ui = 0;
        self.blk = None;
        self.framing_err = 0;
    }

    /// Set the Receiver's lane map from the partner Transmitter's mapping `map` (repair, reversal) over a board that is reversed or not (4.2, 4.3).
    pub fn set_map(&mut self, map: &LaneMap, board_rev: bool) {
        let tl = map.tx_logical();
        let mut rl = vec![None; self.g.lanes()];
        let mut ex = vec![None; self.g.lanes()];
        for p in 0..self.g.lanes() {
            let q = map.rx_lane(p, board_rev);
            rl[q] = tl[p];
            ex[q] = map.test_id(p).map(|i| i as u8);
        }
        self.rx_logical = rl;
        self.expect_id = ex;
    }

    /// Clock repair pattern detected (at least 16 consecutive iterations) on the clock pins `[ckp, ckn, trk]`.
    pub fn clk_ok(&self) -> [bool; 3] {
        [self.clk_streak[0].best >= DETECT_ITER, self.clk_streak[1].best >= DETECT_ITER, self.clk_streak[2].best >= DETECT_ITER]
    }

    pub fn val_ok(&self) -> bool {
        self.val_streak.best >= DETECT_ITER
    }

    /// Per physical lane: Per Lane ID pattern of the lane's own ID detected.
    pub fn id_ok(&self) -> Vec<bool> {
        self.id_streak.iter().enumerate().map(|(p, s)| self.expect_id[p].is_none() || s.best >= DETECT_ITER).collect()
    }

    /// Per physical lane: no LFSR mismatch since the last clear (0 errors; the threshold is the caller's).
    pub fn lane_errors(&self) -> &[u32] {
        &self.lane_err
    }

    fn expected_id(&self, p: usize) -> Option<u8> {
        self.expect_id[p]
    }

    /// One tick of the partner's pins.
    pub fn tick(&mut self, d: &Dir) {
        self.t += 1;
        // clock repair pattern on the three clock-like pins: bursts of 32 edges (16 cycles) followed by quiet, counted per pin
        let pins = [d.ckp, d.ckn, d.trk];
        for (i, &l) in pins.iter().enumerate() {
            if l.known() && self.clk_prev[i].known() && l != self.clk_prev[i] {
                self.clk_edges[i] += 1;
                self.clk_quiet[i] = 0;
            } else {
                self.clk_quiet[i] += 1;
                if self.clk_quiet[i] == 8 && self.clk_edges[i] > 0 {
                    // the burst ended: an iteration if exactly 32 edges at the repair pattern cadence (16 clock cycles)
                    if self.clk_edges[i] == 32 {
                        self.clk_streak[i].hit();
                    } else {
                        self.clk_streak[i].miss();
                    }
                    self.clk_edges[i] = 0;
                }
            }
            self.clk_prev[i] = l;
        }
        // sampling edge of the forwarded clock (any known level change of CKP while CKN is its complement)
        let edge = d.ckp.known() && self.prev_ckp.known() && d.ckp != self.prev_ckp && d.ckn.known() && d.ckn != d.ckp;
        self.prev_ckp = d.ckp;
        if !edge {
            return;
        }
        self.clk_edges_seen += 1;
        self.last_edge_tick = self.t;
        self.ui_n += 1;
        let v = d.vld;
        // valid pattern detector (VALTRAIN: 1111 0000)
        if v.known() {
            self.val_hist = (self.val_hist << 1) | u8::from(v.is_hi());
            self.val_n += 1;
            if self.val_n >= 8 && self.val_n % 8 == 0 {
                if self.val_hist == 0b1111_0000 {
                    self.val_streak.hit();
                } else {
                    self.val_streak.miss();
                }
            }
            if self.val_hist == 0b1111_0000 && self.val_n % 8 != 0 {
                // re-align on the pattern
                self.val_n = 0;
                self.val_streak.run = 0;
            }
        }
        // per-lane ID pattern, per lane aligned on its own first match
        for p in 0..self.g.lanes() {
            let b = d.data.bit(p);
            if !b.known() {
                self.id_hist[p] = self.id_hist[p] << 1;
                continue;
            }
            self.id_hist[p] = (self.id_hist[p] << 1) | u16::from(b.is_hi());
            // the pattern is sent LSB first: after 16 UI the first bit is the MSB of the history
            let Some(eid) = self.expected_id(p) else { continue };
            let want = id_pattern(eid).reverse_bits();
            self.id_since[p] += 1;
            if self.id_hist[p] == want {
                if self.id_streak[p].run == 0 || self.id_since[p] == 16 {
                    self.id_streak[p].hit();
                    self.id_since[p] = 0;
                }
            } else if self.id_streak[p].run > 0 && self.id_since[p] >= 16 {
                self.id_streak[p].miss();
                self.id_since[p] = 0;
            }
        }
        // block framing and data
        match self.blk {
            None => {
                if v.is_hi() {
                    self.blk = Some(0);
                    self.blk_bytes = vec![0; self.functional.len()];
                    self.block_ui(d, 0);
                }
            }
            Some(k) => {
                let k = k + 1;
                self.block_ui(d, k);
                if k == 7 {
                    self.blk = None;
                    let bytes = std::mem::take(&mut self.blk_bytes);
                    self.blocks.push_back(bytes);
                } else {
                    self.blk = Some(k);
                }
            }
        }
    }

    fn block_ui(&mut self, d: &Dir, k: u32) {
        let want_v = k < 4;
        if d.vld.known() && d.vld.is_hi() != want_v {
            self.framing_err += 1;
        }
        self.lfsr_ui += 1;
        for p in 0..self.g.lanes() {
            let Some(l) = self.rx_logical[p] else { continue };
            if l < self.g.n && !self.functional.contains(&l) {
                continue;
            }
            let b = d.data.bit(p);
            if !b.known() {
                self.unknown_on_lane |= 1 << p;
                if self.compare_lfsr {
                    self.lane_err[p] += 1;
                }
                self.lfsr[l].step();
                continue;
            }
            let plain = self.lfsr[l].scramble(b.is_hi());
            if self.compare_lfsr {
                if plain {
                    self.lane_err[p] += 1;
                }
            } else if let Some(bi) = self.functional.iter().position(|&x| x == l)
                && let Some(by) = self.blk_bytes.get_mut(bi)
            {
                *by |= u8::from(plain) << k;
            }
        }
    }
}
