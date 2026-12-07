// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test bench pieces: a DFI script player (a controller stand-in that issues scripted commands with their data enables at the
//! DFI timing), the composed bench (`DfiPhy` + one `ddr4::Device` per byte lane, driven at pin level) and the fast bench
//! (`DfiMem`). Both run the same script and log the read data they return, which is what the differential test compares.

use crate::checker::DfiChecker;
use crate::dfi::{Cmd, CtlCycle, Data, DfiCfg, LANES, MAX_PH, PhyCycle};
use crate::fastmem::DfiMem;
use crate::params::DramParams;
use crate::phy::{Bus, DfiPhy, Edge, PinDrive, WBITS};
use crate::train::TrainCfg;
use crate::rules::Violation;
use ddr4::{Bits, Config, Device, EyeCfg, Options, PinsIn, Uninit};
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
    /// Pending data enables with the rank mask of their command (`Cmd::cs`).
    pending_wr: BTreeMap<u64, (Data, u32, u8)>,
    pending_rd: BTreeMap<u64, u8>,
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
            pending_rd: BTreeMap::new(),
            init_start_at: 0,
        };
        let ops: Vec<(u64, Op)> = p.script.ops.iter().map(|(k, v)| (*k, v.clone())).collect();
        let bc = cfg.burst_clocks() as u64;
        for (g, op) in ops {
            match op {
                Op::Wr(cmd, data) => {
                    for (i, d) in data.into_iter().enumerate().take(bc as usize) {
                        p.pending_wr.insert(g + p.wl + i as u64, (d.0, d.1, cmd.cs));
                    }
                }
                Op::Rd(cmd) => {
                    for i in 0..bc {
                        p.pending_rd.insert(g + p.rl + i, cmd.cs);
                    }
                }
                Op::Cmd(_) => {}
            }
        }
        for (k, v) in p.script.wr_en.clone() {
            p.pending_wr.insert(k, (v.0, v.1, 1));
        }
        for k in p.script.rd_en.clone() {
            p.pending_rd.insert(k, 1);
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
            if let Some((d, m, cs)) = self.pending_wr.remove(&g) {
                ph.wrdata_en = true;
                ph.wrdata_cs = cs;
                ph.wrdata = d;
                ph.wrdata_mask = m;
            }
            if let Some(cs) = self.pending_rd.remove(&g) {
                ph.rddata_en = true;
                ph.rddata_cs = cs;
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
    /// `RANK_BUS`: two ranks, or a rank and the PHY, driving the DQS / DQ nets at once (multi-rank benches).
    pub bus_conflicts: Vec<String>,
    /// Evaluations in which rank r's DQ termination (lane 0) was RTT_NOM (60 ohm) / RTT_WR (120 ohm) / RTT_PARK-like other value.
    pub rtt_nom_seen: Vec<u64>,
    pub rtt_wr_seen: Vec<u64>,
    /// With `trace_rtt`: (time ps, rank 0..n DQ termination of lane 0) at every change, and (time ps, "cmd rank") of every command on the pins.
    pub rtt_trace: Vec<(u64, Vec<u16>)>,
    pub cmd_trace: Vec<(u64, String)>,
}

pub fn device_config(p: &DramParams, reset_ps: u64, cke_ps: u64) -> Config {
    let mut o = Options::fast_init(reset_ps, cke_ps);
    o.uninit = Uninit::Zero;
    Config::with_options(p.width, p.density, &p.grade, p.tck_ps, o).expect("device config")
}

/// The board between the PHY and the components of a [`PinBench`] (picoseconds; all zero = an ideal board with no flight time):
/// per byte lane the delay of CK and the command / address bus to the component (the fly-by topology: the clock reaches the far
/// components later; DQS is routed point to point and is not delayed) and the delay of the component's read data
/// (DQ trails DQS by tDQSQ, plus the flight back to the PHY). Per bit: `wr_bit_sk` is how much later DQ0..DQ7 and DM_n (index 8) of a lane reach
/// the component than its DQS (the write path), `rd_bit_sk` how much later DQ0..DQ7 reach the PHY than the lane's `rd_sk` (the read path).
#[derive(Clone, Debug, Default)]
pub struct Board {
    pub ck_sk: Vec<u64>,
    pub rd_sk: Vec<u64>,
    pub wr_bit_sk: Vec<[u64; WBITS]>,
    pub rd_bit_sk: Vec<[u64; 8]>,
    /// Lanes whose DQ pins are not connected (read as X).
    pub open_dq: u16,
    /// Per lane: DQ bits that read as a constant 0 at the PHY whatever the component drives (a broken trace: no delay passes them).
    pub rd_stuck: Vec<u8>,
}

impl Board {
    pub fn is_zero(&self) -> bool {
        self.ck_sk.iter().chain(self.rd_sk.iter()).all(|x| *x == 0)
            && self.wr_bit_sk.iter().all(|l| l.iter().all(|x| *x == 0))
            && self.rd_bit_sk.iter().all(|l| l.iter().all(|x| *x == 0))
            && self.open_dq == 0
            && self.rd_stuck.iter().all(|x| *x == 0)
    }
    /// The board of tb_ddr4.sv / tb_mig_native.sv: clock skew `base + step * lane`, read data `rd_base + rd_step * lane` late.
    pub fn flyby(lanes: usize, base: u64, step: u64, rd_base: u64, rd_step: u64) -> Board {
        Board {
            ck_sk: (0..lanes as u64).map(|l| base + step * l).collect(),
            rd_sk: (0..lanes as u64).map(|l| rd_base + rd_step * l).collect(),
            wr_bit_sk: vec![[0; WBITS]; lanes],
            rd_bit_sk: vec![[0; 8]; lanes],
            open_dq: 0,
            rd_stuck: vec![0; lanes],
        }
    }
    /// The same board with a per bit skew pattern: DQ `b` of lane `l` reaches the component `wr(l, b)` ps later than DQS (DM_n: b = 8) and
    /// reaches the PHY `rd(l, b)` ps later than the lane's read data.
    pub fn with_bit_skew(mut self, wr: impl Fn(usize, usize) -> u64, rd: impl Fn(usize, usize) -> u64) -> Board {
        let lanes = self.ck_sk.len().max(self.rd_sk.len());
        self.wr_bit_sk = (0..lanes).map(|l| std::array::from_fn(|b| wr(l, b))).collect();
        self.rd_bit_sk = (0..lanes).map(|l| std::array::from_fn(|b| rd(l, b))).collect();
        self
    }
}

/// The outputs of a component at one time, as far as the bus needs them.
#[derive(Clone, Copy, Debug, Default)]
struct OutSample {
    oe: u8,
    val: u8,
    unk: u8,
    /// The component drives DQS (a read burst: the per bit data window applies; write leveling feedback is a level on DQ with DQS an input).
    strobe: bool,
}

/// The composed path: DFI PHY driving one DDR4 component per byte lane at pin level.
pub struct PinBench {
    pub phy: DfiPhy,
    pub devs: Vec<Device>,
    pub chk: DfiChecker,
    pub board: Board,
    hist: Vec<(u64, PinDrive)>,
    sched: Vec<std::collections::BTreeSet<u64>>,
    out_hist: Vec<Vec<(u64, OutSample)>>,
    tck: u64,
    lanes: usize,
    hold_until: Vec<u64>,
    hold_phy: u64,
    bus: Bus,
    pub log: RunLog,
    /// Record the termination / command traces in `log` (debug).
    pub trace_rtt: bool,
}

impl PinBench {
    pub fn new(cfg: DfiCfg, p: &DramParams, reset_ps: u64, cke_ps: u64) -> PinBench {
        let dc = device_config(p, reset_ps, cke_ps);
        // rank-major: devs[rank * lanes + lane]
        let mut devs: Vec<Device> = (0..cfg.lanes * cfg.ranks).map(|_| Device::new(dc.clone())).collect();
        for d in &mut devs {
            ddr4::features::install(d);
        }
        PinBench {
            phy: DfiPhy::new(cfg),
            devs,
            chk: DfiChecker::new(cfg),
            board: Board::default(),
            hist: Vec::new(),
            sched: vec![Default::default(); cfg.lanes * cfg.ranks],
            out_hist: vec![Vec::new(); cfg.lanes * cfg.ranks],
            tck: p.tck_ps as u64,
            lanes: cfg.lanes,
            hold_until: vec![0; cfg.ranks],
            hold_phy: 0,
            trace_rtt: false,
            bus: Bus::default(),
            log: RunLog {
                rtt_nom_seen: vec![0; cfg.ranks],
                rtt_wr_seen: vec![0; cfg.ranks],
                ..RunLog::default()
            },
        }
    }

    /// A bench whose PHY trains (the leveling enables start [`crate::train`]'s engine).
    pub fn with_training(cfg: DfiCfg, p: &DramParams, tcfg: TrainCfg, reset_ps: u64, cke_ps: u64) -> PinBench {
        let mut b = PinBench::new(cfg, p, reset_ps, cke_ps);
        b.phy = DfiPhy::with_training(cfg, tcfg);
        b
    }

    /// Install a board (single rank). Components see CK and the command bus `ck_sk` late; the PHY sees read data `rd_sk` late.
    pub fn set_board(&mut self, b: Board) {
        self.board = b;
    }

    fn settle_to(&mut self, t: u64) {
        if self.skewed() {
            self.settle(t);
        }
    }

    fn drive_at(&self, t: u64) -> PinDrive {
        match self.hist.partition_point(|e| e.0 <= t) {
            0 => self.hist.first().map(|e| e.1).unwrap_or_else(|| self.phy.pins()),
            i => self.hist[i - 1].1,
        }
    }

    /// Is the board / PHY path with flight times, per bit delays and per rank history in use (a board with skew, or a training PHY)?
    fn skewed(&self) -> bool {
        !self.board.is_zero() || self.phy.trainer().is_some()
    }

    /// Install the DQ data eye (`ddr4::eye`) of every component: `f(rank, lane)`.
    pub fn set_eye(&mut self, f: impl Fn(usize, usize) -> EyeCfg) {
        let lanes = self.lanes;
        for (di, d) in self.devs.iter_mut().enumerate() {
            d.set_eye(f(di / lanes, di % lanes)).expect("eye configuration");
        }
    }

    /// The delay (ps) of every write bit of lane `l` between the PHY's waveform and the component: board flight plus the PHY's delay line.
    fn wr_delays(&self, l: usize) -> [u64; WBITS] {
        let d = self.phy.pins();
        let sk = self.board.wr_bit_sk.get(l).copied().unwrap_or([0; WBITS]);
        std::array::from_fn(|b| sk[b] + if d.bit_wr { d.wr_dly_ps[l][b] as u64 } else { 0 })
    }

    /// One component evaluated at time `t` with CK / command pins from `ca`, DQS from `dq` and DQ bit `b` from the PHY's drive `delay[b]` earlier.
    #[allow(clippy::field_reassign_with_default)]
    #[allow(clippy::needless_range_loop)]
    fn eval_one(&mut self, di: usize, t: u64, ca: &PinDrive, dq: &PinDrive, bits: &[PinDrive; WBITS], bit_wr: bool) -> OutSample {
        let (l, rk) = (di % self.lanes, di / self.lanes);
        let c = ca.cmd;
        let mut pi = PinsIn::default();
        pi.ck_t = Bits::bit(ca.ck);
        pi.ck_c = Bits::bit(!ca.ck);
        pi.cke = Bits::bit(c.cke);
        pi.cs_n = Bits::bit((c.cs >> rk) & 1 == 0);
        pi.act_n = Bits::bit(c.act_n);
        pi.a = Bits::known(c.address & 0x3ffff);
        pi.bg = Bits::known(c.bg as u32 & 3);
        pi.ba = Bits::known(c.ba as u32 & 3);
        pi.c = Bits::known(0);
        pi.par = Bits::known(0);
        pi.odt = Bits::bit((c.odt >> rk) & 1 == 1);
        pi.reset_n = Bits::bit(c.reset_n);
        pi.ten = Bits::known(0);
        // DQ and DM_n bit by bit: each from the waveform `delay` ago
        let mut v = 0u32;
        let mut u = 0u32;
        for b in 0..8 {
            let src = &bits[b];
            let (oe, val, x) = if bit_wr {
                (src.dq_oe_e[l], src.dq_e.dq[l], src.dq_e.dq_x[l])
            } else {
                (src.dq_oe[l], src.dq.dq[l], src.dq.dq_x[l])
            };
            if oe {
                v |= (((val >> b) & 1) as u32) << b;
                u |= (((x >> b) & 1) as u32) << b;
            } else {
                u |= 1 << b;
            }
        }
        pi.dq = Bits::new(v, u);
        let src = &bits[8];
        let (oe, dm) = if bit_wr { (src.dq_oe_e[l], src.dm_n_e[l]) } else { (src.dq_oe[l], src.dm_n[l]) };
        pi.dm_n = if oe { Bits::bit(dm) } else { Bits::x(1) };
        if dq.dqs_oe[l] {
            pi.dqs_t = Bits::bit(dq.dqs[l]);
            pi.dqs_c = Bits::bit(!dq.dqs[l]);
        } else {
            pi.dqs_t = Bits::x(1);
            pi.dqs_c = Bits::x(1);
        }
        let o = self.devs[di].eval(t, &pi);
        OutSample { oe: (o.dq_oe & 0xff) as u8, val: (o.dq.val & 0xff) as u8, unk: (o.dq.unk & 0xff) as u8, strobe: o.dqs_oe & 1 != 0 }
    }

    /// The evaluation of an event on a board with flight times and per bit delays: a component's DQS changes at the event's time, DQ bit `b` `wr_delays` later
    /// and CK and the command bus `ck_sk` later, so it is evaluated at all these times; the read data reaches the PHY `rd_sk` (+ per bit) late.
    fn eval_skewed(&mut self, t: u64) {
        let d = self.phy.pins();
        self.hist.push((t, d));
        if self.hist.len() > 1024 {
            self.hist.drain(..512);
        }
        for l in 0..self.lanes {
            let sk = self.board.ck_sk.get(l).copied().unwrap_or(0);
            let dl = self.wr_delays(l);
            for rk in 0..self.devs.len() / self.lanes {
                let di = rk * self.lanes + l;
                self.sched[di].insert(t);
                if sk > 0 {
                    self.sched[di].insert(t + sk);
                }
                for x in dl {
                    if x > 0 {
                        self.sched[di].insert(t + x);
                    }
                }
            }
        }
        self.settle(t + 1);
    }

    /// Evaluate every component up to (not including) time `t` and refresh the bus the PHY sees at `t`.
    #[allow(clippy::needless_range_loop)]
    fn settle(&mut self, t: u64) {
        let nr = self.devs.len() / self.lanes;
        for l in 0..self.lanes {
            let sk = self.board.ck_sk.get(l).copied().unwrap_or(0);
            let dl = self.wr_delays(l);
            let bit_wr = self.phy.pins().bit_wr;
            for rk in 0..nr {
                let di = rk * self.lanes + l;
                while let Some(&tt) = self.sched[di].iter().next() {
                    if tt >= t {
                        break;
                    }
                    self.sched[di].remove(&tt);
                    let ca = self.drive_at(tt.saturating_sub(sk));
                    let dq = self.drive_at(tt);
                    let bits: [PinDrive; WBITS] = std::array::from_fn(|b| self.drive_at(tt.saturating_sub(dl[b])));
                    let o = self.eval_one(di, tt, &ca, &dq, &bits, bit_wr);
                    self.out_hist[di].push((tt, o));
                    if self.out_hist[di].len() > 256 {
                        self.out_hist[di].drain(..128);
                    }
                }
            }
        }
        let t = t.saturating_sub(1);
        let phy_pins = self.phy.pins();
        let half = (self.tck / 2) as i64;
        for l in 0..self.lanes.min(LANES) {
            let flight = self.board.rd_sk.get(l).copied().unwrap_or(0);
            let bsk = self.board.rd_bit_sk.get(l).copied().unwrap_or([0; 8]);
            let ck = self.board.ck_sk.get(l).copied().unwrap_or(0) as i64;
            let (mut val, mut unk, mut driven) = (0u8, 0u8, 0u8);
            for b in 0..8usize {
                let want = t.saturating_sub(flight + bsk[b] + phy_pins.rd_dly_ps[l][b] as u64);
                for rk in 0..nr {
                    let di = rk * self.lanes + l;
                    let h = &self.out_hist[di];
                    let o = match h.partition_point(|e| e.0 <= want) {
                        0 => OutSample::default(),
                        i => h[i - 1].1,
                    };
                    if (o.oe >> b) & 1 == 0 {
                        continue;
                    }
                    let mut x = (o.unk >> b) & 1;
                    // the per bit read window of the component's eye: unknown outside [tDQSQ, tQH] of the beat
                    if let Some(e) = self.devs[di].eye().filter(|_| o.strobe) {
                        // the CK edges reach the component at m * tCK + ck_sk (rising) and m * tCK + tCK / 2 + ck_sk (falling): the age is the time since the edge
                        let ph = (want as i64 - ck).rem_euclid(self.tck as i64);
                        let age = if ph >= half { ph - half } else { ph };
                        if !e.read_bit_valid(b, age, half) {
                            x = 1;
                        }
                    }
                    let v = (o.val >> b) & 1;
                    if (driven >> b) & 1 == 1 && (((val >> b) & 1) != v || ((unk >> b) & 1) != x) {
                        x = 1;
                    }
                    val = (val & !(1 << b)) | (v << b);
                    unk = (unk & !(1 << b)) | (x << b);
                    driven |= 1 << b;
                }
            }
            self.bus.dq[l] = val & driven & !unk;
            self.bus.dq_x[l] = unk | !driven;
            if (self.board.open_dq >> l) & 1 == 1 {
                self.bus.dq[l] = 0;
                self.bus.dq_x[l] = 0xff;
            }
            let stuck = self.board.rd_stuck.get(l).copied().unwrap_or(0);
            self.bus.dq[l] &= !stuck;
            self.bus.dq_x[l] &= !stuck;
        }
    }

    #[allow(clippy::field_reassign_with_default)]
    fn rtt_nom_n(&self) -> usize {
        self.devs.len() / self.lanes
    }

    #[allow(clippy::field_reassign_with_default)]
    fn eval(&mut self, t: u64) {
        if self.skewed() {
            return self.eval_skewed(t);
        }
        let d: PinDrive = self.phy.pins();
        let lanes = self.lanes;
        // the shared data nets: per lane the bits driven by the ranks (two ranks driving different values read as X)
        let mut val = [0u8; LANES];
        let mut unk = [0u8; LANES];
        let mut driven = [0u8; LANES];
        let mut rank_drv = vec![false; self.rtt_nom_n()];
        let mut rtt0 = vec![0u16; self.rtt_nom_n()];
        for (di, dev) in self.devs.iter_mut().enumerate() {
            let (rk, l) = (di / lanes, di % lanes);
            let c = d.cmd;
            let mut pi = PinsIn::default();
            pi.ck_t = Bits::bit(d.ck);
            pi.ck_c = Bits::bit(!d.ck);
            pi.cke = Bits::bit(c.cke);
            pi.cs_n = Bits::bit((c.cs >> rk) & 1 == 0);
            pi.act_n = Bits::bit(c.act_n);
            pi.a = Bits::known(c.address & 0x3ffff);
            pi.bg = Bits::known(c.bg as u32 & 3);
            pi.ba = Bits::known(c.ba as u32 & 3);
            pi.c = Bits::known(0);
            pi.par = Bits::known(0);
            pi.odt = Bits::bit((c.odt >> rk) & 1 == 1);
            pi.reset_n = Bits::bit(c.reset_n);
            pi.ten = Bits::known(0);
            if d.dq_oe[l] {
                pi.dq = Bits::new(d.dq.dq[l] as u32, d.dq.dq_x[l] as u32);
                pi.dm_n = Bits::bit(d.dm_n[l]);
            } else {
                pi.dq = Bits::x(8);
                pi.dm_n = Bits::x(1);
            }
            if d.dqs_oe[l] {
                pi.dqs_t = Bits::bit(d.dqs[l]);
                pi.dqs_c = Bits::bit(!d.dqs[l]);
            } else {
                pi.dqs_t = Bits::x(1);
                pi.dqs_c = Bits::x(1);
            }
            let o = dev.eval(t, &pi);
            if o.dq_oe & 0xff != 0 || o.dqs_oe & 1 != 0 {
                rank_drv[rk] = true;
            }
            if l == 0 {
                rtt0[rk] = o.rtt_dq[0];
                match o.rtt_dq[0] {
                    60 => self.log.rtt_nom_seen[rk] += 1,
                    120 => self.log.rtt_wr_seen[rk] += 1,
                    _ => {}
                }
            }
            let oe = (o.dq_oe & 0xff) as u8;
            let (v, u) = ((o.dq.val & 0xff) as u8, (o.dq.unk & 0xff) as u8);
            // bits this rank drives and the first drivers' value; a second driver with another value or an X makes the bit X
            let both = driven[l] & oe;
            unk[l] |= (u & oe) | (both & (val[l] ^ v));
            val[l] = (val[l] & !oe) | (v & oe);
            driven[l] |= oe;
        }
        if self.trace_rtt {
            let cur: Vec<u16> = (0..rank_drv.len()).map(|r| rtt0[r]).collect();
            if self.log.rtt_trace.last().is_none_or(|x| x.1 != cur) {
                self.log.rtt_trace.push((t, cur));
            }
            if d.cmd.cs != 0 && t.is_multiple_of(self.tck) {
                self.log.cmd_trace.push((t, format!("{:?} cs {:#x} odt {:#x}", d.cmd.decode(), d.cmd.cs, d.cmd.odt)));
            }
        }
        // a rank keeps driving DQS through its read postamble (tRPST = 0.5 tCK) after the data: held for half a clock
        for (r, drv) in rank_drv.iter_mut().enumerate() {
            if *drv {
                self.hold_until[r] = t + self.tck / 2;
            } else if t < self.hold_until[r] {
                *drv = true;
            }
        }
        let phy_drives = d.dqs_oe.iter().any(|b| *b);
        if phy_drives {
            self.hold_phy = t + self.tck / 2;
        }
        let drivers = rank_drv.iter().filter(|b| **b).count() + usize::from(phy_drives || t < self.hold_phy);
        if drivers > 1 {
            self.log.bus_conflicts.push(format!("RANK_BUS violated at {t} ps: ranks {rank_drv:?} and the PHY ({phy_drives}) drive the data nets"));
        }
        for l in 0..lanes.min(LANES) {
            self.bus.dq[l] = val[l];
            self.bus.dq_x[l] = unk[l] | !driven[l];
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
                self.settle_to(t0);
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
                self.settle_to(t0 + tck / 4);
                self.phy.edge(Edge::Q1, &self.bus);
                self.eval(t0 + tck / 4);
                self.settle_to(t0 + tck / 2);
                self.phy.edge(Edge::Fall, &self.bus);
                self.eval(t0 + tck / 2);
                self.settle_to(t0 + 3 * tck / 4);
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
