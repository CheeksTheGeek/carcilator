// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI PHY model: DFI cycles in, DRAM pin waveform out (and read data back), for `ddr4::Device` components.
//!
//! Timing (docs/ref/dfi/README.md): a DFI cycle `n` is latched mid-cycle; its phase `p` is memory clock `g = R*n + p`. The
//! command of phase `p` reaches the DRAM pins at memory clock `g + tctrl_delay` (tctrl_delay = R), write data enabled at `g`
//! is on DQ at clock `g + R`, a read enable at `g` captures the beats of pin clock `g + R`, and the captured clock's data is
//! returned with `dfi_rddata_valid` at phase slot `g + 3R` (tphy_rdlat = 3R: the capture of a lane may be moved up to three
//! quarter clocks later by read training, so the data of a DFI cycle is complete one cycle later than it would be otherwise).
//!
//! The pin side is driven by four events per memory clock `m`: `Rise` (CK rising edge, DQS rises with it), `Q1` (a quarter
//! clock later: write beat 1 on DQ, read beat 0 captured), `Fall`, `Q3` (write beat 0 of clock m+1 on DQ, read beat 1
//! captured). Commands of clock `m+1` are placed on the pins at `Fall(m)` so the device samples them half a clock later
//! (tIS = tIH = tCK/2). DQS toggles with CK during a burst (tDQSS = 0), with a one clock preamble and a half clock postamble.
//!
//! Per byte lane the write waveform (DQS, DQ, DM_n and their output enables) is the ideal waveform delayed by `wr_n[lane]`
//! quarter clocks (nominal 4: the ideal waveform is generated one clock early and every lane is delayed by one clock; write
//! leveling moves a lane's DQS and data to match the clock's flight time to that lane's component) and the read capture of a lane
//! happens `rd_r[lane]` quarter clocks after the nominal Q1 / Q3 events (read training). [`crate::train`] finds both values from
//! the device's own feedback on the pins.
//! The same machine runs under Carcilator (`ddr4-mig-carc`, events from the shell's `ck` / `ck90`) and in the Rust tests
//! (`PinBench`).

use crate::dfi::{Cmd, CtlCycle, Data, DfiCfg, LANES, MAX_PH, PhaseRsp, PhyCycle};
use crate::status::Status;
use crate::train::{Act, TrainCfg, Trainer};
use std::collections::HashMap;

/// The four events of one memory clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Rise,
    Q1,
    Fall,
    Q3,
}

/// The DQ/DQS/DM_n bus as seen by the PHY (inputs): one byte per lane, four-state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bus {
    pub dq: [u8; LANES],
    pub dq_x: [u8; LANES],
}

/// What the PHY drives on the pins after an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinDrive {
    pub ck: bool,
    pub cmd: Cmd,
    pub dq: Bus,
    /// DQ output enable per byte lane.
    pub dq_oe: [bool; LANES],
    /// DM_n per lane (true = high = not masked).
    pub dm_n: [bool; LANES],
    /// DQS level and output enable per byte lane.
    pub dqs: [bool; LANES],
    pub dqs_oe: [bool; LANES],
    /// The write waveform of DQ / DM_n one event (a quarter clock) earlier than `dq` / `dq_oe` / `dm_n`: with `bit_wr` the board applies
    /// `wr_dly_ps` per bit to this waveform instead of using the classic one (the same position at the default taps).
    pub dq_e: Bus,
    pub dq_oe_e: [bool; LANES],
    pub dm_n_e: [bool; LANES],
    /// Per bit write delay in ps (DQ0..7, DM_n) of the rank being written; meaningful with `bit_wr`.
    pub wr_dly_ps: [[u16; WBITS]; LANES],
    /// Some write tap of the active rank is not the default: the per-bit path is in use.
    pub bit_wr: bool,
    /// Per bit read data delay in ps of the rank being read (the capture sees the data this much later).
    pub rd_dly_ps: [[u16; 8]; LANES],
}

/// Nominal write delay of a lane in quarter clocks (the ideal waveform is one clock early).
pub const WR_NOMINAL: u8 = 4;
/// Taps of a per-bit delay line (0..NTAP-1). One tap is [`tap_ps`] picoseconds; the nominal write tap [`WR_TAP_MID`] puts DQ in the middle
/// of the data eye, a read data delay of 0 taps leaves the data where the capture event finds it.
pub const NTAP: usize = 48;
/// The write tap that leaves a DQ bit where the classic (untrained) waveform has it: centred on its DQS edge.
pub const WR_TAP_MID: u8 = 24;
/// Bits of a lane that have a write delay line: DQ0..DQ7 and DM_n.
pub const WBITS: usize = 9;

/// Picoseconds of one tap at clock period `tck_ps`: a quarter clock is `WR_TAP_MID` taps (rounded down).
pub fn tap_ps(tck_ps: u32) -> u32 {
    (tck_ps / 4) / WR_TAP_MID as u32
}

/// Per-bit tap tables of one rank: write (DQ0..7, DM_n) and read (DQ0..7) delay of every byte lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taps {
    pub wr: [[u8; WBITS]; LANES],
    pub rd: [[u8; 8]; LANES],
}

impl Default for Taps {
    fn default() -> Taps {
        Taps { wr: [[WR_TAP_MID; WBITS]; LANES], rd: [[0; 8]; LANES] }
    }
}
/// Ring of waveform samples: events kept (a multiple of 4, at least the write delay range + 1).
const RING: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    cmd: Option<Cmd>,
    wr: Option<(Data, u32)>,
    wr_rank: u8,
    rd_rank: u8,
    rd: bool,
    /// Capture this clock's beats without returning them (training reads).
    cap: bool,
    rdata: Data,
}

/// One sample of the ideal write waveform (all lanes alike).
#[derive(Clone, Copy, Debug)]
struct Wave {
    dqs: bool,
    dqs_oe: bool,
    dq_oe: bool,
    dq: [u8; LANES],
    dq_x: [u8; LANES],
    dm_n: [bool; LANES],
}

impl Default for Wave {
    fn default() -> Wave {
        Wave { dqs: false, dqs_oe: false, dq_oe: false, dq: [0; LANES], dq_x: [0; LANES], dm_n: [true; LANES] }
    }
}

pub struct DfiPhy {
    cfg: DfiCfg,
    status: Status,
    slots: HashMap<u64, Slot>,
    /// Memory clock of the latest Rise (-1 before the first).
    m: i64,
    /// DFI cycles begun.
    n: u64,
    /// Events so far (4 per memory clock).
    ev: u64,
    drive: PinDrive,
    /// The ideal waveform now, and the last `RING` samples of it.
    cur: Wave,
    ring: [Wave; RING],
    /// Write delay and read capture shift per lane, quarter clocks.
    wr_n: [u8; LANES],
    rd_r: [u8; LANES],
    /// Reads waiting for a later event: (event, clock, beat, lane).
    caps: Vec<(u64, u64, usize, usize)>,
    /// Phase-slot index (memory clocks) of data read-back already queued: rsp of cycle -> phases.
    pending_rsp: HashMap<u64, [PhaseRsp; MAX_PH]>,
    train: Option<Trainer>,
    /// The leveling enables of the previous DFI cycle (training starts on a rising edge).
    lvl_prev: (bool, bool, bool),
    /// Per rank per bit delay taps, the rank of the burst on the data pins now, the clock period (for the tap size).
    taps: Vec<Taps>,
    wr_rank_now: usize,
    rd_rank_now: usize,
    tck_ps: u32,
    pub stats: PhyStats,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PhyStats {
    pub cycles: u64,
    pub commands: u64,
    pub write_clocks: u64,
    pub read_clocks: u64,
}

impl DfiPhy {
    pub fn new(cfg: DfiCfg) -> DfiPhy {
        DfiPhy {
            cfg,
            status: Status::new(cfg.timing, cfg.lanes),
            slots: HashMap::new(),
            m: -1,
            n: 0,
            ev: 0,
            drive: PinDrive {
                ck: false,
                cmd: Cmd::idle(false, false),
                dq: Bus::default(),
                dq_oe: [false; LANES],
                dm_n: [true; LANES],
                dqs: [false; LANES],
                dqs_oe: [false; LANES],
                dq_e: Bus::default(),
                dq_oe_e: [false; LANES],
                dm_n_e: [true; LANES],
                wr_dly_ps: [[0; WBITS]; LANES],
                bit_wr: false,
                rd_dly_ps: [[0; 8]; LANES],
            },
            cur: Wave::default(),
            ring: [Wave::default(); RING],
            wr_n: [WR_NOMINAL; LANES],
            rd_r: [0; LANES],
            caps: Vec::new(),
            pending_rsp: HashMap::new(),
            train: None,
            lvl_prev: (false, false, false),
            taps: vec![Taps::default(); cfg.ranks],
            wr_rank_now: 0,
            rd_rank_now: 0,
            tck_ps: 0,
            stats: PhyStats::default(),
        }
    }

    /// The clock period (ps): the size of a delay tap and the quarter clock of the nominal write delay follow from it.
    pub fn set_tck_ps(&mut self, tck_ps: u32) {
        self.tck_ps = tck_ps;
    }

    /// Per bit delay taps of a rank.
    pub fn taps(&self, rank: usize) -> &Taps {
        &self.taps[rank]
    }

    pub fn taps_mut(&mut self, rank: usize) -> &mut Taps {
        &mut self.taps[rank]
    }

    /// A PHY that trains: the leveling enables of the DFI start the calibration engine of [`crate::train`], which drives the pins
    /// itself (mode registers, DQS pulses, MPR reads) and answers `dfi_wrlvl_resp` / `dfi_rdlvl_resp` from what the device returned.
    pub fn with_training(cfg: DfiCfg, tcfg: TrainCfg) -> DfiPhy {
        let mut p = DfiPhy::new(cfg);
        p.tck_ps = tcfg.tck_ps;
        p.train = Some(Trainer::new(tcfg, cfg));
        p
    }

    pub fn cfg(&self) -> &DfiCfg {
        &self.cfg
    }

    pub fn status_mut(&mut self) -> &mut Status {
        &mut self.status
    }

    pub fn drive(&self) -> &PinDrive {
        &self.drive
    }

    /// The pin state right now (after the last event).
    pub fn pins(&self) -> PinDrive {
        self.drive
    }

    /// The calibration engine (None: instant-success leveling answers).
    pub fn trainer(&self) -> Option<&Trainer> {
        self.train.as_ref()
    }

    pub fn trainer_mut(&mut self) -> Option<&mut Trainer> {
        self.train.as_mut()
    }

    /// Trained (or default) write delay / read capture shift of every lane, in quarter clocks.
    pub fn lane_delays(&self) -> ([u8; LANES], [u8; LANES]) {
        (self.wr_n, self.rd_r)
    }

    fn slot(&mut self, clk: u64) -> &mut Slot {
        self.slots.entry(clk).or_default()
    }

    /// Start DFI cycle `n`: the PHY's signals during it (read data of the memory clocks of two cycles ago).
    /// Call at the DFI clock rising edge, after the `Rise` event of memory clock `R*n`.
    pub fn cycle_begin(&mut self) -> PhyCycle {
        let r = self.cfg.nph as u64;
        let mut out = PhyCycle::default();
        self.status.fill(&mut out);
        if let Some(t) = &self.train {
            out.wrlvl_resp = t.wrlvl_resp(self.lvl_prev.0);
            out.rdlvl_resp = t.rdlvl_resp(self.lvl_prev.1, self.lvl_prev.2);
            out.err = t.failed();
        }
        if let Some(ph) = self.pending_rsp.remove(&self.n) {
            out.ph = ph;
        }
        // data captured at pin clocks R(n-2)..R(n-1)-1 returns in this cycle (tphy_rdlat = 3R)
        if self.n >= 2 {
            for p in 0..self.cfg.nph {
                let clk = r * (self.n - 2) + p as u64;
                if let Some(s) = self.slots.get(&clk)
                    && s.rd
                {
                    out.ph[p].rddata = s.rdata;
                    out.ph[p].rddata_valid = true;
                }
            }
        }
        self.n += 1;
        self.stats.cycles += 1;
        out
    }

    /// Latch the controller's signals of the current cycle (mid-cycle; before `Fall` of the cycle's last clock).
    pub fn latch(&mut self, c: &CtlCycle) {
        let r = self.cfg.nph as u64;
        let t = self.cfg.timing;
        let cyc = self.n.saturating_sub(1);
        self.status.latch(c);
        for p in 0..self.cfg.nph {
            let g = r * cyc + p as u64;
            let ph = &c.ph[p];
            let cclk = g + t.tctrl_delay as u64;
            self.slot(cclk).cmd = Some(ph.cmd);
            if !matches!(ph.cmd.decode(), crate::dfi::DramCmd::Des) {
                self.stats.commands += 1;
            }
            if ph.wrdata_en {
                // the ideal waveform is generated one clock early (every lane is delayed by WR_NOMINAL quarters = one clock)
                let dclk = g + t.wr_path as u64 + t.tphy_wrdata as u64 - 1;
                let rk = (ph.wrdata_cs.trailing_zeros().min(3)) as u8;
                self.slot(dclk).wr = Some((ph.wrdata, ph.wrdata_mask));
                self.slot(dclk).wr_rank = rk;
                self.stats.write_clocks += 1;
            }
            if ph.rddata_en {
                let rk = (ph.rddata_cs.trailing_zeros().min(3)) as u8;
                self.slot(g + t.tctrl_delay as u64).rd_rank = rk;
                self.slot(g + t.tctrl_delay as u64).rd = true;
                self.stats.read_clocks += 1;
            }
        }
        // training starts on the rising edge of a leveling enable
        let lv = (c.wrlvl_en, c.rdlvl_gate_en, c.rdlvl_en);
        if let Some(tr) = self.train.as_mut() {
            let start = (self.m.max(0) as u64) + 2 * r + 4;
            if lv.0 && !self.lvl_prev.0 {
                tr.start_write_leveling(start);
            }
            if lv.1 && !self.lvl_prev.1 {
                tr.start_read_gate(start);
            }
            if lv.2 && !self.lvl_prev.2 {
                self.rd_r = tr.start_read_centre(start, self.rd_r);
            }
        }
        self.lvl_prev = lv;
    }

    fn wdata(&self, clk: i64) -> bool {
        clk >= 0 && self.slots.get(&(clk as u64)).is_some_and(|s| s.wr.is_some())
    }

    /// One pin event. `bus` is the resolved DQ net (what the DRAM drives while reading).
    pub fn edge(&mut self, e: Edge, bus: &Bus) -> PinDrive {
        match e {
            Edge::Rise => {
                self.m += 1;
                let m = self.m;
                self.drive.ck = true;
                let d = self.wdata(m);
                let oe = d || self.wdata(m + 1);
                self.cur.dqs_oe = oe;
                self.cur.dq_oe = oe;
                self.cur.dqs = d;
                if d {
                    self.wr_rank_now = (self.slots.get(&(m as u64)).map_or(0, |s| s.wr_rank) as usize).min(self.taps.len() - 1);
                } else if oe {
                    self.wr_rank_now = (self.slots.get(&((m + 1) as u64)).map_or(0, |s| s.wr_rank) as usize).min(self.taps.len() - 1);
                }
                if let Some(s) = self.slots.get(&(m.max(0) as u64))
                    && (s.rd || s.cap)
                {
                    self.rd_rank_now = (s.rd_rank as usize).min(self.taps.len() - 1);
                }
                if !oe {
                    self.cur.dm_n = [true; LANES];
                }
                // power-on: the command of clock 0 is the idle state already driven
                if self.m > 4 * (self.cfg.nph as i64) + 8 {
                    let keep = (self.m - 4 * self.cfg.nph as i64 - 8) as u64;
                    self.slots.retain(|k, _| *k >= keep);
                }
            }
            Edge::Q1 => {
                let m = self.m;
                if m >= 0 {
                    if let Some((d, mask)) = self.slots.get(&(m as u64)).and_then(|s| s.wr) {
                        self.set_dq(&d, mask, 1);
                    }
                    self.capture_beat(m as u64, 0, bus);
                }
            }
            Edge::Fall => {
                self.drive.ck = false;
                self.cur.dqs = false;
                let next = (self.m + 1) as u64;
                self.drive.cmd = self.slots.get(&next).and_then(|s| s.cmd).unwrap_or_else(|| {
                    // no DFI cycle reached this clock yet: keep CKE / RESET_n, deselect
                    Cmd::idle(self.drive.cmd.reset_n, self.drive.cmd.cke)
                });
            }
            Edge::Q3 => {
                let m = self.m;
                if let Some((d, mask)) = self.slots.get(&((m + 1).max(0) as u64)).and_then(|s| s.wr) {
                    self.set_dq(&d, mask, 0);
                }
                if m >= 0 {
                    self.capture_beat(m as u64, 1, bus);
                }
            }
        }
        // the calibration engine acts on this event (it may place commands, move the ideal DQS, set lane delays, sample the bus)
        if self.train.is_some() {
            self.run_train(bus);
        }
        // the ideal waveform of this event, then every lane's delayed view of it
        let wi = (self.ev % RING as u64) as usize;
        self.ring[wi] = self.cur;
        for l in 0..LANES {
            let back = self.wr_n[l] as u64 % RING as u64;
            let w = &self.ring[((self.ev + RING as u64 - back) % RING as u64) as usize];
            self.drive.dqs[l] = w.dqs;
            self.drive.dqs_oe[l] = w.dqs_oe;
            self.drive.dq_oe[l] = w.dq_oe;
            self.drive.dq.dq[l] = w.dq[l];
            self.drive.dq.dq_x[l] = w.dq_x[l];
            self.drive.dm_n[l] = w.dm_n[l];
            // the same waveform one event earlier (a quarter clock): the per-bit delay lines add to it
            let eb = back.saturating_sub(1);
            let we = &self.ring[((self.ev + RING as u64 - eb) % RING as u64) as usize];
            self.drive.dq_oe_e[l] = we.dq_oe;
            self.drive.dq_e.dq[l] = we.dq[l];
            self.drive.dq_e.dq_x[l] = we.dq_x[l];
            self.drive.dm_n_e[l] = we.dm_n[l];
        }
        self.drive_taps();
        // captures that were moved to this event
        let ev = self.ev;
        if self.caps.iter().any(|c| c.0 == ev) {
            let mut i = 0;
            while i < self.caps.len() {
                if self.caps[i].0 == ev {
                    let (_, clk, beat, lane) = self.caps.swap_remove(i);
                    self.capture_lane(clk, beat, lane, bus);
                } else {
                    i += 1;
                }
            }
        }
        self.ev += 1;
        self.drive
    }

    /// The per-bit delays of the ranks on the data pins now.
    #[allow(clippy::needless_range_loop)]
    fn drive_taps(&mut self) {
        let q = (self.tck_ps / 4) as i64;
        let tp = tap_ps(self.tck_ps) as i64;
        let wt = self.taps[self.wr_rank_now].wr;
        self.drive.bit_wr = self.tck_ps != 0 && wt.iter().any(|l| l.iter().any(|t| *t != WR_TAP_MID));
        for l in 0..LANES {
            for b in 0..WBITS {
                let d = q + (wt[l][b] as i64 - WR_TAP_MID as i64) * tp;
                self.drive.wr_dly_ps[l][b] = d.clamp(0, u16::MAX as i64) as u16;
            }
            for b in 0..8 {
                self.drive.rd_dly_ps[l][b] = (self.taps[self.rd_rank_now].rd[l][b] as i64 * tp) as u16;
            }
        }
    }

    fn set_dq(&mut self, d: &Data, mask: u32, beat: usize) {
        for l in 0..LANES {
            self.cur.dq[l] = d.v[Data::idx(beat, l)];
            self.cur.dq_x[l] = d.x[Data::idx(beat, l)];
            let masked = l < self.cfg.lanes && (mask >> Data::idx(beat, l)) & 1 == 1;
            self.cur.dm_n[l] = !masked;
        }
    }

    /// Capture beat `beat` of clock `clk` for every lane: now for a lane with shift 0, at a later event otherwise.
    fn capture_beat(&mut self, clk: u64, beat: usize, bus: &Bus) {
        if !self.slots.get(&clk).is_some_and(|s| s.rd || s.cap) {
            return;
        }
        for l in 0..LANES {
            let r = self.rd_r[l] as u64;
            if r == 0 {
                self.capture_lane(clk, beat, l, bus);
            } else {
                self.caps.push((self.ev + r, clk, beat, l));
            }
        }
    }

    fn capture_lane(&mut self, clk: u64, beat: usize, lane: usize, bus: &Bus) {
        if let Some(s) = self.slots.get_mut(&clk) {
            s.rdata.v[Data::idx(beat, lane)] = bus.dq[lane];
            s.rdata.x[Data::idx(beat, lane)] = bus.dq_x[lane];
        }
    }

    /// Run the calibration engine's actions of this event.
    fn run_train(&mut self, bus: &Bus) {
        let ev = self.ev;
        let acts = match self.train.as_mut() {
            Some(t) => t.take_acts(ev),
            None => return,
        };
        for a in acts {
            match a {
                Act::Cmd(cmd) => {
                    // the command of the next memory clock (placed on the pins at the coming Fall)
                    let next = (self.m + 1).max(0) as u64;
                    let cmd = Cmd { reset_n: self.drive.cmd.reset_n, cke: self.drive.cmd.cke, ..cmd };
                    self.slot(next).cmd = Some(cmd);
                }
                Act::WrDelay(n) => self.wr_n = [n; LANES],
                Act::RdShift(r) => self.rd_r = [r; LANES],
                Act::DqsOe(on) => {
                    if let Some(t) = self.train.as_mut() {
                        t.ovr = if on { Some((true, false)) } else { None };
                    }
                }
                Act::DqsLevel(v) => {
                    if let Some(t) = self.train.as_mut() {
                        t.ovr = t.ovr.map(|o| (o.0, v));
                    }
                }
                Act::Capture(clk) => self.slot(clk).cap = true,
                Act::CaptureRank(clk, rank) => {
                    let s = self.slot(clk);
                    s.cap = true;
                    s.rd_rank = rank;
                }
                Act::WrData { clk, data, mask, rank } => {
                    let s = self.slot(clk);
                    s.wr = Some((data, mask));
                    s.wr_rank = rank;
                }
                Act::WrTaps(rank, t) => self.taps[rank as usize].wr = t,
                Act::RdTaps(rank, t) => self.taps[rank as usize].rd = t,
                Act::LaneRd(r) => self.rd_r = r,
                Act::Sample(tag) => {
                    if let Some(t) = self.train.as_mut() {
                        t.record_sample(tag, *bus);
                    }
                }
                Act::EvalRead { k, clk } => {
                    let beats: Vec<Data> = (0..4u64).map(|i| self.slots.get(&(clk + i)).map(|s| s.rdata).unwrap_or_default()).collect();
                    if let Some(t) = self.train.as_mut() {
                        t.record_read(k, &beats);
                    }
                }
                Act::Finish(stage) => {
                    if let Some(t) = self.train.as_mut() {
                        let (w, r) = (self.wr_n, self.rd_r);
                        let (nw, nr) = t.finish(stage, w, r);
                        self.wr_n = nw;
                        self.rd_r = nr;
                    }
                }
            }
        }
        // a DQS pulse of the engine (write leveling) overrides the ideal waveform's strobe while it lasts
        if let Some((oe, lvl)) = self.train.as_ref().and_then(|t| t.ovr) {
            self.cur.dqs_oe = oe;
            self.cur.dqs = lvl;
        }
    }
}
