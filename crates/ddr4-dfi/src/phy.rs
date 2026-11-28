// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI PHY model: DFI cycles in, DRAM pin waveform out (and read data back), for `ddr4::Device` components.
//!
//! Timing (docs/ref/dfi/README.md): a DFI cycle `n` is latched mid-cycle; its phase `p` is memory clock `g = R*n + p`. The
//! command of phase `p` reaches the DRAM pins at memory clock `g + tctrl_delay` (tctrl_delay = R), write data enabled at `g`
//! is on DQ at clock `g + R`, a read enable at `g` captures the beats of pin clock `g + R`, and the captured clock's data is
//! returned with `dfi_rddata_valid` at phase slot `g + 2R` (tphy_rdlat = 2R).
//!
//! The pin side is driven by four events per memory clock `m`: `Rise` (CK rising edge, DQS rises with it), `Q1` (a quarter
//! clock later: write beat 1 on DQ, read beat 0 captured), `Fall`, `Q3` (write beat 0 of clock m+1 on DQ, read beat 1
//! captured). Commands of clock `m+1` are placed on the pins at `Fall(m)` so the device samples them half a clock later
//! (tIS = tIH = tCK/2). DQS toggles with CK during a burst (tDQSS = 0), with a one clock preamble and a half clock postamble.
//! The same machine runs under Carcilator (`ddr4-mig-carc`, events from the shell's `ck` / `ck90`) and in the Rust tests
//! (`PinBench`).

use crate::dfi::{Cmd, CtlCycle, Data, DfiCfg, LANES, MAX_PH, PhyCycle, PhaseRsp};
use crate::status::Status;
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
    pub dq_oe: bool,
    /// DM_n per lane (true = high = not masked).
    pub dm_n: [bool; LANES],
    pub dqs: bool,
    pub dqs_oe: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    cmd: Option<Cmd>,
    wr: Option<(Data, u32)>,
    rd: bool,
    rdata: Data,
}

pub struct DfiPhy {
    cfg: DfiCfg,
    status: Status,
    slots: HashMap<u64, Slot>,
    /// Memory clock of the latest Rise (-1 before the first).
    m: i64,
    /// DFI cycles begun.
    n: u64,
    drive: PinDrive,
    /// Phase-slot index (memory clocks) of data read-back already queued: rsp of cycle -> phases.
    pending_rsp: HashMap<u64, [PhaseRsp; MAX_PH]>,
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
            drive: PinDrive {
                ck: false,
                cmd: Cmd::idle(false, false),
                dq: Bus::default(),
                dq_oe: false,
                dm_n: [true; LANES],
                dqs: false,
                dqs_oe: false,
            },
            pending_rsp: HashMap::new(),
            stats: PhyStats::default(),
        }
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

    fn slot(&mut self, clk: u64) -> &mut Slot {
        self.slots.entry(clk).or_default()
    }

    /// Start DFI cycle `n`: the PHY's signals during it (read data of the memory clocks of the previous cycle).
    /// Call at the DFI clock rising edge, after the `Rise` event of memory clock `R*n`.
    pub fn cycle_begin(&mut self) -> PhyCycle {
        let r = self.cfg.nph as u64;
        let mut out = PhyCycle::default();
        self.status.fill(&mut out);
        if let Some(ph) = self.pending_rsp.remove(&self.n) {
            out.ph = ph;
        }
        // data captured at pin clocks R(n-1)..R*n-1 returns in this cycle
        if self.n >= 1 {
            for p in 0..self.cfg.nph {
                let clk = r * (self.n - 1) + p as u64;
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
                let dclk = g + t.wr_path as u64 + t.tphy_wrdata as u64;
                self.slot(dclk).wr = Some((ph.wrdata, ph.wrdata_mask));
                self.stats.write_clocks += 1;
            }
            if ph.rddata_en {
                self.slot(g + t.tctrl_delay as u64).rd = true;
                self.stats.read_clocks += 1;
            }
        }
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
                self.drive.dqs_oe = oe;
                self.drive.dq_oe = oe;
                self.drive.dqs = d;
                if !oe {
                    self.drive.dm_n = [true; LANES];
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
                    if let Some(s) = self.slots.get_mut(&(m as u64))
                        && s.rd
                    {
                        capture(&mut s.rdata, bus, 0);
                    }
                }
            }
            Edge::Fall => {
                self.drive.ck = false;
                self.drive.dqs = false;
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
                if m >= 0
                    && let Some(s) = self.slots.get_mut(&(m as u64))
                    && s.rd
                {
                    capture(&mut s.rdata, bus, 1);
                }
            }
        }
        self.drive
    }

    fn set_dq(&mut self, d: &Data, mask: u32, beat: usize) {
        for l in 0..LANES {
            self.drive.dq.dq[l] = d.v[Data::idx(beat, l)];
            self.drive.dq.dq_x[l] = d.x[Data::idx(beat, l)];
            let masked = l < self.cfg.lanes && (mask >> Data::idx(beat, l)) & 1 == 1;
            self.drive.dm_n[l] = !masked;
        }
    }
}

fn capture(d: &mut Data, bus: &Bus, beat: usize) {
    for l in 0..LANES {
        d.v[Data::idx(beat, l)] = bus.dq[l];
        d.x[Data::idx(beat, l)] = bus.dq_x[l];
    }
}
