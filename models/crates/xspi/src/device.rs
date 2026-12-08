// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xSPI NOR flash target at the pins (JESD251D, JESD251-1.01, SFDP JESD216H).
//!
//! `Device::eval(t, &PinsIn) -> PinsOut` is time driven (see the crate docs). Behaviour not fixed by the standard ("defined here"): the
//! register map (`vregs`), the status bit layout, the busy times (taken from the device's own SFDP image), the suspend latency, the
//! legacy 1S command set beyond Table 3, and the output delays `ds_delay_*` / `io_delay` (default 0, Figure 35 note).

use crate::generated::Grade;
use crate::proto::*;
use crate::sfdp::{self, Sfdp};
use crate::{PinsIn, PinsOut, Ps, US};

/// Device-side fault knobs (the output rules of the checker, XSPI-O* and XSPI-S6..S8, are exercised through them).
#[derive(Clone, Copy, Debug, Default)]
pub struct DevFaults {
    /// DS tri-state this long after CS# rises (0: with CS#).
    pub ds_hiz_delay: Ps,
    /// Re-drive DS this long after CS# rises (0: never): DS driven while CS# is HIGH.
    pub ds_redrive_after_cs: Ps,
    /// IO drive starts while the controller still drives (during the last modifier cycle) in read transactions.
    pub drive_io_early: bool,
}

#[derive(Clone, Debug)]
pub struct DeviceCfg {
    pub grade: Grade,
    pub profile: Profile,
    pub size_log2: u32,
    pub page_log2: u32,
    pub boot_mode: Mode,
    pub ext: ExtPolicy,
    pub codes: Codes,
    /// CK rising / falling edge to DS rising / falling edge (ps).
    pub ds_delay_rise: Ps,
    pub ds_delay_fall: Ps,
    /// CK edge to the IO transition (ps).
    pub io_delay: Ps,
    pub id: [u8; 3],
    /// Profile 2.0: writes carry the initial latency (Format 2.B with latency, DS is the write mask).
    pub p2_write_latency: bool,
    /// Profile 2.0: drive DS HIGH in the command phase, so reads wait 2x the latency.
    pub p2_double_latency: bool,
    /// The device implements 4S-4D-4D (JESD251-1.01).
    pub x4: bool,
    pub faults: DevFaults,
}

impl DeviceCfg {
    pub fn new(profile: Profile) -> DeviceCfg {
        DeviceCfg {
            grade: Grade::X400,
            profile,
            size_log2: 20,
            page_log2: 8,
            boot_mode: Mode::S1,
            ext: ExtPolicy::Inverse,
            codes: Codes::default(),
            ds_delay_rise: 0,
            ds_delay_fall: 0,
            io_delay: 0,
            id: [0xEF, 0x40, 0x14],
            p2_write_latency: false,
            p2_double_latency: false,
            x4: false,
            faults: DevFaults::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    Cmd,
    Ext,
    Mod,
    Lat,
    Data,
    Ignore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Program,
    Erase,
    Chip,
}

#[derive(Clone, Debug)]
struct Busy {
    job: Job,
    end: Ps,
    /// What to apply when it finishes.
    apply: Vec<(usize, u8)>,
    erase: Option<(usize, usize)>,
}

#[derive(Clone, Debug)]
struct Txn {
    ph: Ph,
    plan: Option<Plan>,
    cmd: u8,
    bytes: Vec<u8>,
    nmod: usize,
    lat_left: u32,
    addr: u64,
    data: Vec<u8>,
    out_n: u64,
    acc: u8,
    nbits: u32,
    p2: Option<P2Cmd>,
    p2_lat: u32,
    ds_mask: Vec<bool>,
}

impl Txn {
    fn new() -> Txn {
        Txn { ph: Ph::Idle, plan: None, cmd: 0, bytes: vec![], nmod: 0, lat_left: 0, addr: 0, data: vec![], out_n: 0, acc: 0, nbits: 0, p2: None, p2_lat: 0, ds_mask: vec![] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ev {
    Io(u8),
    IoOe(u8),
    Ds(bool),
    DsOe(bool),
}

pub struct Device {
    pub cfg: DeviceCfg,
    pub mem: Vec<u8>,
    sfdp: Vec<u8>,
    sf: Sfdp,
    mode: Mode,
    sr: u8,
    fsr: u8,
    vregs: [u8; 16],
    wrap: Option<u32>,
    reset_en: bool,
    dpd: bool,
    ready_at: Ps,
    busy: Option<Busy>,
    suspended: Option<(Busy, Ps)>,
    t: Txn,
    prev: PinsIn,
    out: PinsOut,
    sched: Vec<(Ps, u64, Ev)>,
    seq: u64,
    // Profile 2.0 state
    unlock: u8,
    sren: bool,
    sfdp_armed: bool,
    word_prog: bool,
    p2_sr: u16,
    in_txn: bool,
    now: Ps,
}

const T_SUSP: Ps = 20 * US;

impl Device {
    pub fn new(cfg: DeviceCfg) -> Device {
        let img = sfdp::default_image(&sfdp::Config { profile: cfg.profile, size_log2: cfg.size_log2, page_log2: cfg.page_log2 });
        Device::with_sfdp(cfg, img)
    }
    pub fn with_sfdp(cfg: DeviceCfg, img: Vec<u8>) -> Device {
        let mut vregs = [0u8; 16];
        vregs[1] = 16;
        vregs[4] = 6; // Profile 2.0 CR0: initial latency (CK cycles)
        let size = 1usize << cfg.size_log2;
        let mode = cfg.boot_mode;
        Device {
            mem: vec![0xFF; size],
            sf: Sfdp::new(img.clone()),
            sfdp: img,
            mode,
            sr: 0,
            fsr: 0x80,
            vregs,
            wrap: None,
            reset_en: false,
            dpd: false,
            ready_at: 0,
            busy: None,
            suspended: None,
            t: Txn::new(),
            prev: PinsIn::default(),
            out: PinsOut::default(),
            sched: vec![],
            seq: 0,
            unlock: 0,
            sren: false,
            sfdp_armed: false,
            word_prog: false,
            p2_sr: 0x80,
            in_txn: false,
            now: 0,
            cfg,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn sfdp_bytes(&self) -> &[u8] {
        &self.sfdp
    }
    pub fn status(&self) -> u8 {
        self.sr
    }
    pub fn memory(&self) -> &[u8] {
        &self.mem
    }
    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }
    /// The configured read latency of Profile 1.0 reads (vreg 1).
    pub fn dummy_cycles(&self) -> u32 {
        self.vregs[1] as u32
    }
    pub fn proto_cfg(&self) -> ProtoCfg {
        ProtoCfg { mode: self.mode, profile: self.cfg.profile, ext: self.cfg.ext, codes: self.cfg.codes, dummy: self.vregs[1] as u32, sfdp_mod4: true, sfdp_dummy20: self.sf.field("xspi1", "sfdp_dummy_20") == Some(1) }
    }

    /// Earliest time the model wants to be evaluated without an input change.
    pub fn wake(&self) -> Option<Ps> {
        let mut w: Option<Ps> = self.sched.iter().map(|e| e.0).min();
        for t in [self.busy.as_ref().map(|b| b.end), if self.ready_at > 0 { Some(self.ready_at) } else { None }].into_iter().flatten() {
            w = Some(w.map_or(t, |x| x.min(t)));
        }
        w
    }

    fn schedule(&mut self, t: Ps, e: Ev) {
        self.seq += 1;
        self.sched.push((t, self.seq, e));
    }

    fn apply_due(&mut self, t: Ps) {
        let mut due: Vec<(Ps, u64, Ev)> = self.sched.iter().filter(|e| e.0 <= t).cloned().collect();
        if due.is_empty() {
            return;
        }
        self.sched.retain(|e| e.0 > t);
        due.sort_by_key(|e| (e.0, e.1));
        for (_, _, e) in due {
            match e {
                Ev::Io(v) => self.out.io = v,
                Ev::IoOe(m) => self.out.io_oe = m,
                Ev::Ds(v) => self.out.ds = v,
                Ev::DsOe(v) => self.out.ds_oe = v,
            }
        }
    }

    fn timers(&mut self, t: Ps) {
        if let Some(b) = &self.busy {
            if b.end <= t {
                let b = self.busy.take().unwrap();
                self.finish(&b);
            }
        }
        if self.ready_at != 0 && self.ready_at <= t {
            self.ready_at = 0;
        }
    }

    fn finish(&mut self, b: &Busy) {
        match b.job {
            Job::Program => {
                for &(a, v) in &b.apply {
                    self.mem[a] &= v;
                }
            }
            Job::Erase | Job::Chip => {
                if let Some((a, n)) = b.erase {
                    self.mem[a..a + n].fill(0xFF);
                }
            }
        }
        self.sr &= !0b11;
        self.fsr |= 0x80;
        self.p2_sr |= 0x80;
    }

    /// Evaluate the device at time `t` with the resolved pins `p`.
    pub fn eval(&mut self, t: Ps, p: &PinsIn) -> PinsOut {
        self.now = t;
        self.timers(t);
        self.apply_due(t);
        let pr = self.prev;
        if pr.cs_n && !p.cs_n {
            self.cs_fall(t);
        }
        if !p.cs_n && !pr.cs_n && pr.ck != p.ck {
            self.on_edge(t, p.ck, p);
        }
        if !pr.cs_n && p.cs_n {
            self.cs_rise(t, p);
        }
        self.prev = *p;
        self.apply_due(t);
        self.out
    }

    fn cs_fall(&mut self, t: Ps) {
        self.t = Txn::new();
        self.t.ph = Ph::Cmd;
        self.in_txn = true;
        if self.mode != Mode::S1 {
            self.schedule(t, Ev::DsOe(true));
            let hi = self.cfg.profile == Profile::P2 && self.cfg.p2_double_latency && self.mode == Mode::D8;
            self.schedule(t, Ev::Ds(hi));
        }
    }

    fn cs_rise(&mut self, t: Ps, _p: &PinsIn) {
        if !self.in_txn {
            return;
        }
        self.in_txn = false;
        let hiz = t + self.cfg.faults.ds_hiz_delay;
        self.schedule(hiz, Ev::DsOe(false));
        self.schedule(hiz, Ev::Ds(false));
        self.schedule(t + self.cfg.io_delay, Ev::IoOe(0));
        if self.cfg.faults.ds_redrive_after_cs > 0 {
            self.schedule(t + self.cfg.faults.ds_redrive_after_cs, Ev::DsOe(true));
            self.schedule(t + self.cfg.faults.ds_redrive_after_cs + 500, Ev::DsOe(false));
        }
        if self.cfg.profile == Profile::P2 && self.mode == Mode::D8 {
            self.end_p2(t);
        } else {
            self.end_p1(t);
        }
    }

    fn dpd_blocked(&self, t: Ps) -> bool {
        self.dpd || (self.ready_at != 0 && t < self.ready_at)
    }

    // ------------------------------------------------------------ edge sampling
    fn on_edge(&mut self, t: Ps, rising: bool, p: &PinsIn) {
        // latency counting and read data of the PREVIOUS phase first, then the bits of this edge
        self.advance(t, rising, p);
        match self.mode {
            Mode::S1 => {
                if rising {
                    self.sample(t, (p.io & 1) as u16, 1, rising);
                }
            }
            Mode::D8 => self.sample(t, p.io as u16, 8, rising),
            Mode::Q4 => self.sample(t, (p.io & 0xF) as u16, 4, rising),
        }
    }

    /// Accumulate `n` bits; a completed byte goes to `byte_in`.
    fn sample(&mut self, t: Ps, v: u16, n: u32, rising: bool) {
        // while the device drives data out, the sampled bus is its own output
        if matches!(self.t.ph, Ph::Lat | Ph::Ignore) || (self.t.ph == Ph::Data && self.t.plan.map(|pl| pl.dir == Dir::In).unwrap_or(false)) || (self.t.ph == Ph::Data && self.t.p2.map(|c| c.read).unwrap_or(false)) {
            return;
        }
        self.t.acc = self.t.acc.checked_shl(n).unwrap_or(0) | (v as u8 & ((1u16 << n) - 1) as u8);
        self.t.nbits += n;
        if self.t.nbits == 8 {
            let b = self.t.acc;
            self.t.acc = 0;
            self.t.nbits = 0;
            self.byte_in(t, b, rising);
        }
    }

    fn byte_in(&mut self, t: Ps, b: u8, rising: bool) {
        let p2 = self.cfg.profile == Profile::P2 && self.mode == Mode::D8;
        match self.t.ph {
            Ph::Cmd => {
                self.t.cmd = b;
                if p2 {
                    self.t.p2 = Some(p2_cmd(b));
                    self.t.nmod = 5;
                    self.t.ph = Ph::Mod;
                    return;
                }
                let pc = self.proto_cfg();
                match plan(&pc, b) {
                    Some(pl) if self.accepts(&pl) => {
                        self.t.plan = Some(pl);
                        self.t.nmod = pl.modbytes as usize;
                        self.t.ph = if pl.ext { Ph::Ext } else { self.after_cmd() };
                    }
                    _ => self.t.ph = Ph::Ignore,
                }
            }
            Ph::Ext => {
                if b != self.cfg.ext.ext_for(self.t.cmd) {
                    self.t.plan = None;
                    self.t.ph = Ph::Ignore;
                    return;
                }
                self.t.ph = self.after_cmd();
            }
            Ph::Mod => {
                self.t.bytes.push(b);
                if self.t.bytes.len() == self.t.nmod {
                    if p2 {
                        self.p2_mod_done(t, rising);
                    } else {
                        self.t.addr = self.t.bytes.iter().fold(0u64, |a, &x| a << 8 | x as u64);
                        self.mod_done(t);
                    }
                }
            }
            Ph::Data => {
                // write data
                self.t.data.push(b);
                if p2 {
                    let masked = self.p2_mask_now();
                    self.t.ds_mask.push(masked);
                }
            }
            _ => {}
        }
    }

    fn p2_mask_now(&self) -> bool {
        self.cfg.profile == Profile::P2 && self.cfg.p2_write_latency && self.prev.ds
    }

    fn after_cmd(&mut self) -> Ph {
        if self.t.nmod > 0 {
            Ph::Mod
        } else {
            self.mod_done_ph()
        }
    }

    fn mod_done_ph(&mut self) -> Ph {
        let pl = self.t.plan.unwrap();
        self.t.lat_left = pl.lat;
        match pl.dir {
            // 1S zero latency: the first data bit follows on the next falling edge
            Dir::In if self.mode == Mode::S1 && pl.lat == 0 => {
                self.t.out_n = 0;
                Ph::Data
            }
            Dir::In => Ph::Lat,
            Dir::Out | Dir::None => Ph::Data,
        }
    }

    fn mod_done(&mut self, _t: Ps) {
        self.t.ph = self.mod_done_ph();
    }

    fn accepts(&self, pl: &Plan) -> bool {
        if self.dpd_blocked(self.now) {
            return pl.op == Op::DpdExit && self.dpd;
        }
        let busy = self.busy.is_some();
        if busy && !matches!(pl.op, Op::Rdsr | Op::Rdfsr | Op::Suspend | Op::Clfsr | Op::SoftReset | Op::ResetEnable | Op::ResetDefault | Op::EnterDefault) {
            return false;
        }
        if pl.wren && self.sr & 0b10 == 0 {
            return false;
        }
        // the SFDP image declares which optional commands exist
        if self.cfg.profile == Profile::P1 {
            let sup = |n: &str| self.sf.field("xspi1", n) == Some(1);
            let ok = match pl.op {
                Op::ReadSfdp => self.mode == Mode::S1 || sup("sup_read_sfdp_8d"),
                Op::ReadFastWrapped => sup("sup_read_fast_wrapped"),
                Op::SetupWrap => sup("sup_setup_read_wrap"),
                Op::Erase4 => sup("sup_erase4k"),
                Op::Erase32 => sup("sup_erase32k"),
                Op::EraseChip => sup("sup_erase_chip"),
                Op::Rdfsr => sup("sup_read_flag_status"),
                Op::ReadVreg => sup("sup_read_vreg"),
                Op::WriteVreg => sup("sup_write_vreg"),
                Op::Wrsr => sup("sup_write_status_cfg"),
                Op::Clfsr => sup("sup_clear_flag_status"),
                Op::DpdEnter => sup("sup_dpd_enter"),
                Op::DpdExit => sup("sup_dpd_exit"),
                Op::SoftReset => sup("sup_soft_reset"),
                Op::ResetEnable => sup("sup_reset_enable"),
                Op::ResetDefault => sup("sup_reset_enter_default"),
                Op::EnterDefault => sup("sup_enter_default"),
                _ => true,
            };
            if self.mode != Mode::S1 && !ok {
                return false;
            }
        }
        true
    }

    // ------------------------------------------------------------ latency / data out
    /// Called on every edge after sampling: counts latency, produces read data.
    fn advance(&mut self, t: Ps, rising: bool, _p: &PinsIn) {
        if self.cfg.profile == Profile::P2 && self.mode == Mode::D8 {
            return self.advance_p2(t, rising);
        }
        let Some(pl) = self.t.plan else { return };
        if self.t.ph == Ph::Lat {
            if self.mode == Mode::S1 {
                if rising {
                    if self.t.lat_left > 0 {
                        self.t.lat_left -= 1;
                    }
                    if self.t.lat_left == 0 {
                        self.t.ph = Ph::Data;
                        self.t.out_n = 0;
                        self.t.nbits = 0;
                    }
                }
                return;
            }
            if rising {
                if self.t.lat_left == 0 {
                    self.t.ph = Ph::Data;
                    self.t.out_n = 0;
                } else {
                    self.t.lat_left -= 1;
                    if self.t.lat_left == 0 && false {
                        return;
                    }
                    return;
                }
            } else {
                return;
            }
        }
        if self.t.ph == Ph::Data && pl.dir == Dir::In {
            self.drive_next(t, rising, pl);
        }
    }

    fn drive_next(&mut self, t: Ps, rising: bool, pl: Plan) {
        match self.mode {
            Mode::S1 => {
                if rising {
                    return;
                }
                // data bit n changes on the falling edge, the controller samples it on the next rising edge
                let n = self.t.out_n;
                let byte = self.read_byte(pl, n / 8);
                let bit = (byte >> (7 - (n % 8))) & 1;
                self.t.out_n += 1;
                self.schedule(t + self.cfg.io_delay, Ev::Io(bit << 1));
                self.schedule(t + self.cfg.io_delay, Ev::IoOe(0x02));
            }
            Mode::D8 => {
                let n = self.t.out_n;
                let byte = self.read_byte(pl, n);
                self.t.out_n += 1;
                let d = if rising { self.cfg.ds_delay_rise } else { self.cfg.ds_delay_fall };
                self.schedule(t + d, Ev::Ds(rising));
                self.schedule(t + self.cfg.io_delay, Ev::Io(byte));
                self.schedule(t + self.cfg.io_delay, Ev::IoOe(0xFF));
            }
            Mode::Q4 => {
                // 4S-4D-4D: two nibbles per byte, high nibble first (defined here); out_n counts nibbles
                let n = self.t.out_n;
                let byte = self.read_byte(pl, n / 2);
                self.t.out_n += 1;
                let x = if n.is_multiple_of(2) { byte >> 4 } else { byte & 0xF };
                let d = if rising { self.cfg.ds_delay_rise } else { self.cfg.ds_delay_fall };
                self.schedule(t + d, Ev::Ds(rising));
                self.schedule(t + self.cfg.io_delay, Ev::Io(x));
                self.schedule(t + self.cfg.io_delay, Ev::IoOe(0x0F));
            }
        }
    }

    /// Byte `i` of the read data stream of `pl`.
    fn read_byte(&mut self, pl: Plan, i: u64) -> u8 {
        let addr = self.t.addr;
        match pl.op {
            Op::ReadSfdp => {
                let a = self.sfdp_addr(addr) + i;
                let word_swap = false;
                let _ = word_swap;
                self.sfdp.get(a as usize).copied().unwrap_or(0xFF)
            }
            Op::ReadZero | Op::ReadFast | Op::ReadFast1s | Op::ReadFastWrapped => {
                let base = addr;
                let a = self.read_addr(pl.op, base, i);
                self.mem[(a as usize) & (self.mem.len() - 1)]
            }
            Op::ReadId => self.cfg.id[(i % 3) as usize],
            Op::Rdsr => self.sr,
            Op::Rdfsr => self.fsr,
            Op::ReadVreg => self.vregs[(addr & 15) as usize],
            _ => 0xFF,
        }
    }

    fn sfdp_addr(&self, addr: u64) -> u64 {
        if self.mode != Mode::S1 && !self.proto_cfg().sfdp_mod4 { (addr >> 8) & 0xFF_FFFF } else { addr & 0xFF_FFFF }
    }

    fn read_addr(&self, op: Op, base: u64, i: u64) -> u64 {
        let group = match (op, self.wrap) {
            (Op::ReadFastWrapped, w) => Some(w.unwrap_or(32) as u64),
            (_, Some(w)) => Some(w as u64),
            _ => None,
        };
        match group {
            Some(g) => (base & !(g - 1)) | ((base + i) & (g - 1)),
            None => base + i,
        }
    }

    // ------------------------------------------------------------ end of a Profile 1.0 / 1S transaction
    fn end_p1(&mut self, t: Ps) {
        let Some(pl) = self.t.plan else { return };
        if self.t.ph == Ph::Ignore {
            return;
        }
        // an unfinished command / extension / modifier phase does nothing
        if matches!(self.t.ph, Ph::Cmd | Ph::Ext) || (self.t.ph == Ph::Mod && self.t.bytes.len() < self.t.nmod) {
            return;
        }
        let addr = self.t.addr;
        let data = std::mem::take(&mut self.t.data);
        let data: Vec<u8> = if self.mode == Mode::S1 { data } else { data[..data.len() & !1].to_vec() };
        match pl.op {
            Op::Wren => self.sr |= 0b10,
            Op::Wrdi => self.sr &= !0b10,
            Op::Program => {
                if data.is_empty() {
                    return;
                }
                self.start_program(t, addr, &data);
            }
            Op::Erase4 => self.start_erase(t, addr, 4096, 1),
            Op::Erase32 => self.start_erase(t, addr, 32768, 2),
            Op::Erase64 => self.start_erase(t, addr, 65536, 3),
            Op::EraseChip => {
                let end = t + self.sf.chip_erase_typ();
                self.sr |= 0b01;
                self.fsr &= !0x80;
                self.busy = Some(Busy { job: Job::Chip, end, apply: vec![], erase: Some((0, self.mem.len())) });
            }
            Op::Clfsr => self.fsr &= !0x30,
            Op::WriteVreg | Op::WriteCfg2 => {
                if let Some(&v) = data.first() {
                    self.vregs[(addr & 15) as usize] = v;
                    self.sr &= !0b10;
                    if addr & 15 == 0 {
                        self.mode = match v & 0xF {
                            0 => Mode::S1,
                            2 => Mode::D8,
                            3 if self.cfg.x4 => Mode::Q4,
                            _ => self.mode,
                        };
                    }
                }
            }
            Op::SetupWrap => {
                if let Some(&v) = data.first().or(data.get(1)) {
                    self.wrap = match v & 0x1F {
                        1 => Some(16),
                        2 => Some(32),
                        3 => Some(64),
                        _ => None,
                    };
                }
            }
            Op::Wrsr => {
                if let Some(&v) = data.first() {
                    self.sr = (self.sr & 0b11) | (v & !0b11);
                    self.sr &= !0b10;
                }
            }
            Op::Suspend => self.suspend(t),
            Op::Resume => self.resume(t),
            Op::DpdEnter => self.dpd = true,
            Op::DpdExit => {
                if self.dpd {
                    self.dpd = false;
                    self.ready_at = t + self.sf.dpd_exit_delay();
                }
            }
            Op::ResetEnable => {
                self.reset_en = true;
                return;
            }
            Op::ResetDefault => {
                if self.reset_en {
                    self.reset(true);
                }
            }
            Op::SoftReset => self.reset(false),
            Op::EnterDefault => {
                self.mode = self.cfg.boot_mode;
            }
            _ => {}
        }
        self.reset_en = false;
    }

    fn reset(&mut self, enter_default: bool) {
        self.busy = None;
        self.suspended = None;
        self.sr = 0;
        self.fsr = 0x80;
        self.vregs = [0; 16];
        self.vregs[1] = 16;
        self.vregs[4] = 6;
        self.wrap = None;
        if enter_default {
            self.mode = self.cfg.boot_mode;
        }
    }

    fn start_program(&mut self, t: Ps, addr: u64, data: &[u8]) {
        let page = 1usize << self.cfg.page_log2;
        let a0 = addr as usize & (self.mem.len() - 1);
        let base = a0 & !(page - 1);
        let mut apply = vec![];
        for (i, &b) in data.iter().enumerate() {
            apply.push((base + ((a0 - base + i) & (page - 1)), b));
        }
        self.sr |= 0b01;
        self.fsr &= !0x80;
        self.busy = Some(Busy { job: Job::Program, end: t + self.sf.page_prog_typ(), apply, erase: None });
    }

    fn start_erase(&mut self, t: Ps, addr: u64, size: usize, typ: u8) {
        let a = (addr as usize & (self.mem.len() - 1)) & !(size - 1);
        let tt = self.sf.erase_typ(typ);
        self.sr |= 0b01;
        self.fsr &= !0x80;
        self.busy = Some(Busy { job: Job::Erase, end: t + tt, apply: vec![], erase: Some((a, size.min(self.mem.len()))) });
    }

    fn suspend(&mut self, t: Ps) {
        if let Some(b) = self.busy.take() {
            let remaining = b.end.saturating_sub(t);
            let bits = if b.job == Job::Program { 0x04 } else { 0x40 };
            self.fsr |= bits;
            self.sr &= !0b01;
            self.fsr |= 0x80;
            let mut b = b;
            b.end = remaining;
            self.suspended = Some((b, t + T_SUSP));
        }
    }

    fn resume(&mut self, t: Ps) {
        if let Some((mut b, _)) = self.suspended.take() {
            b.end += t;
            self.fsr &= !0x44;
            self.sr |= 0b01;
            self.fsr &= !0x80;
            self.busy = Some(b);
        }
    }

    // ------------------------------------------------------------ Profile 2.0
    fn p2_latency(&self) -> u32 {
        let l = (self.vregs[4] & 0x1F) as u32;
        if self.cfg.p2_double_latency { 2 * l } else { l }
    }

    fn p2_mod_done(&mut self, _t: Ps, _rising: bool) {
        let c = self.t.p2.unwrap();
        let (w, _clean) = p2_word_addr(&self.t.bytes);
        self.t.addr = w;
        if c.read || self.cfg.p2_write_latency {
            self.t.p2_lat = self.p2_latency();
            self.t.lat_left = self.t.p2_lat;
            self.t.ph = Ph::Lat;
            let d = self.cfg.ds_delay_fall;
            if c.read {
                self.schedule(_t + d, Ev::Ds(false));
            } else {
                self.schedule(_t + d, Ev::DsOe(false));
            }
        } else {
            self.t.ph = Ph::Data;
        }
    }

    fn advance_p2(&mut self, t: Ps, rising: bool) {
        let Some(c) = self.t.p2 else { return };
        if self.t.ph == Ph::Lat {
            if !rising {
                return;
            }
            if self.t.lat_left == 0 {
                self.t.ph = Ph::Data;
                self.t.out_n = 0;
            } else {
                self.t.lat_left -= 1;
                return;
            }
        }
        if self.t.ph == Ph::Data && c.read {
            let n = self.t.out_n;
            self.t.out_n += 1;
            let byte = self.p2_read_byte(c, n);
            let d = if rising { self.cfg.ds_delay_rise } else { self.cfg.ds_delay_fall };
            self.schedule(t + d, Ev::Ds(rising));
            self.schedule(t + self.cfg.io_delay, Ev::Io(byte));
            self.schedule(t + self.cfg.io_delay, Ev::IoOe(0xFF));
        }
    }

    fn p2_wrap_words(&self) -> u64 {
        match (self.vregs[4] >> 5) & 3 {
            0 => 8,
            1 => 16,
            2 => 32,
            _ => 64,
        }
    }

    fn p2_read_byte(&mut self, c: P2Cmd, n: u64) -> u8 {
        let wi = n / 2;
        let word = if c.linear { self.t.addr + wi } else { let g = self.p2_wrap_words(); (self.t.addr & !(g - 1)) | ((self.t.addr + wi) & (g - 1)) };
        let hi = n.is_multiple_of(2);
        let w: u16 = if self.t.cmd == 0xBF && self.sfdp_armed {
            let a = word as usize * 2;
            (self.sfdp.get(a).copied().unwrap_or(0xFF) as u16) << 8 | self.sfdp.get(a + 1).copied().unwrap_or(0xFF) as u16
        } else if self.t.cmd == 0xBF && self.sren {
            self.p2_sr
        } else if c.reg {
            match word {
                0 => 0xEF20,
                1 => 0x0014,
                4 => self.vregs[4] as u16,
                _ => 0xFFFF,
            }
        } else {
            let a = (word as usize * 2) & (self.mem.len() - 1);
            (self.mem[a] as u16) << 8 | self.mem[a + 1] as u16
        };
        if hi { (w >> 8) as u8 } else { w as u8 }
    }

    fn end_p2(&mut self, t: Ps) {
        let Some(c) = self.t.p2 else { return };
        if !c.ext_ok || self.t.bytes.len() < 5 {
            return;
        }
        if c.read {
            if self.t.cmd == 0xBF && self.t.ph == Ph::Data {
                self.sren = false;
                self.sfdp_armed = false;
            }
            return;
        }
        let data = std::mem::take(&mut self.t.data);
        let mask = std::mem::take(&mut self.t.ds_mask);
        if data.len() < 2 {
            return;
        }
        let word = ((data[0] as u16) << 8) | data[1] as u16;
        // DS HIGH during a byte transfer: the byte is not written (JESD251D 6.10.3.5.3)
        let masked = |i: usize| mask.get(i).copied().unwrap_or(false);
        let addr = self.t.addr;
        if c.reg {
            // register space: Enter Default Protocol Mode is 555/AA, 2AA/55, 555/F5 (6.10.3.4); CR0 at word 4
            match (addr, word) {
                (0x555, 0xAA) => self.unlock = 10,
                (0x2AA, 0x55) if self.unlock == 10 => self.unlock = 11,
                (0x555, 0xF5) if self.unlock == 11 => {
                    self.mode = self.cfg.boot_mode;
                    self.unlock = 0;
                }
                (4, w) => self.vregs[4] = w as u8,
                _ => self.unlock = 0,
            }
            return;
        }
        // memory space: the AMD-style command sequences of Table 6 (Write Memory Linear / Wrapped, category 3-5)
        if self.busy.is_some() && !(addr == 0x555 && (word == 0x71 || word == 0x70)) {
            if word == 0xB0 {
                self.suspend(t);
            }
            if addr == 0x555 && word == 0x70 {
                self.sren = true;
            }
            return;
        }
        if self.word_prog {
            self.word_prog = false;
            let a = (addr as usize * 2) & (self.mem.len() - 1);
            let old = (self.mem[a] as u16) << 8 | self.mem[a + 1] as u16;
            let mut new = old & word;
            if masked(0) {
                new = (new & 0x00FF) | (old & 0xFF00);
            }
            if masked(1) {
                new = (new & 0xFF00) | (old & 0x00FF);
            }
            self.p2_sr &= !0x80;
            self.sr |= 1;
            self.busy = Some(Busy { job: Job::Program, end: t + 8 * US, apply: vec![(a, (new >> 8) as u8), (a + 1, new as u8)], erase: None });
            return;
        }
        match (self.unlock, addr, word) {
            (3, 0x555, 0xAA) => self.unlock = 4,
            (_, 0x555, 0xAA) => self.unlock = 1,
            (1, 0x2AA, 0x55) => self.unlock = 2,
            (2, 0x555, 0xA0) => {
                self.word_prog = true;
                self.unlock = 0;
            }
            (2, 0x555, 0x80) => self.unlock = 3,
            (4, 0x2AA, 0x55) => self.unlock = 5,
            (5, a, 0x30) => {
                let size = 4096usize;
                let base = ((a as usize * 2) & (self.mem.len() - 1)) & !(size - 1);
                self.p2_sr &= !0x80;
                self.sr |= 1;
                let tt = self.sf.erase_typ(1);
                self.busy = Some(Busy { job: Job::Erase, end: t + tt, apply: vec![], erase: Some((base, size)) });
                self.unlock = 0;
            }
            (5, 0x555, 0x10) => {
                self.p2_sr &= !0x80;
                self.sr |= 1;
                self.busy = Some(Busy { job: Job::Chip, end: t + self.sf.chip_erase_typ(), apply: vec![], erase: Some((0, self.mem.len())) });
                self.unlock = 0;
            }
            (_, 0x555, 0x90) => {
                self.sfdp_armed = true;
                self.unlock = 0;
            }
            (_, 0x555, 0x70) => {
                self.sren = true;
                self.unlock = 0;
            }
            (_, 0x555, 0x71) => {
                self.p2_sr &= !0x30;
                self.unlock = 0;
            }
            (_, _, 0xB0) => self.suspend(t),
            (_, _, 0x30) => self.resume(t),
            _ => self.unlock = 0,
        }
    }
}
