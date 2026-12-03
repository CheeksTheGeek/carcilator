// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The MDIO management interface: Clause 22 frames (22.2.4.5) and the Clause 45 extension (45.3), the bus timing of 22.2.2.13, 22.3.4 and 45.4.2, the
//! monitor [`MdioMon`], a station side bit generator ([`sta_bits`]) and the PHY side register models ([`MdioPhy`]: Clause 22 registers 0..15, Clause 45
//! PMA/PMD (device 1) and PCS (device 3)).
//!
//! Bit `k` of a frame is on the bus during the MDC cycle that ends with the rising edge at which it is sampled; the driver launches it after the previous
//! rising edge (the station within 10 ns setup / hold, the PHY within 300 ns: rules `ETH-D4..D6`). The start of frame cannot be checked on its own: the first
//! zero after the preamble IS the first ST bit, and ST = 01 / 00 differ only in the second bit, so a station cannot send an "invalid" ST on the wire.

use crate::mutation::lim;
use crate::rules::{Log, MdioRule, PinRule};
use periph::Ps;
use std::collections::HashMap;

/// A decoded management frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mgmt {
    /// ST = 00 (Clause 45) rather than 01 (Clause 22).
    pub c45: bool,
    pub op: u8,
    /// PHYAD or PRTAD.
    pub phy: u8,
    /// REGAD or DEVAD.
    pub reg: u8,
    pub data: u16,
}

/// What drives a bit time of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drv {
    Sta(bool),
    /// High impedance (the pull-up reads 1).
    Z,
    /// The PHY drives it (read data and the second turnaround bit).
    Phy,
}

fn is_read(c45: bool, op: u8) -> bool {
    if c45 { op == 3 || op == 2 } else { op == 2 }
}

/// The bit times of a frame sent by the station, from the preamble (`pre` ones) to one idle bit after the data.
pub fn sta_bits(pre: usize, c45: bool, op: u8, phy: u8, reg: u8, data: u16) -> Vec<Drv> {
    let mut v: Vec<Drv> = vec![Drv::Sta(true); pre];
    v.extend([false, !c45].map(Drv::Sta));
    v.extend([op >> 1 & 1 == 1, op & 1 == 1].map(Drv::Sta));
    v.extend((0..5).rev().map(|i| Drv::Sta(phy >> i & 1 == 1)));
    v.extend((0..5).rev().map(|i| Drv::Sta(reg >> i & 1 == 1)));
    if is_read(c45, op) {
        v.push(Drv::Z);
        v.push(Drv::Phy);
        v.extend(std::iter::repeat_n(Drv::Phy, 16));
    } else {
        v.extend([Drv::Sta(true), Drv::Sta(false)]);
        v.extend((0..16).rev().map(|i| Drv::Sta(data >> i & 1 == 1)));
    }
    v.push(Drv::Z);
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Sta,
    Phy,
}

/// Decodes the bits sampled at the rising edges of MDC into frames: counts preamble ones, then collects the 32 bits of ST .. DATA.
#[derive(Default)]
struct Decoder {
    ones: u32,
    bits: Vec<bool>,
}

impl Decoder {
    fn field(&self, a: usize, n: usize) -> u64 {
        self.bits[a..a + n].iter().fold(0, |x, &b| x << 1 | u64::from(b))
    }
    fn c45(&self) -> bool {
        self.bits.len() > 1 && !self.bits[1]
    }
}

/// The MDIO / MDC monitor.
pub struct MdioMon {
    pub log: Log<MdioRule>,
    pub pins: Log<PinRule>,
    /// A station that suppresses the preamble (22.2.4.5.2): a frame may follow the previous one directly.
    pub allow_suppressed_preamble: bool,
    pub frames: Vec<Mgmt>,
    prev_mdc: Option<bool>,
    last_rise: Option<Ps>,
    last_fall: Option<Ps>,
    prev_bus: Option<bool>,
    prev_driver: Option<Who>,
    last_change: Option<(Ps, Who)>,
    dec: Decoder,
}

impl Default for MdioMon {
    fn default() -> Self {
        MdioMon::new()
    }
}

impl MdioMon {
    pub fn new() -> MdioMon {
        MdioMon {
            log: Log::default(),
            pins: Log::default(),
            allow_suppressed_preamble: false,
            frames: Vec::new(),
            prev_mdc: None,
            last_rise: None,
            last_fall: None,
            prev_bus: None,
            prev_driver: None,
            last_change: None,
            dec: Decoder::default(),
        }
    }

    /// One evaluation: `bus` is the resolved MDIO value (pulled up when nobody drives), `sta` / `phy` say who is driving it.
    pub fn eval(&mut self, t: Ps, mdc: bool, bus: bool, sta: bool, phy: bool, known: bool) {
        if !known {
            self.pins.report(PinRule::Unknown, t, "X / Z on MDC or MDIO".into());
            return;
        }
        let who = if sta {
            Some(Who::Sta)
        } else if phy {
            Some(Who::Phy)
        } else {
            self.prev_driver
        };
        let rise = self.prev_mdc == Some(false) && mdc;
        let fall = self.prev_mdc == Some(true) && !mdc;
        if rise {
            if let Some(r) = self.last_rise
                && t - r < lim("D7.period", 400_000) as u64
            {
                self.log.report(MdioRule::MdcPeriod, t, format!("MDC period {} ps", t - r));
            }
            if let Some(f) = self.last_fall
                && t - f < lim("D8.low", 160_000) as u64
            {
                self.log.report(MdioRule::MdcHighLow, t, format!("MDC low for {} ps", t - f));
            }
            if let (Some(r), Some(f)) = (self.last_rise, self.last_fall)
                && f >= r
                && f - r < lim("D8.high", 160_000) as u64
            {
                self.log.report(MdioRule::MdcHighLow, t, format!("MDC high for {} ps", f - r));
            }
            if let Some((c, Who::Sta)) = self.last_change
                && t - c < lim("D4.setup", 10_000) as u64
            {
                self.log.report(MdioRule::StaSetup, t, format!("MDIO changed {} ps before the edge", t - c));
            }
            self.last_rise = Some(t);
            self.bit_in(t, bus, sta, phy);
        }
        if fall {
            self.last_fall = Some(t);
        }
        if self.prev_bus.is_some_and(|p| p != bus)
            && let (Some(r), Some(w)) = (self.last_rise, who)
        {
            let delay = t - r;
            match w {
                Who::Sta if delay < lim("D5.hold", 10_000) as u64 => {
                    self.log.report(MdioRule::StaHold, t, format!("MDIO changed {delay} ps after the edge"));
                }
                Who::Phy if delay > lim("D6.delay", 300_000) as u64 => {
                    self.log.report(MdioRule::PhyDelay, t, format!("MDIO changed {delay} ps after the edge"));
                }
                _ => {}
            }
            self.last_change = Some((t, w));
        }
        self.prev_mdc = Some(mdc);
        self.prev_bus = Some(bus);
        if sta || phy {
            self.prev_driver = who;
        }
    }

    /// A bit sampled at a rising MDC edge.
    fn bit_in(&mut self, t: Ps, v: bool, sta: bool, phy: bool) {
        if self.dec.bits.is_empty() {
            if v {
                self.dec.ones += 1;
                return;
            }
            // the first zero is the first bit of ST
            let pre = lim("D1.pre", 32) as u32;
            if self.dec.ones < pre && !self.allow_suppressed_preamble {
                self.log.report(MdioRule::Preamble, t, format!("{} one bits before the start of frame, {pre} are required", self.dec.ones));
            }
        }
        self.dec.bits.push(v);
        let k = self.dec.bits.len(); // ST = 1,2  OP = 3,4  PHYAD = 5..9  REGAD = 10..14  TA = 15,16  DATA = 17..32
        let c45 = self.dec.c45();
        match k {
            4 => {
                let op = self.dec.field(2, 2) as u8;
                if !c45 && !(op == 1 || op == 2) {
                    self.log.report(MdioRule::Opcode, t, format!("operation code {op:02b} with ST = 01"));
                }
            }
            15 | 16 => {
                let read = is_read(c45, self.dec.field(2, 2) as u8);
                match (read, k) {
                    (true, 15) if sta || phy => self.log.report(MdioRule::Turnaround, t, "MDIO driven in the first turnaround bit of a read".into()),
                    (true, 16) if v => self.log.report(MdioRule::Turnaround, t, "the PHY did not drive 0 in the second turnaround bit of a read".into()),
                    (false, 15) if !v => self.log.report(MdioRule::Turnaround, t, "first turnaround bit of a write is not 1".into()),
                    (false, 16) if v => self.log.report(MdioRule::Turnaround, t, "second turnaround bit of a write is not 0".into()),
                    _ => {}
                }
            }
            32 => {
                let d = &self.dec;
                self.frames.push(Mgmt { c45, op: d.field(2, 2) as u8, phy: d.field(4, 5) as u8, reg: d.field(9, 5) as u8, data: d.field(16, 16) as u16 });
                self.dec = Decoder::default();
            }
            _ => {}
        }
    }
}

/// The PHY (Clause 22) and MMD (Clause 45) side: samples MDIO at the rising edge of MDC and says what to drive for the next bit time.
pub struct MdioPhy {
    pub phyad: u8,
    dec: Decoder,
    /// Data being driven for a read: the bits still to send (D15 first).
    out: Vec<bool>,
    c22: [u16; 32],
    /// Clause 45 registers by (DEVAD, address) and the address register of each device.
    mmd: HashMap<(u8, u16), u16>,
    addr: [u16; 32],
    pending_inc: Option<(u8, u16)>,
    /// Inputs of the status registers.
    pub link: bool,
    pub block_lock: bool,
    pub hi_ber: bool,
    pub ber_cnt: u8,
    pub err_blocks: u8,
    ll_link: bool,
    ll_lock: bool,
    lh_ber: bool,
    ll_pma: bool,
    pub frames: Vec<Mgmt>,
}

const SCRIPT: &str = include_str!("../../../tools/eth/mdio_script.txt");

/// The management transactions of the end-to-end run (`tools/eth/mdio_script.txt`): for a read `data` is the expected answer of [`MdioPhy`] (PHYAD 5).
pub fn script() -> Vec<Mgmt> {
    SCRIPT
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            assert_eq!(f.len(), 5, "mdio_script.txt: bad row `{l}`");
            Mgmt { c45: f[0] == "1", op: f[1].parse().unwrap(), phy: f[2].parse().unwrap(), reg: f[3].parse().unwrap(), data: u16::from_str_radix(f[4], 16).unwrap() }
        })
        .collect()
}

/// The PCS data delay reported in the TimeSync registers (ns, defined here).
pub const PCS_DELAY_MAX_NS: u32 = 7;
pub const PCS_DELAY_MIN_NS: u32 = 6;

/// PHY identifier of the model (defined here: a placeholder, not a registered OUI).
pub const PHY_ID: u32 = 0x4554_4801;

impl MdioPhy {
    pub fn new(phyad: u8) -> MdioPhy {
        let mut p = MdioPhy {
            phyad,
            dec: Decoder::default(),
            out: Vec::new(),
            c22: [0; 32],
            mmd: HashMap::new(),
            addr: [0; 32],
            pending_inc: None,
            link: true,
            block_lock: true,
            hi_ber: false,
            ber_cnt: 0,
            err_blocks: 0,
            ll_link: true,
            ll_lock: true,
            lh_ber: false,
            ll_pma: true,
            frames: Vec::new(),
        };
        p.reset_regs();
        p
    }

    fn reset_regs(&mut self) {
        self.c22 = [0; 32];
        self.c22[0] = 0x2100; // 100 Mb/s, full duplex
        self.c22[4] = 0x0181;
        self.mmd.clear();
        self.mmd.insert((1, 4), 0x0001); // PMA/PMD speed ability: 10 Gb/s
        self.mmd.insert((3, 4), 0x0001); // PCS speed ability: 10 Gb/s
        self.mmd.insert((1, 5), 0x000A); // devices in package: PMA/PMD and PCS
        self.mmd.insert((3, 5), 0x000A);
        self.mmd.insert((1, 2), (PHY_ID >> 16) as u16);
        self.mmd.insert((1, 3), PHY_ID as u16);
        self.mmd.insert((3, 2), (PHY_ID >> 16) as u16);
        self.mmd.insert((3, 3), PHY_ID as u16);
        self.mmd.insert((3, 8), 0x8001); // device present (10), 10GBASE-R capable
        self.mmd.insert((3, 0), 0x2040); // speed selection 10 Gb/s
        self.mmd.insert((1, 0), 0x2040);
        // TimeSync PCS capability and data delays (45.2.3.67 .. 45.2.3.69, 802.3 Clause 90.7): transmit and receive path, maximum then minimum, lower then upper 16 bits, in ns.
        // The values are defined here: the reference PCS is one block (6.4 ns) deep, so 7 ns at most and 6 ns at least.
        self.mmd.insert((3, 1800), 0x0003);
        for (a, v) in [(1801u16, PCS_DELAY_MAX_NS), (1803, PCS_DELAY_MIN_NS), (1805, PCS_DELAY_MAX_NS), (1807, PCS_DELAY_MIN_NS)] {
            self.mmd.insert((3, a), v as u16);
            self.mmd.insert((3, a + 1), (v >> 16) as u16);
        }
    }

    fn read22(&mut self, reg: u8) -> u16 {
        match reg {
            1 => {
                // 100BASE-X FD, 10 Mb/s FD, AN ability, extended capability; link status latches low (22.2.4.2.13)
                let v = 0x5009 | u16::from(self.ll_link) << 2;
                self.ll_link = self.link;
                v
            }
            2 => (PHY_ID >> 16) as u16,
            3 => PHY_ID as u16,
            r => self.c22[usize::from(r & 31)],
        }
    }

    fn write22(&mut self, reg: u8, v: u16) {
        match reg {
            0 => {
                if v & 0x8000 != 0 {
                    self.reset_regs(); // 0.15 resets the PHY and clears itself (22.2.4.1.1)
                    self.ll_link = self.link;
                } else {
                    // 0.9 (restart AN) is self-clearing, 0.4:0 are reserved: write as 0, read as 0
                    self.c22[0] = v & 0x7DE0;
                }
            }
            4 => self.c22[4] = v,
            16..=31 => self.c22[usize::from(reg)] = v,
            _ => {}
        }
    }

    fn read45(&mut self, dev: u8, a: u16) -> u16 {
        match (dev, a) {
            (1 | 3, 1) => {
                // status 1: bit 2 receive link status latches low, bit 7 fault
                let live = if dev == 3 { self.link && self.block_lock } else { self.link };
                let v = (u16::from(self.ll_pma) << 2) | (u16::from(!live) << 7);
                self.ll_pma = live;
                v
            }
            (3, 32) => u16::from(self.block_lock && !self.hi_ber) << 12 | u16::from(self.hi_ber) << 1 | u16::from(self.block_lock),
            (3, 33) => {
                let v = u16::from(self.ll_lock) << 15 | u16::from(self.lh_ber) << 14 | u16::from(self.ber_cnt & 63) << 8 | u16::from(self.err_blocks);
                self.ll_lock = self.block_lock;
                self.lh_ber = self.hi_ber;
                v
            }
            _ => self.mmd.get(&(dev, a)).copied().unwrap_or(0),
        }
    }

    fn write45(&mut self, dev: u8, a: u16, v: u16) {
        match (dev, a) {
            (1 | 3, 0) => {
                if v & 0x8000 != 0 {
                    self.reset_regs(); // self-clearing reset
                } else {
                    self.mmd.insert((dev, 0), v & 0x6FFC);
                }
            }
            (_, 1..=3) | (_, 4..=8) | (3, 32) | (3, 33) | (3, 1800..=1808) => {}
            _ => {
                self.mmd.insert((dev, a), v);
            }
        }
    }

    /// Latch the status inputs (call whenever they change, before the next read).
    pub fn status(&mut self, link: bool, block_lock: bool, hi_ber: bool) {
        if !link {
            self.ll_link = false;
        }
        if !(link && block_lock) {
            self.ll_pma = false;
        }
        if !block_lock {
            self.ll_lock = false;
        }
        if hi_ber {
            self.lh_ber = true;
        }
        self.link = link;
        self.block_lock = block_lock;
        self.hi_ber = hi_ber;
    }

    /// The bit sampled at a rising edge of MDC; returns what the PHY drives for the next bit time (`None`: high impedance).
    pub fn edge(&mut self, v: bool) -> Option<bool> {
        if self.dec.bits.is_empty() {
            if v {
                self.dec.ones += 1;
                return None;
            }
            if self.dec.ones < 32 {
                // not a frame: wait for 32 ones again (22.2.4.5.2: a PHY observes 32 ones before it responds)
                self.dec.ones = 0;
                return None;
            }
        }
        self.dec.bits.push(v);
        let k = self.dec.bits.len();
        let c45 = self.dec.c45();
        let (op, phy, reg) = (self.dec.field(2.min(k), if k >= 4 { 2 } else { 0 }) as u8, if k >= 9 { self.dec.field(4, 5) as u8 } else { 0 }, if k >= 14 { self.dec.field(9, 5) as u8 } else { 0 });
        let mine = k >= 9 && phy == self.phyad;
        let valid_op = k < 4 || c45 || op == 1 || op == 2;
        if k == 16 && mine && valid_op && is_read(c45, op) {
            // the PHY has seen the second turnaround bit start: load the data
            let d = if c45 {
                let a = self.addr[usize::from(reg)];
                if op == 2 {
                    self.pending_inc = Some((reg, a));
                }
                self.read45(reg, a)
            } else {
                self.read22(reg)
            };
            self.out = (0..16).rev().map(|i| d >> i & 1 == 1).collect();
        }
        let mut drive = None;
        if k >= 14 && mine && valid_op && is_read(c45, op) {
            // k = 14: REGAD complete, the next bit (TA1) is high impedance; k = 15: TA1 sampled, drive TA2 = 0; k = 16 .. 31: drive D15 .. D0
            if k == 15 {
                drive = Some(false);
            } else if (16..32).contains(&k) {
                drive = self.out.get(k - 16).copied();
            }
        }
        if k == 32 {
            let d = &self.dec;
            let f = Mgmt { c45, op: d.field(2, 2) as u8, phy: d.field(4, 5) as u8, reg: d.field(9, 5) as u8, data: d.field(16, 16) as u16 };
            self.frames.push(f);
            if f.phy == self.phyad {
                let data = f.data;
                match (c45, f.op) {
                    (false, 1) => self.write22(f.reg, data),
                    (true, 0) => self.addr[usize::from(f.reg)] = data,
                    (true, 1) => {
                        let a = self.addr[usize::from(f.reg)];
                        self.write45(f.reg, a, data);
                    }
                    (true, 2) => {
                        if let Some((dev, a)) = self.pending_inc.take()
                            && a != 0xFFFF
                        {
                            self.addr[usize::from(dev)] = a + 1; // 45.3: the address register is incremented after the read, never past 65535
                        }
                    }
                    _ => {}
                }
            }
            self.pending_inc = None;
            self.dec = Decoder::default();
            self.out.clear();
        }
        drive
    }
}
