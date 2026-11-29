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
}

/// Nominal write delay of a lane in quarter clocks (the ideal waveform is one clock early).
pub const WR_NOMINAL: u8 = 4;
/// Ring of waveform samples: events kept (a multiple of 4, at least the write delay range + 1).
const RING: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    cmd: Option<Cmd>,
    wr: Option<(Data, u32)>,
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
            },
            cur: Wave::default(),
            ring: [Wave::default(); RING],
            wr_n: [WR_NOMINAL; LANES],
            rd_r: [0; LANES],
            caps: Vec::new(),
            pending_rsp: HashMap::new(),
            train: None,
            lvl_prev: (false, false, false),
            stats: PhyStats::default(),
        }
    }

    /// A PHY that trains: the leveling enables of the DFI start the calibration engine of [`crate::train`], which drives the pins
    /// itself (mode registers, DQS pulses, MPR reads) and answers `dfi_wrlvl_resp` / `dfi_rdlvl_resp` from what the device returned.
    pub fn with_training(cfg: DfiCfg, tcfg: TrainCfg) -> DfiPhy {
        let mut p = DfiPhy::new(cfg);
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
                self.slot(dclk).wr = Some((ph.wrdata, ph.wrdata_mask));
                self.stats.write_clocks += 1;
            }
            if ph.rddata_en {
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
                let (w, rr) = (self.wr_n, self.rd_r);
                let (nw, nr) = tr.start_read_centre(w, rr);
                self.wr_n = nw;
                self.rd_r = nr;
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
        }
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
