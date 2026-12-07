// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mainband signalling at the pins (UCIe 4.0 4.1, 4.4, 5.11, 5.12): the Transmitter that plays training patterns and flit data over the lanes with Valid framing, forwarded clock,
//! postamble and parking, and the Receiver that detects the patterns and recovers the data. Both work on the tick grid of `pins.rs` and are edge based: a UI is one forwarded
//! clock edge, 2 ticks at 4 GT/s and 1 tick at 8 GT/s (the data rate does not have to be told to the Receiver).

use crate::lane::{Lfsr, LaneMap, id_pattern};
use crate::ckrepair::{Pin, Remap};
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
    /// Advanced Package MBINIT.REPAIRCLK round (4.5.3.3.3): 128 iterations of the clock repair pattern on one logical pin, the other three tri-stated.
    ClkPin(Pin),
    /// Advanced Package MBINIT.REPAIRVAL round (4.5.3.3.4): 128 iterations of VALTRAIN on TVLD_L (`false`) or TRDVLD_L (`true`) with the forwarded clock, the other Valid lane tri-stated.
    ValPin(bool),
}

impl Job {
    pub fn ui(self) -> u32 {
        match self {
            Job::Clk | Job::ClkPin(_) => ITER * CLK_ITER_UI,
            Job::Val | Job::ValPin(_) => ITER * 8,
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

/// Defects of the Transmitter for the negative tests of the checker (every field's default is the legal behaviour).
#[derive(Clone, Debug)]
pub struct MbFlt {
    pub post_ui: u32,
    pub valid_hi: u32,
    pub ckn_same: bool,
    pub ui_override: u64,
    pub data_glitch: bool,
    pub tri_leak: bool,
    pub trk_high: bool,
    pub park_high: bool,
    pub no_alt_park: bool,
    pub x_lane: bool,
    pub clk_edges: u32,
    pub val_iters: u32,
    pub id_corrupt: bool,
    pub lfsr_flip: bool,
    /// Physical lanes outside the functional set (after a width degrade) that keep driving, in the LFSR pattern tests / in ACTIVE (UC-LN3).
    pub stray_lfsr: Vec<usize>,
    pub stray_active: Vec<usize>,
    /// UI of one iteration of the clock repair pattern (16 cycles on, 8 cycles off: 48).
    pub clk_iter: u32,
    /// Advanced Package repair rounds: when the round tests the first pin the second also drives the pattern (UC-CR1), iterations of the round (128), VALTRAIN also on the other Valid lane (UC-CR6).
    pub ck_extra: Option<(Pin, Pin)>,
    pub ck_iters: u32,
    pub val_extra: bool,
}

impl Default for MbFlt {
    fn default() -> MbFlt {
        MbFlt { post_ui: POSTAMBLE_UI, valid_hi: 4, ckn_same: false, ui_override: 0, data_glitch: false, tri_leak: false, trk_high: false, park_high: false, no_alt_park: false, x_lane: false, clk_edges: 32, val_iters: ITER, id_corrupt: false, lfsr_flip: false, stray_lfsr: Vec::new(), stray_active: Vec::new(), clk_iter: CLK_ITER_UI, ck_extra: None, ck_iters: ITER, val_extra: false }
    }
}

/// The mainband Transmitter of one module.
#[derive(Clone, Debug)]
pub struct MbTx {
    pub flt: MbFlt,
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
    /// Runtime Recalibration (UCIe 4.0 4.6, 5.5.1): the Track Transmitter sends the pattern of the forwarded clock (`trk_pat`, with the clock running whatever the clock mode); when it
    /// does not, an unterminated Link holds Track at `trk_idle_hi`, which alternates between consecutive iterations.
    pub trk_pat: bool,
    pub trk_idle_hi: bool,
    /// Defects: the pattern is not sent (UC-RC1); the idle level does not alternate (UC-RC2).
    pub flt_recal_no_pattern: bool,
    pub flt_recal_no_flip: bool,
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
    /// UI count of the first block of data in ACTIVE: later blocks start a multiple of 8 UI after it (4.1.2).
    pub grid: Option<u64>,
    /// Lanes forced stuck (defect injection: physical lane -> level).
    pub stuck: Vec<(usize, Level)>,
    /// Clock / track remap (4.3.4, 4.3.5) and Valid repair (4.3.7) of the Advanced Package Transmitter: logical lane -> physical pin.
    pub ck_remap: Remap,
    pub val_repaired: bool,
}

impl MbTx {
    pub fn new(g: Geometry) -> MbTx {
        MbTx {
            g,
            flt: MbFlt::default(),
            ui_ticks: 2,
            map: LaneMap::new(g),
            idle: Idle::Tri,
            cont: false,
            alt_park: false,
            trk_pat: false,
            trk_idle_hi: false,
            flt_recal_no_pattern: false,
            flt_recal_no_flip: false,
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
            grid: None,
            stuck: Vec::new(),
            ck_remap: Remap::NORMAL,
            val_repaired: false,
        }
    }

    /// Logical -> physical pins of the repaired Advanced Package Transmitter: the failed clock / track pin is tri-stated.
    fn permute(&self, o: &mut Dir) {
        let r = self.ck_remap;
        if r != Remap::NORMAL {
            let mut ph = [Level::Z; 4];
            ph[Pin::Rdck.idx()] = o.rdck;
            ph[r.ckp.idx()] = o.ckp;
            ph[r.ckn.idx()] = o.ckn;
            ph[r.trk.idx()] = o.trk;
            (o.ckp, o.ckn, o.rdck, o.trk) = (ph[0], ph[1], ph[2], ph[3]);
        }
        if self.val_repaired {
            o.rdvld = o.vld;
            o.vld = Level::Z;
        }
    }

    pub fn reset_lfsr(&mut self) {
        self.lfsr = (0..68).map(Lfsr::seeded).collect();
    }

    pub fn play(&mut self, j: Job) {
        let ui = match j {
            Job::Val | Job::ValPin(_) => self.flt.val_iters * 8,
            Job::Clk => ITER * self.flt.clk_iter,
            Job::ClkPin(_) => self.flt.ck_iters * self.flt.clk_iter,
            _ => j.ui(),
        };
        self.job = Some((j, ui, 0));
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

    /// The level of Track when the Transmitter drives it in ACTIVE: the forwarded clock's level while the Runtime Recalibration pattern runs, else the idle level.
    fn trk_level(&self, ckp: bool) -> Level {
        if self.trk_pat && !self.flt_recal_no_pattern {
            Level::from_bool(ckp)
        } else if self.flt.trk_high || self.trk_idle_hi {
            Level::Hi
        } else {
            Level::Lo
        }
    }

    fn idle_dir(&self, o: &mut Dir) {
        let g = self.g;
        match self.idle {
            Idle::Tri => {
                *o = Dir { sb_d: o.sb_d, sb_ck: o.sb_ck, sb_drd: o.sb_drd, sb_ckrd: o.sb_ckrd, ..Dir::reset(g) };
                if self.flt.tri_leak {
                    o.data.set(0, Level::Lo);
                }
            }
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
                o.trk = self.trk_level(self.ckp);
                o.rdck = if g.adv() { Level::Lo } else { Level::Z };
                if self.flt.x_lane {
                    o.data.set(1, Level::X);
                }
            }
        }
    }

    /// One tick: the pins to drive.
    pub fn tick(&mut self) -> Dir {
        let first = self.tick_in_ui == 0;
        let ut = if self.flt.ui_override > 0 { self.flt.ui_override } else { self.ui_ticks };
        self.tick_in_ui = (self.tick_in_ui + 1) % ut;
        if first {
            self.ui();
        }
        let mut o = self.out;
        if self.flt.data_glitch && !first && self.job.is_none() && self.blk.is_none() && self.idle == Idle::Low && self.ui_count % 64 == 7 {
            let b = o.data.bit(0);
            o.data.set(0, if b == Level::Hi { Level::Lo } else { Level::Hi });
        }
        for &(p, l) in &self.stuck {
            if p < self.g.lanes() {
                o.data.set(p, l);
            }
        }
        self.permute(&mut o);
        o
    }

    fn set_clock(&self, o: &mut Dir, p: bool, g: Geometry) {
        o.ckp = Level::from_bool(p);
        o.ckn = Level::from_bool(p == self.flt.ckn_same);
        o.trk = self.trk_level(p);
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
            if self.flt.tri_leak {
                o.data.set(0, Level::Lo);
            }
            self.out = o;
            return;
        }
        self.idle_dir(&mut o);
        let aligned = self.grid.is_none_or(|g0| (self.ui_count - g0) % 8 == 0);
        let flit_active = self.blk.is_some() || (!self.pending.is_empty() && aligned);
        // a gated clock restarts so that its first UI is on the 8 UI grid of the first block of ACTIVE
        let want_start = self.cont || self.trk_pat || self.job.is_some() || (!self.pending.is_empty() && self.grid.is_none_or(|g0| (self.ui_count + u64::from(PREAMBLE_UI) - g0) % 8 == 0));
        // the Clk job drives the clock and track pins by itself
        if let Some((Job::Clk, ref mut left, ref mut pos)) = self.job {
            let on = *pos % self.flt.clk_iter < self.flt.clk_edges;
            let lvl = Level::from_bool(on && ((*pos % self.flt.clk_iter) % 2 == 0));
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
        if let Some((Job::ClkPin(p), ref mut left, ref mut pos)) = self.job {
            let on = *pos % self.flt.clk_iter < self.flt.clk_edges;
            let lvl = Level::from_bool(on && ((*pos % self.flt.clk_iter) % 2 == 0));
            (o.ckp, o.ckn, o.trk, o.rdck) = (Level::Z, Level::Z, Level::Z, Level::Z);
            for q in std::iter::once(p).chain(self.flt.ck_extra.filter(|e| e.0 == p).map(|e| e.1)) {
                match q {
                    Pin::Ckp => o.ckp = lvl,
                    Pin::Ckn => o.ckn = lvl,
                    Pin::Rdck => o.rdck = lvl,
                    Pin::Trk => o.trk = lvl,
                }
            }
            *pos += 1;
            *left -= 1;
            if *left == 0 {
                self.job = None;
                self.jobs_done += 1;
            }
            self.out = o;
            return;
        }
        // Advanced Package MBINIT.REPAIRCLK between the rounds: clock, track and the redundant lane are single pins held low (the pattern of a round starts from low on every pin)
        if g.adv() && self.idle == Idle::ClkOnly && self.job.is_none() {
            (o.ckp, o.ckn, o.trk, o.rdck) = (Level::Lo, Level::Lo, Level::Lo, Level::Lo);
            self.clk = Clk::Parked(false);
            self.out = o;
            return;
        }
        // forwarded clock
        match self.clk {
            Clk::Parked(l) => {
                o.ckp = Level::from_bool(l);
                o.ckn = Level::from_bool(!l);
                if want_start {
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
            self.set_clock(&mut o, self.ckp, g);
            let mut data = Lv::bits(0);
            let mut vld = false;
            let mut produced = false;
            let mut valpin = None;
            if let Some((j, left0, pos0)) = self.job {
                produced = true;
                if let Job::ValPin(r) = j {
                    valpin = Some(r);
                }
                let (mut left, mut pos) = (left0, pos0);
                let blockpos = pos % 8;
                match j {
                    Job::Val | Job::ValPin(_) => vld = blockpos < self.flt.valid_hi,
                    Job::Id => {
                        vld = blockpos < self.flt.valid_hi;
                        let bit = pos % 16;
                        for p in 0..g.lanes() {
                            let b = self.test_drive(p).map(|id| (id_pattern(id as u8) >> bit) & 1 != 0);
                            match b {
                                Some(b) => data.set(p, Level::from_bool(b)),
                                None => data.set(p, Level::Z),
                            }
                        }
                        if self.flt.id_corrupt && pos == 700 {
                            let b = data.bit(2);
                            data.set(2, if b == Level::Hi { Level::Lo } else { Level::Hi });
                        }
                    }
                    Job::Lfsr => {
                        vld = blockpos < self.flt.valid_hi;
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
                        if !self.flt.stray_lfsr.is_empty() {
                            let full = self.map.tx_logical();
                            for p in self.flt.stray_lfsr.clone() {
                                if tl[p].is_none() && let Some(l) = full[p] {
                                    let b = self.lfsr[l].scramble(false);
                                    data.set(p, Level::from_bool(b));
                                }
                            }
                        }
                        if self.flt.lfsr_flip && pos == 100 && data.bit(0) != Level::Z {
                            let b = data.bit(0);
                            data.set(0, if b == Level::Hi { Level::Lo } else { Level::Hi });
                        }
                    }
                    Job::Clk | Job::ClkPin(_) => {}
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
                    if self.grid.is_none() {
                        self.grid = Some(self.ui_count);
                    }
                }
                let (bytes, pos) = self.blk.as_mut().map(|(b, p)| (b.clone(), *p)).unwrap_or_default();
                vld = pos < self.flt.valid_hi;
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
                for p in self.flt.stray_active.clone() {
                    if tl[p].is_none() {
                        data.set(p, Level::from_bool(pos % 2 == 0));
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
                self.post = self.flt.post_ui;
                o.data = data;
                if o.data.z_in(Lv::mask(g.lanes())) == 0 || self.idle != Idle::Tri {
                    // unmapped lanes stay Z (tri-stated), mapped lanes known
                }
                o.vld = Level::from_bool(vld);
                o.rdvld = if g.adv() { Level::Lo } else { Level::Z };
                if let Some(red) = valpin {
                    let pat = Level::from_bool(vld);
                    (o.vld, o.rdvld) = if red { (Level::Z, pat) } else { (pat, Level::Z) };
                    if self.flt.val_extra {
                        (o.vld, o.rdvld) = (pat, pat);
                    }
                }
                self.last_bits = Lv { v: data.v & !data.u, u: 0 };
            } else if self.cont || self.trk_pat {
                // free-running (also while the Track pattern of a Runtime Recalibration runs: the clock is enabled for it, 4.6): keep toggling, valid low
            } else if self.post > 0 {
                self.post -= 1;
            } else {
                // clock gating after the postamble: park at the next level
                let l = if self.flt.park_high { true } else if self.alt_park && !self.flt.no_alt_park { self.park_next } else { false };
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
    // (pins CKP, CKN, RDCK, TRK: `Pin::idx`)
    clk_edges: [u32; 4],
    clk_quiet: [u32; 4],
    clk_prev: [Level; 4],
    clk_streak: [Streak; 4],
    // valid pattern on Valid and on the redundant Valid (Advanced Package)
    val_hist: [u8; 2],
    val_n: [u32; 2],
    val_streak: [Streak; 2],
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
    /// Advanced Package Receiver repair (4.3.4, 4.3.7): logical clock / track lane -> physical pin that carries it, Valid taken from the redundant Valid pin.
    pub rx_remap: Remap,
    pub val_repaired: bool,
}

impl MbRx {
    pub fn new(g: Geometry) -> MbRx {
        MbRx {
            g,
            map_rx: (0..g.lanes()).collect(),
            prev_ckp: Level::Z,
            last_edge_tick: 0,
            t: 0,
            clk_edges: [0; 4],
            clk_quiet: [0; 4],
            clk_prev: [Level::Z; 4],
            clk_streak: Default::default(),
            val_hist: [0; 2],
            val_n: [0; 2],
            val_streak: Default::default(),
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
            rx_remap: Remap::NORMAL,
            val_repaired: false,
        }
    }

    pub fn clear(&mut self) {
        self.clk_streak = Default::default();
        self.val_streak = Default::default();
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
        [self.clk_streak[0].best >= DETECT_ITER, self.clk_streak[1].best >= DETECT_ITER, self.clk_streak[3].best >= DETECT_ITER]
    }

    /// Advanced Package: longest runs of consecutive iterations on the (logical, after the Receiver repair) pins RCKP_L, RCKN_L, RRDCK_L, RTRK_L.
    pub fn clk_runs(&self) -> [u32; 4] {
        std::array::from_fn(|i| self.clk_streak[i].best)
    }

    pub fn val_ok(&self) -> bool {
        self.val_streak[0].best >= DETECT_ITER
    }

    /// Advanced Package: longest runs of VALTRAIN iterations on RVLD_L and RRDVLD_L.
    pub fn val_runs(&self) -> (u32, u32) {
        (self.val_streak[0].best, self.val_streak[1].best)
    }

    /// The pins as the logical lanes of the repaired Receiver (4.3.4, 4.3.7).
    fn unmap(&self, d: &Dir) -> Dir {
        let mut o = *d;
        let r = self.rx_remap;
        if r != Remap::NORMAL {
            let pick = |p: Pin| match p {
                Pin::Ckp => d.ckp,
                Pin::Ckn => d.ckn,
                Pin::Rdck => d.rdck,
                Pin::Trk => d.trk,
            };
            (o.ckp, o.ckn, o.trk, o.rdck) = (pick(r.ckp), pick(r.ckn), pick(r.trk), Level::Z);
        }
        if self.val_repaired {
            (o.vld, o.rdvld) = (d.rdvld, Level::Z);
        }
        o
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
        let d = &self.unmap(d);
        self.t += 1;
        // clock repair pattern on the three clock-like pins: bursts of 32 edges (16 cycles) followed by quiet, counted per pin
        let pins = [d.ckp, d.ckn, d.rdck, d.trk];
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
        // valid pattern detectors (VALTRAIN: 1111 0000) on Valid and the redundant Valid
        for (k, vl) in [d.vld, d.rdvld].into_iter().enumerate() {
            if vl.known() {
                self.val_hist[k] = (self.val_hist[k] << 1) | u8::from(vl.is_hi());
                self.val_n[k] += 1;
                if self.val_n[k] >= 8 && self.val_n[k] % 8 == 0 {
                    if self.val_hist[k] == 0b1111_0000 {
                        self.val_streak[k].hit();
                    } else {
                        self.val_streak[k].miss();
                    }
                }
                if self.val_hist[k] == 0b1111_0000 && self.val_n[k] % 8 != 0 {
                    // re-align on the pattern
                    self.val_n[k] = 0;
                    self.val_streak[k].run = 0;
                }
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
