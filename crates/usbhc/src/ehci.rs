// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EHCI (Enhanced Host Controller Interface for USB, Revision 1.0): capability and operational registers, periodic frame list /
//! queue head / queue element transfer descriptor codecs, a behavioural controller (asynchronous schedule, interrupt queue heads of
//! the periodic schedule, port ownership, async advance doorbell), a driver and the driver-visible rule checker (`EHCI-*`).
//! Isochronous (iTD / siTD) and split-transaction structures are codec-level only (no controller behaviour).

use crate::legacy::{Counts, LegacyHc, LegacySim, Observed, Observer, parse_fault, rnd};
use crate::mem::{Dma, HostIf, yield_now};
use crate::xhci::backend::{Kind, Plug, UsbBackend, UsbErr};
use crate::{Ps, Violation};
use periph::rule_enum;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

pub mod reg {
    /// Capability registers (2.2).
    pub const CAPLENGTH: u64 = 0x00;
    pub const HCSPARAMS: u64 = 0x04;
    pub const HCCPARAMS: u64 = 0x08;
    pub const CAPLEN: u64 = 0x10;
    /// Operational registers (2.3), from the operational base.
    pub const USBCMD: u64 = 0x00;
    pub const USBSTS: u64 = 0x04;
    pub const USBINTR: u64 = 0x08;
    pub const FRINDEX: u64 = 0x0c;
    pub const CTRLDSSEGMENT: u64 = 0x10;
    pub const PERIODICLISTBASE: u64 = 0x14;
    pub const ASYNCLISTADDR: u64 = 0x18;
    pub const CONFIGFLAG: u64 = 0x40;
    pub const PORTSC: u64 = 0x44;
    pub const CMD_RS: u32 = 1;
    pub const CMD_HCRESET: u32 = 2;
    pub const CMD_PSE: u32 = 1 << 4;
    pub const CMD_ASE: u32 = 1 << 5;
    pub const CMD_IAAD: u32 = 1 << 6;
    pub const STS_USBINT: u32 = 1;
    pub const STS_ERR: u32 = 2;
    pub const STS_IAA: u32 = 1 << 5;
    pub const STS_HCH: u32 = 1 << 12;
    pub const STS_PSS: u32 = 1 << 14;
    pub const STS_ASS: u32 = 1 << 15;
    pub const P_CCS: u32 = 1;
    pub const P_CSC: u32 = 2;
    pub const P_PE: u32 = 4;
    pub const P_PEC: u32 = 8;
    pub const P_PR: u32 = 1 << 8;
    pub const P_PP: u32 = 1 << 12;
    pub const P_PO: u32 = 1 << 13;
    pub const P_RW1C: u32 = P_CSC | P_PEC | (1 << 5);
}

/// qTD token bits (3.5.3).
pub mod qtd {
    pub const ACTIVE: u32 = 0x80;
    pub const HALTED: u32 = 0x40;
    pub const DBE: u32 = 0x20;
    pub const BABBLE: u32 = 0x10;
    pub const XACT: u32 = 0x08;
    pub const ERRORS: u32 = HALTED | DBE | BABBLE | XACT | 0x04 | 0x02;
    pub const PID_OUT: u32 = 0;
    pub const PID_IN: u32 = 1;
    pub const PID_SETUP: u32 = 2;
    pub const IOC: u32 = 1 << 15;
    pub const MAX_BYTES: u32 = 0x5000;
    pub fn token(status: u32, pid: u32, ioc: bool, total: u32, dt: bool) -> u32 {
        status | (pid << 8) | (3 << 10) | (u32::from(ioc) << 15) | (total << 16) | (u32::from(dt) << 31)
    }
    pub fn total(token: u32) -> u32 {
        (token >> 16) & 0x7fff
    }
    pub fn bytes(next: u32, alt: u32, token: u32, buf: u32, len: u32) -> [u8; 32] {
        let mut b = [0u8; 32];
        b[0..4].copy_from_slice(&next.to_le_bytes());
        b[4..8].copy_from_slice(&alt.to_le_bytes());
        b[8..12].copy_from_slice(&token.to_le_bytes());
        // buffer pointers: page 0 holds the current offset in its low 12 bits; further pages follow
        let mut a = u64::from(buf);
        for i in 0..5 {
            let p = if i == 0 { a as u32 } else { (a as u32) & !0xfff };
            b[12 + 4 * i..16 + 4 * i].copy_from_slice(&p.to_le_bytes());
            a = (u64::from(buf) & !0xfff) + 0x1000 * (i as u64 + 1);
            let _ = len;
        }
        b
    }
}

/// Queue head (3.6): 48 bytes. `eps` 2 = high speed; `dtc`: take the data toggle from the qTD.
#[allow(clippy::too_many_arguments)]
pub fn qh(link: u32, dev: u8, ep: u8, eps: u8, dtc: bool, head: bool, mps: u16, next_qtd: u32) -> [u8; 48] {
    let d1 = u32::from(dev) | (u32::from(ep) << 8) | (u32::from(eps) << 12) | (u32::from(dtc) << 14) | (u32::from(head) << 15) | (u32::from(mps) << 16) | (4 << 28);
    let mut b = [0u8; 48];
    b[0..4].copy_from_slice(&link.to_le_bytes());
    b[4..8].copy_from_slice(&d1.to_le_bytes());
    b[8..12].copy_from_slice(&(1u32 << 30).to_le_bytes());
    b[16..20].copy_from_slice(&next_qtd.to_le_bytes());
    b[20..24].copy_from_slice(&1u32.to_le_bytes());
    b
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EhciModelFault {
    #[default]
    None,
    /// A retired qTD reports more bytes left than it was given (EHCI-V1).
    TotalBytesGrew,
    /// A halted qTD keeps its Active bit (EHCI-V2).
    HaltedKeepsActive,
}

impl EhciModelFault {
    /// The controller defect named `s` (its variant name; "" and `None` are no defect).
    pub fn parse(s: &str) -> Option<EhciModelFault> {
        parse_fault(EhciModelFault::ALL, EhciModelFault::None, s)
    }
    pub const ALL: &'static [EhciModelFault] = &[EhciModelFault::TotalBytesGrew, EhciModelFault::HaltedKeepsActive];
}

pub struct Ehci {
    cmd: u32,
    sts: u32,
    intr: u32,
    frindex: u32,
    periodic: u32,
    asynclist: u32,
    config: u32,
    ports: [u32; 2],
    port_addr: [u8; 2],
    reset_pending: [bool; 2],
    acc: u64,
    now: u64,
    pub clk_per_uframe: u64,
    pub fault: EhciModelFault,
    pub retired: u64,
    pub irq: u32,
}

impl Default for Ehci {
    fn default() -> Self {
        Ehci::new()
    }
}

impl Ehci {
    pub fn new() -> Ehci {
        Ehci { cmd: 0x0008_0000, sts: reg::STS_HCH, intr: 0, frindex: 0, periodic: 0, asynclist: 0, config: 0, ports: [reg::P_PP | reg::P_PO; 2], port_addr: [0; 2], reset_pending: [false; 2], acc: 0, now: 0, clk_per_uframe: 50, fault: EhciModelFault::None, retired: 0, irq: 0 }
    }

    fn port_of(&self, addr: u8) -> Option<u8> {
        (0..2).find(|&i| self.ports[i] & reg::P_PE != 0 && self.port_addr[i] == addr).map(|i| i as u8 + 1)
    }

    pub async fn run<D: Dma, U: UsbBackend>(x: &RefCell<Ehci>, dma: &mut D, usb: &mut U) {
        loop {
            for i in 0..2usize {
                let port = i as u8 + 1;
                let att = usb.attached(port).is_some();
                let rst = x.borrow().reset_pending[i] && x.borrow().ports[i] & reg::P_PR == 0;
                if rst {
                    let sp = usb.reset(port, false).await;
                    let mut s = x.borrow_mut();
                    s.reset_pending[i] = false;
                    s.port_addr[i] = 0;
                    // a high-speed device enables the port; full / low speed devices are left to the companion controller (4.2)
                    if sp == Some(3) {
                        s.ports[i] |= reg::P_PE | reg::P_PEC;
                    }
                }
                let mut s = x.borrow_mut();
                let owned = s.config & 1 != 0 && s.ports[i] & reg::P_PO == 0;
                if att && s.ports[i] & reg::P_CCS == 0 {
                    s.ports[i] |= reg::P_CCS | reg::P_CSC;
                }
                if !att && s.ports[i] & reg::P_CCS != 0 {
                    s.ports[i] &= !(reg::P_CCS | reg::P_PE);
                    s.ports[i] |= reg::P_CSC;
                }
                let _ = owned;
            }
            let go = {
                let mut s = x.borrow_mut();
                s.acc += 1;
                let running = s.cmd & reg::CMD_RS != 0;
                if running {
                    s.sts &= !reg::STS_HCH;
                } else {
                    s.sts |= reg::STS_HCH;
                }
                s.sts = (s.sts & !(reg::STS_PSS | reg::STS_ASS)) | if running && s.cmd & reg::CMD_PSE != 0 { reg::STS_PSS } else { 0 } | if running && s.cmd & reg::CMD_ASE != 0 { reg::STS_ASS } else { 0 };
                if running && s.acc >= s.clk_per_uframe {
                    s.acc = 0;
                    s.frindex = (s.frindex + 1) & 0x3fff;
                    true
                } else {
                    false
                }
            };
            if go {
                let (cmd, al, pl, fr) = {
                    let s = x.borrow();
                    (s.cmd, s.asynclist, s.periodic, s.frindex)
                };
                if cmd & reg::CMD_PSE != 0 && pl != 0 {
                    let mut e = [0u8; 4];
                    dma.read(u64::from(pl) + 4 * u64::from((fr >> 3) & 0x3ff), &mut e).await;
                    let mut p = u32::from_le_bytes(e);
                    for _ in 0..8 {
                        if p & 1 != 0 || (p >> 1) & 3 != 1 {
                            break;
                        }
                        p = Ehci::qh(x, dma, usb, u64::from(p & !0x1f)).await;
                    }
                }
                if cmd & reg::CMD_ASE != 0 && al != 0 {
                    let mut p = al;
                    for _ in 0..16 {
                        let next = Ehci::qh(x, dma, usb, u64::from(p & !0x1f)).await;
                        p = next;
                        if p & !0x1f == al & !0x1f {
                            break;
                        }
                    }
                    // an async advance doorbell is answered once the schedule has been traversed (4.8.2)
                    let mut s = x.borrow_mut();
                    if s.cmd & reg::CMD_IAAD != 0 {
                        s.cmd &= !reg::CMD_IAAD;
                        s.sts |= reg::STS_IAA;
                        s.irq += 1;
                    }
                }
            }
            yield_now().await;
        }
    }

    /// Process one queue head; returns its horizontal link pointer.
    async fn qh<D: Dma, U: UsbBackend>(x: &RefCell<Ehci>, dma: &mut D, usb: &mut U, a: u64) -> u32 {
        let mut b = [0u8; 48];
        dma.read(a, &mut b).await;
        let w = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        let (link, d1, next, token) = (w(0), w(1), w(4), w(6));
        if token & qtd::HALTED != 0 || next & 1 != 0 {
            return link;
        }
        let (dev, ep, mps) = ((d1 & 0x7f) as u8, ((d1 >> 8) & 0xf) as u8, ((d1 >> 16) & 0x7ff) as u16);
        let Some(port) = x.borrow().port_of(dev) else { return link };
        let read_qtd = async |dma: &mut D, p: u32| {
            let mut q = [0u8; 32];
            dma.read(u64::from(p & !0x1f), &mut q).await;
            q
        };
        let qw = |q: &[u8; 32], i: usize| u32::from_le_bytes(q[4 * i..4 * i + 4].try_into().unwrap());
        let first = read_qtd(dma, next).await;
        if qw(&first, 2) & qtd::ACTIVE == 0 {
            // an inactive qTD at the head: advance the queue past it
            dma.write(a + 16, &qw(&first, 0).to_le_bytes()).await;
            return link;
        }
        let buf_of = |q: &[u8; 32], skip: usize, len: usize, dma: &mut D| {
            let _ = (q, skip, len, dma);
        };
        let _ = buf_of;
        // the data of a qTD: its buffer pages from the current offset
        let pages = |q: &[u8; 32]| -> Vec<(u64, usize)> {
            let total = qtd::total(qw(q, 2)) as usize;
            let mut out = Vec::new();
            let mut left = total;
            let off = (qw(q, 3) & 0xfff) as usize;
            for i in 0..5usize {
                if left == 0 {
                    break;
                }
                let base = u64::from(qw(q, 3 + i) & !0xfff);
                let o = if i == 0 { off } else { 0 };
                let n = (0x1000 - o).min(left);
                out.push((base + o as u64, n));
                left -= n;
            }
            out
        };
        let pid = (qw(&first, 2) >> 8) & 3;
        if pid == qtd::PID_SETUP {
            // control transfer: SETUP, data qTDs, status qTD
            let mut chain = vec![(next, first)];
            let mut n = qw(&first, 0);
            while n & 1 == 0 && chain.len() < 40 {
                let q = read_qtd(dma, n).await;
                chain.push((n, q));
                n = qw(&q, 0);
            }
            let mut s8 = [0u8; 8];
            dma.read(pages(&first)[0].0, &mut s8).await;
            let dir_in = s8[0] & 0x80 != 0;
            let datas: Vec<_> = chain[1..chain.len().saturating_sub(1)].to_vec();
            let mut out = Vec::new();
            if !dir_in {
                for (_, q) in &datas {
                    for (pa, pl) in pages(q) {
                        let mut v = vec![0u8; pl];
                        dma.read(pa, &mut v).await;
                        out.extend(v);
                    }
                }
            }
            let r = usb.control(port, dev, mps.max(8), s8, &out).await;
            let mut st = 0u32;
            if r.is_ok() && s8[0] == 0 && s8[1] == 5 {
                x.borrow_mut().port_addr[usize::from(port - 1)] = s8[2];
            }
            if let Err(e) = &r {
                st = if *e == UsbErr::Stall { qtd::HALTED } else { qtd::HALTED | qtd::XACT };
            }
            let mut off = 0usize;
            for (k, (qa, q)) in chain.iter().enumerate() {
                let total = qtd::total(qw(q, 2));
                let mut rem = 0u32;
                if let (Ok(data), true) = (&r, dir_in && k > 0 && k + 1 < chain.len()) {
                    let mut put = 0usize;
                    for (pa, pl) in pages(q) {
                        let nn = pl.min(data.len().saturating_sub(off));
                        if nn > 0 {
                            dma.write(pa, &data[off..off + nn]).await;
                        }
                        off += nn;
                        put += nn;
                    }
                    rem = total - put as u32;
                } else if r.is_err() {
                    rem = total;
                }
                let tok = (qw(q, 2) & !(0x7fff << 16) & !0xff) | (rem << 16) | if k == 0 { st } else { 0 };
                Ehci::retire(x, dma, u64::from(*qa & !0x1f), tok, qw(q, 2), 0).await;
                if st != 0 && k == 0 {
                    break;
                }
            }
            let new_next = if st == 0 { n } else { qw(&first, 0) };
            dma.write(a + 16, &new_next.to_le_bytes()).await;
            if st != 0 {
                dma.write(a + 24, &(qtd::HALTED).to_le_bytes()).await;
            }
            return link;
        }
        // a bulk / interrupt qTD: one transfer of its whole buffer
        usb.configure(port, &[(0x01, Kind::Bulk, mps.max(8), 0), (0x81, Kind::Bulk, mps.max(8), 0), (0x82, Kind::Interrupt, 8, 4)]);
        let kind = if (d1 >> 7) & 1 != 0 { Kind::Interrupt } else { Kind::Bulk };
        let tok = qw(&first, 2);
        let total = qtd::total(tok) as usize;
        let mut rem = 0u32;
        let mut st = 0u32;
        if pid == qtd::PID_OUT {
            let mut v = Vec::new();
            for (pa, pl) in pages(&first) {
                let mut c = vec![0u8; pl];
                dma.read(pa, &mut c).await;
                v.extend(c);
            }
            match usb.out(port, dev, ep, kind, &v).await {
                Ok(()) => {}
                Err(UsbErr::Nak) => return link,
                Err(UsbErr::Stall) => st = qtd::HALTED,
                Err(_) => st = qtd::HALTED | qtd::XACT,
            }
        } else {
            match usb.input(port, dev, ep, kind, total).await {
                Ok(d) => {
                    let mut off = 0usize;
                    for (pa, pl) in pages(&first) {
                        let nn = pl.min(d.len().saturating_sub(off));
                        if nn > 0 {
                            dma.write(pa, &d[off..off + nn]).await;
                        }
                        off += nn;
                    }
                    rem = (total - d.len().min(total)) as u32;
                }
                Err(UsbErr::Nak) => return link,
                Err(UsbErr::Stall) => st = qtd::HALTED,
                Err(_) => st = qtd::HALTED | qtd::XACT,
            }
        }
        let newtok = (tok & !(0x7fff << 16) & !0xff) | ((if st != 0 { total as u32 } else { rem }) << 16) | st;
        Ehci::retire(x, dma, u64::from(next & !0x1f), newtok, tok, 0).await;
        dma.write(a + 16, &qw(&first, 0).to_le_bytes()).await;
        if st != 0 {
            dma.write(a + 24, &qtd::HALTED.to_le_bytes()).await;
        }
        link
    }

    async fn retire<D: Dma>(x: &RefCell<Ehci>, dma: &mut D, qa: u64, tok: u32, orig: u32, _z: u32) {
        let f = x.borrow().fault;
        let mut t = tok & !qtd::ACTIVE;
        if f == EhciModelFault::TotalBytesGrew && t & qtd::ERRORS == 0 {
            t = (t & !(0x7fff << 16)) | ((qtd::total(orig) + 100).min(0x7fff) << 16);
        }
        if f == EhciModelFault::HaltedKeepsActive && t & qtd::HALTED != 0 {
            t |= qtd::ACTIVE;
        }
        dma.write(qa + 8, &t.to_le_bytes()).await;
        let mut s = x.borrow_mut();
        s.retired += 1;
        if orig & qtd::IOC != 0 || t & qtd::ERRORS != 0 {
            s.sts |= if t & qtd::ERRORS != 0 { reg::STS_ERR } else { reg::STS_USBINT };
            s.irq += 1;
        }
    }
}

impl LegacyHc for Ehci {
    fn read(&mut self, off: u64, _size: usize) -> u32 {
        match off {
            reg::CAPLENGTH => reg::CAPLEN as u32 | (0x0100 << 16),
            reg::HCSPARAMS => 2 | (1 << 12),
            reg::HCCPARAMS => 2,
            o if o >= reg::CAPLEN => {
                let r = o - reg::CAPLEN;
                match r {
                    reg::USBCMD => self.cmd,
                    reg::USBSTS => self.sts,
                    reg::USBINTR => self.intr,
                    reg::FRINDEX => self.frindex,
                    reg::CTRLDSSEGMENT => 0,
                    reg::PERIODICLISTBASE => self.periodic,
                    reg::ASYNCLISTADDR => self.asynclist,
                    reg::CONFIGFLAG => self.config,
                    p if (reg::PORTSC..reg::PORTSC + 8).contains(&p) => self.ports[((p - reg::PORTSC) / 4) as usize],
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    fn write(&mut self, off: u64, _size: usize, v: u32) {
        if off < reg::CAPLEN {
            return;
        }
        match off - reg::CAPLEN {
            reg::USBCMD => {
                if v & reg::CMD_HCRESET != 0 {
                    *self = Ehci { fault: self.fault, clk_per_uframe: self.clk_per_uframe, now: self.now, ..Ehci::new() };
                    return;
                }
                self.cmd = (self.cmd & reg::CMD_IAAD & !v) | (v & (reg::CMD_RS | reg::CMD_PSE | reg::CMD_ASE | reg::CMD_IAAD | 0x00ff_0000 | 0xc));
            }
            reg::USBSTS => self.sts &= !(v & 0x3f),
            reg::USBINTR => self.intr = v & 0x3f,
            reg::FRINDEX => {
                if self.cmd & reg::CMD_RS == 0 {
                    self.frindex = v & 0x3fff;
                }
            }
            reg::PERIODICLISTBASE => self.periodic = v & !0xfff,
            reg::ASYNCLISTADDR => self.asynclist = v & !0x1f,
            reg::CONFIGFLAG => {
                self.config = v & 1;
                if v & 1 != 0 {
                    for p in &mut self.ports {
                        *p &= !reg::P_PO;
                    }
                }
            }
            p if (reg::PORTSC..reg::PORTSC + 8).contains(&p) => {
                let i = ((p - reg::PORTSC) / 4) as usize;
                let q = &mut self.ports[i];
                *q &= !(v & reg::P_RW1C);
                if v & reg::P_PR != 0 && *q & reg::P_PR == 0 && *q & reg::P_CCS != 0 {
                    *q |= reg::P_PR;
                    *q &= !reg::P_PE;
                    self.reset_pending[i] = true;
                } else if v & reg::P_PR == 0 {
                    *q &= !reg::P_PR;
                }
                if v & reg::P_PE == 0 && *q & reg::P_PR == 0 && v & reg::P_PR == 0 && self.cmd != 0 {
                    // software disables a port by writing PE = 0
                    *q &= !reg::P_PE;
                }
                *q = (*q & !reg::P_PO) | (v & reg::P_PO);
                *q = (*q & !reg::P_PP) | (v & reg::P_PP);
            }
            _ => {}
        }
    }

    fn clock(&mut self) {
        self.now += 1;
    }
}

// =====================================================================================================================
// driver
// =====================================================================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EhciFault {
    #[default]
    None,
    /// EHCI-R1: PERIODICLISTBASE not 4 KB aligned.
    PeriodicBaseMisaligned,
    /// EHCI-R2: ASYNCLISTADDR not 32-byte aligned.
    AsyncAddrMisaligned,
    /// EHCI-R3: Asynchronous Schedule Enable set before ASYNCLISTADDR is programmed.
    AseBeforeAsyncAddr,
    /// EHCI-R4: HCRESET while the controller runs.
    ResetWhileRunning,
    /// EHCI-R5: the port reset is released too early.
    ShortPortReset,
    /// EHCI-R6: a PORTSC write that sets a change bit not read as set.
    PortscClearsUnseen,
    /// EHCI-T1: a qTD pointer that is not 32-byte aligned.
    QtdMisaligned,
    /// EHCI-T2: a qTD with Total Bytes to Transfer above 20480.
    TotalBytesTooBig,
    /// EHCI-T3: the queue head ASYNCLISTADDR points to does not have the H bit.
    HeadWithoutH,
    /// EHCI-T4: a SETUP qTD that is not 8 bytes with DATA0.
    SetupLen9,
    /// EHCI-T5: a qTD queued with a stale status bit.
    StaleStatus,
    /// EHCI-T6: a status stage qTD with data toggle 0.
    StatusDt0,
    /// EHCI-T7: a queue head with the reserved EPS value 3.
    EpsReserved,
}

impl EhciFault {
    /// The driver defect named `s` (its variant name; "" and `None` are no defect).
    pub fn parse(s: &str) -> Option<EhciFault> {
        parse_fault(EhciFault::ALL, EhciFault::None, s)
    }
    pub const ALL: &'static [EhciFault] = &[
        EhciFault::PeriodicBaseMisaligned, EhciFault::AsyncAddrMisaligned, EhciFault::AseBeforeAsyncAddr, EhciFault::ResetWhileRunning, EhciFault::ShortPortReset,
        EhciFault::PortscClearsUnseen, EhciFault::QtdMisaligned, EhciFault::TotalBytesTooBig, EhciFault::HeadWithoutH, EhciFault::SetupLen9, EhciFault::StaleStatus,
        EhciFault::StatusDt0, EhciFault::EpsReserved,
    ];
}

type Res<T> = Result<T, String>;

/// Minimum port reset time in controller clocks (the USB 2.0 root hub's 50 ms scaled to the model's 50-clock microframe; defined here).
pub const PR_MIN: u64 = 200;

pub struct EhciDriver<H: HostIf> {
    pub h: H,
    pub fault: EhciFault,
    next: u64,
    op: u64,
    head: u64,
    fired: bool,
    /// Clocks the driver holds a port reset (default just above `PR_MIN`).
    pub pr_hold: u64,
    /// Total Bytes to Transfer to put in the next bulk qTD instead of its length (boundary tests).
    pub total_override: Option<u32>,
}

impl<H: HostIf> EhciDriver<H> {
    pub fn new(h: H, base: u64) -> Self {
        EhciDriver { h, fault: EhciFault::None, next: base, op: 0, head: 0, fired: false, pr_hold: PR_MIN + 50, total_override: None }
    }
    fn fire(&mut self, f: EhciFault) -> bool {
        if self.fault == f && !self.fired {
            self.fired = true;
            true
        } else {
            false
        }
    }
    pub fn alloc(&mut self, size: usize, align: u64) -> u64 {
        let a = self.next.div_ceil(align) * align;
        self.next = a + size as u64;
        self.h.mwrite(a, &vec![0u8; size]);
        a
    }
    async fn rd(&mut self, r: u64) -> Res<u32> {
        let o = self.op + r;
        self.h.r32(o).await
    }
    async fn wr(&mut self, r: u64, v: u32) -> Res<()> {
        let o = self.op + r;
        self.h.w32(o, v).await
    }
    async fn wait_for(&mut self, what: &str, r: u64, mask: u32, want: u32) -> Res<()> {
        for _ in 0..2000 {
            if self.rd(r).await? & mask == want {
                return Ok(());
            }
            self.h.wait(10).await;
        }
        Err(format!("timeout waiting for {what}"))
    }

    /// 4.1: halt, reset, program the schedule bases, start, take the ports (CONFIGFLAG).
    pub async fn init(&mut self) -> Res<()> {
        let cl = self.h.r32(reg::CAPLENGTH).await?;
        self.op = u64::from(cl & 0xff);
        self.wait_for("HCH", reg::USBSTS, reg::STS_HCH, reg::STS_HCH).await?;
        if self.fault == EhciFault::ResetWhileRunning && !self.fired {
            self.fired = true;
            self.wr(reg::USBCMD, reg::CMD_RS).await?;
            self.wait_for("running", reg::USBSTS, reg::STS_HCH, 0).await?;
        }
        self.wr(reg::USBCMD, reg::CMD_HCRESET).await?;
        self.wait_for("HCRESET", reg::USBCMD, reg::CMD_HCRESET, 0).await?;
        self.wait_for("HCH after reset", reg::USBSTS, reg::STS_HCH, reg::STS_HCH).await?;
        let fl = self.alloc(4096, 4096);
        let mut list = Vec::new();
        for _ in 0..1024 {
            list.extend_from_slice(&1u32.to_le_bytes());
        }
        self.h.mwrite(fl, &list);
        let mut pb = fl as u32;
        if self.fire(EhciFault::PeriodicBaseMisaligned) {
            pb |= 0x400;
        }
        self.wr(reg::PERIODICLISTBASE, pb).await?;
        if pb != fl as u32 {
            self.wr(reg::PERIODICLISTBASE, fl as u32).await?;
        }
        // the reclamation head queue head: H = 1, links to itself, overlay halted (4.8.3)
        let head_is_h = !(self.fault == EhciFault::HeadWithoutH && !self.fired);
        if !head_is_h {
            self.fired = true;
        }
        self.head = self.alloc(48 + 32, 32);
        let mut hq = qh((self.head as u32) | 2, 0, 0, 2, false, head_is_h, 64, 1);
        hq[24..28].copy_from_slice(&qtd::HALTED.to_le_bytes());
        self.h.mwrite(self.head, &hq);
        if self.fire(EhciFault::AseBeforeAsyncAddr) {
            self.wr(reg::USBCMD, reg::CMD_ASE).await?;
            self.wr(reg::USBCMD, 0).await?;
        }
        let mut aa = self.head as u32;
        if self.fire(EhciFault::AsyncAddrMisaligned) {
            aa |= 0x8;
        }
        self.wr(reg::ASYNCLISTADDR, aa).await?;
        if aa != self.head as u32 {
            self.wr(reg::ASYNCLISTADDR, self.head as u32).await?;
        }
        self.wr(reg::USBINTR, 0x3f).await?;
        self.wr(reg::USBCMD, reg::CMD_RS | reg::CMD_ASE | reg::CMD_PSE | (8 << 16)).await?;
        self.wait_for("running", reg::USBSTS, reg::STS_HCH, 0).await?;
        self.wr(reg::CONFIGFLAG, 1).await?;
        Ok(())
    }

    pub async fn reset_port(&mut self, port: u8) -> Res<()> {
        let r = reg::PORTSC + 4 * u64::from(port - 1);
        for _ in 0..200 {
            if self.rd(r).await? & reg::P_CCS != 0 {
                break;
            }
            self.h.wait(10).await;
        }
        let v = self.rd(r).await?;
        if v & reg::P_CCS == 0 {
            return Err(format!("nothing on port {port}"));
        }
        // acknowledge the connect change that was read, then reset
        self.wr(r, (v & reg::P_RW1C) | reg::P_PP).await?;
        let mut w = reg::P_PP | reg::P_PR;
        if self.fire(EhciFault::PortscClearsUnseen) {
            w |= reg::P_PEC;
        }
        self.wr(r, w).await?;
        let hold = if self.fault == EhciFault::ShortPortReset && !self.fired { self.fired = true; 10 } else { self.pr_hold };
        self.h.wait(hold).await;
        self.wr(r, reg::P_PP).await?;
        for _ in 0..200 {
            let v = self.rd(r).await?;
            if v & reg::P_PR == 0 {
                break;
            }
            self.h.wait(10).await;
        }
        self.h.wait(60).await;
        let v = self.rd(r).await?;
        if v & reg::P_PE == 0 {
            return Err(format!("port {port} not enabled after reset (PORTSC {v:#x}): a companion controller owns full speed devices"));
        }
        self.wr(r, (v & reg::P_RW1C) | reg::P_PP | reg::P_PE).await?;
        Ok(())
    }

    async fn run_qh(&mut self, dev: u8, ep: u8, mps: u16, qtds: Vec<[u8; 32]>) -> Res<Vec<u32>> {
        let n = qtds.len();
        let mut addrs = Vec::new();
        for _ in 0..n {
            addrs.push(self.alloc(32, 32));
        }
        let misalign = self.fire(EhciFault::QtdMisaligned);
        for (i, mut q) in qtds.into_iter().enumerate() {
            let mut next = if i + 1 < n { addrs[i + 1] as u32 } else { 1 };
            if i == 0 && misalign && n > 1 {
                next |= 8;
            }
            q[0..4].copy_from_slice(&next.to_le_bytes());
            self.h.mwrite(addrs[i], &q);
        }
        let q = self.alloc(48 + 16, 32);
        let mut eps = 2;
        if self.fire(EhciFault::EpsReserved) {
            eps = 3;
        }
        let mut qhb = qh(self.head as u32 | 2, dev, ep, eps, ep == 0, false, mps, addrs[0] as u32);
        if misalign && n == 1 {
            let nx = (addrs[0] as u32) | 8;
            qhb[16..20].copy_from_slice(&nx.to_le_bytes());
        }
        self.h.mwrite(q, &qhb);
        // link the queue head into the ring after the head (4.8.1)
        self.h.mwrite(self.head, &(q as u32 | 2).to_le_bytes());
        let mut toks = vec![0u32; n];
        for _ in 0..2000 {
            self.h.wait(10).await;
            let mut done = true;
            for i in 0..n {
                let b = self.h.mread(addrs[i] + 8, 4);
                toks[i] = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if toks[i] & qtd::ACTIVE != 0 && toks[i] & qtd::HALTED == 0 {
                    done = false;
                }
            }
            let qt = self.h.mread(q + 24, 4);
            if done || qt[0] & 0x40 != 0 {
                break;
            }
        }
        // remove the queue head: unlink, ring the async advance doorbell, wait for IAA (4.8.2)
        self.h.mwrite(self.head, &(self.head as u32 | 2).to_le_bytes());
        let c = self.rd(reg::USBCMD).await?;
        self.wr(reg::USBCMD, c | reg::CMD_IAAD).await?;
        self.wait_for("async advance", reg::USBSTS, reg::STS_IAA, reg::STS_IAA).await?;
        self.wr(reg::USBSTS, reg::STS_IAA | reg::STS_USBINT | reg::STS_ERR).await?;
        if toks.iter().any(|t| t & qtd::ACTIVE != 0 && t & qtd::HALTED == 0) {
            return Err("a qTD stayed active".into());
        }
        if let Some(t) = toks.iter().find(|t| **t & qtd::ERRORS != 0) {
            return Err(format!("transfer failed: qTD token {t:#x}"));
        }
        Ok(toks)
    }

    pub async fn control(&mut self, dev: u8, mps: u16, setup: [u8; 8], dir_in: bool, len: usize, out: &[u8]) -> Res<Vec<u8>> {
        let sb = self.alloc(8, 32);
        self.h.mwrite(sb, &setup);
        let db = self.alloc(len.max(1), 32);
        if !dir_in {
            self.h.mwrite(db, out);
        }
        let mut st = qtd::ACTIVE;
        if self.fire(EhciFault::StaleStatus) {
            st |= 0x04;
        }
        let setup_len = if self.fire(EhciFault::SetupLen9) { 9 } else { 8 };
        let mut qs = vec![qtd::bytes(0, 1, qtd::token(st, qtd::PID_SETUP, false, setup_len, false), sb as u32, 8)];
        if len > 0 {
            let total = if self.fire(EhciFault::TotalBytesTooBig) { 0x5001 } else { len as u32 };
            qs.push(qtd::bytes(0, 1, qtd::token(qtd::ACTIVE, if dir_in { qtd::PID_IN } else { qtd::PID_OUT }, false, total, true), db as u32, len as u32));
        }
        let dt = !self.fire(EhciFault::StatusDt0);
        qs.push(qtd::bytes(0, 1, qtd::token(qtd::ACTIVE, if dir_in && len > 0 { qtd::PID_OUT } else { qtd::PID_IN }, true, 0, dt), 0, 0));
        self.run_qh(dev, 0, mps, qs).await?;
        Ok(if dir_in { self.h.mread(db, len) } else { Vec::new() })
    }

    pub async fn bulk(&mut self, dev: u8, ep: u8, dir_in: bool, data: &[u8], len: usize) -> Res<Vec<u8>> {
        let n = if dir_in { len } else { data.len() };
        let total = self.total_override.take().unwrap_or(n as u32);
        let b = self.alloc((n.max(1)).max(total as usize), 32);
        if !dir_in {
            self.h.mwrite(b, data);
        }
        let q = qtd::bytes(0, 1, qtd::token(qtd::ACTIVE, if dir_in { qtd::PID_IN } else { qtd::PID_OUT }, true, total, false), b as u32, total);
        let toks = self.run_qh(dev, ep, 512, vec![q]).await?;
        Ok(if dir_in { self.h.mread(b, n.saturating_sub(qtd::total(toks[0]) as usize)) } else { Vec::new() })
    }

    pub async fn session(&mut self, port: u8) -> Res<()> {
        self.session_seeded(port, 0).await.map(|_| ())
    }

    /// The session with a seed (0 = the fixed session of the unit tests): the bulk loopback length and pattern follow the seed.
    pub async fn session_seeded(&mut self, port: u8, seed: u64) -> Res<Counts> {
        let mut c = Counts::default();
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let (n, mul) = if seed == 0 { (300usize, 7u32) } else { (8 + (rnd(&mut s) % 500) as usize, (rnd(&mut s) % 251) as u32 | 1) };
        self.init().await?;
        self.reset_port(port).await?;
        let d8 = self.control(0, 64, [0x80, 6, 0, 1, 0, 0, 8, 0], true, 8, &[]).await?;
        if d8.len() < 8 || d8[1] != 1 {
            return Err(format!("bad device descriptor {d8:02x?}"));
        }
        self.control(0, 64, [0, 5, 7, 0, 0, 0, 0, 0], false, 0, &[]).await?;
        let dev = self.control(7, 64, [0x80, 6, 0, 1, 0, 0, 18, 0], true, 18, &[]).await?;
        if dev.len() != 18 {
            return Err("short device descriptor".into());
        }
        self.control(7, 64, [0, 9, 1, 0, 0, 0, 0, 0], false, 0, &[]).await?;
        c.control += 4;
        let data: Vec<u8> = (0..n as u32).map(|i| (i * mul) as u8).collect();
        self.bulk(7, 1, false, &data, 0).await?;
        c.bulk_out += n as u64;
        let back = self.bulk(7, 1, true, &[], n + 100).await?;
        if back != data {
            return Err(format!("bulk loopback differs ({} bytes back)", back.len()));
        }
        c.bulk_in += back.len() as u64;
        // a halted endpoint stalls: the qTD retires Halted (3.5.3); CLEAR_FEATURE(ENDPOINT_HALT) recovers it
        self.control(7, 64, [0x02, 3, 0, 0, 1, 0, 0, 0], false, 0, &[]).await?;
        match self.bulk(7, 1, false, &data[..8], 0).await {
            Err(e) if e.contains("token") => {}
            other => return Err(format!("a halted endpoint did not stall: {other:?}")),
        }
        c.stalls += 1;
        self.control(7, 64, [0x02, 1, 0, 0, 1, 0, 0, 0], false, 0, &[]).await?;
        c.control += 2;
        c.recoveries += 1;
        Ok(c)
    }
}

// =====================================================================================================================
// rule checker
// =====================================================================================================================

rule_enum! {
    /// An EHCI rule seen from the driver. `R`: registers; `T`: queue heads and qTDs; `V`: controller behaviour.
    pub enum EhciRule {
        PeriodicBaseAlign => ("EHCI-R1", "EHCI 1.0 2.3.6 (PERIODICLISTBASE)", "the Periodic Frame List Base Address is 4 KB aligned"),
        AsyncAddrAlign => ("EHCI-R2", "EHCI 1.0 2.3.7 (ASYNCLISTADDR)", "the Asynchronous List Address is 32-byte aligned"),
        AseBeforeAsyncAddr => ("EHCI-R3", "EHCI 1.0 2.3.1 (Asynchronous Schedule Enable), 4.1", "the asynchronous schedule is enabled only after ASYNCLISTADDR has been programmed"),
        ResetWhileRunning => ("EHCI-R4", "EHCI 1.0 2.3.1 (Host Controller Reset)", "HCRESET is written only while the controller is halted (USBSTS.HCHalted = 1)"),
        PortReset => ("EHCI-R5", "EHCI 1.0 2.3.9 (Port Reset); USB 2.0 7.1.7.5", "the port reset is held long enough for the reset sequence (defined here: 200 controller clocks, the 50 ms root hub reset scaled to the model's 50-clock microframe)"),
        PortscChange => ("EHCI-R6", "EHCI 1.0 2.3.9 (CSC, PEC are write-1-to-clear)", "a PORTSC write sets a status change bit only when the last read showed it set"),
        QtdAlign => ("EHCI-T1", "EHCI 1.0 3.5.1 (Next qTD Pointer), 3.6 (queue head), 3.1 (link pointers)", "qTD and queue head pointers are 32-byte aligned (pointer bits 4:1 are zero)"),
        TotalBytes => ("EHCI-T2", "EHCI 1.0 3.5.3 (qTD token: Total Bytes to Transfer)", "Total Bytes to Transfer is at most 5 * 4096 = 20480"),
        HeadH => ("EHCI-T3", "EHCI 1.0 3.6.2 (H bit), 4.8.3, 2.3.7", "the queue head ASYNCLISTADDR names has Head of Reclamation List Flag set"),
        SetupQtd => ("EHCI-T4", "EHCI 1.0 3.5.3 (PID Code, Data Toggle), USB 2.0 8.5.3", "a SETUP qTD transfers exactly 8 bytes with data toggle 0"),
        QtdStatus => ("EHCI-T5", "EHCI 1.0 3.5.3 (Status)", "a qTD is queued with every status bit except Active clear"),
        StatusToggle => ("EHCI-T6", "EHCI 1.0 3.5.3 (Data Toggle), USB 2.0 8.5.3", "the status stage qTD of a control transfer has data toggle 1"),
        EpsValue => ("EHCI-T7", "EHCI 1.0 3.6.2 (EPS: 00 full, 01 low, 10 high, 11 reserved)", "a queue head's Endpoint Speed is not the reserved value 3"),
        TotalBytesGrew => ("EHCI-V1", "EHCI 1.0 4.10.4 (Write Back qTD), 3.5.3", "a retired qTD reports at most the Total Bytes to Transfer it was queued with"),
        HaltedActive => ("EHCI-V2", "EHCI 1.0 4.10.4, 3.5.3 (Status: Halted, Active)", "a qTD that reports Halted has Active cleared"),
    }
}

impl EhciRule {
    pub fn of_driver_fault(f: EhciFault) -> Option<EhciRule> {
        Some(match f {
            EhciFault::None => return None,
            EhciFault::PeriodicBaseMisaligned => EhciRule::PeriodicBaseAlign,
            EhciFault::AsyncAddrMisaligned => EhciRule::AsyncAddrAlign,
            EhciFault::AseBeforeAsyncAddr => EhciRule::AseBeforeAsyncAddr,
            EhciFault::ResetWhileRunning => EhciRule::ResetWhileRunning,
            EhciFault::ShortPortReset => EhciRule::PortReset,
            EhciFault::PortscClearsUnseen => EhciRule::PortscChange,
            EhciFault::QtdMisaligned => EhciRule::QtdAlign,
            EhciFault::TotalBytesTooBig => EhciRule::TotalBytes,
            EhciFault::HeadWithoutH => EhciRule::HeadH,
            EhciFault::SetupLen9 => EhciRule::SetupQtd,
            EhciFault::StaleStatus => EhciRule::QtdStatus,
            EhciFault::StatusDt0 => EhciRule::StatusToggle,
            EhciFault::EpsReserved => EhciRule::EpsValue,
        })
    }
    pub fn of_model_fault(f: EhciModelFault) -> Option<EhciRule> {
        match f {
            EhciModelFault::None => None,
            EhciModelFault::TotalBytesGrew => Some(EhciRule::TotalBytesGrew),
            EhciModelFault::HaltedKeepsActive => Some(EhciRule::HaltedActive),
        }
    }
}

#[derive(Default)]
pub struct EhciChecker {
    pub viol: Vec<Violation<EhciRule>>,
    t: Ps,
    op: u64,
    run: bool,
    hch: bool,
    async_set: bool,
    shadow: crate::mem::Mem,
    last_port: [u32; 2],
    pr_start: [Option<Ps>; 2],
    qtd_total: std::collections::HashMap<u64, u32>,
    checked: HashSet<u64>,
}

impl EhciChecker {
    pub fn new() -> EhciChecker {
        EhciChecker { op: reg::CAPLEN, hch: true, ..Default::default() }
    }
    pub fn rules(&self) -> Vec<EhciRule> {
        let mut v: Vec<EhciRule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
    fn v(&mut self, r: EhciRule, msg: String) {
        if crate::xhci::checker::rule_off_id(r.id()) {
            return;
        }
        self.viol.push(Violation { rule: r, t: self.t, msg });
    }

    /// The structures reachable from the asynchronous list head: queue heads and their qTD chains.
    fn check_async(&mut self, head: u32) {
        let mut p = head;
        for _ in 0..16 {
            if p & 0x1e != 2 && p & 0x1e != 0 && p & 1 == 0 {
                self.v(EhciRule::QtdAlign, format!("queue head pointer {p:#x} is not 32-byte aligned"));
            }
            let a = u64::from(p & !0x1f);
            let q = self.shadow.vec(a, 48);
            let w = |i: usize| u32::from_le_bytes(q[4 * i..4 * i + 4].try_into().unwrap());
            let (link, d1, next) = (w(0), w(1), w(4));
            if (d1 >> 12) & 3 == 3 && self.checked.insert(a) {
                self.v(EhciRule::EpsValue, format!("queue head at {a:#x}: EPS 3 is reserved"));
            }
            let mut n = next;
            let mut first = true;
            let mut count = 0;
            while n & 1 == 0 && count < 40 {
                count += 1;
                if n & 0x1f != 0 {
                    self.v(EhciRule::QtdAlign, format!("qTD pointer {n:#x} is not 32-byte aligned"));
                }
                let qa = u64::from(n & !0x1f);
                let b = self.shadow.vec(qa, 32);
                let qw = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
                let tok = qw(2);
                if self.checked.insert(qa | 1 << 63) {
                    let pid = (tok >> 8) & 3;
                    let total = qtd::total(tok);
                    if i64::from(total) > crate::xhci::checker::lim("ehci_total", i64::from(qtd::MAX_BYTES)) {
                        self.v(EhciRule::TotalBytes, format!("qTD at {qa:#x}: Total Bytes {total}"));
                    }
                    if pid == qtd::PID_SETUP && (total != 8 || tok >> 31 != 0) {
                        self.v(EhciRule::SetupQtd, format!("SETUP qTD at {qa:#x}: {total} bytes, DT {}", tok >> 31));
                    }
                    if tok & 0xff != qtd::ACTIVE {
                        self.v(EhciRule::QtdStatus, format!("qTD at {qa:#x} queued with status {:#x}", tok & 0xff));
                    }
                    // the status stage: IOC set, no data, opposite direction
                    if tok & qtd::IOC != 0 && total == 0 && !first && tok >> 31 == 0 {
                        self.v(EhciRule::StatusToggle, format!("status stage qTD at {qa:#x} has DT 0"));
                    }
                    self.qtd_total.insert(qa, total);
                }
                first = false;
                n = qw(0);
            }
            p = link;
            if p & !0x1f == head & !0x1f {
                break;
            }
        }
    }
}

impl Observer for EhciChecker {
    fn set_time(&mut self, t: u64) {
        self.t = t;
    }
    fn rd(&mut self, off: u64, _size: usize, v: u32) {
        if off == self.op + reg::USBSTS {
            self.hch = v & reg::STS_HCH != 0;
        }
        if off >= self.op + reg::PORTSC && off < self.op + reg::PORTSC + 8 {
            self.last_port[((off - self.op - reg::PORTSC) / 4) as usize] = v;
        }
    }
    fn wr(&mut self, off: u64, _size: usize, v: u32) {
        if off < self.op {
            return;
        }
        match off - self.op {
            reg::USBCMD => {
                if v & reg::CMD_HCRESET != 0 && !self.hch {
                    self.v(EhciRule::ResetWhileRunning, "HCRESET written while the controller runs".into());
                }
                if v & reg::CMD_ASE != 0 && !self.async_set {
                    self.v(EhciRule::AseBeforeAsyncAddr, "Asynchronous Schedule Enable set before ASYNCLISTADDR was programmed".into());
                }
                self.run = v & reg::CMD_RS != 0;
            }
            reg::PERIODICLISTBASE => {
                if v & 0xfff != 0 {
                    self.v(EhciRule::PeriodicBaseAlign, format!("PERIODICLISTBASE {v:#x} not 4 KB aligned"));
                }
            }
            reg::ASYNCLISTADDR => {
                if v & 0x1f != 0 {
                    self.v(EhciRule::AsyncAddrAlign, format!("ASYNCLISTADDR {v:#x} not 32-byte aligned"));
                } else {
                    self.async_set = true;
                    let q = self.shadow.vec(u64::from(v), 8);
                    let d1 = u32::from_le_bytes(q[4..8].try_into().unwrap());
                    if d1 >> 15 & 1 == 0 {
                        self.v(EhciRule::HeadH, format!("the queue head at {v:#x} lacks the H bit"));
                    }
                }
            }
            p if (reg::PORTSC..reg::PORTSC + 8).contains(&p) => {
                let i = ((p - reg::PORTSC) / 4) as usize;
                let bad = v & reg::P_RW1C & !self.last_port[i];
                if bad != 0 {
                    self.v(EhciRule::PortscChange, format!("PORTSC{} write {v:#x} sets change bits {bad:#x} not seen set", i + 1));
                }
                if v & reg::P_PR != 0 {
                    self.pr_start[i] = Some(self.t);
                } else if let Some(t0) = self.pr_start[i].take() {
                    let clocks = (self.t - t0) / 4000;
                    if (clocks as i64) < crate::xhci::checker::lim("ehci_pr_min", PR_MIN as i64) {
                        self.v(EhciRule::PortReset, format!("port reset held {clocks} clocks (minimum {PR_MIN})"));
                    }
                }
            }
            _ => {}
        }
    }
    fn mem_wr(&mut self, addr: u64, d: &[u8]) {
        self.shadow.write(addr, d);
        // a queue head linked into the list: check what it reaches
        if d.len() == 4 && addr & 0x1f == 0 {
            let link = u32::from_le_bytes(d.try_into().unwrap());
            if link & 2 != 0 && link & 1 == 0 && self.async_set {
                self.check_async(link);
            }
        }
    }
    fn mem_rd(&mut self, addr: u64, d: &[u8]) {
        self.shadow.write(addr, d);
        if d.len() == 4 {
            if let Some(&orig) = self.qtd_total.get(&(addr - 8)) {
                let tok = u32::from_le_bytes(d.try_into().unwrap());
                if tok & qtd::ACTIVE == 0 && qtd::total(tok) > orig {
                    self.v(EhciRule::TotalBytesGrew, format!("qTD at {:#x}: {} bytes left of {orig}", addr - 8, qtd::total(tok)));
                }
                if tok & qtd::HALTED != 0 && tok & qtd::ACTIVE != 0 {
                    self.v(EhciRule::HaltedActive, format!("qTD at {:#x} is Halted and Active", addr - 8));
                }
            }
        }
    }
}

pub type EhciSim = LegacySim<Ehci>;

pub fn sim(plugs: &[(u8, Plug)], fault: EhciModelFault) -> EhciSim {
    let mut m = Ehci::new();
    m.fault = fault;
    LegacySim::new(m, 2, plugs, |x, mut dma, mut hub| {
        Box::pin(async move {
            Ehci::run(&x, &mut dma, &mut hub).await;
        })
    })
}

/// The seeded session (`session_seeded`) with devices on both root ports, the driver on `port`: rules raised, the result and the counters.
pub fn run_session_seeded(df: EhciFault, mf: EhciModelFault, seed: u64, port: u8) -> (Vec<EhciRule>, Result<Counts, String>) {
    let chk = Rc::new(RefCell::new(EhciChecker::new()));
    let mut d = EhciDriver::new(Observed::new(sim(&[(1, Plug::Hs), (2, Plug::Hs)], mf), chk.clone()), 0x10_0000);
    d.fault = df;
    let r = crate::mem::block_on(d.session_seeded(port, seed));
    let rules = chk.borrow().rules();
    (rules, r)
}

pub fn run_session(df: EhciFault, mf: EhciModelFault) -> (Vec<EhciRule>, Result<(), String>) {
    let chk = Rc::new(RefCell::new(EhciChecker::new()));
    let mut d = EhciDriver::new(Observed::new(sim(&[(1, Plug::Hs)], mf), chk.clone()), 0x10_0000);
    d.fault = df;
    let r = crate::mem::block_on(d.session(1));
    let rules = chk.borrow().rules();
    (rules, r)
}
