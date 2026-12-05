// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The cited-rule checker: watches the pins (with the controller's and the target's output enables) and reports violations of
//! the rules of `rules.rs` at the simulation time (ps) they are detected. Limits come from `timing.rs` (generated tables).

use crate::generated::Grade;
use crate::proto::*;
use crate::rules::{Rule, Violation};
use crate::timing::Timing;
use crate::Ps;

/// One observation of the pins. `io` and `ds` are the resolved levels; `c_oe` / `t_oe` say who drives which IO lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub t: Ps,
    pub cs_n: bool,
    pub ck: bool,
    pub io: u8,
    pub c_oe: u8,
    pub t_oe: u8,
    pub ds: bool,
    pub c_ds_oe: bool,
    pub t_ds_oe: bool,
}

impl Sample {
    pub fn idle(t: Ps) -> Sample {
        Sample { t, cs_n: true, ck: false, io: 0, c_oe: 0, t_oe: 0, ds: false, c_ds_oe: false, t_ds_oe: false }
    }
}

#[derive(Clone, Debug)]
pub struct CheckerCfg {
    pub grade: Grade,
    pub proto: ProtoCfg,
    /// Mode the device boots in (Enter default protocol mode returns here).
    pub boot_mode: Mode,
    pub x4: bool,
    /// Decode the command stream (protocol rules XSPI-P*); the timing tests switch it off.
    pub decode: bool,
}

impl CheckerCfg {
    pub fn new(grade: Grade, mode: Mode) -> CheckerCfg {
        CheckerCfg { grade, proto: ProtoCfg::new(mode), boot_mode: Mode::S1, x4: false, decode: true }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ph {
    Cmd,
    Ext,
    Mod,
    Done,
}

pub struct Checker {
    cfg: CheckerCfg,
    tm: Timing,
    v: Vec<Violation>,
    prev: Option<Sample>,
    // clock
    last_rise: Option<Ps>,
    last_fall: Option<Ps>,
    prev_rise: Option<Ps>,
    cs_fall_t: Option<Ps>,
    cs_rise_t: Option<Ps>,
    ck_fall_any: Option<Ps>,
    first_rise_seen: bool,
    // controller IO timing
    last_ctl_io_change: Option<Ps>,
    hold_edge: Option<Ps>,
    // target outputs
    ds_rise: Option<Ps>,
    ds_fall: Option<Ps>,
    ds_fall_toggled: bool,
    ds_low_since: Option<Ps>,
    ds_prev_rise: Option<Ps>,
    last_ds_edge: Option<Ps>,
    pending_io: Option<Ps>,
    s6_flagged: bool,
    // decode
    ph: Ph,
    plan: Option<Plan>,
    cmd: u8,
    bytes: Vec<u8>,
    nmod: usize,
    data_n: usize,
    acc: u8,
    nbits: u32,
    edges: u32,
    wel: bool,
    p2: Option<P2Cmd>,
    ignore: bool,
    data: Vec<u8>,
    p2_seq: u8,
}

impl Checker {
    pub fn new(cfg: CheckerCfg) -> Checker {
        let tm = Timing::new(cfg.grade);
        Checker {
            cfg,
            tm,
            v: vec![],
            prev: None,
            last_rise: None,
            last_fall: None,
            prev_rise: None,
            cs_fall_t: None,
            cs_rise_t: None,
            ck_fall_any: None,
            first_rise_seen: false,
            last_ctl_io_change: None,
            hold_edge: None,
            ds_rise: None,
            ds_fall: None,
            ds_fall_toggled: false,
            ds_low_since: None,
            ds_prev_rise: None,
            last_ds_edge: None,
            pending_io: None,
            s6_flagged: false,
            ph: Ph::Done,
            plan: None,
            cmd: 0,
            bytes: vec![],
            nmod: 0,
            data_n: 0,
            acc: 0,
            nbits: 0,
            edges: 0,
            wel: false,
            p2: None,
            ignore: false,
            data: vec![],
            p2_seq: 0,
        }
    }

    pub fn violations(&self) -> &[Violation] {
        &self.v
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.v)
    }
    pub fn mode(&self) -> Mode {
        self.cfg.proto.mode
    }

    fn flag(&mut self, rule: Rule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    /// Feed one observation (a change of any pin or output enable at time `s.t`).
    pub fn eval(&mut self, s: &Sample) {
        let Some(p) = self.prev else {
            self.prev = Some(*s);
            return;
        };
        let t = s.t;
        // pending deadlines first
        self.deadlines(t, s);
        if p.cs_n != s.cs_n {
            if p.ck {
                self.flag(Rule::CsEdgeCkHigh, t, format!("CS# {} while CK is HIGH", if s.cs_n { "rises" } else { "falls" }));
            }
            if s.cs_n {
                self.cs_rise(s);
            } else {
                self.cs_fall(s);
            }
        }
        if p.ck != s.ck {
            if s.ck {
                self.ck_rise(s, &p);
            } else {
                self.ck_fall(s, &p);
            }
        }
        // controller IO changes (setup and hold)
        let ctl_change = (s.c_oe != 0 || p.c_oe != 0) && (s.io != p.io || s.c_oe != p.c_oe);
        if ctl_change {
            if let Some(e) = self.hold_edge.take() {
                if t.saturating_sub(e) < self.tm.ih() {
                    self.flag(Rule::Hold, t, format!("IO changed {} ps after the CK edge at {} (tIH = {})", t - e, e, self.tm.ih()));
                }
            }
            self.last_ctl_io_change = Some(t);
        }
        // contention
        if (s.c_oe & s.t_oe) != 0 && (p.c_oe & p.t_oe) == 0 {
            self.flag(Rule::IoContention, t, format!("IO lanes {:#04x} driven by both", s.c_oe & s.t_oe));
        }
        if s.c_ds_oe && s.t_ds_oe && !(p.c_ds_oe && p.t_ds_oe) {
            self.flag(Rule::DsContention, t, "DS driven by both".into());
        }
        self.target_outputs(s, &p);
        self.prev = Some(*s);
    }

    /// End of the run at time `t`: settle deadline rules.
    pub fn finish(&mut self, t: Ps) {
        if let Some(p) = self.prev {
            let mut s = p;
            s.t = t;
            self.deadlines(t, &s);
        }
    }

    fn deadlines(&mut self, t: Ps, s: &Sample) {
        // tCSHDST: the target tri-states DS within tPERIOD after CS# HIGH
        if s.cs_n && s.t_ds_oe && !self.s6_flagged {
            if let Some(r) = self.cs_rise_t {
                if t > r + self.tm.csh_dst() {
                    self.s6_flagged = true;
                    self.flag(Rule::CsHDsT, t, format!("DS still driven {} ps after CS# HIGH (tCSHDST = {})", t - r, self.tm.csh_dst()));
                }
            }
        }
    }

    fn cs_fall(&mut self, s: &Sample) {
        let t = s.t;
        if let Some(f) = self.ck_fall_any {
            if t - f < self.tm.ckl_csl() && !s.ck {
                self.flag(Rule::CkLCsL, t, format!("CS# LOW {} ps after CK LOW (tCKLCSL = {})", t - f, self.tm.ckl_csl()));
            }
        }
        if s.t_ds_oe {
            // a target already driving DS when CS# falls (tDSTCSL = 0: it must be tri-stated by now)
            if self.prev.map(|p| p.t_ds_oe).unwrap_or(false) {
                self.flag(Rule::DsTCsL, t, "DS still driven when CS# falls".into());
            }
        }
        self.cs_fall_t = Some(t);
        self.last_rise = None;
        self.last_fall = None;
        self.prev_rise = None;
        self.first_rise_seen = false;
        self.edges = 0;
        self.ds_rise = None;
        self.ds_fall = None;
        self.ds_fall_toggled = false;
        self.ds_prev_rise = None;
        self.last_ds_edge = None;
        self.pending_io = None;
        self.ds_low_since = if s.t_ds_oe && !s.ds { Some(t) } else { None };
        // decode restart
        self.ph = Ph::Cmd;
        self.plan = None;
        self.bytes.clear();
        self.data.clear();
        self.data_n = 0;
        self.nmod = 0;
        self.acc = 0;
        self.nbits = 0;
        self.p2 = None;
        self.ignore = false;
    }

    fn cs_rise(&mut self, s: &Sample) {
        let t = s.t;
        // tCKLCSH
        if self.edges > 0 {
            if let Some(f) = self.last_fall {
                if t - f < self.tm.ckl_csh() {
                    self.flag(Rule::CkLCsH, t, format!("CS# HIGH {} ps after CK LOW (tCKLCSH = {})", t - f, self.tm.ckl_csh()));
                }
            }
        }
        // tDSLCSH
        if s.t_ds_oe {
            let low = self.ds_low_since.map(|x| t - x).unwrap_or(0);
            if s.ds || low < self.tm.dsl_csh() {
                self.flag(Rule::DsLCsH, t, format!("DS LOW for {} ps before CS# HIGH (need {})", if s.ds { 0 } else { low }, self.tm.dsl_csh()));
            }
        }
        // pending read IO transition at the end of the data phase
        if let Some(ti) = self.pending_io.take() {
            if let Some(e) = self.last_ds_edge {
                if ti > e && ti - e > self.tm.rq() {
                    self.flag(Rule::Rq, t, format!("IO valid {} ps after the DS edge (tRQ = {})", ti - e, self.tm.rq()));
                }
            }
        }
        self.cs_rise_t = Some(t);
        self.s6_flagged = false;
        self.end_txn(t);
    }

    fn ck_rise(&mut self, s: &Sample, _p: &Sample) {
        let t = s.t;
        if s.cs_n {
            // a CK edge while CS# is HIGH: tCSHCKH from the last CS# rise
            if let Some(r) = self.cs_rise_t {
                if t - r < self.tm.csh_ckh() && !self.first_rise_seen_after_cs(r) {
                    self.flag(Rule::CsHCkH, t, format!("CK HIGH {} ps after CS# HIGH (tCSHCKH = {})", t - r, self.tm.csh_ckh()));
                }
            }
            return;
        }
        if let Some(r) = self.cs_rise_t {
            if !self.first_rise_seen && self.cs_fall_t.map(|f| f > r).unwrap_or(false) && t - r < self.tm.csh_ckh() {
                self.flag(Rule::CsHCkH, t, format!("CK HIGH {} ps after CS# HIGH (tCSHCKH = {})", t - r, self.tm.csh_ckh()));
            }
        }
        if !self.first_rise_seen {
            self.first_rise_seen = true;
            if let Some(f) = self.cs_fall_t {
                if t - f < self.tm.csl_ckh() {
                    self.flag(Rule::CsLCkH, t, format!("CK HIGH {} ps after CS# LOW (tCSLCKH = {})", t - f, self.tm.csl_ckh()));
                }
            }
        }
        if let Some(r) = self.last_rise {
            if t - r < self.tm.period() {
                self.flag(Rule::Period, t, format!("CK period {} ps (tPERIOD = {})", t - r, self.tm.period()));
            }
        }
        if let Some(f) = self.last_fall {
            if t - f < self.tm.ckmpw() {
                self.flag(Rule::CkLow, t, format!("CK LOW pulse {} ps (tCKMPW = {})", t - f, self.tm.ckmpw()));
            }
            if let Some(r) = self.last_rise {
                let (h, l) = (f - r, t - f);
                let d = h.abs_diff(l);
                // a LOW pulse longer than twice the minimum period is a stopped clock (JESD251D 5.3: CK may stop LOW), not a distorted cycle
                if d > 2 * self.tm.ckdcd() && l <= 2 * self.tm.period_nominal() {
                    self.flag(Rule::Dcd, t, format!("CK high {h} ps low {l} ps: distortion {} ps/2 (tCKDCD = {})", d, self.tm.ckdcd()));
                }
            }
        }
        self.prev_rise = self.last_rise;
        self.last_rise = Some(t);
        self.edges += 1;
        self.sample_edge(s, true);
    }

    fn first_rise_seen_after_cs(&self, _r: Ps) -> bool {
        false
    }

    fn ck_fall(&mut self, s: &Sample, _p: &Sample) {
        let t = s.t;
        self.ck_fall_any = Some(t);
        if s.cs_n {
            return;
        }
        if let Some(r) = self.last_rise {
            if t - r < self.tm.ckmpw() {
                self.flag(Rule::CkHigh, t, format!("CK HIGH pulse {} ps (tCKMPW = {})", t - r, self.tm.ckmpw()));
            }
        }
        self.last_fall = Some(t);
        self.edges += 1;
        self.sample_edge(s, false);
    }

    /// A CK edge that samples IO (rising edges in 1S, both edges in the DDR modes): setup, hold, decode.
    fn sample_edge(&mut self, s: &Sample, rising: bool) {
        let mode = self.cfg.proto.mode;
        if mode == Mode::S1 && !rising {
            return;
        }
        let lanes: u8 = match mode {
            Mode::S1 => 0x01,
            Mode::D8 => 0xFF,
            Mode::Q4 => 0x0F,
        };
        if s.c_oe & lanes == 0 {
            return;
        }
        let t = s.t;
        if let Some(c) = self.last_ctl_io_change {
            if t - c < self.tm.isu() {
                self.flag(Rule::Setup, t, format!("IO valid only {} ps before the CK edge (tISU = {})", t - c, self.tm.isu()));
            }
        }
        self.hold_edge = Some(t);
        let v = match mode {
            Mode::S1 => (s.io & 1) as u16,
            Mode::D8 => s.io as u16,
            Mode::Q4 => (s.io & 0xF) as u16,
        };
        if self.cfg.decode {
            self.unit(t, v, mode.lanes());
        }
    }

    // ------------------------------------------------------------ decode
    fn unit(&mut self, t: Ps, v: u16, n: u32) {
        if self.ignore || self.ph == Ph::Done && self.plan.is_none() && self.p2.is_none() {
            return;
        }
        self.acc = (self.acc << n) | (v as u8 & ((1u16 << n) - 1) as u8);
        self.nbits += n;
        if self.nbits < 8 {
            return;
        }
        let b = self.acc;
        self.acc = 0;
        self.nbits = 0;
        self.byte(t, b);
    }

    fn p2_active(&self) -> bool {
        self.cfg.proto.profile == Profile::P2 && self.cfg.proto.mode == Mode::D8
    }

    fn byte(&mut self, t: Ps, b: u8) {
        match self.ph {
            Ph::Cmd => {
                self.cmd = b;
                if self.p2_active() {
                    let c = p2_cmd(b);
                    self.p2 = Some(c);
                    if !c.ext_ok {
                        self.flag(Rule::P2ExtBits, t, format!("Profile 2.0 command byte {b:#04x}: bits 44-40 are not 11111b"));
                    }
                    self.nmod = 5;
                    self.ph = Ph::Mod;
                    return;
                }
                match plan(&self.cfg.proto, b) {
                    Some(pl) => {
                        if pl.wren && !self.wel {
                            self.flag(Rule::NoWren, t, format!("command {b:#04x} ({:?}) without a preceding Write Enable", pl.op));
                        }
                        self.plan = Some(pl);
                        self.nmod = pl.modbytes as usize;
                        self.ph = if pl.ext { Ph::Ext } else if self.nmod > 0 { Ph::Mod } else { Ph::Done };
                        if self.ph == Ph::Done {
                            self.mod_done(t);
                        }
                    }
                    None => self.ignore = true,
                }
            }
            Ph::Ext => {
                if b != self.cfg.proto.ext.ext_for(self.cmd) {
                    self.flag(Rule::ExtMismatch, t, format!("command {:#04x} extension {b:#04x} (expected {:#04x})", self.cmd, self.cfg.proto.ext.ext_for(self.cmd)));
                }
                self.ph = if self.nmod > 0 { Ph::Mod } else { Ph::Done };
                if self.ph == Ph::Done {
                    self.mod_done(t);
                }
            }
            Ph::Mod => {
                self.bytes.push(b);
                if self.bytes.len() == self.nmod {
                    self.ph = Ph::Done;
                    self.mod_done(t);
                }
            }
            Ph::Done => {
                if self.plan.map(|p| p.dir == Dir::Out).unwrap_or(false) || self.p2.map(|c| !c.read).unwrap_or(false) {
                    self.data.push(b);
                }
            }
        }
    }

    fn mod_done(&mut self, t: Ps) {
        if let Some(c) = self.p2 {
            let (_, clean) = p2_word_addr(&self.bytes);
            let _ = c;
            if !clean {
                self.flag(Rule::P2Reserved, t, "Profile 2.0 reserved column address bits 15-3 are not zero".into());
            }
            self.ignore = c.read;
            return;
        }
        let Some(pl) = self.plan else { return };
        let addr = self.bytes.iter().fold(0u64, |a, &x| a << 8 | x as u64);
        let ddr = self.cfg.proto.mode.ddr();
        if ddr && matches!(pl.op, Op::ReadFast | Op::ReadFastWrapped | Op::Program) && addr & 1 != 0 {
            self.flag(Rule::AddrLsb, t, format!("address {addr:#x} has bit 0 set in a DDR mode"));
        }
        if ddr && pl.op == Op::ReadSfdp && addr & 3 != 0 {
            self.flag(Rule::SfdpAlign, t, format!("SFDP address {addr:#x} is not 4-byte aligned"));
        }
        if pl.dir != Dir::Out {
            // read data and latency are not decoded; the transaction is checked again at CS# HIGH
            self.ignore = true;
        }
    }

    fn end_txn(&mut self, t: Ps) {
        if !self.cfg.decode {
            return;
        }
        let mode = self.cfg.proto.mode;
        let started = self.edges > 0;
        let incomplete = started && !self.ignore && matches!(self.ph, Ph::Cmd | Ph::Ext | Ph::Mod) && !(self.p2.is_some() && self.ph == Ph::Done);
        if incomplete && !(self.ph == Ph::Cmd && self.plan.is_none() && self.p2.is_none() && self.nbits == 0 && self.edges == 0) {
            self.flag(Rule::TruncCmd, t, format!("CS# HIGH in the {:?} phase after {} edges", self.ph, self.edges));
            self.wel_after(None);
            return;
        }
        if let Some(c) = self.p2 {
            // Profile 2.0: the Enter Default Protocol Mode sequence (register space writes 555/AA, 2AA/55, 555/F5, JESD251D 6.10.3.4)
            if c.reg && !c.read && self.data.len() >= 2 {
                let (a, _) = p2_word_addr(&self.bytes);
                let w = (self.data[0] as u16) << 8 | self.data[1] as u16;
                self.p2_seq = match (self.p2_seq, a, w) {
                    (_, 0x555, 0xAA) => 1,
                    (1, 0x2AA, 0x55) => 2,
                    (2, 0x555, 0xF5) => {
                        self.cfg.proto.mode = self.cfg.boot_mode;
                        0
                    }
                    _ => 0,
                };
            }
            return;
        }
        let Some(pl) = self.plan else {
            if self.p2.is_none() {
                // an unknown command: it does not change the write-enable state
            }
            return;
        };
        if pl.dir == Dir::Out && pl.modbytes as usize == self.bytes.len() && matches!(pl.op, Op::Program | Op::Wrsr | Op::WriteVreg | Op::WriteCfg2 | Op::SetupWrap) && self.data.is_empty() {
            self.flag(Rule::NoData, t, format!("{:?} without a data unit", pl.op));
        }
        let addr = self.bytes.iter().fold(0u64, |a, &x| a << 8 | x as u64);
        match pl.op {
            Op::Wren => self.wel = true,
            Op::Wrdi => self.wel = false,
            Op::WriteVreg | Op::WriteCfg2 if !self.data.is_empty() => {
                if self.wel {
                    let v = self.data[0];
                    if addr & 15 == 0 {
                        self.cfg.proto.mode = match v & 0xF {
                            0 => Mode::S1,
                            2 => Mode::D8,
                            3 if self.cfg.x4 => Mode::Q4,
                            _ => mode,
                        };
                    } else if addr & 15 == 1 {
                        self.cfg.proto.dummy = v as u32;
                    }
                }
                self.wel = false;
            }
            Op::EnterDefault => self.cfg.proto.mode = self.cfg.boot_mode,
            Op::ResetDefault => self.cfg.proto.mode = self.cfg.boot_mode,
            _ => {
                if pl.wren {
                    self.wel = false;
                }
            }
        }
    }

    fn wel_after(&mut self, _x: Option<bool>) {}

    // ------------------------------------------------------------ target outputs
    fn target_outputs(&mut self, s: &Sample, p: &Sample) {
        let t = s.t;
        // DS drive state
        if s.t_ds_oe && !p.t_ds_oe {
            if s.cs_n {
                self.flag(Rule::DsDrvCsHigh, t, "target drives DS while CS# is HIGH".into());
            }
            if !s.cs_n {
                self.ds_low_since = if s.ds { None } else { Some(t) };
            }
        }
        if !s.t_ds_oe && p.t_ds_oe && s.cs_n {
            if let Some(r) = self.cs_rise_t {
                if t > r + self.tm.csh_dst() && !self.s6_flagged {
                    self.s6_flagged = true;
                    self.flag(Rule::CsHDsT, t, format!("DS tri-stated {} ps after CS# HIGH (tCSHDST = {})", t - r, self.tm.csh_dst()));
                }
            }
        }
        if s.t_ds_oe && !s.cs_n {
            if s.ds != p.ds && p.t_ds_oe {
                if s.ds {
                    self.ds_edge(t, true);
                } else {
                    self.ds_edge(t, false);
                }
            }
        }
        // read IO transitions (value changes or the drive starting while the target drives)
        let io_change = s.t_oe != 0 && s.t_ds_oe && (s.io != p.io || s.t_oe != p.t_oe);
        if io_change && !s.cs_n {
            // an earlier unresolved change is associated with the previous DS edge
            if let Some(ti) = self.pending_io.take() {
                self.assoc_io(ti, None, t);
            }
            self.pending_io = Some(t);
        }
    }

    fn assoc_io(&mut self, ti: Ps, next_edge: Option<Ps>, t: Ps) {
        let prev = self.last_ds_edge.filter(|&e| e <= ti);
        let lag = prev.map(|e| ti - e);
        let lead = next_edge.map(|e| e - ti);
        let to_prev = match (lag, lead) {
            (Some(a), Some(b)) => a <= b,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if to_prev {
            if let Some(a) = lag {
                if a > self.tm.rq() {
                    self.flag(Rule::Rq, t, format!("IO valid {a} ps after the DS edge (tRQ = {})", self.tm.rq()));
                }
            }
        } else if let Some(b) = lead {
            if b > self.tm.rqh() {
                self.flag(Rule::Rqh, t, format!("IO changed {b} ps before the next DS edge (tRQH = {})", self.tm.rqh()));
            }
        }
    }

    fn ds_edge(&mut self, t: Ps, rising: bool) {
        // pending IO transition: nearest-edge association
        if let Some(ti) = self.pending_io.take() {
            self.assoc_io(ti, Some(t), t);
        }
        if rising {
            if let (Some(f), true) = (self.ds_fall, self.ds_fall_toggled) {
                if t - f < self.tm.dsmpw() {
                    self.flag(Rule::DsLow, t, format!("DS LOW pulse {} ps (tDSMPW = {})", t - f, self.tm.dsmpw()));
                }
                if let Some(r) = self.ds_rise {
                    let h = f.saturating_sub(r);
                    let l = t - f;
                    let d = h.abs_diff(l);
                    if d > 2 * self.tm.ds_dcd() {
                        self.flag(Rule::DsDcd, t, format!("DS high {h} ps low {l} ps (limit {})", self.tm.ds_dcd()));
                    }
                }
            }
            self.ds_prev_rise = self.ds_rise;
            self.ds_rise = Some(t);
            self.ds_low_since = None;
        } else {
            if let Some(r) = self.ds_rise {
                if t - r < self.tm.dsmpw() {
                    self.flag(Rule::DsHigh, t, format!("DS HIGH pulse {} ps (tDSMPW = {})", t - r, self.tm.dsmpw()));
                }
                self.ds_fall_toggled = true;
            }
            self.ds_fall = Some(t);
            self.ds_low_since = Some(t);
        }
        self.last_ds_edge = Some(t);
    }
}
