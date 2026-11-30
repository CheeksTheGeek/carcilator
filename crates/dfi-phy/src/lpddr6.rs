// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPDDR6 (JESD209-6, one sub-channel of a 12-DQ x 24-beat device, DDR command mode, BL24) behind DFI 6.0.1.
//!
//! What DFI 6.0.1 defines for LPDDR6 and what is "defined here":
//! * CA (s3.1.2.2, T16): `dfi_cmdaddr[3:0]` is the CA bus at the rising edge of CK, `[7:4]` at the falling edge (`[7:4]` are not used in SDR command mode,
//!   which this PHY does not implement); one DDR command is two command clocks, `dfi_cs` high in both (s4.3.5.2, F31 to F34), the timing reference of the
//!   command is its second clock (T54: CMD2).
//! * Clocks (s2.1, F31 to F34): command ratio 1:1 with data ratio 1:2, or command ratio 1:2 with data ratio 1:4; a data clock is one WCK cycle (WCK = 2 x CK),
//!   so a data phase `dfi_wrdata_pN` carries two beats. The DFI command must start on the even CK cycle of the CK synchronization (s4.3.5.2): DFI clock `n` is
//!   CK cycle `gc0 + n * Rc` with `gc0` even, and the controller of this crate starts commands in phase 0 only.
//! * WCK (s3.4, T34, s4.6, F88 / F89): the PHY drives WCK in the state of `dfi_wck_en` / `dfi_wck_toggle` of the data phase that covers the WCK cycle.
//! * The packet. DFI 6.0.1 carries no LPDDR6 packet format: `dfi_wrdata` / `dfi_rddata` are "DFI Data Width" buses with side bands for ECC, DBI and
//!   CRC (T28, T31), and no clause maps the 12 x 24 packet of JESD209-6 s2.4.2 onto them. Defined here: one data phase carries the 12 DQ of two consecutive beats of one
//!   sub-channel in pin order (`wrdata_pN[11:0]` = beat 2k, `[27:16]` = beat 2k + 1 of the u16 pair), the controller forms the packet (payload bits to beats,
//!   `lpddr6::packet`), the PHY does not interpret it. A packet is 12 data clocks (`dfirw_length` 12). Only sub-channel 0 is modelled; the pins of sub-channel 1
//!   receive the same clock and CA and no data.
//!
//! Timing of this PHY (defined here): `tctrl_delay` 0, `tphy_wrlat = 2 * WL - LEAD` data clocks from the clock of CMD2 with `LEAD = Rd + 13` (the PHY holds the
//! data until the pin time), `trddata_en = 2 * RL`, `tphy_rdlat = (2 + 2 * RL) mod Rd` at Rc 2 and 0 at Rc 1 (a word comes back in the DFI clock of its enable, from the word pointer, which bursts of 12 data clocks keep at 0; see lpddr5.rs), `dfirw_length` 12.

use std::collections::{HashMap, VecDeque};

use dfi::{CmdKind, LinkCfg, MemType, Ratio};
use lpddr6::command::{decode, encode};
use lpddr6::config::Uninit;
use lpddr6::{Bits, Cmd, Config, Device, Frame, Options, PinsIn, Violation};

use crate::{DfiIn, DfiOut, Handshakes};

/// DFI clocks `dfi_init_complete` stays low after reset.
pub const INIT_CYCLES: u64 = 6;
/// CK period (ps) and the MR1 band the model runs at (JESD209-6 Tables 49 to 72).
pub const TCK_PS: u32 = 1252;
pub const BAND: u8 = 4;

fn frame(w0: u32, w1: u32, cs2: bool) -> Frame {
    let k = Bits::known;
    Frame { cs1: k(1), r1: k(w0 & 0xf), f1: k((w0 >> 4) & 0xf), cs2: k(cs2 as u32), r2: k(w1 & 0xf), f2: k((w1 >> 4) & 0xf) }
}

/// The classifier of the LPDDR6 command encoding (JESD209-6 Table 254) for the generic checker.
pub fn classify(_m: MemType, words: &[u32]) -> CmdKind {
    match decode(&frame(words[0], words[1], true), false) {
        Ok(Cmd::Wr { .. }) => CmdKind::Write,
        Ok(Cmd::Rd { .. }) => CmdKind::Read,
        Ok(Cmd::Ref { .. }) => CmdKind::Refresh,
        _ => CmdKind::Other,
    }
}

/// The two `dfi_cmdaddr` words of a command: `{falling edge CA, rising edge CA}` of the first and of the second command clock.
pub fn pack(c: &Cmd) -> [u32; 2] {
    let f = encode(c);
    let v = |b: Bits| b.val & 0xf;
    [v(f.r1) | v(f.f1) << 4, v(f.r2) | v(f.f2) << 4]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wck {
    Disabled,
    Low,
    High,
    Half,
    Full,
}

pub struct Lpddr6Phy {
    dev: Device,
    pins: PinsIn,
    ui: u64,
    tck: u64,
    /// CK cycles done and UI steps done.
    gc: u64,
    rc: usize,
    rd: usize,
    wl: u64,
    rl: u64,
    trfc_ck: u64,
    tras: u64,
    trppb: u64,
    trpab: u64,
    trcd: u64,
    twtr: u64,
    wdata: HashMap<u64, u16>,
    rlog: HashMap<u64, u16>,
    first: Option<(u32, u64)>,
    wr_cmds: VecDeque<u64>,
    wr_buf: Vec<u16>,
    rd_cmds: VecDeque<(u64, u64)>,
    rd_fifo: VecDeque<[u16; 2]>,
    rd_ptr: usize,
    hs: Handshakes,
    viols: Vec<Violation>,
    reset_release: u64,
    pub dropped_writes: u64,
}

impl Lpddr6Phy {
    /// Power up and program the device (reset, the CK synchronizing NOP, the MR1 band write) as the PHY independent boot sequence (DFI 6.0.1 s4.2). `rc` / `rd`:
    /// command and data ratio, (1, 2) or (2, 4).
    pub fn new(rc: usize, rd: usize) -> Lpddr6Phy {
        assert!(matches!((rc, rd), (1, 2) | (2, 4)), "LPDDR6 DFI ratios: 1:1 / 1:2 or 1:2 / 1:4");
        let opt = Options { fast_init: Some((10_000, 10_000)), uninit: Uninit::Zero, ..Options::default() };
        let cfg = Config::new(TCK_PS, 16, opt).expect("config");
        let ui = TCK_PS as u64 / 4;
        let mut p = Lpddr6Phy {
            dev: Device::new(cfg),
            pins: PinsIn::default(),
            ui,
            tck: TCK_PS as u64,
            gc: 0,
            rc,
            rd,
            wl: 0,
            rl: 0,
            trfc_ck: 0,
            tras: 0,
            trppb: 0,
            trpab: 0,
            trcd: 0,
            twtr: 0,
            wdata: HashMap::new(),
            rlog: HashMap::new(),
            first: None,
            wr_cmds: VecDeque::new(),
            wr_buf: Vec::new(),
            rd_cmds: VecDeque::new(),
            rd_fifo: VecDeque::new(),
            rd_ptr: 0,
            hs: Handshakes::default(),
            viols: Vec::new(),
            reset_release: 20_000 / ui + 1,
            dropped_writes: 0,
        };
        p.boot();
        p
    }

    /// One CK cycle: 4 UI steps, CK high in the first two. `cs`, `r`, `f`: chip select and the CA of the rising and falling edge; `wck`: the state of the two
    /// WCK cycles of the CK cycle.
    fn tick(&mut self, cs: bool, r: u32, f: u32, wck: [Wck; 2]) {
        for i in 0..4u64 {
            let s = self.gc * 4 + i;
            let ck = i < 2;
            let hi = match wck[(i / 2) as usize] {
                Wck::Disabled | Wck::Low => false,
                Wck::High => true,
                Wck::Full => s & 1 == 1,
                Wck::Half => (s >> 1) & 1 == 1,
            };
            let dq = self.wdata.get(&s).map(|&v| Bits::known(v as u32 & 0xfff)).unwrap_or(Bits::x(12));
            self.pins.reset_n = Bits::known((s >= self.reset_release) as u32);
            for sc in self.pins.sc.iter_mut() {
                sc.ck_t = Bits::known(ck as u32);
                sc.ck_c = Bits::known(!ck as u32);
                sc.wck_t = Bits::known(hi as u32);
                sc.wck_c = Bits::known(!hi as u32);
                sc.cs = Bits::known((cs && ck) as u32);
                sc.ca = Bits::known(if ck { r } else { f });
                sc.dq = dq;
            }
            let o = self.dev.eval(s * self.ui, &self.pins);
            self.viols.extend(self.dev.take_violations());
            if o.sc[0].dq_oe != 0 {
                self.rlog.insert(s, o.sc[0].dq.val as u16);
            }
        }
        self.gc += 1;
        if self.rlog.len() > 4000 {
            let old = self.gc.saturating_sub(300) * 4;
            self.rlog.retain(|g, _| *g >= old);
        }
        if self.wdata.len() > 4000 {
            let old = self.gc.saturating_sub(300) * 4;
            self.wdata.retain(|g, _| *g >= old);
        }
    }

    fn boot(&mut self) {
        let tck = self.tck;
        let c0 = (60_000 / tck + 2) & !1;
        let c1 = (c0 + 2 + 2_000_000 / tck + 4) & !1;
        let mut sched: HashMap<u64, (bool, u32, u32)> = HashMap::new();
        let mut put = |c: u64, cmd: Cmd| {
            let f = encode(&cmd);
            sched.insert(c, (f.cs1.val != 0, f.r1.val, f.f1.val));
            sched.insert(c + 1, (f.cs2.val != 0, f.r2.val, f.f2.val));
        };
        put(c0, Cmd::Nop);
        put(c1, Cmd::Mrw1 { ma: 1, bc: false });
        put(c1 + 2, Cmd::Mrw2 { op: BAND });
        let cur = (c1 + 24) & !1;
        while self.gc < cur {
            let (cs, r, f) = sched.get(&self.gc).copied().unwrap_or((false, 0, 0));
            self.tick(cs, r, f, [Wck::Disabled; 2]);
        }
        self.viols.clear();
        let tm = self.dev.tm(0).expect("band");
        self.wl = tm.lat.wl as u64;
        self.rl = tm.lat.rl as u64;
        self.tras = tm.tras as u64;
        self.trppb = tm.trppb as u64;
        self.trpab = tm.trpab as u64;
        self.trcd = tm.trcdr.max(tm.trcdw) as u64;
        self.twtr = tm.twtr_l.max(tm.twtr_s) as u64;
        self.trfc_ck = self.dev.config().trfc_ab_ns().map(|n| self.dev.config().ns_to_nck(n as f64) as u64).unwrap_or(400);
        // the DFI starts on an even CK cycle and a DFI clock boundary
        while !self.gc.is_multiple_of(2) || !self.gc.is_multiple_of(self.rc as u64) {
            self.tick(false, 0, 0, [Wck::Disabled; 2]);
        }
    }

    pub fn wl(&self) -> u64 {
        self.wl
    }
    pub fn rl(&self) -> u64 {
        self.rl
    }
    /// Device timings in CK cycles: ACT to column command, row active time, per bank / all bank precharge, write to read, all bank refresh.
    pub fn timings(&self) -> (u64, u64, u64, u64, u64, u64) {
        (self.trcd, self.tras, self.trppb, self.trpab, self.twtr, self.trfc_ck)
    }

    /// The link the checker is configured with for this PHY.
    pub fn link(&self) -> LinkCfg {
        let ratio = |x: usize| if x == 1 { Ratio::R1 } else if x == 2 { Ratio::R2 } else { Ratio::R4 };
        let mut c = LinkCfg::new(MemType::Lpddr6 { sdr: false }, ratio(self.rc), ratio(self.rd));
        let lead = self.rd as u64 + 13;
        assert!(2 * self.wl > lead, "WL {} too short for the write data lead of {lead} data clocks", self.wl);
        c.timing.tphy_wrlat = (2 * self.wl - lead) as u32;
        c.timing.wck_wr_lead = lead as u32;
        c.timing.trddata_en = (2 * self.rl) as u32;
        // the enable of a read starts in data phase (2 * (k + 1) + 2 * RL) mod Rd with k even (command clock of CMD1); the word pointer is 0 after every burst
        c.timing.tphy_rdlat = if self.rc == 2 { ((2 + 2 * self.rl) % self.rd as u64) as u32 } else { 0 };
        c.timing.dfirw_length = 12;
        c.timing.tinit_start = 8;
        c.timing.tinit_complete = 8;
        c.rolling_read = true;
        c
    }

    pub fn device_violations(&self) -> Vec<Violation> {
        self.viols.clone()
    }

    pub fn mode_register(&self, ma: u8) -> u8 {
        self.dev.mode_registers(0).op(ma)
    }

    /// Process one DFI clock.
    pub fn step(&mut self, i: &DfiIn) -> DfiOut {
        let mut out = DfiOut::default();
        let mc = &i.mc;
        out.phy.init_complete = self.hs.step_count() >= INIT_CYCLES;

        for p in 0..self.rc {
            let ph = mc.cmd[p];
            let cs = ph.cs != 0;
            let (r, f) = (ph.cmdaddr & 0xf, (ph.cmdaddr >> 4) & 0xf);
            let st: [Wck; 2] = std::array::from_fn(|j| {
                let d = &mc.data[p * 2 + j];
                if !d.wck_en {
                    Wck::Disabled
                } else {
                    match d.wck_toggle & 3 {
                        0 => Wck::Low,
                        1 => Wck::High,
                        2 => Wck::Half,
                        _ => Wck::Full,
                    }
                }
            });
            let cyc = self.gc;
            self.tick(cs, r, f, st);
            match self.first.take() {
                None if cs => self.first = Some((ph.cmdaddr, cyc)),
                None => {}
                Some((w0, c0)) => match decode(&frame(w0, ph.cmdaddr, cs), false) {
                    Ok(Cmd::Wr { long: false, .. }) => self.wr_cmds.push_back(c0),
                    Ok(Cmd::Rd { long: false, .. }) => self.rd_cmds.push_back((c0, 0)),
                    _ => {}
                },
            }
        }

        // write data: 24 beats per write, gathered from the enabled data clocks
        for q in 0..self.rd {
            if mc.data[q].wrdata_en {
                self.wr_buf.push(i.wrdata[q][0]);
                self.wr_buf.push(i.wrdata[q][1]);
                if self.wr_buf.len() == 24 {
                    self.finish_write();
                }
            } else if !self.wr_buf.is_empty() {
                self.wr_buf.clear();
                self.dropped_writes += 1;
            }
        }

        // read data: words (two beats) the device has driven by now, in order, up to Rd per DFI clock
        let done = self.gc * 4;
        while let Some(&(c0, w)) = self.rd_cmds.front() {
            let base = (c0 + 1 + self.rl) * 4 + 2 * w;
            if base + 1 >= done {
                break;
            }
            let g = |s: u64| self.rlog.get(&s).copied().unwrap_or(0xdead);
            self.rd_fifo.push_back([g(base), g(base + 1)]);
            if w + 1 == 12 {
                self.rd_cmds.pop_front();
            } else {
                self.rd_cmds.front_mut().unwrap().1 = w + 1;
            }
        }
        let take = self.rd_fifo.len().min(self.rd);
        for k in 0..take {
            let pos = (self.rd_ptr + k) % self.rd;
            out.phy.rddata_valid[pos] = true;
            out.rddata[pos] = self.rd_fifo.pop_front().unwrap();
        }
        self.rd_ptr = (self.rd_ptr + take) % self.rd;

        self.hs.respond(mc, &mut out.phy);
        out
    }

    fn finish_write(&mut self) {
        let Some(c0) = self.wr_cmds.pop_front() else {
            self.wr_buf.clear();
            self.dropped_writes += 1;
            return;
        };
        let base = (c0 + 1 + self.wl) * 4;
        if base < self.gc * 4 {
            self.dropped_writes += 1;
        } else {
            for (k, d) in self.wr_buf.iter().enumerate() {
                self.wdata.insert(base + k as u64, *d);
            }
        }
        self.wr_buf.clear();
    }

    pub fn request_phyupd(&mut self) {
        self.hs.request_phyupd();
    }
}

impl crate::DfiPhyModel for Lpddr6Phy {
    fn mem(&self) -> MemType {
        MemType::Lpddr6 { sdr: false }
    }
    fn link(&self) -> LinkCfg {
        Lpddr6Phy::link(self)
    }
    fn classifier(&self) -> Box<dyn dfi::Classifier> {
        Box::new(classify)
    }
    fn step(&mut self, i: &DfiIn) -> DfiOut {
        Lpddr6Phy::step(self, i)
    }
    fn request_phyupd(&mut self) {
        Lpddr6Phy::request_phyupd(self)
    }
    fn device_violations(&self) -> Vec<(String, String)> {
        Lpddr6Phy::device_violations(self).iter().map(|v| (v.rule.name().to_string(), v.to_string())).collect()
    }
    fn mode_register(&self, ma: u8) -> u8 {
        Lpddr6Phy::mode_register(self, ma)
    }
}
