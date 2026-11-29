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
//! The third handshake (`dfi_rdlvl_en`) then runs the per-bit stages, rank by rank, answering only when all of them have finished:
//!
//! * **Read DQ deskew** (`RD-DESKEW`): MPR serial format (location 0, 0x55 on every DQ: every bit toggles every beat); the lane's
//!   capture moves one quarter clock later and every bit gets its own data delay line (`NTAP` taps of [`crate::phy::tap_ps`]); the
//!   sweep reads at every tap value, the passing taps of each bit form its window and the tap in the middle of the longest run is kept.
//! * **Write DQ deskew** (`WR-DESKEW`): VrefDQ first set to the middle of range 1 (a mid-range start, JESD79-4C 4.13); then per tap value
//!   all DQ bits of all lanes get that write delay, an alternating 0xff / 0x00 burst is written to a scratch row and read back through the
//!   trained read path; the passing taps of each bit are its window. DM_n follows (`WR-DM`): the DQ taps are fixed, DM_n is swept with a mask
//!   pattern whose masked beats must keep the prefilled value.
//! * **VrefDQ** (`VREF`): MR6 VrefDQ training mode (4.13): enter, then a write / read-back experiment for every code of range 1 (range 2 when
//!   the passing run touches an end of range 1), each after the 150 ns (Vref_time) the device needs; the codes that pass on every bit of every
//!   byte lane form the window (a component's MR6 value is common to its rank: one value for all lanes; no code passes on all lanes:
//!   `VREF-COMMON`); the centre is written and verified.
//!   With the VrefDQ in place the write DQ deskew is repeated (the eye is widest there, the centres follow).
//! * **Verify** (`VERIFY`): a data-dependent pattern written and read back with everything trained.
//!
//! The scratch row is rewritten with X at the end (a never-written cell reads X, as on the fast path). The resolution of the
//! lane-level stages is the PHY's event grid, a quarter clock (tCK / 4: 156 ps at DDR4-3200, 208 ps at DDR4-2400), the per-bit stages
//! work in taps (8 ps at DDR4-2400, 6 ps at DDR4-3200).

use crate::dfi::{Cmd, Data, DfiCfg, LANES};
use crate::phy::{Bus, NTAP, Taps, WBITS, WR_NOMINAL, WR_TAP_MID};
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
    /// MR6 as the controller programmed it (tCCD_L in A12:A10 is preserved around the VrefDQ training value).
    pub mr6: u32,
    /// Row-cycle timings of the scratch accesses (memory clocks).
    pub trcd: u32,
    pub trp: u32,
    pub tras: u32,
    pub twr: u32,
    pub trtp: u32,
    pub twtr_l: u32,
    pub tccd_l: u32,
    /// The data mask is enabled (MR5 A10): the DM_n deskew needs it (an ECC DIMM without data mask skips that stage).
    pub dm: bool,
    /// Run the per bit stages (read / write DQ deskew, VrefDQ, verification) in the third handshake; false: the lane level stages only (the
    /// untrained negative run of the testbenches).
    pub bit_stages: bool,
    /// tRFC1 (memory clocks): the engine refreshes between the stages, a long calibration must not leave the device owing refreshes.
    pub trfc: u32,
}

impl TrainCfg {
    /// 150 ns in memory clocks plus a margin (tVREFDQE, Vref_time, tVREFDQX).
    fn n150(&self) -> u64 {
        150_000u64.div_ceil(self.tck_ps.max(1) as u64) + 4
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Wl,
    Gate,
    /// Per rank: read DQ deskew, write DQ deskew, write DM_n deskew, VrefDQ (range 1, then range 2), verify.
    RdDq(u8),
    WrDq(u8),
    /// The write DQ deskew again, at the trained VrefDQ.
    WrDq2(u8),
    WrDm(u8),
    Vref(u8, bool),
    Verify(u8),
}

/// A window of passing capture shifts (first, last).
type Window = (u8, u8);

/// What the engine asks the PHY to do at an event.
#[derive(Clone, Copy, Debug)]
pub enum Act {
    /// A command for the next memory clock's pins.
    Cmd(Cmd),
    /// Every lane's write delay / read capture shift.
    WrDelay(u8),
    RdShift(u8),
    /// Per lane read capture shifts.
    LaneRd([u8; LANES]),
    /// The engine owns DQS: drive it low (true) / release it (false), and its level.
    DqsOe(bool),
    DqsLevel(bool),
    /// Capture the read data of this clock (not returned to the controller).
    Capture(u64),
    /// The same for a read of rank `.1` (selects that rank's per bit delays).
    CaptureRank(u64, u8),
    /// Write data of pin clock `clk`'s slot (the clock the ideal waveform is generated at) for rank `rank`.
    WrData { clk: u64, data: Data, mask: u32, rank: u8 },
    /// The per bit delay tables of a rank.
    WrTaps(u8, [[u8; WBITS]; LANES]),
    RdTaps(u8, [[u8; 8]; LANES]),
    /// Record the DQ bus.
    Sample(u8),
    /// Record the captured beats of clock `clk..clk+4` of read experiment `k`.
    EvalRead { k: u8, clk: u64 },
    Finish(Stage),
}

/// The windows of passing taps of the bits of the lanes of a rank (first, last), per lane.
pub type BitWindows<const N: usize> = Vec<[Option<(u8, u8)>; N]>;

/// What training found.
#[derive(Clone, Debug, Default)]
pub struct TrainReport {
    /// Write delay of every lane in quarter clocks (nominal 4 = DQS aligned with the clock at the PHY).
    pub wr_n: Vec<u8>,
    /// Write leveling: the DQ feedback of every lane at every DQS position (0, 1, 2 = X).
    pub wl_fb: Vec<[u8; 8]>,
    /// Capture shift of every lane (quarter clocks) and the window of passing shifts.
    pub rd_r: Vec<u8>,
    pub rd_window: Vec<Option<(u8, u8)>>,
    /// Which capture shifts read the pattern, per lane.
    pub rd_pass: Vec<[bool; 4]>,
    pub wl_done: bool,
    pub gate_done: bool,
    pub centre_done: bool,
    /// Per rank, per lane: the read delay tap of every DQ bit and the window of passing taps (first, last).
    pub rd_tap: Vec<Vec<[u8; 8]>>,
    pub rd_tap_win: Vec<BitWindows<8>>,
    /// Per rank, per lane: the write delay tap of every DQ bit and DM_n (index 8) and the windows.
    pub wr_tap: Vec<Vec<[u8; WBITS]>>,
    pub wr_tap_win: Vec<BitWindows<WBITS>>,
    /// Per rank: the trained VrefDQ (range 2?, code A5:A0), its window of passing codes in that range, the percent x 100 of VDDQ.
    pub vref: Vec<Option<(bool, u8)>>,
    pub vref_win: Vec<Option<(u8, u8)>>,
    /// Per rank: the codes of range 1 that pass on every bit of every lane.
    pub vref_pass: Vec<Vec<bool>>,
    /// Per rank: stages finished (the last one is the verification).
    pub rank_done: Vec<bool>,
}

pub struct Trainer {
    cfg: TrainCfg,
    lanes: usize,
    ranks: usize,
    acts: BTreeMap<u64, Vec<Act>>,
    /// The engine's DQS override: (output enable, level).
    pub ovr: Option<(bool, bool)>,
    samples: [Option<Bus>; 8],
    reads: Vec<Option<Vec<Data>>>,
    wl_ok: u16,
    gate_ok: u16,
    centre_ok: u16,
    pub report: TrainReport,
    fail: Option<String>,
    log: Vec<String>,
    /// The event being processed (4 per memory clock).
    now_ev: u64,
    /// Lane capture shifts while the per bit stages run.
    lane_rd: [u8; LANES],
    /// Per rank per bit delay tables being built.
    taps: Vec<Taps>,
    /// Per (lane, bit) pass flags of every experiment of the running sweep: `[k][lane][bit]`.
    sweep: Vec<[[bool; 9]; LANES]>,
    /// Per lane pass flag of every VrefDQ code of the running sweep.
    vref_lane: Vec<Vec<bool>>,
    /// Pass maps of the VrefDQ sweeps of the current rank (range 1, range 2).
    vref_codes: [Vec<bool>; 2],
    /// Stages whose first `Finish` (the settling of a VrefDQ value) has been seen: the next one is the end of the sweep.
    pending: Vec<Stage>,
}

const SCRATCH_ROW: u32 = 0x1ff0;
/// Minimum width of a passing window (taps / codes) for a bit to count as trained.
const MIN_RUN: usize = 4;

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

/// The same for the serial format: every DQ returns MPR0 = 0x55.
fn mpr_serial_beat(beat: usize) -> u8 {
    if (0x55u8 >> (7 - beat)) & 1 == 1 { 0xff } else { 0 }
}

/// The alternating test pattern of the write sweeps: beat g is 0xff for even g, 0x00 for odd g (every bit toggles every beat, both polarities).
fn alt_beat(g: usize) -> u8 {
    if g.is_multiple_of(2) { 0xff } else { 0 }
}

/// The DM_n experiment: masked beats keep the prefill.
const DM_MASKED: [bool; 8] = [false, true, true, false, false, true, true, false];
const PREFILL: u8 = 0x5a;
const VERIFY_BYTES: [u8; 8] = [0xa5, 0x3c, 0xc3, 0x5a, 0x96, 0x69, 0xf0, 0x0f];

/// A pattern burst: the four clocks of the data and the byte mask of every clock, one byte value per beat.
fn burst(lanes: usize, bytes: &dyn Fn(usize) -> u8, masked: &dyn Fn(usize) -> bool) -> Vec<(Data, u32)> {
    (0..4)
        .map(|i| {
            let mut d = Data::default();
            let mut m = 0u32;
            for b in 0..2 {
                for l in 0..lanes {
                    d.v[Data::idx(b, l)] = bytes(2 * i + b);
                    if masked(2 * i + b) {
                        m |= 1 << Data::idx(b, l);
                    }
                }
            }
            (d, m)
        })
        .collect()
}

/// The longest run of consecutive `true`s of `pass`: (first, last).
fn longest_run(pass: &[bool]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut cur: Option<(usize, usize)> = None;
    for (k, p) in pass.iter().enumerate() {
        if *p {
            cur = Some(cur.map_or((k, k), |c| (c.0, k)));
            if best.is_none_or(|b| cur.unwrap().1 - cur.unwrap().0 > b.1 - b.0) {
                best = cur;
            }
        } else {
            cur = None;
        }
    }
    best
}

#[allow(clippy::needless_range_loop)]
impl Trainer {
    pub fn new(cfg: TrainCfg, dfi: DfiCfg) -> Trainer {
        let ranks = dfi.ranks;
        Trainer {
            cfg,
            lanes: dfi.lanes,
            ranks,
            acts: BTreeMap::new(),
            ovr: None,
            samples: [None; 8],
            reads: vec![None; 64],
            wl_ok: 0,
            gate_ok: 0,
            centre_ok: 0,
            report: TrainReport {
                wr_n: vec![WR_NOMINAL; LANES],
                rd_r: vec![0; LANES],
                rd_window: vec![None; LANES],
                rd_pass: vec![[false; 4]; LANES],
                wl_fb: vec![[2; 8]; LANES],
                rd_tap: vec![vec![[0; 8]; LANES]; ranks],
                rd_tap_win: vec![vec![[None; 8]; LANES]; ranks],
                wr_tap: vec![vec![[WR_TAP_MID; WBITS]; LANES]; ranks],
                wr_tap_win: vec![vec![[None; WBITS]; LANES]; ranks],
                vref: vec![None; ranks],
                vref_win: vec![None; ranks],
                vref_pass: vec![Vec::new(); ranks],
                rank_done: vec![false; ranks],
                ..TrainReport::default()
            },
            fail: None,
            log: Vec::new(),
            now_ev: 0,
            lane_rd: [0; LANES],
            taps: vec![Taps::default(); ranks],
            sweep: Vec::new(),
            vref_lane: Vec::new(),
            vref_codes: [Vec::new(), Vec::new()],
            pending: Vec::new(),
        }
    }

    fn lane_mask(&self) -> u16 {
        ((1u32 << self.lanes) - 1) as u16
    }

    pub fn take_acts(&mut self, ev: u64) -> Vec<Act> {
        self.now_ev = ev;
        self.acts.remove(&ev).unwrap_or_default()
    }

    fn at(&mut self, clk: u64, phase: u64, a: Act) {
        self.acts.entry(ev(clk, phase)).or_default().push(a);
    }

    /// The memory clock being processed.
    fn now(&self) -> u64 {
        self.now_ev / 4
    }

    /// A command that is on the pins at memory clock `pin_clk`.
    fn cmd_at(&mut self, pin_clk: u64, c: Cmd) {
        self.at(pin_clk - 1, 0, Act::Cmd(c));
    }

    /// The same on rank `rank`.
    fn cmd_rank(&mut self, pin_clk: u64, rank: usize, c: Cmd) {
        self.cmd_at(pin_clk, c.on(1 << rank));
    }

    /// REF on `rank` at `t` (all banks idle) and the end of the stage after tRFC: a long calibration must not leave the device owing
    /// refreshes (JESD79-4C 4.26: at most 8 postponed).
    fn end_with_refresh(&mut self, rank: usize, t: u64, stage: Stage) {
        // (all ranks: the others owe refreshes as well, and their banks are idle)
        self.cmd_at(t, Cmd::refresh().on(((1u16 << self.ranks) - 1) as u8));
        let _ = rank;
        self.at(t + self.cfg.trfc as u64 + 8, 0, Act::Finish(stage));
    }

    pub fn record_sample(&mut self, tag: u8, bus: Bus) {
        if (tag as usize) < 8 {
            self.samples[tag as usize] = Some(bus);
        }
    }

    pub fn record_read(&mut self, k: u8, beats: &[Data]) {
        if (k as usize) < self.reads.len() {
            self.reads[k as usize] = Some(beats.to_vec());
        }
    }

    /// `dfi_wrlvl_resp`: the lanes that levelled, while `en` (the enable of the cycle before) is high and the stage has finished.
    pub fn wrlvl_resp(&self, en: bool) -> u16 {
        if en && self.report.wl_done { self.wl_ok } else { 0 }
    }

    /// `dfi_rdlvl_resp` for the gate (`gate_en`) and the centring / deskew (`centre_en`) enables.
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
                    // the device returns the same level on every DQ of the lane: the majority of the known bits (a broken trace of one bit
                    // does not blind write leveling; the per bit stages find it)
                    let known = !b.dq_x[l];
                    let ones = (b.dq[l] & known).count_ones();
                    let zeros = (!b.dq[l] & known).count_ones();
                    fb[s] = if known.count_ones() < 6 {
                        2
                    } else if zeros == 0 || (ones >= 6 && zeros <= 2) {
                        1
                    } else if ones == 0 || (zeros >= 6 && ones <= 2) {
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
        self.reads = vec![None; 64];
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
                None => {
                    // what the lane returned at each shift (value / unknown bytes of the first two clocks), for the diagnosis
                    let got: Vec<String> = (0..4)
                        .map(|k| match &self.reads[k] {
                            Some(b) if b.len() == 4 => (0..4)
                                .map(|i| format!("{:02x}/{:02x}", b[i / 2].v[Data::idx(i % 2, l)], b[i / 2].x[Data::idx(i % 2, l)]))
                                .collect::<Vec<_>>()
                                .join(" "),
                            _ => "none".into(),
                        })
                        .collect();
                    self.set_fail(format!(
                        "RD-GATE lane {l}: the staggered MPR pattern (page 0 location 0) is not read at any capture shift 0..3 quarter clocks after the nominal sampling points (read data of the lane arrives outside the training range; pass {pass:?}; value/unknown of beats 0..3 per shift {got:?}; expected {:02x} {:02x} {:02x} {:02x})",
                        mpr_beat(0),
                        mpr_beat(1),
                        mpr_beat(2),
                        mpr_beat(3)
                    ))
                }
            }
        }
        self.gate_ok = ok;
        self.report.gate_done = true;
    }

    /// The third handshake: the capture of every lane in the middle of its window (quarter clocks) and then the per bit stages. Returns the
    /// lanes' capture shifts to use from now on; `start` is the first memory clock the engine may use.
    pub fn start_read_centre(&mut self, start: u64, rd: [u8; LANES]) -> [u8; LANES] {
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
        self.report.centre_done = false;
        if self.fail.is_some() || ok & self.lane_mask() != self.lane_mask() || !self.cfg.bit_stages {
            // a lane without a window: the failure of the gate stage stands
            self.report.centre_done = true;
            return rd;
        }
        // per bit: the capture of every lane one quarter clock later; the delay lines move the bits back from there
        for r in rd.iter_mut().take(self.lanes) {
            *r += 1;
        }
        self.report.rd_r[..self.lanes].copy_from_slice(&rd[..self.lanes]);
        self.lane_rd = rd;
        self.start_rd_dq(0, start + 4);
        rd
    }

    // ------------------------------------------------------------------------------------------------ per bit stages
    /// Start of the read DQ deskew of `rank`.
    fn start_rd_dq(&mut self, rank: usize, start: u64) {
        let c = self.cfg.clone();
        self.reads = vec![None; 64];
        self.vref_codes = [Vec::new(), Vec::new()];
        // MPR page 0, serial format (MR3 A2 = 1, A12:A11 = 00)
        let mpr = (c.mr3 & !(3 << 11)) | 0x4;
        self.cmd_rank(start, rank, Cmd::mrs(3, mpr));
        let r0 = start + c.tmod as u64 + 8;
        for k in 0..NTAP as u64 {
            let rk = r0 + 40 * k;
            let mut t = self.taps[rank].rd;
            for l in 0..LANES {
                t[l] = [k as u8; 8];
            }
            self.at(rk - 3, 0, Act::RdTaps(rank as u8, t));
            self.cmd_rank(rk, rank, Cmd::rd(0, 0, 0, false));
            for i in 0..4 {
                self.at(rk, 0, Act::CaptureRank(rk + c.rl as u64 + i, rank as u8));
            }
            self.at(rk + c.rl as u64 + 8, 0, Act::EvalRead { k: k as u8, clk: rk + c.rl as u64 });
        }
        let te = r0 + 40 * NTAP as u64 + 8;
        self.cmd_rank(te, rank, Cmd::mrs(3, c.mr3));
        self.end_with_refresh(rank, te + c.tmod as u64 + 8, Stage::RdDq(rank as u8));
    }

    /// Per (lane, bit) pass flags of experiment `k` against `expect(beat, bit)`, bits 0..8.
    fn judge(&self, k: usize, lane: usize, expect: &dyn Fn(usize) -> u8) -> [bool; 8] {
        let mut ok = [true; 8];
        match &self.reads[k] {
            None => ok = [false; 8],
            Some(beats) => {
                if beats.len() != 4 {
                    return [false; 8];
                }
                for (i, bt) in beats.iter().enumerate() {
                    for b in 0..2 {
                        let ix = Data::idx(b, lane);
                        let e = expect(2 * i + b);
                        for bit in 0..8 {
                            if (bt.x[ix] >> bit) & 1 == 1 || ((bt.v[ix] ^ e) >> bit) & 1 == 1 {
                                ok[bit] = false;
                            }
                        }
                    }
                }
            }
        }
        ok
    }

    /// The windows of a sweep (`self.sweep[k][lane][bit]`): per lane and bit the longest run, and the tap in its middle.
    fn windows(&self, nbits: usize) -> Vec<Vec<Option<(usize, usize)>>> {
        (0..self.lanes)
            .map(|l| {
                (0..nbits)
                    .map(|b| {
                        let p: Vec<bool> = self.sweep.iter().map(|s| s[l][b]).collect();
                        longest_run(&p)
                    })
                    .collect()
            })
            .collect()
    }

    fn eval_rd_dq(&mut self, rank: usize) {
        self.sweep = (0..NTAP)
            .map(|k| {
                let mut s = [[false; 9]; LANES];
                for l in 0..self.lanes {
                    let j = self.judge(k, l, &mpr_serial_beat);
                    s[l][..8].copy_from_slice(&j);
                }
                s
            })
            .collect();
        let win = self.windows(8);
        let mut t = self.taps[rank];
        for l in 0..self.lanes {
            let mut line = Vec::new();
            for b in 0..8 {
                match win[l][b] {
                    Some((lo, hi)) if hi - lo + 1 >= MIN_RUN => {
                        let c = (lo + hi) / 2;
                        t.rd[l][b] = c as u8;
                        self.report.rd_tap[rank][l][b] = c as u8;
                        self.report.rd_tap_win[rank][l][b] = Some((lo as u8, hi as u8));
                        line.push(format!("{c} ({lo}..{hi})"));
                    }
                    w => {
                        self.report.rd_tap_win[rank][l][b] = w.map(|(a, b)| (a as u8, b as u8));
                        self.set_fail(format!(
                            "RD-DESKEW rank {rank} lane {l} bit {b}: the MPR pattern passes at no run of {MIN_RUN} or more delay taps (0..{}); window {:?}",
                            NTAP - 1,
                            w
                        ));
                    }
                }
            }
            self.log.push(format!(
                "DDR4 CAL read DQ deskew rank {rank} lane {l}: delay taps (window) per DQ: {} ({} ps per tap)",
                line.join(", "),
                crate::phy::tap_ps(self.cfg.tck_ps)
            ));
        }
        self.taps[rank] = t;
        let tr = t.rd;
        let now = self.now();
        self.at(now + 1, 0, Act::RdTaps(rank as u8, tr));
        if self.fail.is_some() {
            return;
        }
        self.start_vref_value(rank, now + 8, false, 25, Stage::WrDq(rank as u8));
    }

    /// MR6 VrefDQ sequence: enter training (range), set `code`, exit; the stage `then` starts when the device has settled.
    fn start_vref_value(&mut self, rank: usize, start: u64, range2: bool, code: u8, then: Stage) {
        let c = self.cfg.clone();
        let n = c.n150();
        let base = c.mr6 & !0xff;
        let rg = (range2 as u32) << 6;
        let mut t = start;
        self.cmd_rank(t, rank, Cmd::mrs(6, base | 1 << 7 | rg));
        t += n;
        self.cmd_rank(t, rank, Cmd::mrs(6, base | 1 << 7 | rg | code as u32));
        t += n;
        self.cmd_rank(t, rank, Cmd::mrs(6, base));
        t += n + c.tmod as u64;
        self.at(t, 0, Act::Finish(then));
    }

    /// The write / read-back sweep over write taps (`dm` false: all DQ bits of every lane; true: DM_n only), one experiment per tap.
    fn start_wr_sweep(&mut self, rank: usize, start: u64, dm: bool) {
        let c = self.cfg.clone();
        self.reads = vec![None; 64];
        let rd_off = (c.wl + 4 + c.twtr_l + 2) as u64;
        let pitch = rd_off + c.rl as u64 + 14 + if dm { 2 * (c.tccd_l as u64 + 4) } else { 0 };
        self.cmd_rank(start, rank, Cmd::act(0, 0, SCRATCH_ROW));
        let p0 = start + c.trcd as u64 + 8;
        let alt = burst(self.lanes, &alt_beat, &|_| false);
        let alt_m = burst(self.lanes, &alt_beat, &|g| DM_MASKED[g]);
        let pre = burst(self.lanes, &|_| PREFILL, &|_| false);
        for k in 0..NTAP as u64 {
            let mut p = p0 + pitch * k;
            let mut t = self.taps[rank].wr;
            for l in 0..LANES {
                if dm {
                    t[l][8] = k as u8;
                } else {
                    t[l][..8].copy_from_slice(&[k as u8; 8]);
                }
            }
            self.at(p - 8, 0, Act::WrTaps(rank as u8, t));
            let wr_burst = |s: &mut Trainer, p: u64, data: &Vec<(Data, u32)>| {
                s.cmd_rank(p, rank, Cmd::wr(0, 0, 0, false));
                for (i, (d, m)) in data.iter().enumerate() {
                    s.at(p + c.wl as u64 - 4 + i as u64, 0, Act::WrData { clk: p + c.wl as u64 - 1 + i as u64, data: *d, mask: *m, rank: rank as u8 });
                }
            };
            if dm {
                // prefill (DM_n constant: the tap does not matter), then the masked pattern
                wr_burst(self, p, &pre);
                p += c.tccd_l as u64 + 4;
                wr_burst(self, p, &alt_m);
            } else {
                wr_burst(self, p, &alt);
            }
            let rd = p + rd_off;
            self.cmd_rank(rd, rank, Cmd::rd(0, 0, 0, false));
            for i in 0..4 {
                self.at(rd, 0, Act::CaptureRank(rd + c.rl as u64 + i, rank as u8));
            }
            self.at(rd + c.rl as u64 + 8, 0, Act::EvalRead { k: k as u8, clk: rd + c.rl as u64 });
        }
        let te = p0 + pitch * NTAP as u64 + 4;
        self.cmd_rank(te, rank, Cmd::pre(0, 0));
        let stage = if dm { Stage::WrDm(rank as u8) } else { self.sweep_stage(rank) };
        self.end_with_refresh(rank, te + c.trp as u64 + 8, stage);
    }

    fn eval_wr_dq(&mut self, rank: usize, refine: bool) {
        self.sweep = (0..NTAP)
            .map(|k| {
                let mut s = [[false; 9]; LANES];
                for l in 0..self.lanes {
                    let j = self.judge(k, l, &alt_beat);
                    s[l][..8].copy_from_slice(&j);
                }
                s
            })
            .collect();
        let win = self.windows(8);
        let mut t = self.taps[rank];
        for l in 0..self.lanes {
            let mut line = Vec::new();
            for b in 0..8 {
                match win[l][b] {
                    Some((lo, hi)) if hi - lo + 1 >= MIN_RUN => {
                        let c = (lo + hi) / 2;
                        t.wr[l][b] = c as u8;
                        self.report.wr_tap[rank][l][b] = c as u8;
                        self.report.wr_tap_win[rank][l][b] = Some((lo as u8, hi as u8));
                        line.push(format!("{c} ({lo}..{hi})"));
                    }
                    w => {
                        self.report.wr_tap_win[rank][l][b] = w.map(|(a, b)| (a as u8, b as u8));
                        self.set_fail(format!(
                            "WR-DESKEW rank {rank} lane {l} bit {b}: the written pattern is read back at no run of {MIN_RUN} or more write delay taps (0..{}); window {:?}",
                            NTAP - 1,
                            w
                        ));
                    }
                }
            }
            self.log.push(format!(
                "DDR4 CAL write DQ deskew{} rank {rank} lane {l}: delay taps (window) per DQ: {} ({} ps per tap, tap {WR_TAP_MID} = centred on DQS)",
                if refine { " (at the trained VrefDQ)" } else { "" },
                line.join(", "),
                crate::phy::tap_ps(self.cfg.tck_ps)
            ));
        }
        self.taps[rank] = t;
        let tw = t.wr;
        let now = self.now();
        self.at(now + 1, 0, Act::WrTaps(rank as u8, tw));
        if self.fail.is_some() {
            return;
        }
        if refine {
            self.start_verify(rank, now + 8);
        } else if self.cfg.dm {
            self.start_wr_sweep(rank, now + 8, true);
        } else {
            // no data mask on this interface: DM_n carries no data, nothing to deskew
            self.start_vref_sweep(rank, now + 8, false);
        }
    }

    fn eval_wr_dm(&mut self, rank: usize) {
        let exp = |g: usize| if DM_MASKED[g] { PREFILL } else { alt_beat(g) };
        self.sweep = (0..NTAP)
            .map(|k| {
                let mut s = [[false; 9]; LANES];
                for l in 0..self.lanes {
                    let j = self.judge(k, l, &exp);
                    // DM_n is judged as a whole: every bit of the lane must have followed
                    s[l][8] = j.iter().all(|b| *b);
                }
                s
            })
            .collect();
        let mut t = self.taps[rank];
        for l in 0..self.lanes {
            let p: Vec<bool> = self.sweep.iter().map(|s| s[l][8]).collect();
            match longest_run(&p) {
                Some((lo, hi)) if hi - lo + 1 >= MIN_RUN => {
                    let c = (lo + hi) / 2;
                    t.wr[l][8] = c as u8;
                    self.report.wr_tap[rank][l][8] = c as u8;
                    self.report.wr_tap_win[rank][l][8] = Some((lo as u8, hi as u8));
                    self.log.push(format!("DDR4 CAL write DM_n deskew rank {rank} lane {l}: delay tap {c} (window {lo}..{hi})"));
                }
                w => self.set_fail(format!(
                    "WR-DM rank {rank} lane {l}: the masked beats keep the prefilled value at no run of {MIN_RUN} or more DM_n delay taps (0..{}); window {:?}",
                    NTAP - 1,
                    w
                )),
            }
        }
        self.taps[rank] = t;
        let tw = t.wr;
        let now = self.now();
        self.at(now + 1, 0, Act::WrTaps(rank as u8, tw));
        if self.fail.is_some() {
            return;
        }
        self.start_vref_sweep(rank, now + 8, false);
    }

    /// The VrefDQ sweep: training mode on, one write / read-back experiment per code, training mode off.
    fn start_vref_sweep(&mut self, rank: usize, start: u64, range2: bool) {
        let c = self.cfg.clone();
        self.reads = vec![None; 64];
        let n = c.n150();
        let base = c.mr6 & !0xff;
        let rg = (range2 as u32) << 6;
        let rd_off = (c.wl + 4 + c.twtr_l + 2) as u64;
        let pitch = n + rd_off + c.rl as u64 + 14;
        let mut t = start;
        self.cmd_rank(t, rank, Cmd::mrs(6, base | 1 << 7 | rg));
        t += n;
        // rows may be opened inside the training mode (4.13); the first value must be in place before the first write
        self.cmd_rank(t, rank, Cmd::act(0, 0, SCRATCH_ROW));
        let p0 = t + c.trcd as u64 + 8;
        let alt = burst(self.lanes, &alt_beat, &|_| false);
        for code in 0..51u64 {
            let pm = p0 + pitch * code;
            self.cmd_rank(pm, rank, Cmd::mrs(6, base | 1 << 7 | rg | code as u32));
            let p = pm + n;
            self.cmd_rank(p, rank, Cmd::wr(0, 0, 0, false));
            for (i, (d, m)) in alt.iter().enumerate() {
                self.at(p + c.wl as u64 - 4 + i as u64, 0, Act::WrData { clk: p + c.wl as u64 - 1 + i as u64, data: *d, mask: *m, rank: rank as u8 });
            }
            let rd = p + rd_off;
            self.cmd_rank(rd, rank, Cmd::rd(0, 0, 0, false));
            for i in 0..4 {
                self.at(rd, 0, Act::CaptureRank(rd + c.rl as u64 + i, rank as u8));
            }
            self.at(rd + c.rl as u64 + 8, 0, Act::EvalRead { k: code as u8, clk: rd + c.rl as u64 });
        }
        let te = p0 + pitch * 51 + 4;
        self.cmd_rank(te, rank, Cmd::pre(0, 0));
        let tx = te + c.trp as u64 + 4 + n;
        self.cmd_rank(tx, rank, Cmd::mrs(6, base));
        self.end_with_refresh(rank, tx + n + c.tmod as u64, Stage::Vref(rank as u8, range2));
    }

    fn eval_vref(&mut self, rank: usize, range2: bool) {
        let mut pass = vec![false; 51];
        let mut per_lane: Vec<Vec<bool>> = vec![vec![false; 51]; self.lanes];
        for code in 0..51 {
            let mut all = true;
            for l in 0..self.lanes {
                let j = self.judge(code, l, &alt_beat);
                let lane_ok = j.iter().all(|b| *b);
                per_lane[l][code] = lane_ok;
                all &= lane_ok;
            }
            pass[code] = all;
        }
        self.vref_codes[range2 as usize] = pass.clone();
        self.vref_lane = per_lane.clone();
        let run = longest_run(&pass);
        let rname = if range2 { "range 2 (45.00 % + 0.65 % x code)" } else { "range 1 (60.00 % + 0.65 % x code)" };
        let touches = |r: (usize, usize)| r.0 == 0 || r.1 == 50;
        let now = self.now();
        if !range2 && run.is_none_or(touches) {
            // the window is cut off by the end of range 1: range 2 reaches lower values
            self.log.push(format!("DDR4 CAL VrefDQ rank {rank}: range 1 window {run:?} reaches an end of the range, sweeping range 2 as well"));
            self.start_vref_sweep(rank, now + 8, true);
            return;
        }
        // the best window of the ranges swept: the longest not touching an end, else the longest
        let mut best: Option<(bool, usize, usize)> = None;
        for r2 in [false, true] {
            let p = &self.vref_codes[r2 as usize];
            if p.is_empty() {
                continue;
            }
            if let Some((lo, hi)) = longest_run(p) {
                let score = |lo: usize, hi: usize| (hi - lo) + if lo == 0 || hi == 50 { 0 } else { 1000 };
                if best.is_none_or(|b| score(lo, hi) > score(b.1, b.2)) {
                    best = Some((r2, lo, hi));
                }
            }
        }
        self.report.vref_pass[rank] = self.vref_codes[0].clone();
        let Some((r2, lo, hi)) = best.filter(|b| b.2 - b.1 + 1 >= 2) else {
            // some lane passes on its own: the common value of the rank is what is missing
            let lanes: Vec<String> = (0..self.lanes)
                .map(|l| {
                    let r = longest_run(&per_lane[l]);
                    format!("lane {l}: {r:?}")
                })
                .collect();
            let any_lane = (0..self.lanes).any(|l| longest_run(&per_lane[l]).is_some());
            let reason = if any_lane { "VREF-COMMON" } else { "VREF-RANGE" };
            self.set_fail(format!(
                "{reason} rank {rank}: no VrefDQ code of range 1 or 2 passes the write / read-back on every bit of every byte lane (a component's MR6 value is common to its rank); passing runs per lane in the last sweep: {}",
                lanes.join("; ")
            ));
            return;
        };
        let code = ((lo + hi) / 2) as u8;
        self.report.vref[rank] = Some((r2, code));
        self.report.vref_win[rank] = Some((lo as u8, hi as u8));
        let pct = crate_vref_pct(r2, code);
        self.log.push(format!(
            "DDR4 CAL VrefDQ rank {rank}: {} code {code} = {:.2} % of VDDQ (passing codes {lo}..{hi} = {:.2} % .. {:.2} %)",
            if r2 { "range 2" } else { "range 1" },
            pct as f64 / 100.0,
            crate_vref_pct(r2, lo as u8) as f64 / 100.0,
            crate_vref_pct(r2, hi as u8) as f64 / 100.0
        ));
        let _ = rname;
        self.start_vref_value(rank, now + 8, r2, code, Stage::WrDq2(rank as u8));
    }

    /// The verification with everything trained: a data-dependent burst written and read back.
    fn start_verify(&mut self, rank: usize, start: u64) {
        let c = self.cfg.clone();
        self.reads = vec![None; 64];
        let rd_off = (c.wl + 4 + c.twtr_l + 2) as u64;
        self.cmd_rank(start, rank, Cmd::act(0, 0, SCRATCH_ROW));
        let p = start + c.trcd as u64 + 8;
        let data = burst(self.lanes, &|g| VERIFY_BYTES[g], &|_| false);
        self.cmd_rank(p, rank, Cmd::wr(0, 0, 0, false));
        for (i, (d, m)) in data.iter().enumerate() {
            self.at(p + c.wl as u64 - 4 + i as u64, 0, Act::WrData { clk: p + c.wl as u64 - 1 + i as u64, data: *d, mask: *m, rank: rank as u8 });
        }
        let rd = p + rd_off;
        self.cmd_rank(rd, rank, Cmd::rd(0, 0, 0, false));
        for i in 0..4 {
            self.at(rd, 0, Act::CaptureRank(rd + c.rl as u64 + i, rank as u8));
        }
        self.at(rd + c.rl as u64 + 8, 0, Act::EvalRead { k: 0, clk: rd + c.rl as u64 });
        // the scrub: the scratch cells are zeroed (a write of X data is a violation itself), then the row is closed
        let ps = rd + c.rl as u64 + 14;
        let x = (0..4).map(|_| (Data::default(), 0u32)).collect::<Vec<_>>();
        self.cmd_rank(ps, rank, Cmd::wr(0, 0, 0, false));
        for (i, (d, m)) in x.iter().enumerate() {
            self.at(ps + c.wl as u64 - 4 + i as u64, 0, Act::WrData { clk: ps + c.wl as u64 - 1 + i as u64, data: *d, mask: *m, rank: rank as u8 });
        }
        let te = ps + c.wl as u64 + 4 + c.twr as u64 + 8;
        self.cmd_rank(te, rank, Cmd::pre(0, 0));
        self.end_with_refresh(rank, te + c.trp as u64 + 8, Stage::Verify(rank as u8));
    }

    fn eval_verify(&mut self, rank: usize) {
        let mut bad = Vec::new();
        for l in 0..self.lanes {
            let j = self.judge(0, l, &|g| VERIFY_BYTES[g]);
            for b in 0..8 {
                if !j[b] {
                    bad.push(format!("lane {l} bit {b}"));
                }
            }
        }
        if !bad.is_empty() {
            self.set_fail(format!("VERIFY rank {rank}: the verification pattern is not read back with the trained delays and VrefDQ at {}", bad.join(", ")));
            return;
        }
        self.report.rank_done[rank] = true;
        self.log.push(format!("DDR4 CAL rank {rank}: trained and verified"));
        let now = self.now();
        if rank + 1 < self.ranks {
            self.start_rd_dq(rank + 1, now + 8);
        } else {
            self.report.centre_done = true;
        }
    }

    /// An engine stage ended: evaluate it; returns the lanes' (write delay, capture shift) to use from now on.
    pub fn finish(&mut self, stage: Stage, wr: [u8; LANES], rd: [u8; LANES]) -> ([u8; LANES], [u8; LANES]) {
        let mut wr = wr;
        let now = self.now();
        match stage {
            Stage::Wl => {
                self.eval_wl();
                for (l, w) in wr.iter_mut().enumerate().take(self.lanes) {
                    *w = self.report.wr_n[l];
                }
            }
            Stage::Gate => self.eval_gate(),
            Stage::RdDq(r) => {
                if self.fail.is_none() {
                    self.eval_rd_dq(r as usize);
                }
            }
            Stage::WrDq(r) | Stage::WrDq2(r) => {
                if self.fail.is_some() {
                    return (wr, rd);
                }
                // the first call (the Vref value is in place) starts the sweep; the second (the sweep is over) evaluates it
                if self.sweep_pending(stage) {
                    self.eval_wr_dq(r as usize, matches!(stage, Stage::WrDq2(_)));
                } else {
                    self.mark_pending(stage);
                    self.start_wr_sweep(r as usize, now + 8, false);
                }
            }
            Stage::WrDm(r) => {
                if self.fail.is_none() {
                    self.eval_wr_dm(r as usize);
                }
            }
            Stage::Vref(r, r2) => {
                if self.fail.is_none() {
                    self.eval_vref(r as usize, r2);
                }
            }
            Stage::Verify(r) => {
                if self.fail.is_none() {
                    self.eval_verify(r as usize);
                }
            }
        }
        (wr, rd)
    }

    /// The `Finish` that ends a write DQ sweep: the first sweep of a rank (`WrDq`) or the one at the trained VrefDQ (`WrDq2`).
    fn sweep_stage(&self, rank: usize) -> Stage {
        if self.pending.contains(&Stage::WrDq2(rank as u8)) { Stage::WrDq2(rank as u8) } else { Stage::WrDq(rank as u8) }
    }

    fn sweep_pending(&self, s: Stage) -> bool {
        self.pending.contains(&s)
    }

    fn mark_pending(&mut self, s: Stage) {
        self.pending.push(s);
    }
}

fn crate_vref_pct(range2: bool, code: u8) -> u32 {
    (if range2 { 4500 } else { 6000 }) + 65 * code as u32
}
