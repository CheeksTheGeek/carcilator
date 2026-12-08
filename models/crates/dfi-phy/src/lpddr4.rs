// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPDDR4 (JESD209-4E, x16, one channel, BL16) behind a DFI link, 1:1 or 1:2 frequency ratio.
//!
//! DFI 6.0.1 removed LPDDR4 (its revision history: "Removed DDR/2/3/4 and LPDDR/2/3/4 support"), so the clauses cited here are those of DFI 4.0 and DFI 5.2
//! (`/root/hw-specs/dfi`; extracts in /mnt/ssd/carc-models-specs/dfi), which the checker of `crates/dfi` applies with `MemType::Lpddr4`:
//!
//! * CA mapping (4.0 / 5.2 s3.1.1, "Mapping the CA Bus to the dfi_address Bus": "For LPDDR4, the CA bus is a SDR (single data rate) CA bus and is only 6 bits wide"):
//!   CA[5:0] of one memory clock is `dfi_cmdaddr[5:0]` of one command phase; `dfi_cs_pN` is the CS pin of that clock. A memory command is two clocks with CS high in the
//!   first, a column command two such groups, {WRITE-1 / READ-1, CAS-2} (5.2 Table 48: "4 clock SDR command: {CMD-1, CMD-1, CAS-2, CAS-2}").
//! * `dfi_reset_n` and `dfi_cke_pN` (4.0 / 5.2 s3.1, "dfi_reset_n is specific to DDR3, DDR4 and LPDDR4 DRAMs") cross the DFI: the memory power-up and mode register
//!   programming belong to the controller, the PHY passes the pins (it raises `dfi_init_complete` after [`INIT_CYCLES`] clocks and holds no memory state of its own).
//! * Ratio (4.0 s4.9 Figures 45 / 51, 5.2 Figures 28 / 84): command phase `p` of DFI clock `n` is memory clock `n * R + p`, data phase `q` is data clock `n * R + q`;
//!   a data clock is one memory clock (two beats of 16 bits, so one `dfi_wrdata_pN` is `[u16; 2]`). Only equal command and data ratios (1:1, 1:2) exist for LPDDR4.
//! * Timing reference (4.0 s4.5.1 / s4.7.1, 5.2 s4.7.6.2): "DFI timing parameters for read and write commands will be referenced from the second tick of the second
//!   command in the same manner that JEDEC LPDDR4 references RL and WL", i.e. the 2nd CAS-2 clock, the 4th clock of the column command.
//!
//! Timing of this PHY (all "defined here", the specification leaves the values to the PHY): the write data enable of data clock `d` reaches the pins as the beat pair
//! whose first DQS_t edge is `LEAD` (2) memory clocks later, so `tphy_wrlat = WL + 1 - LEAD` (the first DQS_t rising edge is WL + 1 clocks after the 4th clock of the
//! WRITE, JESD209-4E Figure "Write Timing"); the PHY needs no matching of enables to commands, it is a delay line plus the strobe waveform. `tphy_wrdata` is 0.
//! `trddata_en = RL` (the enable coincides with the first data clock at the pins). Read data of a RD is captured from the device at every CK edge while it drives DQ and
//! DQS (the first 16 beats from RL - 1 clocks after the command, all inside ten clocks), returned as eight words 14 clocks after RL (a read that the device does not
//! answer, from a closed bank, is returned as zeros: a read enable is always answered), in order, up to `R` words per DFI clock from the word pointer: `tphy_rdlat` is
//! [`RDLAT`] data clocks. `dfirw_length` is 8 (BL16, no link ECC).

use std::collections::{BTreeMap, VecDeque};

use dfi::{CmdKind, LinkCfg, MemType, Ratio};
use lpddr4::spec::{LAT_X16, band_of_tck};
use lpddr4::{Bits, ChanOut, Config, Device, PinsIn, Violation};

use crate::{DfiIn, DfiOut, Handshakes};

/// DFI clocks `dfi_init_complete` stays low after the start.
pub const INIT_CYCLES: u64 = 6;
/// Memory clocks between the write data enable of a data clock and its first DQS_t edge at the pins.
pub const LEAD: i64 = 2;
/// `tphy_rdlat` in data clocks: the read data of a RD is complete 14 clocks after RL, returned at up to R words per DFI clock.
pub const RDLAT: u32 = 24;
/// Memory clocks after RL at which the 16 beats of a read are collected.
const COLLECT: i64 = 14;

/// The classifier of the LPDDR4 command encoding (JESD209-4E Table 175, first clock of a two-clock group: WRITE-1 `CA[4:0]` = L L H L L, READ-1 L H L L L; bit i is
/// CA i) for the generic checker. The CAS-2 group is `Other`.
pub fn classify(_m: MemType, words: &[u32]) -> CmdKind {
    match words[0] & 0x1f {
        0b00100 => CmdKind::Write,
        0b00010 => CmdKind::Read,
        _ => CmdKind::Other,
    }
}

#[derive(Clone, Copy)]
enum Pin {
    Reset,
    Ck,
    Cke,
    Cs,
    Ca,
    Dq,
    DqsT,
    DqsC,
    Dmi,
}

#[derive(Clone, Copy)]
struct Ev {
    pin: Pin,
    v: Bits,
    en: u32,
}

#[derive(Clone, Copy, Default)]
struct Ctl {
    dq: Bits,
    dq_en: u32,
    dqs_t: Bits,
    dqs_c: Bits,
    dqs_en: u32,
    dmi: Bits,
    dmi_en: u32,
}

struct PendRead {
    /// Memory clock at which the data of this read is complete (collect then).
    due: i64,
    t0: u64,
}

pub struct Lpddr4Phy {
    dev: Device,
    violations: Vec<Violation>,
    tck: u64,
    t0: u64,
    cyc: i64,
    r: usize,
    wl: i64,
    rl: i64,
    ev: BTreeMap<u64, Vec<Ev>>,
    pins: PinsIn,
    ctl: Ctl,
    out: ChanOut,
    edge_now: bool,
    beats: Vec<(u64, u16)>,
    reads: Vec<PendRead>,
    last_reset: bool,
    /// Clocks left of a column command being decoded (WRITE-1 / READ-1 seen) and whether it is a read.
    col: Option<(u8, bool)>,
    rd_fifo: VecDeque<[u16; 2]>,
    rd_ptr: usize,
    hs: Handshakes,
    /// Reads whose burst did not show exactly 16 beats (a fault run that reads a closed bank): answered with zeros.
    pub short_reads: u64,
}

impl Lpddr4Phy {
    /// A PHY and device for the configuration (one channel); `r` is the frequency ratio, 1 or 2 (command and data).
    pub fn new(cfg: Config, r: usize) -> Lpddr4Phy {
        assert!(matches!(r, 1 | 2), "LPDDR4 DFI ratios: 1:1 or 1:2");
        assert_eq!(cfg.channels, 1, "the PHY drives one channel");
        let tck = cfg.tck_ps as u64;
        let lat = LAT_X16[band_of_tck(cfg.tck_ps).expect("clock outside the LPDDR4 latency bands")];
        let mut p = Lpddr4Phy {
            dev: Device::new(cfg),
            violations: vec![],
            tck,
            t0: 2 * tck,
            cyc: 0,
            r,
            wl: lat.wl_a as i64,
            rl: lat.rl as i64,
            ev: BTreeMap::new(),
            pins: PinsIn::default(),
            ctl: Ctl::default(),
            out: ChanOut::default(),
            edge_now: false,
            beats: vec![],
            reads: vec![],
            last_reset: false,
            col: None,
            rd_fifo: VecDeque::new(),
            rd_ptr: 0,
            hs: Handshakes::default(),
            short_reads: 0,
        };
        p.pins.reset_n = Bits::known(0);
        p.pins.ch[0].ck_t = Bits::known(0);
        p.pins.ch[0].ck_c = Bits::known(1);
        p.pins.ch[0].cke = Bits::known(0);
        p.pins.ch[0].cs = Bits::known(0);
        p.pins.ch[0].ca = Bits::known(0);
        p.eval_at(0);
        p
    }

    /// The link the checker is configured with for this PHY.
    pub fn link(&self) -> LinkCfg {
        let ratio = if self.r == 1 { Ratio::R1 } else { Ratio::R2 };
        let mut c = LinkCfg::new(MemType::Lpddr4, ratio, ratio);
        assert!(self.wl + 1 >= LEAD, "LPDDR4 PHY: WL {} is shorter than the PHY lead", self.wl);
        c.timing.tphy_wrlat = (self.wl + 1 - LEAD) as u32;
        c.timing.trddata_en = self.rl as u32;
        c.timing.tphy_rdlat = RDLAT;
        c.timing.dfirw_length = 8;
        // defined here: a PHY update acknowledge waits for the data enables and bursts in flight
        c.timing.tphyupd_resp = ((self.wl.max(self.rl) + 24) / self.r as i64) as u32 + 8;
        c.timing.tinit_start = 8;
        c.timing.tinit_complete = 8;
        c.rolling_read = true;
        c
    }

    pub fn wl(&self) -> i64 {
        self.wl
    }
    pub fn rl(&self) -> i64 {
        self.rl
    }
    pub fn ratio(&self) -> usize {
        self.r
    }
    /// The device model (state inspection by tests).
    pub fn device(&self) -> &Device {
        &self.dev
    }
    /// Device checker violations so far.
    pub fn device_violations(&self) -> Vec<Violation> {
        self.violations.clone()
    }
    pub fn mode_register(&self, ma: u8) -> u8 {
        self.dev.mode_registers(0).op(ma as usize)
    }
    pub fn request_phyupd(&mut self) {
        self.hs.request_phyupd();
    }

    fn edge(&self, cyc: i64) -> u64 {
        self.t0 + cyc as u64 * self.tck
    }

    fn put(&mut self, t: u64, pin: Pin, v: Bits, en: u32) {
        self.ev.entry(t).or_default().push(Ev { pin, v, en });
    }

    fn apply(&mut self, e: Ev) {
        let c = &mut self.pins.ch[0];
        match e.pin {
            Pin::Reset => self.pins.reset_n = e.v,
            Pin::Ck => {
                self.edge_now = true;
                c.ck_t = e.v;
                c.ck_c = Bits::new(!e.v.val & 1, e.v.unk);
            }
            Pin::Cke => c.cke = e.v,
            Pin::Cs => c.cs = e.v,
            Pin::Ca => c.ca = e.v,
            Pin::Dq => {
                self.ctl.dq = e.v;
                self.ctl.dq_en = e.en;
            }
            Pin::DqsT => {
                self.ctl.dqs_t = e.v;
                self.ctl.dqs_en = e.en;
            }
            Pin::DqsC => self.ctl.dqs_c = e.v,
            Pin::Dmi => {
                self.ctl.dmi = e.v;
                self.ctl.dmi_en = e.en;
            }
        }
    }

    /// Resolve every bidirectional pin: the device drives it where its output enable is set, the PHY where it drives, else the bus floats (X).
    fn merge(&mut self) {
        let (k, o) = (self.ctl, self.out);
        let net = |ctl: Bits, en: u32, dev: Bits, oe: u32, width: u32| -> Bits {
            let (mut v, mut u) = (0, 0);
            for i in 0..width {
                let m = 1 << i;
                if oe & m != 0 {
                    v |= dev.val & m;
                    u |= dev.unk & m;
                } else if en & m != 0 {
                    v |= ctl.val & m;
                    u |= ctl.unk & m;
                } else {
                    u |= m;
                }
            }
            Bits::new(v, u)
        };
        let p = &mut self.pins.ch[0];
        p.dq = net(k.dq, k.dq_en, o.dq, o.dq_oe, 16);
        p.dqs_t = net(k.dqs_t, k.dqs_en, o.dqs_t, o.dqs_oe, 2);
        p.dqs_c = net(k.dqs_c, k.dqs_en, o.dqs_c, o.dqs_oe, 2);
        p.dmi = net(k.dmi, k.dmi_en, o.dmi, o.dmi_oe, 2);
    }

    fn eval_at(&mut self, t: u64) {
        for _ in 0..4 {
            self.merge();
            let before = self.pins;
            let out = self.dev.eval(t, &before);
            self.out = out.ch[0];
            self.merge();
            if self.pins == before {
                break;
            }
        }
        let edge = std::mem::take(&mut self.edge_now);
        let o = self.out;
        if edge && o.dq_oe != 0 && o.dqs_oe != 0 && self.beats.last().map(|b| b.0) != Some(t) {
            self.beats.push((t, o.dq.val as u16));
        }
        self.violations.extend(self.dev.take_violations());
    }

    fn step_to(&mut self, t: u64) {
        while let Some(&x) = self.ev.keys().next() {
            if x > t {
                break;
            }
            for e in self.ev.remove(&x).unwrap() {
                self.apply(e);
            }
            self.eval_at(x);
        }
        self.eval_at(t);
    }

    /// The write waveform of one data clock `d` (two beats): its first DQS_t rising edge is at memory clock `d + LEAD`, two clocks of preamble before it when the
    /// strobe is not already driven, DQ / DMI centred on every DQS edge (DMI low: no mask). A burst is a run of consecutive data clocks: the releases (Hi-Z) of the
    /// previous word that this word's preamble would overlap are cancelled and the strobe stays low until its first edge (the chained burst, tWPST, or a long enough
    /// low time, tWPRE), so a burst is released once, after its last word.
    fn drive_word(&mut self, d: i64, w: [u16; 2]) {
        let tck = self.tck as i64;
        let first = self.edge(d + LEAD) as i64;
        let pre = first - 2 * tck;
        let mut chained = false;
        for (_, v) in self.ev.range_mut(pre as u64..) {
            let n = v.len();
            v.retain(|e| !(matches!(e.pin, Pin::Dq | Pin::Dmi | Pin::DqsT | Pin::DqsC) && e.en == 0));
            chained |= v.len() != n;
        }
        if !chained {
            self.put(pre as u64, Pin::DqsT, Bits::known(0), 3);
            self.put(pre as u64, Pin::DqsC, Bits::known(3), 3);
        }
        for (i, &x) in w.iter().enumerate() {
            let te = first + (i as i64 * tck) / 2;
            let lvl = if i % 2 == 0 { 3 } else { 0 };
            self.put(te as u64, Pin::DqsT, Bits::known(lvl), 3);
            self.put(te as u64, Pin::DqsC, Bits::known(3 - lvl), 3);
            let tq = (te - tck / 4) as u64;
            self.put(tq, Pin::Dq, Bits::known(x as u32), 0xFFFF);
            self.put(tq, Pin::Dmi, Bits::known(0), 3);
        }
        let last = first + tck / 2;
        self.put((last + tck / 4 + 1) as u64, Pin::Dq, Bits::x(16), 0);
        self.put((last + tck / 4 + 1) as u64, Pin::Dmi, Bits::x(2), 0);
        self.put((last + tck) as u64, Pin::DqsT, Bits::x(2), 0);
        self.put((last + tck) as u64, Pin::DqsC, Bits::x(2), 0);
    }

    /// One memory clock: the control pins centred a quarter clock before the rising CK edge, the device evaluated through the clock, finished reads collected.
    fn tick(&mut self, reset_n: bool, cke: bool, cs: bool, ca: u8) {
        let k = self.cyc;
        self.cyc += 1;
        let (t, tck) = (self.edge(k), self.tck);
        let setup = t - tck / 4;
        if reset_n != self.last_reset {
            self.last_reset = reset_n;
            self.put(setup, Pin::Reset, Bits::known(reset_n as u32), 0);
        }
        self.put(setup, Pin::Cke, Bits::known(cke as u32), 0);
        self.put(setup, Pin::Cs, Bits::known(cs as u32), 0);
        self.put(setup, Pin::Ca, Bits::known(ca as u32), 0);
        self.put(t, Pin::Ck, Bits::known(1), 0);
        self.put(t + tck / 2, Pin::Ck, Bits::known(0), 0);
        // a column command is four clocks from its first (WRITE-1 / READ-1); a read is collected from the clock of its 4th
        match self.col.take() {
            Some((1, is_rd)) => {
                if is_rd {
                    self.reads.push(PendRead { due: k + self.rl + COLLECT, t0: t });
                }
            }
            Some((n, is_rd)) => self.col = Some((n - 1, is_rd)),
            None if cs => match ca & 0x1f {
                0b00100 => self.col = Some((3, false)),
                0b00010 => self.col = Some((3, true)),
                _ => {}
            },
            None => {}
        }
        self.step_to(t + tck - 1 - tck / 4);
        while self.reads.first().is_some_and(|r| r.due <= k) {
            let r = self.reads.remove(0);
            // the burst: the first 16 beats at or after RL - 1 clocks, all inside ten clocks
            let lo = r.t0 + (self.rl as u64 - 1) * self.tck;
            let got: Vec<(u64, u16)> = self.beats.iter().filter(|b| b.0 >= lo).take(16).copied().collect();
            let mut d = [0u16; 16];
            if got.len() == 16 && got[15].0 <= lo + 10 * self.tck {
                for (i, g) in got.iter().enumerate() {
                    d[i] = g.1;
                }
                let last = got[15].0;
                self.beats.retain(|b| b.0 > last);
            } else {
                self.short_reads += 1;
            }
            for k in 0..8 {
                self.rd_fifo.push_back([d[2 * k], d[2 * k + 1]]);
            }
        }
    }

    /// Process one DFI clock.
    pub fn step(&mut self, i: &DfiIn) -> DfiOut {
        let mut out = DfiOut::default();
        let mc = &i.mc;
        let n = self.hs.step_count() as i64;
        let r = self.r;
        out.phy.init_complete = n as u64 >= INIT_CYCLES;
        for q in 0..r {
            if mc.data[q].wrdata_en {
                self.drive_word(n * r as i64 + q as i64, i.wrdata[q]);
            }
        }
        for p in 0..r {
            let ph = mc.cmd[p];
            self.tick(mc.reset_n[p], mc.cke[p], ph.cs & 1 != 0, (ph.cmdaddr & 0x3f) as u8);
        }
        let take = self.rd_fifo.len().min(r);
        for k in 0..take {
            let pos = (self.rd_ptr + k) % r;
            out.phy.rddata_valid[pos] = true;
            out.rddata[pos] = self.rd_fifo.pop_front().unwrap();
        }
        self.rd_ptr = (self.rd_ptr + take) % r;
        self.hs.respond(mc, &mut out.phy);
        out
    }
}

impl crate::DfiPhyModel for Lpddr4Phy {
    fn mem(&self) -> MemType {
        MemType::Lpddr4
    }
    fn link(&self) -> LinkCfg {
        Lpddr4Phy::link(self)
    }
    fn classifier(&self) -> Box<dyn dfi::Classifier> {
        Box::new(classify)
    }
    fn step(&mut self, i: &DfiIn) -> DfiOut {
        Lpddr4Phy::step(self, i)
    }
    fn request_phyupd(&mut self) {
        Lpddr4Phy::request_phyupd(self)
    }
    fn device_violations(&self) -> Vec<(String, String)> {
        self.violations.iter().map(|v| (v.rule.name().to_string(), v.to_string())).collect()
    }
    fn mode_register(&self, ma: u8) -> u8 {
        Lpddr4Phy::mode_register(self, ma)
    }
}
