// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test bench pieces: a DFI script player (a controller stand-in that issues scripted commands with their data enables at the
//! DFI timing), the composed bench (`DfiPhy` + one `ddr4::Device` per byte lane, driven at pin level) and the fast bench
//! (`DfiMem`). Both run the same script and log the read data they return, which is what the differential test compares.

use crate::checker::DfiChecker;
use crate::dfi::{Cmd, CtlCycle, Data, DfiCfg, LANES, MAX_PH, PhyCycle};
use crate::fastmem::DfiMem;
use crate::params::DramParams;
use crate::phy::{Bus, DfiPhy, Edge, PinDrive};
use crate::rules::Violation;
use ddr4::{Bits, Config, Device, Options, PinsIn, Uninit};
use std::collections::{BTreeMap, BTreeSet};

/// A scripted controller action at a memory clock.
#[derive(Clone, Debug)]
pub enum Op {
    Cmd(Cmd),
    /// A WRITE command and the data of its clocks (`bl/2` of them) with the byte mask of every clock.
    Wr(Cmd, Vec<(Data, u32)>),
    Rd(Cmd),
}

/// A scripted DFI controller.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub ops: BTreeMap<u64, Op>,
    /// (memory clock, reset_n, cke) level changes.
    pub levels: Vec<(u64, bool, bool)>,
    /// Extra data enables placed directly (negative tests): clock -> data.
    pub wr_en: BTreeMap<u64, (Data, u32)>,
    pub rd_en: BTreeSet<u64>,
}

impl Script {
    pub fn levels_at(&self, clk: u64) -> (bool, bool) {
        let mut l = (false, false);
        for &(c, r, k) in &self.levels {
            if c <= clk {
                l = (r, k);
            }
        }
        l
    }

    /// The DDR4 power-up sequence (JESD79-4C 3.3.1) from clock 0: RESET_n low `reset_clks`, high, CKE low `cke_clks`, CKE high,
    /// tXPR, MR3 MR6 MR5 MR4 MR2 MR1 MR0, tMOD, ZQCL, tZQinit. Returns the first clock traffic may start.
    pub fn init(&mut self, p: &DramParams, reset_clks: u64, cke_clks: u64) -> u64 {
        self.levels.push((0, false, false));
        self.levels.push((reset_clks, true, false));
        let cke = reset_clks + cke_clks;
        self.levels.push((cke, true, true));
        let mut t = cke + p.txpr as u64 + 2;
        for mri in [3usize, 6, 5, 4, 2, 1, 0] {
            self.ops.insert(t, Op::Cmd(Cmd::mrs(mri as u32, p.mr[mri])));
            t += p.tmrd.max(8) as u64 + 2;
        }
        t += p.tmod.max(24) as u64 + 2;
        self.ops.insert(t, Op::Cmd(Cmd::zq(true)));
        t += p.tzqinit as u64 + 4;
        t.max(cke + p.tdllk as u64 + 4096)
    }
}

/// Plays a [`Script`] as DFI cycles.
pub struct Player {
    pub script: Script,
    cfg: DfiCfg,
    n: u64,
    wl: u64,
    rl: u64,
    pending_wr: BTreeMap<u64, (Data, u32)>,
    pending_rd: BTreeSet<u64>,
    /// dfi_init_start asserted from this DFI cycle on.
    pub init_start_at: u64,
}

impl Player {
    pub fn new(script: Script, cfg: DfiCfg) -> Player {
        let t = cfg.timing;
        let mut p = Player {
            script,
            cfg,
            n: 0,
            wl: t.tphy_wrlat as u64,
            rl: t.trddata_en as u64,
            pending_wr: BTreeMap::new(),
            pending_rd: BTreeSet::new(),
            init_start_at: 0,
        };
        let ops: Vec<(u64, Op)> = p.script.ops.iter().map(|(k, v)| (*k, v.clone())).collect();
        let bc = cfg.burst_clocks() as u64;
        for (g, op) in ops {
            match op {
                Op::Wr(_, data) => {
                    for (i, d) in data.into_iter().enumerate().take(bc as usize) {
                        p.pending_wr.insert(g + p.wl + i as u64, d);
                    }
                }
                Op::Rd(_) => {
                    for i in 0..bc {
                        p.pending_rd.insert(g + p.rl + i);
                    }
                }
                Op::Cmd(_) => {}
            }
        }
        for (k, v) in p.script.wr_en.clone() {
            p.pending_wr.insert(k, v);
        }
        for k in p.script.rd_en.clone() {
            p.pending_rd.insert(k);
        }
        p
    }

    /// The controller's signals of the next cycle (`_rsp` is what the PHY drove during the previous one).
    pub fn cycle(&mut self, _rsp: &PhyCycle) -> CtlCycle {
        let r = self.cfg.nph as u64;
        let mut c = CtlCycle::idle(false, false);
        c.init_start = self.n >= self.init_start_at;
        for p in 0..self.cfg.nph {
            let g = self.n * r + p as u64;
            let (reset_n, cke) = self.script.levels_at(g);
            let ph = &mut c.ph[p];
            ph.cmd = Cmd::idle(reset_n, cke);
            match self.script.ops.get(&g) {
                Some(Op::Cmd(cmd)) | Some(Op::Rd(cmd)) | Some(Op::Wr(cmd, _)) => {
                    ph.cmd = Cmd { reset_n, cke, ..*cmd };
                }
                None => {}
            }
            if let Some((d, m)) = self.pending_wr.remove(&g) {
                ph.wrdata_en = true;
                ph.wrdata_cs_n = false;
                ph.wrdata = d;
                ph.wrdata_mask = m;
            }
            if self.pending_rd.remove(&g) {
                ph.rddata_en = true;
                ph.rddata_cs_n = false;
            }
        }
        for p in self.cfg.nph..MAX_PH {
            c.ph[p] = c.ph[0];
            c.ph[p].cmd = Cmd::idle(c.ph[0].cmd.reset_n, c.ph[0].cmd.cke);
            c.ph[p].wrdata_en = false;
            c.ph[p].rddata_en = false;
        }
        self.n += 1;
        c
    }
}

/// What one bench run produced.
#[derive(Debug, Default)]
pub struct RunLog {
    /// (absolute phase slot, data) of every `dfi_rddata_valid`.
    pub reads: Vec<(u64, Data)>,
    pub dfi_violations: Vec<Violation>,
    pub device_violations: Vec<String>,
    pub init_complete_cycle: Option<u64>,
}

pub fn device_config(p: &DramParams, reset_ps: u64, cke_ps: u64) -> Config {
    let mut o = Options::fast_init(reset_ps, cke_ps);
    o.uninit = Uninit::Zero;
    Config::with_options(p.width, p.density, &p.grade, p.tck_ps, o).expect("device config")
}

/// The composed path: DFI PHY driving one DDR4 component per byte lane at pin level.
pub struct PinBench {
    pub phy: DfiPhy,
    pub devs: Vec<Device>,
    pub chk: DfiChecker,
    tck: u64,
    bus: Bus,
    pub log: RunLog,
}

impl PinBench {
    pub fn new(cfg: DfiCfg, p: &DramParams, reset_ps: u64, cke_ps: u64) -> PinBench {
        let dc = device_config(p, reset_ps, cke_ps);
        let mut devs: Vec<Device> = (0..cfg.lanes).map(|_| Device::new(dc.clone())).collect();
        for d in &mut devs {
            ddr4::features::install(d);
        }
        PinBench {
            phy: DfiPhy::new(cfg),
            devs,
            chk: DfiChecker::new(cfg),
            tck: p.tck_ps as u64,
            bus: Bus::default(),
            log: RunLog::default(),
        }
    }

    #[allow(clippy::field_reassign_with_default)]
    fn eval(&mut self, t: u64) {
        let d: PinDrive = self.phy.pins();
        for (l, dev) in self.devs.iter_mut().enumerate() {
            let c = d.cmd;
            let mut pi = PinsIn::default();
            pi.ck_t = Bits::bit(d.ck);
            pi.ck_c = Bits::bit(!d.ck);
            pi.cke = Bits::bit(c.cke);
            pi.cs_n = Bits::bit(c.cs_n);
            pi.act_n = Bits::bit(c.act_n);
            pi.a = Bits::known(c.address & 0x3ffff);
            pi.bg = Bits::known(c.bg as u32 & 3);
            pi.ba = Bits::known(c.ba as u32 & 3);
            pi.c = Bits::known(0);
            pi.par = Bits::known(0);
            pi.odt = Bits::bit(c.odt);
            pi.reset_n = Bits::bit(c.reset_n);
            pi.ten = Bits::known(0);
            if d.dq_oe {
                pi.dq = Bits::new(d.dq.dq[l] as u32, d.dq.dq_x[l] as u32);
                pi.dm_n = Bits::bit(d.dm_n[l]);
                pi.dqs_t = Bits::bit(d.dqs);
                pi.dqs_c = Bits::bit(!d.dqs);
            } else {
                pi.dq = Bits::x(8);
                pi.dm_n = Bits::x(1);
                pi.dqs_t = Bits::x(1);
                pi.dqs_c = Bits::x(1);
            }
            let o = dev.eval(t, &pi);
            let oe = o.dq_oe & 0xff;
            self.bus.dq[l] = (o.dq.val & 0xff) as u8;
            self.bus.dq_x[l] = (((o.dq.unk & 0xff) | (!oe & 0xff)) & 0xff) as u8;
        }
    }

    /// Run `cycles` DFI cycles with the controller `player`.
    pub fn run(&mut self, cycles: u64, player: &mut Player) {
        self.run_with(cycles, &mut |_, rsp| player.cycle(rsp));
    }

    /// Run `cycles` DFI cycles; `ctl(n, rsp)` gives the controller's signals of cycle `n` (`rsp` is the PHY's signals of the
    /// same cycle: a registered controller hands the previous one to its logic).
    pub fn run_with(&mut self, cycles: u64, ctl: &mut dyn FnMut(u64, &PhyCycle) -> CtlCycle) {
        let r = self.phy.cfg().nph as u64;
        let tck = self.tck;
        for n in 0..cycles {
            for p in 0..r {
                let m = n * r + p;
                let t0 = m * tck;
                self.phy.edge(Edge::Rise, &self.bus);
                self.eval(t0);
                if p == 0 {
                    let rsp = self.phy.cycle_begin();
                    let ctl = ctl(n, &rsp);
                    self.log.dfi_violations.extend(self.chk.check(&ctl, &rsp));
                    for q in 0..self.phy.cfg().nph {
                        if rsp.ph[q].rddata_valid {
                            self.log.reads.push((n * r + q as u64, rsp.ph[q].rddata));
                        }
                    }
                    if rsp.init_complete && self.log.init_complete_cycle.is_none() {
                        self.log.init_complete_cycle = Some(n);
                    }
                    self.phy.latch(&ctl);
                }
                self.phy.edge(Edge::Q1, &self.bus);
                self.eval(t0 + tck / 4);
                self.phy.edge(Edge::Fall, &self.bus);
                self.eval(t0 + tck / 2);
                self.phy.edge(Edge::Q3, &self.bus);
                self.eval(t0 + 3 * tck / 4);
            }
        }
        for (i, d) in self.devs.iter_mut().enumerate() {
            for v in d.take_violations() {
                self.log.device_violations.push(format!("lane {i}: {v}"));
            }
        }
    }
}

/// The fast path: `DfiMem`.
pub struct FastBench {
    pub mem: DfiMem,
    pub chk: DfiChecker,
    pub log: RunLog,
}

impl FastBench {
    pub fn new(cfg: DfiCfg, uninit: Uninit) -> FastBench {
        FastBench {
            mem: DfiMem::new(cfg, uninit),
            chk: DfiChecker::new(cfg),
            log: RunLog::default(),
        }
    }

    pub fn run(&mut self, cycles: u64, cfg: &DfiCfg, player: &mut Player) {
        self.run_with(cycles, cfg, &mut |_, rsp| player.cycle(rsp));
    }

    pub fn run_with(&mut self, cycles: u64, cfg: &DfiCfg, ctl: &mut dyn FnMut(u64, &PhyCycle) -> CtlCycle) {
        let r = cfg.nph as u64;
        for n in 0..cycles {
            let rsp = self.mem.cycle_begin();
            let ctl = ctl(n, &rsp);
            self.log.dfi_violations.extend(self.chk.check(&ctl, &rsp));
            for q in 0..cfg.nph {
                if rsp.ph[q].rddata_valid {
                    self.log.reads.push((n * r + q as u64, rsp.ph[q].rddata));
                }
            }
            if rsp.init_complete && self.log.init_complete_cycle.is_none() {
                self.log.init_complete_cycle = Some(n);
            }
            self.mem.latch(&ctl);
        }
    }
}

/// Bytes of lane `l` (beat `b`) of a data word.
pub fn lane_byte(d: &Data, b: usize, l: usize) -> u8 {
    debug_assert!(l < LANES);
    d.v[Data::idx(b, l)]
}
