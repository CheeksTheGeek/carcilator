// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PHY's calibration engine: training through the DRAM pins instead of instant success.
//!
//! The engine runs inside [`crate::phy::DfiPhy`] when the controller raises a leveling enable (`dfi_wrlvl_en`, `dfi_rdlvl_gate_en`,
//! `dfi_rdlvl_en`) and drives the pins itself while it runs (a PHY-initiated training: the controller only waits for the responses;
//! the model of docs/ref/dfi/README.md leaves the controller idle during training). Everything it learns comes back through the
//! device's own outputs on the pins:
//!
//! * **Write leveling** (JESD79-4C 4.7): MR1 A7 = 1 (with MR2 RTT_WR cleared first, Table 38 note), then eight DQS pulses whose
//!   position is moved a quarter clock at a time (`wr_n` 0..7, nominal 4); the device samples CK at every DQS rising edge and returns
//!   the level on all DQs of the byte lane: 0, then X (the DQS edge is within tWLS / tWLH of a CK crossing), then 1. The lane's DQS
//!   and data are placed at the X sample, the middle of the transition. Lane by lane, in parallel. No 0 -> X -> 1 transition within
//!   the eight positions: `WL-RANGE`.
//! * **Read gate and capture centring** (4.10): MR3 A2 = 1 with the staggered MPR format selects a pattern with a different value on
//!   every DQ and beat (page 0 location 0: 0x55, 0x33, 0x0f, 0x00 on DQ0..DQ3, repeated), unique over 8 beats; one READ per capture phase `rd_r` = 0..3 quarter clocks
//!   after the nominal Q1 / Q3 sampling instants; a phase passes for a lane when every beat of every DQ equals the pattern. The gate stage records the
//!   passing window of each lane (none: `RD-GATE`), the centring stage places the capture in the middle of it.
//!
//! The resolution is the PHY's own event grid, a quarter clock (tCK / 4: 156 ps at DDR4-3200, 208 ps at DDR4-2400): per byte lane, not
//! per bit. Write DQ-to-DQS and per-bit read eye centring are not done (gaps in docs/design/ddr4-mig.md).

use crate::dfi::{Cmd, Data, DfiCfg, LANES};
use crate::phy::{Bus, WR_NOMINAL};
use std::collections::BTreeMap;

/// Device and clock parameters of the training sequences (memory clocks).
#[derive(Clone, Debug)]
pub struct TrainCfg {
    pub tck_ps: u32,
    /// `CL + AL` and `CWL + AL`.
    pub rl: u32,
    pub wl: u32,
    pub tmod: u32,
    pub tmrd: u32,
    pub twlmrd: u32,
    pub twldqsen: u32,
    /// The mode registers of rank 0 as the controller programmed them (restored after training).
    pub mr1: u32,
    pub mr2: u32,
    pub mr3: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Wl,
    Gate,
}

/// A window of passing capture shifts (first, last).
type Window = (u8, u8);

/// What the engine asks the PHY to do at an event.
#[derive(Clone, Copy, Debug)]
pub enum Act {
    /// A command for the next memory clock's pins (rank 0).
    Cmd(Cmd),
    /// Every lane's write delay / read capture shift.
    WrDelay(u8),
    RdShift(u8),
    /// The engine owns DQS: drive it low (true) / release it (false), and its level.
    DqsOe(bool),
    DqsLevel(bool),
    /// Capture the read data of this clock (not returned to the controller).
    Capture(u64),
    /// Record the DQ bus.
    Sample(u8),
    /// Record the captured beats of clock `clk..clk+4` of read experiment `k`.
    EvalRead { k: u8, clk: u64 },
    Finish(Stage),
}

/// What training found (all in quarter clocks).
#[derive(Clone, Debug, Default)]
pub struct TrainReport {
    /// Write delay of every lane (nominal 4 = DQS aligned with the clock at the PHY).
    pub wr_n: Vec<u8>,
    /// Write leveling: the DQ feedback of every lane at every DQS position (0, 1, 2 = X).
    pub wl_fb: Vec<[u8; 8]>,
    /// Capture shift of every lane and the window of passing shifts.
    pub rd_r: Vec<u8>,
    pub rd_window: Vec<Option<(u8, u8)>>,
    /// Which capture shifts read the pattern, per lane.
    pub rd_pass: Vec<[bool; 4]>,
    pub wl_done: bool,
    pub gate_done: bool,
    pub centre_done: bool,
}

pub struct Trainer {
    cfg: TrainCfg,
    lanes: usize,
    acts: BTreeMap<u64, Vec<Act>>,
    /// The engine's DQS override: (output enable, level).
    pub ovr: Option<(bool, bool)>,
    samples: [Option<Bus>; 8],
    reads: [Option<Vec<Data>>; 4],
    wl_ok: u16,
    gate_ok: u16,
    centre_ok: u16,
    pub report: TrainReport,
    fail: Option<String>,
    log: Vec<String>,
}

fn ev(clk: u64, phase: u64) -> u64 {
    4 * clk + phase
}

/// The byte a DQ lane returns in beat `beat` of the staggered MPR page 0 location 0 read: DQ `q` carries MPR(q mod 4) (0x55, 0x33, 0x0f,
/// 0x00), the beats are the bits of the pattern from bit 7 down.
fn mpr_beat(beat: usize) -> u8 {
    let pg0 = [0x55u8, 0x33, 0x0f, 0x00];
    let mut b = 0u8;
    for q in 0..8 {
        b |= ((pg0[q % 4] >> (7 - beat)) & 1) << q;
    }
    b
}

#[allow(clippy::needless_range_loop)]
impl Trainer {
    pub fn new(cfg: TrainCfg, dfi: DfiCfg) -> Trainer {
        Trainer {
            cfg,
            lanes: dfi.lanes,
            acts: BTreeMap::new(),
            ovr: None,
            samples: [None; 8],
            reads: [None, None, None, None],
            wl_ok: 0,
            gate_ok: 0,
            centre_ok: 0,
            report: TrainReport {
                wr_n: vec![WR_NOMINAL; LANES],
                rd_r: vec![0; LANES],
                rd_window: vec![None; LANES],
                rd_pass: vec![[false; 4]; LANES],
                wl_fb: vec![[2; 8]; LANES],
                ..TrainReport::default()
            },
            fail: None,
            log: Vec::new(),
        }
    }

    fn lane_mask(&self) -> u16 {
        ((1u32 << self.lanes) - 1) as u16
    }

    pub fn take_acts(&mut self, ev: u64) -> Vec<Act> {
        self.acts.remove(&ev).unwrap_or_default()
    }

    fn at(&mut self, clk: u64, phase: u64, a: Act) {
        self.acts.entry(ev(clk, phase)).or_default().push(a);
    }

    /// A command that is on the pins at memory clock `pin_clk`.
    fn cmd_at(&mut self, pin_clk: u64, c: Cmd) {
        self.at(pin_clk - 1, 0, Act::Cmd(c));
    }

    pub fn record_sample(&mut self, tag: u8, bus: Bus) {
        if (tag as usize) < 8 {
            self.samples[tag as usize] = Some(bus);
        }
    }

    pub fn record_read(&mut self, k: u8, beats: &[Data]) {
        if (k as usize) < 4 {
            self.reads[k as usize] = Some(beats.to_vec());
        }
    }

    /// `dfi_wrlvl_resp`: the lanes that levelled, while `en` (the enable of the cycle before) is high and the stage has finished.
    pub fn wrlvl_resp(&self, en: bool) -> u16 {
        if en && self.report.wl_done { self.wl_ok } else { 0 }
    }

    /// `dfi_rdlvl_resp` for the gate (`gate_en`) and the centring (`centre_en`) enables.
    pub fn rdlvl_resp(&self, gate_en: bool, centre_en: bool) -> u16 {
        if gate_en && self.report.gate_done {
            self.gate_ok
        } else if centre_en && self.report.centre_done {
            self.centre_ok
        } else {
            0
        }
    }

    /// Has a stage failed (the reason is in [`Trainer::failure`])?
    pub fn failed(&self) -> bool {
        self.fail.is_some()
    }

    pub fn failure(&self) -> Option<&str> {
        self.fail.as_deref()
    }

    /// Lines to print (training progress and results); returns and clears them.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    fn set_fail(&mut self, msg: String) {
        if self.fail.is_none() {
            self.fail = Some(msg.clone());
        }
        self.log.push(format!("DDR4 CAL FAIL: {msg}"));
    }

    // ------------------------------------------------------------------------------------------------ write leveling
    pub fn start_write_leveling(&mut self, start: u64) {
        let c = self.cfg.clone();
        self.samples = [None; 8];
        self.report.wl_done = false;
        let mut t = start;
        let gap = (c.tmrd.max(8) + 2) as u64;
        let rtt_wr = (c.mr2 >> 9) & 7 != 0;
        if rtt_wr {
            // MR2 RTT_WR must be 000 before write leveling is entered (Table 38 note 2)
            self.cmd_at(t, Cmd::mrs(2, c.mr2 & !(7 << 9)));
            t += gap;
        }
        self.cmd_at(t, Cmd::mrs(1, c.mr1 | (1 << 7)));
        let entry = t;
        let p0 = entry + c.twlmrd.max(c.tmod) as u64 + 12;
        for s in 0..8u64 {
            let pk = p0 + 16 * s;
            self.at(pk - 6, 0, Act::WrDelay(s as u8));
            self.at(pk - 3, 0, Act::DqsOe(true));
            self.at(pk, 0, Act::DqsLevel(true));
            self.at(pk, 2, Act::DqsLevel(false));
            self.at(pk + 2, 0, Act::DqsOe(false));
            self.at(pk + 9, 0, Act::Sample(s as u8));
        }
        let te = p0 + 16 * 8 + 8;
        self.cmd_at(te, Cmd::mrs(1, c.mr1));
        let mut fin = te + gap;
        if rtt_wr {
            self.cmd_at(fin, Cmd::mrs(2, c.mr2));
            fin += gap;
        }
        self.at(fin + c.tmod as u64 + 8, 0, Act::Finish(Stage::Wl));
    }

    fn eval_wl(&mut self) {
        let mut ok = 0u16;
        for l in 0..self.lanes {
            let mut fb = [2u8; 8];
            for s in 0..8 {
                if let Some(b) = self.samples[s] {
                    fb[s] = if b.dq_x[l] != 0 {
                        2
                    } else if b.dq[l] == 0xff {
                        1
                    } else if b.dq[l] == 0x00 {
                        0
                    } else {
                        2
                    };
                }
            }
            self.report.wl_fb[l] = fb;
            // every 0 -> 1 transition (the X samples of the tWLS / tWLH window sit between them): the DQS edge crosses CK there. The
            // sweep covers two clock periods, so there are two; the one nearest the nominal position (the clock edge the write belongs to) wins
            let mut found: Option<usize> = None;
            let mut last0: Option<usize> = None;
            for s in 0..8 {
                match fb[s] {
                    0 => last0 = Some(s),
                    1 => {
                        if let Some(z) = last0.take() {
                            let xs: Vec<usize> = (z + 1..s).collect();
                            let n = if xs.is_empty() { s } else { xs[xs.len() / 2] };
                            let better = match found {
                                None => true,
                                Some(f) => (n as i64 - WR_NOMINAL as i64).abs() < (f as i64 - WR_NOMINAL as i64).abs(),
                            };
                            if better {
                                found = Some(n);
                            }
                        }
                    }
                    _ => {}
                }
            }
            match found {
                Some(n) => {
                    self.report.wr_n[l] = n as u8;
                    ok |= 1 << l;
                    let off = (n as i64 - WR_NOMINAL as i64) * self.cfg.tck_ps as i64 / 4;
                    self.log.push(format!(
                        "DDR4 CAL write leveling lane {l}: DQS delay {n} quarter clocks ({off:+} ps from the clock at the PHY), feedback {fb:?}"
                    ));
                }
                None => {
                    self.report.wr_n[l] = WR_NOMINAL;
                    self.set_fail(format!(
                        "WL-RANGE lane {l}: no 0 -> 1 transition of the CK sample within the DQS delay range 0..7 quarter clocks (feedback per position {fb:?}; 0 low, 1 high, 2 unknown)"
                    ));
                }
            }
        }
        self.wl_ok = ok;
        self.report.wl_done = true;
    }

    // ------------------------------------------------------------------------------------------------ read gate and centring
    pub fn start_read_gate(&mut self, start: u64) {
        let c = self.cfg.clone();
        self.reads = [None, None, None, None];
        self.report.gate_done = false;
        // MPR page 0, staggered serial format (MR3 A2, A12:A11 = 10)
        let mpr = (c.mr3 & !(3 << 11)) | 0x4 | (2 << 11);
        self.cmd_at(start, Cmd::mrs(3, mpr));
        let r0 = start + c.tmod as u64 + 8;
        for k in 0..4u64 {
            let rk = r0 + 48 * k;
            self.at(rk - 2, 0, Act::RdShift(k as u8));
            self.cmd_at(rk, Cmd::rd(0, 0, 0, false));
            for i in 0..4 {
                self.at(rk, 0, Act::Capture(rk + c.rl as u64 + i));
            }
            self.at(rk + c.rl as u64 + 8, 0, Act::EvalRead { k: k as u8, clk: rk + c.rl as u64 });
        }
        let te = r0 + 48 * 4 + 8;
        self.at(te - 2, 0, Act::RdShift(0));
        self.cmd_at(te, Cmd::mrs(3, c.mr3));
        self.at(te + c.tmod as u64 + 8, 0, Act::Finish(Stage::Gate));
    }

    fn eval_gate(&mut self) {
        let mut ok = 0u16;
        for l in 0..self.lanes {
            let mut pass = [false; 4];
            for (k, p) in pass.iter_mut().enumerate() {
                if let Some(beats) = &self.reads[k] {
                    let mut good = beats.len() == 4;
                    for i in 0..beats.len().min(4) {
                        for b in 0..2 {
                            let ix = Data::idx(b, l);
                            let beat = 2 * i + b;
                            if beats[i].x[ix] != 0 || beats[i].v[ix] != mpr_beat(beat) {
                                good = false;
                            }
                        }
                    }
                    *p = good;
                }
            }
            self.report.rd_pass[l] = pass;
            // the longest run of passing shifts
            let mut best: Option<Window> = None;
            let mut cur: Option<Window> = None;
            for (k, p) in pass.iter().enumerate() {
                if *p {
                    cur = Some(cur.map_or((k as u8, k as u8), |c| (c.0, k as u8)));
                    if best.is_none_or(|b| cur.unwrap().1 - cur.unwrap().0 > b.1 - b.0) {
                        best = cur;
                    }
                } else {
                    cur = None;
                }
            }
            self.report.rd_window[l] = best;
            match best {
                Some((lo, hi)) => {
                    ok |= 1 << l;
                    self.log.push(format!("DDR4 CAL read gate lane {l}: the MPR pattern is read at capture shifts {lo}..{hi} quarter clocks (pass {pass:?})"));
                }
                None => self.set_fail(format!(
                    "RD-GATE lane {l}: the staggered MPR pattern (page 0 location 0) is not read at any capture shift 0..3 quarter clocks after the nominal sampling points (read data of the lane arrives outside the training range; pass {pass:?})"
                )),
            }
        }
        self.gate_ok = ok;
        self.report.gate_done = true;
    }

    /// The centring stage: the capture of every lane in the middle of its window. Returns the lanes' (write delay, capture shift).
    pub fn start_read_centre(&mut self, wr: [u8; LANES], rd: [u8; LANES]) -> ([u8; LANES], [u8; LANES]) {
        let mut rd = rd;
        let mut ok = 0u16;
        for l in 0..self.lanes {
            if let Some((lo, hi)) = self.report.rd_window[l] {
                let r = lo + (hi - lo).div_ceil(2);
                rd[l] = r;
                self.report.rd_r[l] = r;
                ok |= 1 << l;
                let ps = r as i64 * self.cfg.tck_ps as i64 / 4;
                self.log.push(format!("DDR4 CAL read centring lane {l}: capture {r} quarter clocks (+{ps} ps) after the nominal sampling point (window {lo}..{hi})"));
            }
        }
        self.centre_ok = ok & self.lane_mask();
        self.report.centre_done = true;
        (wr, rd)
    }

    /// An engine stage ended: evaluate it; returns the lanes' (write delay, capture shift) to use from now on.
    pub fn finish(&mut self, stage: Stage, wr: [u8; LANES], rd: [u8; LANES]) -> ([u8; LANES], [u8; LANES]) {
        let mut wr = wr;
        match stage {
            Stage::Wl => {
                self.eval_wl();
                for (l, w) in wr.iter_mut().enumerate().take(self.lanes) {
                    *w = self.report.wr_n[l];
                }
            }
            Stage::Gate => self.eval_gate(),
        }
        (wr, rd)
    }
}
