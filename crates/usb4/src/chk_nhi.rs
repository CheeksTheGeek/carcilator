// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rules of the Host Interface programming interface (USB4 12.5, 12.6): what a PCIe monitor sees of a Host Interface Adapter Layer, which is the accesses to its Memory BAR, the
//! interrupt causes the device raises (descriptor write-backs with Interrupt Enable, which show as memory writes) and the interrupt messages it issues; and the USB4 DVSEC read
//! from the PCI configuration space. The checker keeps its own model of the registers the Connection Manager (driver) wrote and of the Interrupt Status / Mask registers.

use crate::chk_ext::Found;
use crate::dvsec;
use crate::mutation::limu;
use crate::nhi_regs::{self as regs, Reg};
use crate::router::{MS, Ps, US};
use crate::rules::Rule;
use std::collections::BTreeMap;

/// A device that does not issue the interrupt of a pending, unmasked cause within this time after the moderation counter ran out has missed it ("defined here": 12.5.2 says "shall
/// initiate an interrupt request" without a time).
pub const IRQ_LATENCY: Ps = 10 * US;
/// How close in time a Producer / Consumer Index read and a Receive Ring Vacancy Status read must be for the status to be judged against the indexes ("defined here").
pub const VACANCY_WINDOW: Ps = 5 * US;

#[derive(Default)]
pub struct NhiChk {
    n: Option<usize>,
    msix: bool,
    /// Shadow of the read / write registers the driver wrote: offset -> (value, mask of the bits that read back), and whether a Host Router reset made the value a default.
    shadow: BTreeMap<u32, (u32, u32)>,
    from_reset: BTreeMap<u32, bool>,
    isr: Vec<u32>,
    imr: Vec<u32>,
    ivar: Vec<u32>,
    rrvc: Vec<u32>,
    itr: [u16; 16],
    no_autoclear: bool,
    /// Rings (TX: false / RX: true, number) whose indexes the driver reset by writing a base address or a size, and whether the driver also wrote a read only index field.
    zero: BTreeMap<(bool, usize), bool>,
    ring_size: BTreeMap<(bool, usize), u32>,
    /// Receive ring: unused descriptors from the last Producer / Consumer Index read, and when.
    unused: BTreeMap<usize, (u32, Ps)>,
    /// Interrupt causes pending and unmasked since, and served.
    since: BTreeMap<usize, (Ps, bool)>,
    last_irq: [Option<(Ps, u16)>; 16],
    hrr: Option<Ps>,
    hir: Option<Ps>,
    pub irqs: u64,
    pub accesses: u64,
}

impl NhiChk {
    /// The harness declares the number of rings (Total Paths) and the interrupt mode of the Host Interface under test.
    pub fn declare(&mut self, n: usize, msix: bool) {
        *self = NhiChk { n: Some(n), msix, ..Default::default() };
        self.clear_regs();
    }

    fn clear_regs(&mut self) {
        let n = self.n.unwrap_or(0);
        let w = (3 * n).div_ceil(32);
        self.isr = vec![0; w];
        self.imr = vec![0; w];
        self.ivar = vec![0; (3 * n).div_ceil(8)];
        self.rrvc = vec![0; n.div_ceil(8)];
        self.itr = [0; 16];
        self.no_autoclear = false;
        self.since.clear();
        self.zero.clear();
        self.unused.clear();
    }

    fn vector_of(&self, c: usize) -> usize {
        if !self.msix { 0 } else { ((self.ivar[c / 8] >> (4 * (c % 8))) & 0xf) as usize }
    }

    fn causes(&self) -> usize {
        3 * self.n.unwrap_or(0)
    }

    fn bit(v: &[u32], c: usize) -> bool {
        v[c / 32] >> (c % 32) & 1 == 1
    }

    fn valid_mask(&self, w: usize) -> u32 {
        let c = self.causes();
        if (w + 1) * 32 <= c { u32::MAX } else { ((1u64 << (c - w * 32)) - 1) as u32 }
    }

    /// The registers whose written bits read back, with the bits that do (Tables 12-14..12-36).
    fn rw_mask(reg: Reg) -> Option<u32> {
        Some(match reg {
            Reg::HiCtrl => regs::HICTRL_NO_AUTOCLEAR,
            Reg::Cl1 | Reg::Cl2 => !1,
            Reg::TxBaseLo(_) | Reg::RxBaseLo(_) => !0xf,
            Reg::TxBaseHi(_) | Reg::RxBaseHi(_) => u32::MAX,
            Reg::TxSize(_) => 0xffff,
            Reg::TxCtrl(_) => 0xf000_0000,
            Reg::RxSize(_) => 0x0fff_ffff,
            Reg::RxCtrl(_) => 0xf007_f000,
            Reg::RxPdf(_) => 0x7ffe_7ffe,
            Reg::Itr(_) => 0xffff,
            Reg::Ivar(_) | Reg::Rrvc(_) => u32::MAX,
            _ => return None,
        })
    }

    pub fn bar(&mut self, t: Ps, write: bool, off: u32, val: u32) -> Found {
        let mut f = vec![];
        let Some(n) = self.n else { return f };
        self.accesses += 1;
        let reg = regs::decode(n, off);
        // while a Host Router reset is in progress the registers other than the reset register are undefined (6.10 CM note)
        let in_reset = self.hrr.is_some() && reg != Reg::Hrr;
        if write {
            self.on_write(t, reg, off, val);
        } else if !in_reset {
            self.on_read(t, reg, off, val, &mut f);
        }
        f
    }

    fn on_write(&mut self, t: Ps, reg: Reg, off: u32, v: u32) {
        let n = self.n.unwrap_or(0);
        if self.hrr.is_some() && reg != Reg::Hrr {
            return;
        }
        if let Some(m) = Self::rw_mask(reg) {
            self.shadow.insert(off, (v, m));
            self.from_reset.insert(off, false);
        }
        match reg {
            Reg::Hrr => {
                if v & 1 == 1 && self.hrr.is_none() {
                    self.hrr = Some(t);
                }
            }
            Reg::Hir => {
                if v & 1 == 1 {
                    self.hir = Some(t);
                    self.reset_all(true);
                }
            }
            Reg::HiCtrl => self.no_autoclear = v & regs::HICTRL_NO_AUTOCLEAR != 0,
            Reg::TxBaseLo(r) | Reg::TxBaseHi(r) => {
                self.zero.insert((false, r), false);
                self.shadow.remove(&(regs::TX_BASE + 0x10 * r as u32 + 8));
            }
            Reg::RxBaseLo(r) | Reg::RxBaseHi(r) => {
                self.zero.insert((true, r), false);
                self.shadow.remove(&(regs::RX_BASE + 0x10 * r as u32 + 8));
            }
            Reg::TxSize(r) => {
                self.zero.insert((false, r), false);
                self.shadow.remove(&(regs::TX_BASE + 0x10 * r as u32 + 8));
                self.ring_size.insert((false, r), v & 0xffff);
            }
            Reg::RxSize(r) => {
                self.zero.insert((true, r), false);
                self.shadow.remove(&(regs::RX_BASE + 0x10 * r as u32 + 8));
                self.ring_size.insert((true, r), v & 0xffff);
            }
            Reg::TxPc(r) => {
                if let Some(poke) = self.zero.get_mut(&(false, r)) {
                    // a write to a ring in the reset state: the read only Consumer Index bits (15:0) are written too when the value has them
                    *poke |= v & 0xffff != 0;
                    if v >> 16 != 0 {
                        self.zero.remove(&(false, r));
                    }
                }
                if self.zero.contains_key(&(false, r)) && v >> 16 == 0 {
                    // stays in the reset state
                } else {
                    self.shadow.insert(off, (v, 0xffff_0000));
                }
            }
            Reg::RxPc(r) => {
                if let Some(poke) = self.zero.get_mut(&(true, r)) {
                    *poke |= v >> 16 != 0;
                    if v & 0xffff != 0 {
                        self.zero.remove(&(true, r));
                    }
                }
                if !(self.zero.contains_key(&(true, r)) && v & 0xffff == 0) {
                    self.shadow.insert(off, (v, 0x0000_ffff));
                }
            }
            Reg::Isc(w) => {
                let m = v & self.valid_mask(w);
                self.isr[w] &= !m;
                self.since.retain(|c, _| c / 32 != w || m >> (c % 32) & 1 == 0);
            }
            Reg::Iss(w) => {
                let m = v & self.valid_mask(w);
                for b in 0..32 {
                    if m >> b & 1 == 1 {
                        self.set_cause(t, w * 32 + b);
                    }
                }
            }
            Reg::Imr(w) => {
                self.imr[w] = v & self.valid_mask(w);
                self.unmask_scan(t, w);
            }
            Reg::Ims(w) => {
                self.imr[w] |= v & self.valid_mask(w);
                self.unmask_scan(t, w);
            }
            Reg::Imc(w) => {
                let m = v & self.valid_mask(w);
                self.imr[w] &= !m;
                self.since.retain(|c, _| c / 32 != w || m >> (c % 32) & 1 == 0);
            }
            Reg::Itr(i) => self.itr[i] = (v & 0xffff) as u16,
            Reg::Ivar(m) => self.ivar[m] = v,
            Reg::Rrvc(m) => self.rrvc[m] = v,
            _ => {}
        }
        let _ = n;
    }

    fn unmask_scan(&mut self, t: Ps, w: usize) {
        for b in 0..32 {
            let c = w * 32 + b;
            if c < self.causes() && Self::bit(&self.isr, c) && Self::bit(&self.imr, c) {
                self.since.entry(c).or_insert((t, false));
            }
        }
    }

    fn set_cause(&mut self, t: Ps, c: usize) {
        if c >= self.causes() {
            return;
        }
        let was = Self::bit(&self.isr, c);
        self.isr[c / 32] |= 1 << (c % 32);
        if !was && Self::bit(&self.imr, c) {
            self.since.insert(c, (t, false));
        }
    }

    /// The device raised interrupt cause `c` (a descriptor write-back with Interrupt Enable, a vacancy).
    pub fn cause(&mut self, t: Ps, c: usize) {
        if self.n.is_some() {
            self.set_cause(t, c);
        }
    }

    fn reset_all(&mut self, host_router: bool) {
        let keys: Vec<u32> = self.shadow.keys().copied().collect();
        for k in keys {
            if host_router {
                self.from_reset.insert(k, true);
                self.shadow.insert(k, (0, self.shadow[&k].1));
            }
        }
        self.clear_regs();
    }

    fn on_read(&mut self, t: Ps, reg: Reg, off: u32, v: u32, f: &mut Found) {
        let n = self.n.unwrap_or(0);
        // fields that read 0 (Rsvd / RsvdZ)
        let rsvd = match reg {
            Reg::Caps => Some(0xff00_f800),
            Reg::TxSize(_) => Some(0xffff_0000),
            Reg::TxCtrl(_) => Some(0x0fff_ffff),
            Reg::RxSize(_) => Some(0xf000_0000),
            Reg::RxCtrl(_) => Some(0x0ff8_0fff),
            Reg::Hrr | Reg::Hir => Some(0xffff_fffe),
            Reg::HiCtrl => None,
            _ => None,
        };
        if let Some(m) = rsvd
            && v & m != 0
        {
            f.push((Rule::NhiReserved, format!("BAR {off:05x}: reserved bits {:08x} read {v:08x}", m)));
        }
        // before the first write a read / write register has its default value (0): CTS TD 12.101 steps 5, 12.012 step 3
        if !self.shadow.contains_key(&off)
            && let Some(m) = Self::rw_mask(reg)
            && v & m != 0
        {
            f.push((Rule::NhiReset, format!("BAR {off:05x}: {v:08x} before any write, default 0")));
        }
        if let Some((want, mask)) = self.shadow.get(&off).copied()
            && v & mask != want & mask
        {
            if self.from_reset.get(&off).copied().unwrap_or(false) {
                f.push((Rule::NhiReset, format!("BAR {off:05x}: {v:08x} after a Host Router reset, default {want:08x}")));
            } else {
                f.push((Rule::NhiReadBack, format!("BAR {off:05x}: read {v:08x}, wrote {want:08x} (mask {mask:08x})")));
            }
        }
        match reg {
            Reg::Caps => {
                let total = v & 0x7ff;
                if !(3..=21).contains(&total) || total as usize != n || (v >> 16) & 0xff != regs::VERSION {
                    f.push((Rule::NhiCaps, format!("Host Interface Capabilities {v:08x}: Total Paths {total} (declared {n}, 3..21), Version {:02x}h", (v >> 16) & 0xff)));
                }
            }
            Reg::Hrr => {
                if let Some(t0) = self.hrr {
                    if v & 1 == 0 {
                        self.hrr = None;
                        self.reset_all(true);
                    } else if t > t0 + limu("I_hrr", regs::T_HR_RESET) {
                        f.push((Rule::NhiReset, format!("Host Router Reset bit still 1 {} ms after it was set", (t - t0) / MS)));
                        self.hrr = None;
                    }
                }
            }
            Reg::Hir => {
                if let Some(t0) = self.hir
                    && v & 1 == 1
                    && t > t0 + limu("I_hirst", regs::T_HI_RESET)
                {
                    f.push((Rule::NhiReset, format!("Host Interface Reset RST bit still 1 {} ms after it was set", (t - t0) / MS)));
                    self.hir = None;
                }
                if v & 1 == 0 {
                    self.hir = None;
                }
            }
            Reg::TxPc(r) | Reg::RxPc(r) => {
                let rx = matches!(reg, Reg::RxPc(_));
                if let Some(poke) = self.zero.get(&(rx, r)).copied() {
                    // after a base address or size write both indexes are 0 (Tables 12-17, 12-18, 12-20, 12-22, 12-23, 12-25)
                    if v != 0 {
                        f.push(if poke {
                            (Rule::NhiReserved, format!("{} ring {r}: Producer / Consumer Index {v:08x}: a read only field took the written value", if rx { "Receive" } else { "Transmit" }))
                        } else {
                            (Rule::NhiIndexReset, format!("{} ring {r}: Producer / Consumer Index {v:08x} after the base address / size was written", if rx { "Receive" } else { "Transmit" }))
                        });
                    }
                }
                if rx {
                    let size = self.ring_size.get(&(true, r)).copied().unwrap_or(0);
                    if size != 0 {
                        let (pi, ci) = (v >> 16, v & 0xffff);
                        self.unused.insert(r, ((ci + size - pi) % size, t));
                    }
                }
            }
            Reg::Isr(w) => {
                let want = self.isr[w];
                if v != want {
                    f.push((Rule::NhiStatus, format!("Interrupt Status DW{w}: read {v:08x}, causes pending {want:08x}")));
                }
                if !self.no_autoclear {
                    self.isr[w] = 0;
                    self.since.retain(|c, _| c / 32 != w);
                }
            }
            Reg::Imr(w) => {
                if v != self.imr[w] {
                    f.push((Rule::NhiReadBack, format!("Interrupt Mask DW{w}: read {v:08x}, expected {:08x}", self.imr[w])));
                }
            }
            Reg::Rrvs(w) => {
                for b in 0..32 {
                    let r = w * 32 + b;
                    if r >= n {
                        break;
                    }
                    if let Some((unused, tr)) = self.unused.get(&r).copied()
                        && t <= tr + limu("I_vac", VACANCY_WINDOW)
                    {
                        let j = (self.rrvc[r / 8] >> (4 * (r % 8))) & 0xf;
                        let want = unused <= regs::vacancy_threshold(j);
                        if (v >> b & 1 == 1) != want {
                            f.push((Rule::NhiVacancy, format!("Receive ring {r}: {unused} unused descriptors, threshold {j}, Vacancy Status {}", v >> b & 1)));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// An interrupt message of `vector` was issued at `t`.
    pub fn irq(&mut self, t: Ps, vector: usize) -> Found {
        let mut f = vec![];
        if self.n.is_none() || vector >= 16 {
            return f;
        }
        self.irqs += 1;
        let pending: Vec<usize> = (0..self.causes()).filter(|c| Self::bit(&self.isr, *c) && Self::bit(&self.imr, *c) && self.vector_of(*c) == vector).collect();
        if pending.is_empty() {
            f.push((Rule::NhiIrq, format!("interrupt vector {vector} with no unmasked pending cause for it")));
        }
        if let Some((tp, iv)) = self.last_irq[vector]
            && t < tp + iv as Ps * limu("I_itr", regs::ITR_UNIT)
        {
            f.push((Rule::NhiThrottle, format!("interrupt vector {vector} {} ns after the previous one (Interval {iv} x 256 ns)", (t - tp) / 1000)));
        }
        self.last_irq[vector] = Some((t, self.itr[vector]));
        for c in pending {
            self.since.insert(c, (self.since.get(&c).map_or(t, |s| s.0), true));
        }
        f
    }

    /// Time passes: an unmasked pending cause whose interrupt did not come.
    pub fn advance(&mut self, t: Ps) -> Found {
        let mut f = vec![];
        let lat = limu("I_irq", IRQ_LATENCY);
        let mut gone = vec![];
        for (c, (s, served)) in &self.since {
            if *served {
                continue;
            }
            let v = self.vector_of(*c);
            let ready = match self.last_irq[v] {
                Some((tp, iv)) => (tp + iv as Ps * limu("I_itr", regs::ITR_UNIT)).max(*s),
                None => *s,
            };
            if t > ready + lat {
                f.push((Rule::NhiIrq, format!("cause {c} pending and unmasked since {} us: no interrupt of vector {v}", s / US)));
                gone.push(*c);
            }
        }
        for c in gone {
            self.since.insert(c, (self.since[&c].0, true));
        }
        f
    }

    /// The DVSEC the host read from PCI configuration space (four DWs).
    pub fn dvsec(&self, d: &[u32; 4]) -> Found {
        let mut f = vec![];
        let h = dvsec::check_header(d);
        if !h.is_empty() {
            f.push((Rule::DvsecHeader, format!("USB4 DVSEC header {d:08x?}: {h:?}")));
        }
        let a = dvsec::check_attrs(d);
        if !a.is_empty() {
            f.push((Rule::DvsecAttrs, format!("USB4 DVSEC {d:08x?}: {a:?}")));
        }
        f
    }
}
