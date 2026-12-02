// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PCIe Programming Interface of the Host Interface Adapter Layer (USB4 12.5 Interrupts, 12.6 Programming Interface): the Memory BAR registers of Table 12-10 (Host Interface
//! Capabilities, Host Router Reset, Host Interface Reset / Control / CL1 / CL2 Enable, the Transmit and Receive Descriptor Ring registers, the Interrupt Status / Mask / Throttling /
//! Vector Allocation registers, the Receive Ring Vacancy Control and Status registers), the interrupt causes, interrupt moderation (Figure 12-7) and the MSI / MSI-X vectors. The
//! rings themselves are `nhi::Nhi`; this layer is what a driver sees through 32-bit register accesses.
//!
//! Every register access, every interrupt cause the device raises and every interrupt message it issues is logged (`log`) so the rule checker can judge the
//! trace the way a PCIe monitor sees it. `fault` selects a defect of this model (1..12) for the E2E runs and the negative tests.

use crate::nhi::{E2E_MOD, Nhi, RxDesc, TxDesc};
use crate::router::{MS, NS, Ps};
use crate::tlp::Tlp;

/// Table 12-10 offsets.
pub const CAPS: u32 = 0x39640;
pub const HRR: u32 = 0x39898;
pub const HIR: u32 = 0x39858;
pub const HICTRL: u32 = 0x39864;
pub const CL1: u32 = 0x39880;
pub const CL2: u32 = 0x39884;
pub const TX_BASE: u32 = 0x00000;
pub const RX_BASE: u32 = 0x08000;
pub const RRVC: u32 = 0x18C00;
pub const RRVS: u32 = 0x19400;
pub const TX_CTRL: u32 = 0x19800;
pub const RX_CTRL: u32 = 0x29800;
pub const ISR: u32 = 0x37800;
pub const ISC: u32 = 0x37808;
pub const ISS: u32 = 0x37810;
pub const IMR: u32 = 0x38200;
pub const IMC: u32 = 0x38208;
pub const IMS: u32 = 0x38210;
pub const ITR: u32 = 0x38C00;
pub const IVAR: u32 = 0x38C40;

/// Host Interface Version: 40h = USB4 Version 2.0 (Table 12-11).
pub const VERSION: u32 = 0x40;
/// The ITR Interval is counted in 256 ns (Table 12-34).
pub const ITR_UNIT: Ps = 256 * NS;
/// "Disable ISR Auto-Clear" bit of the Host Interface Control register (Table 12-14).
pub const HICTRL_NO_AUTOCLEAR: u32 = 1 << 17;
/// Ring Control bits (Tables 12-21, 12-26).
pub const RC_E2E: u32 = 1 << 28;
pub const RC_NS: u32 = 1 << 29;
pub const RC_RAW: u32 = 1 << 30;
pub const RC_VALID: u32 = 1 << 31;
/// A Host Router reset completes within tHRReset = 500 ms (Table 6-13) and a Host Interface reset within tHIReset = 10 ms (Table 12-38).
pub const T_HR_RESET: Ps = 500 * MS;
pub const T_HI_RESET: Ps = 10 * MS;

/// Which register an offset names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    Caps,
    Hrr,
    Hir,
    HiCtrl,
    Cl1,
    Cl2,
    TxBaseLo(usize),
    TxBaseHi(usize),
    TxPc(usize),
    TxSize(usize),
    TxCtrl(usize),
    RxBaseLo(usize),
    RxBaseHi(usize),
    RxPc(usize),
    RxSize(usize),
    RxCtrl(usize),
    RxPdf(usize),
    Isr(usize),
    Isc(usize),
    Iss(usize),
    Imr(usize),
    Imc(usize),
    Ims(usize),
    Itr(usize),
    Ivar(usize),
    Rrvc(usize),
    Rrvs(usize),
    /// Not implemented: writes are discarded, reads are implementation specific (12.6).
    None,
}

fn words(bits: usize) -> usize {
    bits.div_ceil(32)
}

/// Decode a Memory BAR offset for a Host Interface Adapter Layer with `n` rings (Total Paths).
pub fn decode(n: usize, off: u32) -> Reg {
    let o = off as usize;
    let ring = |base: usize, o: usize| -> Option<(usize, usize)> { (o >= base && o < base + 0x10 * n).then(|| ((o - base) / 0x10, ((o - base) % 0x10) / 4)) };
    if !off.is_multiple_of(4) {
        return Reg::None;
    }
    if let Some((r, f)) = ring(TX_BASE as usize, o) {
        return [Reg::TxBaseLo(r), Reg::TxBaseHi(r), Reg::TxPc(r), Reg::TxSize(r)][f];
    }
    if let Some((r, f)) = ring(RX_BASE as usize, o) {
        return [Reg::RxBaseLo(r), Reg::RxBaseHi(r), Reg::RxPc(r), Reg::RxSize(r)][f];
    }
    let ctrl = |base: usize| -> Option<(usize, usize)> { (o >= base && o < base + 0x20 * n && (o - base).is_multiple_of(4)).then(|| ((o - base) / 0x20, ((o - base) % 0x20) / 4)) };
    if let Some((r, f)) = ctrl(TX_CTRL as usize) && f == 0 {
        return Reg::TxCtrl(r);
    }
    if let Some((r, f)) = ctrl(RX_CTRL as usize) {
        return match f {
            0 => Reg::RxCtrl(r),
            1 => Reg::RxPdf(r),
            _ => Reg::None,
        };
    }
    let arr = |base: u32, dws: usize| -> Option<usize> { (off >= base && ((off - base) / 4) < dws as u32).then(|| ((off - base) / 4) as usize) };
    let isw = words(3 * n);
    if let Some(i) = arr(ISR, isw) {
        return Reg::Isr(i);
    }
    if let Some(i) = arr(ISC, isw) {
        return Reg::Isc(i);
    }
    if let Some(i) = arr(ISS, isw) {
        return Reg::Iss(i);
    }
    if let Some(i) = arr(IMR, isw) {
        return Reg::Imr(i);
    }
    if let Some(i) = arr(IMC, isw) {
        return Reg::Imc(i);
    }
    if let Some(i) = arr(IMS, isw) {
        return Reg::Ims(i);
    }
    if let Some(i) = arr(ITR, 16) {
        return Reg::Itr(i);
    }
    if let Some(i) = arr(IVAR, (3 * n).div_ceil(8)) {
        return Reg::Ivar(i);
    }
    if let Some(i) = arr(RRVC, n.div_ceil(8)) {
        return Reg::Rrvc(i);
    }
    if let Some(i) = arr(RRVS, words(n)) {
        return Reg::Rrvs(i);
    }
    match off {
        CAPS => Reg::Caps,
        HRR => Reg::Hrr,
        HIR => Reg::Hir,
        HICTRL => Reg::HiCtrl,
        CL1 => Reg::Cl1,
        CL2 => Reg::Cl2,
        _ => Reg::None,
    }
}

/// The number of unused Receive Descriptors for a Receive Ring Vacancy Control threshold value `j` (Table 12-36): 0 means "none", j > 0 means 2^(j-1).
pub fn vacancy_threshold(j: u32) -> u32 {
    if j == 0 { 0 } else { 1 << (j - 1) }
}

/// One access of the Memory BAR as the monitor sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub t: Ps,
    pub write: bool,
    pub off: u32,
    pub val: u32,
}

/// What a PCIe monitor sees of the Host Interface, in the order it happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    Bar(Bar),
    /// The device raised interrupt cause number `c` (descriptor write-back with Interrupt Enable, vacancy, Interrupt Status Set).
    Cause(Ps, u32),
    /// The device issued an interrupt message for the vector.
    Irq(Ps, u8),
}

/// The Host Interface Adapter Layer with its register file.
pub struct NhiRegs {
    pub nhi: Nhi,
    /// Total Paths: the number of Transmit and Receive Descriptor Rings.
    pub n: usize,
    /// MSI-X (up to 16 vectors) or MSI (one vector).
    pub msix: bool,
    isr: Vec<u32>,
    /// Causes raised through Interrupt Status Set (defect 3 hides them in the Interrupt Status register).
    iss_set: Vec<u32>,
    imr: Vec<u32>,
    ivar: Vec<u32>,
    rrvc: Vec<u32>,
    vacant: Vec<bool>,
    itr_interval: [u16; 16],
    /// Earliest time the next interrupt of a vector may be issued (the end of the moderation counter).
    itr_next: [Ps; 16],
    pend_edge: [bool; 16],
    hi_ctrl: u32,
    cl1: u32,
    cl2: u32,
    tx_ns: Vec<bool>,
    rx_ns: Vec<bool>,
    tx_size: Vec<u32>,
    rx_size_reg: Vec<u32>,
    rx_ctrl: Vec<u32>,
    tx_ctrl: Vec<u32>,
    hrr_until: Option<Ps>,
    /// How long this model takes for a Host Router reset (at most tHRReset).
    pub hrr_time: Ps,
    /// Defect of this model (see the module header and `crates/usb4/tests/negatives.rs`), 0: none.
    pub fault: u32,
    pub log: Vec<Ev>,
}

impl NhiRegs {
    pub fn new(n: usize, msix: bool) -> NhiRegs {
        let mut r = NhiRegs {
            nhi: Nhi::new(n),
            n,
            msix,
            isr: vec![],
            iss_set: vec![],
            imr: vec![],
            ivar: vec![],
            rrvc: vec![],
            vacant: vec![],
            itr_interval: [0; 16],
            itr_next: [0; 16],
            pend_edge: [false; 16],
            hi_ctrl: 0,
            cl1: 0,
            cl2: 0,
            tx_ns: vec![],
            rx_ns: vec![],
            tx_size: vec![],
            rx_size_reg: vec![],
            rx_ctrl: vec![],
            tx_ctrl: vec![],
            hrr_until: None,
            hrr_time: 100 * crate::router::US,
            fault: 0,
            log: vec![],
        };
        r.reset_regs();
        r
    }

    /// The registers and the E2E flow control counters back to their default values (12.6.3.1.2, 12.6.3.1.3).
    fn reset_regs(&mut self) {
        let n = self.n;
        self.nhi = Nhi::new(n);
        // Descriptor Ring n carries the Tunneled Packets of HopID n (12)
        for r in 0..n {
            self.nhi.tx[r].hop = r as u8;
            self.nhi.rx[r].hop = r as u8;
        }
        self.isr = vec![0; words(3 * n)];
        self.iss_set = vec![0; words(3 * n)];
        self.imr = vec![0; words(3 * n)];
        self.ivar = vec![0; (3 * n).div_ceil(8)];
        self.rrvc = vec![0; n.div_ceil(8)];
        self.vacant = vec![false; n];
        self.itr_interval = [0; 16];
        self.itr_next = [0; 16];
        self.pend_edge = [false; 16];
        self.hi_ctrl = 0;
        self.cl1 = 0;
        self.cl2 = 0;
        self.tx_ns = vec![false; n];
        self.rx_ns = vec![false; n];
        self.tx_size = vec![0; n];
        self.rx_size_reg = vec![0; n];
        self.rx_ctrl = vec![0; n];
        self.tx_ctrl = vec![0; n];
    }

    fn causes(&self) -> usize {
        3 * self.n
    }

    fn valid_mask(&self, w: usize) -> u32 {
        let c = self.causes();
        if (w + 1) * 32 <= c { u32::MAX } else { ((1u64 << (c - w * 32)) - 1) as u32 }
    }

    fn cause_set(&self, c: usize) -> bool {
        self.isr[c / 32] >> (c % 32) & 1 == 1
    }

    fn unmasked(&self, c: usize) -> bool {
        self.imr[c / 32] >> (c % 32) & 1 == 1
    }

    /// The MSI-X vector of an interrupt cause (Interrupt Vector Allocation), vector 0 in MSI mode.
    pub fn vector_of(&self, c: usize) -> usize {
        if !self.msix { 0 } else { ((self.ivar[c / 8] >> (4 * (c % 8))) & 0xf) as usize }
    }

    fn nvec(&self) -> usize {
        if self.msix { 16 } else { 1 }
    }

    /// An interrupt cause becomes pending: the Interrupt Status bit is set; an unmasked cause starts an interrupt of its vector.
    fn raise(&mut self, now: Ps, c: usize) {
        if c >= self.causes() {
            return;
        }
        let was = self.cause_set(c);
        self.isr[c / 32] |= 1 << (c % 32);
        if !was {
            self.log.push(Ev::Cause(now, c as u32));
            if self.unmasked(c) {
                let v = self.vector_of(c);
                self.pend_edge[v] = true;
            }
        }
    }

    /// Receive Ring Vacancy (12.5.1): the status bit of ring `r` follows "unused descriptors <= threshold".
    fn update_vacancy(&mut self, now: Ps, r: usize) {
        if !self.nhi.rx[r].enabled {
            self.vacant[r] = false;
            return;
        }
        let ring = &self.nhi.rx[r];
        let size = ring.size as u32;
        let unused = if size == 0 { 0 } else { (ring.prod as u32 + size - ring.cons as u32) % size };
        let j = (self.rrvc[r / 8] >> (4 * (r % 8))) & 0xf;
        let thr = if self.fault == 6 { j } else { vacancy_threshold(j) };
        let now_vacant = unused <= thr;
        if now_vacant && !self.vacant[r] {
            let c = 2 * self.n + r;
            self.raise(now, c);
        }
        self.vacant[r] = now_vacant;
    }

    /// Transmit Ring `r` runs (the Host Interface fetches descriptors and sends packets): the Transmit Data Buffer interrupt cause is raised for descriptors with Interrupt Enable.
    pub fn tx_run(&mut self, now: Ps, r: usize) -> Vec<Tlp> {
        if self.nhi.tx[r].size == 0 {
            return vec![];
        }
        let before = self.nhi.tx[r].irqs;
        let out = self.nhi.tx_run(r);
        if self.nhi.tx[r].irqs != before {
            self.raise(now, r);
        }
        out
    }

    /// A Tunneled Packet arrives for a Receive Ring: the Receive Data Buffer interrupt cause is raised for a descriptor with Interrupt Enable.
    pub fn rx_packet(&mut self, now: Ps, p: &Tlp) -> bool {
        let Some(r) = self.nhi.rx.iter().position(|x| x.enabled && x.hop == p.hop && x.size != 0) else { return false };
        let before = self.nhi.rx[r].irqs;
        let ok = self.nhi.rx_packet(p);
        if self.nhi.rx[r].irqs != before {
            self.raise(now, self.n + r);
        }
        self.update_vacancy(now, r);
        ok
    }

    /// Time passes: interrupt moderation (Figure 12-7). Interval 0: one interrupt per cause that becomes pending; else an interrupt while a cause is pending whenever the counter is 0.
    pub fn tick(&mut self, now: Ps) {
        if let Some(t) = self.hrr_until
            && now >= t
            && self.fault != 7
        {
            self.hrr_until = None;
            self.reset_regs();
        }
        for v in 0..self.nvec() {
            let interval = self.itr_interval[v];
            let level = (0..self.causes()).any(|c| self.cause_set(c) && (self.unmasked(c) || self.fault == 4) && self.vector_of(c) == v);
            let fire = if interval == 0 { self.pend_edge[v] || (self.fault == 4 && level && now >= self.itr_next[v]) } else { level && (now >= self.itr_next[v] || self.fault == 5) };
            if fire {
                self.log.push(Ev::Irq(now, v as u8));
                self.pend_edge[v] = false;
                self.itr_next[v] = now + interval as Ps * ITR_UNIT;
                if self.fault == 5 {
                    self.itr_next[v] = 0;
                }
                if self.fault == 4 && interval == 0 {
                    self.itr_next[v] = now + 64 * ITR_UNIT;
                }
            }
        }
    }

    fn pc_reg(&self, tx: bool, r: usize) -> u32 {
        if tx {
            ((self.nhi.tx[r].prod as u32) << 16) | self.nhi.tx[r].cons as u32
        } else {
            ((self.nhi.rx[r].cons as u32) << 16) | self.nhi.rx[r].prod as u32
        }
    }

    /// A read of the Memory BAR at `off`.
    pub fn read(&mut self, now: Ps, off: u32) -> u32 {
        self.tick(now);
        let v = self.read_inner(now, off);
        self.log.push(Ev::Bar(Bar { t: now, write: false, off, val: v }));
        v
    }

    fn read_inner(&mut self, now: Ps, off: u32) -> u32 {
        match decode(self.n, off) {
            Reg::Caps => (if self.fault == 8 { 22 } else { self.n as u32 }) | (VERSION << 16),
            Reg::Hrr => self.hrr_until.is_some_and(|t| now < t || self.fault == 7) as u32,
            Reg::Hir => 0,
            Reg::HiCtrl => self.hi_ctrl,
            Reg::Cl1 => self.cl1 | if self.fault == 12 { 2 } else { 0 },
            Reg::Cl2 => self.cl2,
            Reg::TxBaseLo(r) => self.nhi.tx[r].base as u32,
            Reg::TxBaseHi(r) => (self.nhi.tx[r].base >> 32) as u32,
            Reg::TxPc(r) => self.pc_reg(true, r),
            Reg::TxSize(r) => self.tx_size[r],
            Reg::TxCtrl(r) => self.tx_ctrl[r],
            Reg::RxBaseLo(r) => self.nhi.rx[r].base as u32,
            Reg::RxBaseHi(r) => (self.nhi.rx[r].base >> 32) as u32,
            Reg::RxPc(r) => self.pc_reg(false, r),
            Reg::RxSize(r) => self.rx_size_reg[r],
            Reg::RxCtrl(r) => self.rx_ctrl[r],
            Reg::RxPdf(r) => ((self.nhi.rx[r].sof_mask as u32) << 16) | self.nhi.rx[r].eof_mask as u32,
            Reg::Isr(w) => {
                let shown = if self.fault == 3 { self.isr[w] & !self.iss_set[w] } else { self.isr[w] };
                if self.hi_ctrl & HICTRL_NO_AUTOCLEAR == 0 {
                    self.isr[w] = 0;
                    self.iss_set[w] = 0;
                }
                shown
            }
            Reg::Isc(_) | Reg::Iss(_) | Reg::Imc(_) | Reg::Ims(_) => 0,
            Reg::Imr(w) => self.imr[w],
            Reg::Itr(v) => {
                let cnt = if self.itr_next[v] > now { ((self.itr_next[v] - now) / ITR_UNIT).min(0xffff) as u32 } else { 0 };
                (cnt << 16) | if self.fault == 2 { 0 } else { self.itr_interval[v] as u32 }
            }
            Reg::Ivar(m) => self.ivar[m],
            Reg::Rrvc(m) => self.rrvc[m],
            Reg::Rrvs(w) => (0..32).filter(|b| w * 32 + b < self.n && self.vacant[w * 32 + b]).fold(0u32, |a, b| a | (1 << b)),
            Reg::None => 0xdead_beef,
        }
    }

    /// A write of the Memory BAR at `off`.
    pub fn write(&mut self, now: Ps, off: u32, v: u32) {
        self.tick(now);
        self.log.push(Ev::Bar(Bar { t: now, write: true, off, val: v }));
        let reg = decode(self.n, off);
        if self.hrr_until.is_some() && reg != Reg::Hrr {
            return;
        }
        match reg {
            Reg::Caps | Reg::Rrvs(_) | Reg::Isr(_) | Reg::None => {}
            Reg::Hrr => {
                if v & 1 == 1 && self.hrr_until.is_none() {
                    self.hrr_until = Some(now + self.hrr_time.min(T_HR_RESET));
                }
            }
            Reg::Hir => {
                if v & 1 == 1 {
                    self.reset_regs();
                }
            }
            Reg::HiCtrl => self.hi_ctrl = v & HICTRL_NO_AUTOCLEAR,
            Reg::Cl1 => self.cl1 = v & !1,
            Reg::Cl2 => self.cl2 = v & !1,
            Reg::TxBaseLo(r) => {
                self.nhi.tx[r].base = (self.nhi.tx[r].base & !0xffff_ffff) | (v & !0xf) as u64;
                self.reset_tx_indexes(r);
            }
            Reg::TxBaseHi(r) => {
                self.nhi.tx[r].base = (self.nhi.tx[r].base & 0xffff_ffff) | ((v as u64) << 32);
                self.reset_tx_indexes(r);
            }
            Reg::TxPc(r) => {
                let size = self.nhi.tx[r].size;
                if size != 0 {
                    self.nhi.tx[r].prod = ((v >> 16) as u16) % size;
                }
                if self.fault == 9 {
                    self.nhi.tx[r].cons = (v & 0xffff) as u16 % size.max(1);
                }
            }
            Reg::TxSize(r) => {
                self.tx_size[r] = v & 0xffff;
                self.nhi.tx[r].size = (v & 0xffff) as u16;
                self.reset_tx_indexes(r);
            }
            Reg::TxCtrl(r) => {
                self.tx_ctrl[r] = v & 0xf000_0000;
                let t = &mut self.nhi.tx[r];
                t.e2e = v & RC_E2E != 0;
                t.raw = v & RC_RAW != 0;
                t.enabled = v & RC_VALID != 0 && t.size != 0;
                self.tx_ns[r] = v & RC_NS != 0;
            }
            Reg::RxBaseLo(r) => {
                self.nhi.rx[r].base = (self.nhi.rx[r].base & !0xffff_ffff) | (v & !0xf) as u64;
                self.reset_rx_indexes(now, r);
            }
            Reg::RxBaseHi(r) => {
                self.nhi.rx[r].base = (self.nhi.rx[r].base & 0xffff_ffff) | ((v as u64) << 32);
                self.reset_rx_indexes(now, r);
            }
            Reg::RxPc(r) => {
                // the Host provides descriptors up to the Consumer Index (bits 15:0); the Producer Index (31:16) is read only
                let size = self.nhi.rx[r].size;
                if size != 0 {
                    let new = (v & 0xffff) as u16 % size;
                    let old = self.nhi.rx[r].prod;
                    let delta = (new + size - old) % size;
                    self.nhi.rx[r].prod = new;
                    self.nhi.rx[r].allocated = (self.nhi.rx[r].allocated + delta as u32) % E2E_MOD;
                    self.update_vacancy(now, r);
                }
            }
            Reg::RxSize(r) => {
                self.rx_size_reg[r] = v & 0x0fff_ffff;
                self.nhi.rx[r].size = (v & 0xffff) as u16;
                self.nhi.rx[r].buf_size = match (v >> 16) & 0xfff {
                    0 => 4096,
                    b => b as u16,
                };
                self.reset_rx_indexes(now, r);
            }
            Reg::RxCtrl(r) => {
                self.rx_ctrl[r] = v & 0xf007_f000;
                let x = &mut self.nhi.rx[r];
                x.e2e = v & RC_E2E != 0;
                x.raw = v & RC_RAW != 0;
                x.tx_e2e_hop = ((v >> 12) & 0x7f) as u8;
                x.enabled = v & RC_VALID != 0 && x.size != 0;
                self.rx_ns[r] = v & RC_NS != 0;
                self.update_vacancy(now, r);
            }
            Reg::RxPdf(r) => {
                // bits 0, 15, 16 and 31 are always 0 (Table 12-27)
                self.nhi.rx[r].eof_mask = (v & 0x7ffe) as u16;
                self.nhi.rx[r].sof_mask = ((v >> 16) & 0x7ffe) as u16;
            }
            Reg::Isc(w) => self.isr[w] &= !v,
            Reg::Iss(w) => {
                let m = v & self.valid_mask(w);
                self.iss_set[w] |= m;
                for b in 0..32 {
                    if m >> b & 1 == 1 {
                        self.raise(now, w * 32 + b);
                    }
                }
            }
            Reg::Imr(w) => {
                self.imr[w] = v & self.valid_mask(w);
                self.mask_changed(w);
            }
            Reg::Imc(w) => self.imr[w] &= !v,
            Reg::Ims(w) => {
                self.imr[w] |= v & self.valid_mask(w);
                self.mask_changed(w);
            }
            Reg::Itr(i) => {
                self.itr_interval[i] = (v & 0xffff) as u16;
                self.itr_next[i] = now + (v >> 16) as Ps * ITR_UNIT;
            }
            Reg::Ivar(m) => self.ivar[m] = v,
            Reg::Rrvc(m) => {
                self.rrvc[m] = v;
                for r in m * 8..((m + 1) * 8).min(self.n) {
                    self.update_vacancy(now, r);
                }
            }
        }
    }

    /// A cause that is set and becomes unmasked starts an interrupt.
    fn mask_changed(&mut self, w: usize) {
        for b in 0..32 {
            let c = w * 32 + b;
            if c < self.causes() && self.cause_set(c) && self.unmasked(c) {
                let v = self.vector_of(c);
                self.pend_edge[v] = true;
            }
        }
    }

    fn reset_tx_indexes(&mut self, r: usize) {
        if self.fault != 1 {
            self.nhi.tx[r].prod = 0;
            self.nhi.tx[r].cons = 0;
        }
    }

    fn reset_rx_indexes(&mut self, now: Ps, r: usize) {
        if self.fault != 1 {
            self.nhi.rx[r].prod = 0;
            self.nhi.rx[r].cons = 0;
        }
        self.update_vacancy(now, r);
    }

    /// The Host posts a Transmit Descriptor: writes it to host memory at the Producer Index and the new Producer Index to the register.
    pub fn host_post_tx(&mut self, now: Ps, r: usize, d: TxDesc) {
        let ring = &self.nhi.tx[r];
        let a = ring.base + 16 * ring.prod as u64;
        for (i, w) in d.dws().iter().enumerate() {
            self.nhi.mem.write_dw(a + 4 * i as u64, *w);
        }
        let pc = self.pc_reg(true, r);
        let next = (((pc >> 16) as u16 + 1) % self.nhi.tx[r].size.max(1)) as u32;
        self.write(now, TX_BASE + 0x10 * r as u32 + 8, (next << 16) | (pc & 0xffff));
    }

    /// The Host hands a Receive Descriptor to the Host Interface: descriptor to memory, then the Consumer Index register.
    pub fn host_post_rx(&mut self, now: Ps, r: usize, d: RxDesc) {
        let ring = &self.nhi.rx[r];
        let a = ring.base + 16 * ring.prod as u64;
        for (i, w) in d.dws().iter().enumerate() {
            self.nhi.mem.write_dw(a + 4 * i as u64, *w);
        }
        let pc = self.pc_reg(false, r);
        let next = ((pc & 0xffff) + 1) % self.nhi.rx[r].size.max(1) as u32;
        self.write(now, RX_BASE + 0x10 * r as u32 + 8, (pc & 0xffff_0000) | next);
    }

    /// Program a Transmit Ring the way a driver does: base address, size, then Ring Control with Ring Valid in a single DW write (12.6.3.2 notes).
    pub fn program_tx(&mut self, now: Ps, r: usize, base: u64, size: u16, raw: bool, e2e: bool) {
        let o = TX_BASE + 0x10 * r as u32;
        self.write(now, o, base as u32);
        self.write(now, o + 4, (base >> 32) as u32);
        self.write(now, o + 12, size as u32);
        self.write(now, TX_CTRL + 0x20 * r as u32, RC_VALID | if raw { RC_RAW } else { 0 } | if e2e { RC_E2E } else { 0 });
    }

    /// The same for a Receive Ring: base, ring and buffer size, PDF masks, Ring Control.
    #[allow(clippy::too_many_arguments)]
    pub fn program_rx(&mut self, now: Ps, r: usize, base: u64, size: u16, buf: u16, raw: bool, e2e: bool, e2e_hop: u8, sof_eof: (u16, u16)) {
        let o = RX_BASE + 0x10 * r as u32;
        self.write(now, o, base as u32);
        self.write(now, o + 4, (base >> 32) as u32);
        self.write(now, o + 12, size as u32 | ((buf as u32 & 0xfff) << 16));
        self.write(now, RX_CTRL + 0x20 * r as u32 + 4, ((sof_eof.0 as u32) << 16) | sof_eof.1 as u32);
        self.write(now, RX_CTRL + 0x20 * r as u32, RC_VALID | if raw { RC_RAW } else { 0 } | if e2e { RC_E2E } else { 0 } | ((e2e_hop as u32) << 12));
    }

    /// Descriptor write-back of a received packet is complete when the Receive Ring's Producer Index moves; this is the register view of a Receive Ring: (producer, consumer).
    pub fn rx_indexes(&self, r: usize) -> (u16, u16) {
        (self.nhi.rx[r].cons, self.nhi.rx[r].prod)
    }
}
