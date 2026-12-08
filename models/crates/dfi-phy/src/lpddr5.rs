// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPDDR5 (JESD209-5C, x16, bank architecture 16B, BL16) behind DFI 6.0.1.
//!
//! CA mapping (DFI 6.0.1 s3.1.2.1, T15): `dfi_cmdaddr[6:0]` is the CA bus at the rising edge of CK, `[13:7]` at the falling edge; one command is one
//! command clock (one phase). `dfi_cs` is the CS pin (active high) of that clock.
//!
//! Clocks (DFI 6.0.1 s2.1, F28 to F30): the command ratio `Rc` is 1 or 2 and the data ratio `Rd` 2 or 4; a data clock is one WCK cycle (two UIs, so one
//! data phase `dfi_wrdata_pN` carries two beats of 16 bits), `ckr = Rd / Rc` is the WCK:CK ratio: 1:1 / 1:2 and 1:2 / 1:4 give WCK:CK 2:1 (CK = DFI clock x
//! Rc), 1:1 / 1:4 gives 4:1. Command phase `p` of DFI clock `n` is CK cycle `n * Rc + p`, data phase `q` is WCK cycle `n * Rd + q`.
//!
//! WCK (s3.4, T34, s4.6): the PHY drives WCK in the state of `dfi_wck_en` / `dfi_wck_toggle` of the data phase that covers the WCK cycle: disabled and STATIC_LOW
//! hold WCK_t low, STATIC_HIGH high, FULL_TOGGLE toggles every UI (the WCK frequency), HALF_TOGGLE every second UI. The encoding is the 6.0.1 one (T34
//! note b: for LPDDR5 with 2:1 WCK:CK the DFI 5.x encoding differs; docs/ref/dfi/versions.md). The memory's WCK synchronisation sequence is the MC's
//! (s4.6: "defined by the memory protocol"); the PHY reflects the state with no change of duration.
//!
//! Timing of this PHY (all "defined here"): `tctrl_delay` 0 (a command reaches the pins in its own CK cycle), `tphy_wrlat = WL * ckr - LEAD` data clocks
//! from the CK cycle of the WR command to `dfi_wrdata_en` with `LEAD = Rd + 9` (the PHY holds the data until the pin time; the lead covers the burst of
//! 8 data clocks and the clock of the last enable), `tphy_wrdata` 0, `trddata_en = RL * ckr` (the enable coincides with the first data clock at the pins),
//! `tphy_rdlat = (Rc - 1) * ckr` (read words are returned in order, up to `Rd` per DFI clock, in the DFI clock of their enable, from the word pointer, which is 0 after every burst of 8 data clocks; the enable of a read that starts in command phase `p` begins in data phase `p * ckr` (the checker places a valid word at the tick of its word), so the latest valid word is `(Rc - 1) * ckr` data clocks after its enable: 0 at Rc 1, 2 at 1:2 / 1:4; found by the mutation run, which fails with one clock less), `dfirw_length` 8
//! (BL16, no link ECC).

use std::collections::{HashMap, VecDeque};

use dfi::{CmdKind, LinkCfg, MemType, Ratio};
use lpddr5::command::{Cmd, CasOps, decode};
use lpddr5::encode::encode;
use lpddr5::generated::{MR1_WL, MR2_RL, NWR, SYNC_RD, SYNC_WR};
use lpddr5::timing::{Options, rate_mbps};
use lpddr5::{Bits, CheckMode, Config, Device, Kind, Org, PinsIn, Violation, Width};

use crate::{DfiIn, DfiOut, Handshakes};

/// DFI clocks `dfi_init_complete` stays low after reset.
pub const INIT_CYCLES: u64 = 6;
/// CK period of the model (ps): CK 800 MHz (the 6400 grade of the device model; the rate is 6400 Mbps at 4:1 and 3200 Mbps at 2:1, Table 204 bands).
pub const TCK_PS: u64 = 1250;

/// The classifier of the LPDDR5 command encoding (JESD209-5C Table 201) for the generic checker.
pub fn classify(_m: MemType, words: &[u32]) -> CmdKind {
    match decode(true, (words[0] & 0x7f) as u8, ((words[0] >> 7) & 0x7f) as u8, Org::B16) {
        Ok(Cmd::Wr { .. }) | Ok(Cmd::Mwr { .. }) => CmdKind::Write,
        Ok(Cmd::Rd { .. }) => CmdKind::Read,
        Ok(Cmd::Ref { .. }) => CmdKind::Refresh,
        _ => CmdKind::Other,
    }
}

/// The CA words of the commands the controllers of this crate send: (rising, falling) CA values packed as `dfi_cmdaddr`.
pub fn pack(c: &Cmd, org: Org) -> u32 {
    let (r1, f1) = encode(c, org);
    r1 as u32 | (f1 as u32) << 7
}

/// A WCK state as the PHY drives it (s3.4: `dfi_wck_en` and the 2-bit `dfi_wck_toggle`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wck {
    Disabled,
    Low,
    High,
    Half,
    Full,
}

struct RdCmd {
    tick: u64,
    word: u64,
}

pub struct Lpddr5Phy {
    dev: Device,
    pins: PinsIn,
    t0: u64,
    gc: u64,
    tck: u64,
    ckr: u64,
    org: Org,
    rc: usize,
    rd: usize,
    /// Data clocks of one burst (8 for BL16, 16 for the BL32 only 8B architecture).
    bw: usize,
    wl: u64,
    rl: u64,
    n: u64,
    wdata: HashMap<u64, u16>,
    rlog: HashMap<u64, Bits>,
    wr_cmds: VecDeque<u64>,
    wr_buf: Vec<u16>,
    rd_cmds: VecDeque<RdCmd>,
    rd_fifo: VecDeque<[u16; 2]>,
    rd_ptr: usize,
    hs: Handshakes,
    /// Write data that arrived too late, without a WRITE command or with a wrong length (a DFI fault; the DFI checker names it).
    pub dropped_writes: u64,
}

impl Lpddr5Phy {
    /// Power up and program the device (reset, initialization, WCK:CK ratio, bank architecture, WL / RL / nWR), as the PHY independent boot sequence
    /// (DFI 6.0.1 s4.2) does before `dfi_init_complete`. `rc` / `rd`: command and data ratio, (1, 2), (1, 4) or (2, 4).
    pub fn new(rc: usize, rd: usize) -> Lpddr5Phy {
        Lpddr5Phy::with_cfg(rc, rd, TCK_PS, 6400, None)
    }

    /// As [`Lpddr5Phy::new`] for another clock period and speed grade (5500 or 6400), and a chosen bank architecture (`None`: BG at 4:1, 16B at 2:1).
    /// The 8B architecture has BL32 only (Table 339): a burst is 16 data clocks, `dfirw_length` 16 (defined here).
    pub fn with_cfg(rc: usize, rd: usize, tck_ps: u64, grade: u32, org: Option<Org>) -> Lpddr5Phy {
        assert!(matches!((rc, rd), (1, 2) | (1, 4) | (2, 4)), "LPDDR5 DFI ratios: 1:1 / 1:2, 1:1 / 1:4 or 1:2 / 1:4");
        let ckr = (rd / rc) as u64;
        let org = org.unwrap_or(if ckr == 4 { Org::Bg } else { Org::B16 });
        let mut cfg = Config::new(Kind::L5, Width::X16, 16, tck_ps, grade).expect("config");
        cfg.options = Options { check: CheckMode::Report, init_div: 1000, ..Options::default() };
        let mut p = Lpddr5Phy {
            dev: Device::new(cfg),
            pins: PinsIn::default(),
            t0: 0,
            gc: 0,
            tck: tck_ps,
            ckr,
            // Tables 12 / 13: 6400 Mbps needs the bank group architecture at 4:1; 16B is limited to 3200 Mbps
            org,
            bw: if org == Org::B8 { 16 } else { 8 },
            rc,
            rd,
            wl: 0,
            rl: 0,
            n: 2 * ckr,
            wdata: HashMap::new(),
            rlog: HashMap::new(),
            wr_cmds: VecDeque::new(),
            wr_buf: Vec::new(),
            rd_cmds: VecDeque::new(),
            rd_fifo: VecDeque::new(),
            rd_ptr: 0,
            hs: Handshakes::default(),
            dropped_writes: 0,
        };
        p.boot();
        p
    }

    /// One CK cycle on the UI grid: `n = 2 * ckr` slots, CK rises at slot 0 and falls at slot `ckr`. `wck`: the WCK state of each of the `ckr` WCK cycles
    /// of the CK cycle, or `None` for the free running clock of the boot sequence.
    fn tick(&mut self, cs: bool, r1: u8, f1: u8, wck: Option<&[Wck]>) {
        let n = self.n;
        for u in 0..n {
            let t = self.t0 + u * self.tck / n;
            let gui = self.gc * n + u;
            if u == 0 {
                self.pins.ck_t = Bits::known(1);
                self.pins.ck_c = Bits::known(0);
                self.pins.cs = Bits::known(cs as u32);
                self.pins.ca = Bits::known(r1 as u32);
            } else if u == self.ckr {
                self.pins.ck_t = Bits::known(0);
                self.pins.ck_c = Bits::known(1);
                self.pins.ca = Bits::known(f1 as u32);
                self.pins.cs = Bits::known(0);
            }
            let hi = match wck {
                None => gui.is_multiple_of(2),
                Some(s) => {
                    let j = (u / 2) as usize;
                    match s[j] {
                        Wck::Disabled | Wck::Low => false,
                        Wck::High => true,
                        Wck::Full => u % 2 == 0,
                        Wck::Half => (self.gc * self.ckr + j as u64).is_multiple_of(2),
                    }
                }
            };
            self.pins.wck_t = Bits::known(if hi { 3 } else { 0 });
            self.pins.wck_c = Bits::known(if hi { 0 } else { 3 });
            match self.wdata.get(&gui) {
                Some(&dq) => {
                    self.pins.dq = Bits::known(dq as u32);
                    self.pins.dmi = Bits::known(0);
                    self.pins.rdqs_t = Bits::known(0);
                }
                None => {
                    self.pins.dq = Bits::x(16);
                    self.pins.dmi = Bits::x(2);
                    self.pins.rdqs_t = Bits::x(2);
                }
            }
            let o = self.dev.eval(t, &self.pins);
            if o.dq_oe != 0 || o.dmi_oe != 0 {
                self.rlog.insert(gui, o.dq);
            }
        }
        self.t0 += self.tck;
        self.gc += 1;
        let old = (self.gc.saturating_sub(300)) * n;
        if self.rlog.len() > 4000 {
            self.rlog.retain(|g, _| *g >= old);
        }
        if self.wdata.len() > 4000 {
            self.wdata.retain(|g, _| *g >= old);
        }
    }

    fn cmd(&mut self, c: Cmd) {
        let (r1, f1) = encode(&c, self.org);
        self.tick(true, r1, f1, None);
    }

    fn idle(&mut self, n: u64) {
        for _ in 0..n {
            self.tick(false, 0, 0, None);
        }
    }

    fn mrw(&mut self, ma: u8, op: u8) {
        self.cmd(Cmd::Mrw1(ma));
        self.cmd(Cmd::Mrw2(op));
        let n = self.dev.timings().nck("tMRD").max(self.dev.timings().nck("tMRW")) + 1;
        self.idle(n);
    }

    fn boot(&mut self) {
        self.pins.reset_n = Bits::known(0);
        self.pins.cs = Bits::known(0);
        self.dev.eval(0, &self.pins);
        self.t0 = 300_000;
        self.pins.reset_n = Bits::known(1);
        let ticks = 2_000_000 / self.tck + 8;
        for _ in 0..ticks {
            self.tick(false, 0, 0, None);
        }
        self.tick(true, 0, 0, None);
        self.idle(4);
        // program: WCK:CK ratio, bank architecture 16B, WL, RL and nWR of the band (Tables 63, 204, 205)
        let ckr = self.ckr as u8;
        let rate = rate_mbps(self.tck, ckr);
        self.mrw(18, if ckr == 2 { 0x80 } else { 0x00 });
        let om = match self.org {
            Org::Bg => 0,
            Org::B8 => 1,
            Org::B16 => 2,
        };
        self.mrw(3, om << 3 | 0b110);
        let wl = SYNC_WR.iter().find(|r| r.0 == ckr && rate >= r.1 && rate <= r.2).map(|r| r.3).expect("WL band");
        let wlcode = MR1_WL.iter().find(|r| r.0 == ckr && r.2 == wl).map(|r| r.1).expect("WL code");
        self.mrw(1, wlcode << 4);
        let rl = SYNC_RD.iter().find(|r| r.0 == 0 && r.1 == ckr && rate >= r.2 && rate <= r.3).expect("RL band");
        let rlcode = MR2_RL.iter().find(|r| r.0 == 0 && r.1 == ckr && r.3 == rl.4).map(|r| r.2).expect("RL code");
        let nwr = NWR.iter().find(|r| r.0 == ckr && rate >= r.2 && rate <= r.3 && r.4[0] >= 0).map(|r| r.1).expect("nWR code");
        self.mrw(2, nwr << 4 | rlcode);
        self.wl = self.dev.latency().wl as u64;
        self.rl = self.dev.latency().rl as u64;
        self.dev.take_violations();
        // the DFI starts on a DFI clock boundary
        while !self.gc.is_multiple_of(self.rc as u64) {
            self.idle(1);
        }
    }

    pub fn wl(&self) -> u64 {
        self.wl
    }
    /// A device timing in CK cycles (tRCD, tRP, tRFCab, tWTR_L, ...).
    pub fn nck(&self, name: &str) -> u64 {
        self.dev.timings().nck(name)
    }
    pub fn rl(&self) -> u64 {
        self.rl
    }
    /// The bank architecture the PHY programmed (BG at 4:1, 16B at 2:1).
    pub fn org(&self) -> Org {
        self.org
    }
    /// WCK cycles (data clocks) per CK cycle.
    pub fn ckr(&self) -> u64 {
        self.ckr
    }

    /// The link the checker is configured with for this PHY.
    pub fn link(&self) -> LinkCfg {
        let ratio = |x: usize| if x == 1 { Ratio::R1 } else if x == 2 { Ratio::R2 } else { Ratio::R4 };
        let mut c = LinkCfg::new(MemType::Lpddr5, ratio(self.rc), ratio(self.rd));
        let lead = self.rd as u64 + self.bw as u64 + 1;
        assert!(self.wl * self.ckr >= lead, "LPDDR5 PHY: WL x WCK:CK = {} is shorter than the {lead} data clocks the PHY needs to gather a burst", self.wl * self.ckr);
        c.timing.tphy_wrlat = (self.wl * self.ckr - lead) as u32;
        c.timing.wck_wr_lead = lead as u32;
        c.timing.trddata_en = (self.rl * self.ckr) as u32;
        c.timing.tphy_rdlat = ((self.rc as u64 - 1) * self.ckr) as u32;
        c.timing.dfirw_length = self.bw as u32;
        // defined here: a PHY update acknowledge waits for the data enables and bursts in flight (up to max(WL, RL) CK cycles plus the longest burst and postamble)
        c.timing.tphyupd_resp = ((self.wl.max(self.rl) + 24) / self.rc as u64) as u32 + 8;
        c.timing.tinit_start = 8;
        c.timing.tinit_complete = 8;
        c.rolling_read = true;
        c
    }

    pub fn device_violations(&self) -> Vec<Violation> {
        self.dev.violations().to_vec()
    }

    pub fn mode_register(&self, ma: u8) -> u8 {
        self.dev.mode_registers().get(ma as usize)
    }

    /// Process one DFI clock.
    pub fn step(&mut self, i: &DfiIn) -> DfiOut {
        let mut out = DfiOut::default();
        let mc = &i.mc;
        let dfi_clk = self.hs.step_count();
        out.phy.init_complete = dfi_clk >= INIT_CYCLES;
        let ckr = self.ckr as usize;

        // command interface: one CK cycle per command phase, the WCK state of the data phases of that CK cycle
        for p in 0..self.rc {
            let ph = mc.cmd[p];
            let cs = ph.cs != 0;
            let (r1, f1) = ((ph.cmdaddr & 0x7f) as u8, ((ph.cmdaddr >> 7) & 0x7f) as u8);
            let st: Vec<Wck> = (0..ckr)
                .map(|j| {
                    let d = &mc.data[p * ckr + j];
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
                })
                .collect();
            self.tick(cs, r1, f1, Some(&st));
            if cs {
                let g = self.gc - 1;
                match decode(true, r1, f1, self.org) {
                    Ok(Cmd::Wr { bl32: false, .. }) => self.wr_cmds.push_back(g),
                    Ok(Cmd::Rd { bl32: false, .. }) => self.rd_cmds.push_back(RdCmd { tick: g, word: 0 }),
                    _ => {}
                }
            }
        }

        // write data: 16 UIs per write, gathered from the enabled data clocks
        for q in 0..self.rd {
            if mc.data[q].wrdata_en {
                self.wr_buf.push(i.wrdata[q][0]);
                self.wr_buf.push(i.wrdata[q][1]);
                if self.wr_buf.len() == 2 * self.bw {
                    self.finish_write();
                }
            } else if !self.wr_buf.is_empty() {
                self.wr_buf.clear();
                self.dropped_writes += 1;
            }
        }

        // read data: words the device has driven by now, in order, up to Rd per DFI clock
        let done = self.gc * self.n;
        while let Some(r) = self.rd_cmds.front_mut() {
            let base = (r.tick + self.rl) * self.n + 2 * r.word;
            if base + 1 >= done {
                break;
            }
            let g = |s: u64| self.rlog.get(&s).map(|b| (b.val & !b.unk) as u16).unwrap_or(0xdead);
            let w = [g(base), g(base + 1)];
            r.word += 1;
            if r.word == self.bw as u64 {
                self.rd_cmds.pop_front();
            }
            self.rd_fifo.push_back(w);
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
        let Some(g) = self.wr_cmds.pop_front() else {
            self.wr_buf.clear();
            self.dropped_writes += 1;
            return;
        };
        let base = (g + self.wl) * self.n;
        if base < self.gc * self.n {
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

impl crate::DfiPhyModel for Lpddr5Phy {
    fn mem(&self) -> MemType {
        MemType::Lpddr5
    }
    fn link(&self) -> LinkCfg {
        Lpddr5Phy::link(self)
    }
    fn classifier(&self) -> Box<dyn dfi::Classifier> {
        Box::new(classify)
    }
    fn step(&mut self, i: &DfiIn) -> DfiOut {
        Lpddr5Phy::step(self, i)
    }
    fn request_phyupd(&mut self) {
        Lpddr5Phy::request_phyupd(self)
    }
    fn device_violations(&self) -> Vec<(String, String)> {
        Lpddr5Phy::device_violations(self).iter().map(|v| (v.rule.name().to_string(), v.to_string())).collect()
    }
    fn mode_register(&self, ma: u8) -> u8 {
        Lpddr5Phy::mode_register(self, ma)
    }
}

/// `CasOps` with only the synchronisation bits (for the controllers of this crate's tests).
pub fn cas(ws_wr: bool, ws_rd: bool) -> Cmd {
    Cmd::Cas(CasOps { ws_wr, ws_rd, ws_fs: false, dc: 0, wrx: false, wxsa: false, wxsb_b3: false })
}
