// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UHCI (Universal Host Controller Interface, Intel Revision 1.1): I/O registers, frame list / transfer descriptor / queue head
//! codecs, a behavioural controller, a driver, and the driver-visible rule checker (`UHCI-*`). Sections cited are those of the
//! UHCI Design Guide revision 1.1.

use crate::legacy::{Counts, LegacyHc, LegacySim, Observed, Observer, parse_fault, rnd};
use crate::mem::{Dma, HostIf, yield_now};
use crate::xhci::backend::{Kind, Plug, UsbBackend, UsbErr};
use crate::{Ps, Violation};
use periph::rule_enum;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub mod reg {
    pub const USBCMD: u64 = 0x00;
    pub const USBSTS: u64 = 0x02;
    pub const USBINTR: u64 = 0x04;
    pub const FRNUM: u64 = 0x06;
    pub const FLBASEADD: u64 = 0x08;
    pub const SOFMOD: u64 = 0x0c;
    pub const PORTSC1: u64 = 0x10;
    pub const PORTSC2: u64 = 0x12;
    pub const CMD_RS: u16 = 1;
    pub const CMD_HCRESET: u16 = 2;
    pub const CMD_GRESET: u16 = 4;
    pub const CMD_CF: u16 = 0x40;
    pub const CMD_MAXP: u16 = 0x80;
    pub const STS_USBINT: u16 = 1;
    pub const STS_ERR: u16 = 2;
    pub const STS_HCH: u16 = 0x20;
    pub const PORT_CCS: u16 = 1;
    pub const PORT_CSC: u16 = 2;
    pub const PORT_PE: u16 = 4;
    pub const PORT_PEC: u16 = 8;
    pub const PORT_PR: u16 = 0x200;
    pub const PORT_RW1C: u16 = PORT_CSC | PORT_PEC;
}

pub mod td {
    pub const ACTIVE: u32 = 1 << 23;
    pub const STALLED: u32 = 1 << 22;
    pub const DBUF: u32 = 1 << 21;
    pub const BABBLE: u32 = 1 << 20;
    pub const NAK: u32 = 1 << 19;
    pub const CRC: u32 = 1 << 18;
    pub const BITSTUFF: u32 = 1 << 17;
    pub const ERRORS: u32 = STALLED | DBUF | BABBLE | NAK | CRC | BITSTUFF;
    pub const IOC: u32 = 1 << 24;
    pub const SPD: u32 = 1 << 29;
    pub const PID_IN: u32 = 0x69;
    pub const PID_OUT: u32 = 0xe1;
    pub const PID_SETUP: u32 = 0x2d;
    /// Link pointer bits.
    pub const T: u32 = 1;
    pub const Q: u32 = 2;
    pub const VF: u32 = 4;
    pub const NULL_LEN: u32 = 0x7ff;
    pub fn token(pid: u32, addr: u8, ep: u8, d: bool, maxlen_enc: u32) -> u32 {
        pid | (u32::from(addr) << 8) | (u32::from(ep) << 15) | (u32::from(d) << 19) | (maxlen_enc << 21)
    }
    /// MaxLen field of a transfer of `len` bytes (length minus one; 0x7ff for none).
    pub fn enc_len(len: usize) -> u32 {
        if len == 0 { NULL_LEN } else { (len - 1) as u32 }
    }
    pub fn dec_len(enc: u32) -> usize {
        if enc == NULL_LEN { 0 } else { enc as usize + 1 }
    }
    pub fn bytes(link: u32, status: u32, token: u32, buf: u32) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&link.to_le_bytes());
        b[4..8].copy_from_slice(&status.to_le_bytes());
        b[8..12].copy_from_slice(&token.to_le_bytes());
        b[12..16].copy_from_slice(&buf.to_le_bytes());
        b
    }
}

/// Controller defects (negative runs of the V rules).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UhciModelFault {
    #[default]
    None,
    /// A retired IN TD reports an actual length above its MaxLen (UHCI-V1).
    ActLenTooBig,
    /// A stalled TD keeps its Active bit (UHCI-V2).
    StallKeepsActive,
}

impl UhciModelFault {
    /// The controller defect named `s` (its variant name; "" and `None` are no defect).
    pub fn parse(s: &str) -> Option<UhciModelFault> {
        parse_fault(UhciModelFault::ALL, UhciModelFault::None, s)
    }
    pub const ALL: &'static [UhciModelFault] = &[UhciModelFault::ActLenTooBig, UhciModelFault::StallKeepsActive];
}

/// The controller.
pub struct Uhci {
    cmd: u16,
    sts: u16,
    intr: u16,
    frnum: u16,
    flbase: u32,
    sofmod: u8,
    ports: [u16; 2],
    pr_since: [u64; 2],
    pub now: u64,
    frame_acc: u64,
    /// Clocks per frame (defined here).
    pub clk_per_frame: u64,
    pub fault: UhciModelFault,
    port_addr: [u8; 2],
    pub irq: u32,
    pub retired: u64,
}

impl Default for Uhci {
    fn default() -> Self {
        Uhci::new()
    }
}

impl Uhci {
    pub fn new() -> Uhci {
        Uhci { cmd: 0, sts: reg::STS_HCH, intr: 0, frnum: 0, flbase: 0, sofmod: 64, ports: [0x80; 2], pr_since: [0; 2], now: 0, frame_acc: 0, clk_per_frame: 200, fault: UhciModelFault::None, port_addr: [0; 2], irq: 0, retired: 0 }
    }

    fn reset(&mut self) {
        self.cmd = 0;
        self.sts = reg::STS_HCH;
        self.intr = 0;
        self.frnum = 0;
        self.flbase = 0;
        self.sofmod = 64;
        self.ports = [0x80; 2];
        self.port_addr = [0; 2];
    }

    pub async fn run<D: Dma, U: UsbBackend>(x: &RefCell<Uhci>, dma: &mut D, usb: &mut U) {
        loop {
            // attach / detach and port reset completion
            for i in 0..2usize {
                let port = i as u8 + 1;
                let att = usb.attached(port).is_some();
                {
                    let mut s = x.borrow_mut();
                    if att && s.ports[i] & reg::PORT_CCS == 0 {
                        s.ports[i] |= reg::PORT_CCS | reg::PORT_CSC;
                    }
                    if !att && s.ports[i] & reg::PORT_CCS != 0 {
                        s.ports[i] &= !(reg::PORT_CCS | reg::PORT_PE);
                        s.ports[i] |= reg::PORT_CSC;
                    }
                }
                let reset_done = {
                    let s = x.borrow();
                    s.ports[i] & reg::PORT_PR == 0 && s.pr_since[i] != 0
                };
                if reset_done {
                    let ok = usb.reset(port, false).await.is_some();
                    let mut s = x.borrow_mut();
                    s.pr_since[i] = 0;
                    s.port_addr[i] = 0;
                    if ok {
                        s.ports[i] |= reg::PORT_PE | reg::PORT_PEC;
                    }
                }
            }
            let frame = {
                let mut s = x.borrow_mut();
                s.frame_acc += 1;
                if s.cmd & reg::CMD_RS != 0 && s.frame_acc >= s.clk_per_frame {
                    s.frame_acc = 0;
                    s.sts &= !reg::STS_HCH;
                    Some((s.flbase, s.frnum))
                } else {
                    if s.cmd & reg::CMD_RS == 0 {
                        s.sts |= reg::STS_HCH;
                    }
                    None
                }
            };
            if let Some((fl, n)) = frame {
                Uhci::frame(x, dma, usb, fl, n).await;
                let mut s = x.borrow_mut();
                s.frnum = (s.frnum + 1) & 0x7ff;
            }
            yield_now().await;
        }
    }

    async fn frame<D: Dma, U: UsbBackend>(x: &RefCell<Uhci>, dma: &mut D, usb: &mut U, fl: u32, n: u16) {
        let mut e = [0u8; 4];
        dma.read(u64::from(fl) + 4 * u64::from(n & 0x3ff), &mut e).await;
        let mut p = u32::from_le_bytes(e);
        for _ in 0..16 {
            if p & td::T != 0 {
                return;
            }
            if p & td::Q != 0 {
                let qh = u64::from(p & !0xf);
                let mut b = [0u8; 8];
                dma.read(qh, &mut b).await;
                let link = u32::from_le_bytes(b[0..4].try_into().unwrap());
                let elem = u32::from_le_bytes(b[4..8].try_into().unwrap());
                if elem & td::T == 0 {
                    let new = Uhci::queue(x, dma, usb, elem).await;
                    if new != elem {
                        dma.write(qh + 4, &new.to_le_bytes()).await;
                    }
                }
                p = link;
            } else {
                // a bare TD in the frame list (isochronous): executed once
                let mut b = [0u8; 16];
                dma.read(u64::from(p & !0xf), &mut b).await;
                p = u32::from_le_bytes(b[0..4].try_into().unwrap());
            }
        }
    }

    fn port_of(&self, addr: u8) -> Option<u8> {
        (0..2).find(|&i| self.ports[i] & reg::PORT_PE != 0 && self.port_addr[i] == addr).map(|i| i as u8 + 1)
    }

    /// Execute the TDs of a queue; returns the queue's new element link pointer.
    async fn queue<D: Dma, U: UsbBackend>(x: &RefCell<Uhci>, dma: &mut D, usb: &mut U, mut elem: u32) -> u32 {
        for _ in 0..16 {
            if elem & td::T != 0 || elem & td::Q != 0 {
                break;
            }
            let a = u64::from(elem & !0xf);
            let mut b = [0u8; 16];
            dma.read(a, &mut b).await;
            let (link, st, tok, buf) = (u32::from_le_bytes(b[0..4].try_into().unwrap()), u32::from_le_bytes(b[4..8].try_into().unwrap()), u32::from_le_bytes(b[8..12].try_into().unwrap()), u32::from_le_bytes(b[12..16].try_into().unwrap()));
            if st & td::ACTIVE == 0 {
                elem = link;
                continue;
            }
            let (pid, dev, ep, maxlen) = (tok & 0xff, ((tok >> 8) & 0x7f) as u8, ((tok >> 15) & 0xf) as u8, td::dec_len(tok >> 21));
            let Some(port) = x.borrow().port_of(dev) else {
                // no such device: a timeout
                Uhci::retire(x, dma, a, st, 0, td::CRC).await;
                elem = link;
                continue;
            };
            if pid == td::PID_SETUP {
                // gather the control transfer: SETUP, data TDs, status TD
                let mut chain = vec![(a, st, tok, buf, link)];
                let mut l = link;
                while l & (td::T | td::Q) == 0 && chain.len() < 40 {
                    let mut c = [0u8; 16];
                    dma.read(u64::from(l & !0xf), &mut c).await;
                    let t = (u32::from_le_bytes(c[0..4].try_into().unwrap()), u32::from_le_bytes(c[4..8].try_into().unwrap()), u32::from_le_bytes(c[8..12].try_into().unwrap()), u32::from_le_bytes(c[12..16].try_into().unwrap()));
                    chain.push((u64::from(l & !0xf), t.1, t.2, t.3, t.0));
                    l = t.0;
                }
                let mut s8 = [0u8; 8];
                dma.read(u64::from(buf), &mut s8).await;
                let dir_in = s8[0] & 0x80 != 0;
                let datas: Vec<_> = chain[1..chain.len().saturating_sub(1)].to_vec();
                let mut out = Vec::new();
                if !dir_in {
                    for d in &datas {
                        let n = td::dec_len(d.2 >> 21);
                        let mut v = vec![0u8; n];
                        dma.read(u64::from(d.3), &mut v).await;
                        out.extend(v);
                    }
                }
                let r = usb.control(port, dev, maxlen.max(8) as u16, s8, &out).await;
                let mut ok = false;
                let mut code = td::CRC;
                match &r {
                    Ok(data) => {
                        ok = true;
                        let mut off = 0usize;
                        if dir_in {
                            for d in &datas {
                                let n = td::dec_len(d.2 >> 21).min(data.len().saturating_sub(off));
                                if n > 0 {
                                    dma.write(u64::from(d.3), &data[off..off + n]).await;
                                }
                                off += n;
                            }
                        }
                        if s8[0] == 0 && s8[1] == 5 {
                            let mut s = x.borrow_mut();
                            let i = usize::from(port - 1);
                            s.port_addr[i] = s8[2];
                        }
                    }
                    Err(UsbErr::Stall) => code = td::STALLED,
                    Err(_) => code = td::CRC,
                }
                let mut off = 0usize;
                for (k, t) in chain.iter().enumerate() {
                    let n = td::dec_len(t.2 >> 21);
                    let act = if ok {
                        if t.2 & 0xff == td::PID_IN && k > 0 && k + 1 < chain.len() {
                            let got = r.as_ref().map_or(0, |d| d.len().saturating_sub(off)).min(n);
                            off += got;
                            got
                        } else if t.2 & 0xff == td::PID_SETUP { 8 } else { n }
                    } else {
                        0
                    };
                    Uhci::retire(x, dma, t.0, t.1, act, if ok { 0 } else if k == 0 { code } else { 0 }).await;
                }
                elem = if ok { chain.last().unwrap().4 } else { elem };
                if !ok {
                    break;
                }
                continue;
            }
            // one bulk / interrupt TD: a single transaction
            x.borrow_mut().retired += 0;
            let kind = if ep == 2 { Kind::Interrupt } else { Kind::Bulk };
            let eps = [(0x01, Kind::Bulk, 64, 0), (0x81, Kind::Bulk, 64, 0), (0x82, Kind::Interrupt, 8, 4)];
            usb.configure(port, &eps);
            if pid == td::PID_OUT {
                let mut v = vec![0u8; maxlen];
                if maxlen > 0 {
                    dma.read(u64::from(buf), &mut v).await;
                }
                match usb.out(port, dev, ep, kind, &v).await {
                    Ok(()) => Uhci::retire(x, dma, a, st, maxlen, 0).await,
                    Err(UsbErr::Nak) => {
                        // stays active: the NAK bit reports it
                        let mut w = [0u8; 4];
                        w.copy_from_slice(&(st | td::NAK).to_le_bytes());
                        dma.write(a + 4, &w).await;
                        break;
                    }
                    Err(UsbErr::Stall) => Uhci::retire(x, dma, a, st, 0, td::STALLED).await,
                    Err(_) => Uhci::retire(x, dma, a, st, 0, td::CRC).await,
                }
            } else {
                match usb.input(port, dev, ep, kind, maxlen).await {
                    Ok(d) => {
                        let n = d.len().min(maxlen);
                        if n > 0 {
                            dma.write(u64::from(buf), &d[..n]).await;
                        }
                        Uhci::retire(x, dma, a, st, n, 0).await;
                    }
                    Err(UsbErr::Nak) => {
                        let mut w = [0u8; 4];
                        w.copy_from_slice(&(st | td::NAK).to_le_bytes());
                        dma.write(a + 4, &w).await;
                        break;
                    }
                    Err(UsbErr::Stall) => Uhci::retire(x, dma, a, st, 0, td::STALLED).await,
                    Err(_) => Uhci::retire(x, dma, a, st, 0, td::CRC).await,
                }
            }
            elem = link;
        }
        elem
    }

    /// Write the TD's status back: Active cleared, actual length (length - 1, 0x7ff for none), error bits (3.2.2).
    async fn retire<D: Dma>(x: &RefCell<Uhci>, dma: &mut D, a: u64, st: u32, actlen: usize, err: u32) {
        let f = x.borrow().fault;
        let mut act = if actlen == 0 { 0x7ff } else { (actlen - 1) as u32 };
        let mut s = (st & !(td::ACTIVE | td::ERRORS | 0x7ff)) | err;
        if f == UhciModelFault::ActLenTooBig && err == 0 && actlen > 0 {
            act = 0x7fe;
        }
        s |= act;
        if f == UhciModelFault::StallKeepsActive && err == td::STALLED {
            s |= td::ACTIVE;
        }
        dma.write(a + 4, &s.to_le_bytes()).await;
        let mut c = x.borrow_mut();
        c.retired += 1;
        if st & td::IOC != 0 || err != 0 {
            c.sts |= if err != 0 { reg::STS_ERR } else { reg::STS_USBINT };
            c.irq += 1;
        }
    }
}

impl LegacyHc for Uhci {
    fn read(&mut self, off: u64, size: usize) -> u32 {
        let r = |o: u64| -> u32 {
            match o {
                reg::USBCMD => u32::from(self.cmd),
                reg::USBSTS => u32::from(self.sts),
                reg::USBINTR => u32::from(self.intr),
                reg::FRNUM => u32::from(self.frnum),
                reg::FLBASEADD => self.flbase,
                reg::SOFMOD => u32::from(self.sofmod),
                reg::PORTSC1 => u32::from(self.ports[0]),
                reg::PORTSC2 => u32::from(self.ports[1]),
                _ => 0,
            }
        };
        if size == 4 { r(off) | (r(off + 2) << 16) } else { r(off) }
    }

    fn write(&mut self, off: u64, size: usize, v: u32) {
        if size == 4 && off != reg::FLBASEADD {
            self.write(off, 2, v & 0xffff);
            self.write(off + 2, 2, v >> 16);
            return;
        }
        match off {
            reg::USBCMD => {
                if v as u16 & reg::CMD_GRESET != 0 || v as u16 & reg::CMD_HCRESET != 0 {
                    self.reset();
                } else {
                    self.cmd = v as u16 & (reg::CMD_RS | reg::CMD_CF | reg::CMD_MAXP | 0x38);
                }
            }
            reg::USBSTS => self.sts &= !(v as u16 & 0x1f),
            reg::USBINTR => self.intr = v as u16 & 0xf,
            reg::FRNUM => {
                // writes are ignored unless the HC is halted (2.1.4)
                if self.sts & reg::STS_HCH != 0 {
                    self.frnum = v as u16 & 0x7ff;
                }
            }
            reg::FLBASEADD => self.flbase = v & !0xfff,
            reg::SOFMOD => self.sofmod = v as u8 & 0x7f,
            reg::PORTSC1 | reg::PORTSC2 => {
                let i = ((off - reg::PORTSC1) / 2) as usize;
                let p = &mut self.ports[i];
                let w = v as u16;
                *p &= !(w & reg::PORT_RW1C);
                if w & reg::PORT_PR != 0 && *p & reg::PORT_PR == 0 {
                    self.pr_since[i] = self.now.max(1);
                }
                *p = (*p & !(reg::PORT_PR | reg::PORT_PE)) | (w & reg::PORT_PR) | if self.pr_since[i] != 0 && w & reg::PORT_PR != 0 { 0 } else { w & reg::PORT_PE };
                if w & reg::PORT_PE != 0 && w & reg::PORT_PR == 0 && *p & reg::PORT_CCS != 0 {
                    *p |= reg::PORT_PE;
                }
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

/// Driver defects: each breaks exactly the named rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UhciFault {
    #[default]
    None,
    /// UHCI-R1: FLBASEADD not 4 KB aligned.
    FlbaseMisaligned,
    /// UHCI-R2: Run/Stop set before FLBASEADD is written.
    RunBeforeFlbase,
    /// UHCI-R3: FRNUM written while the controller runs.
    FrnumWhileRunning,
    /// UHCI-P1: the port reset is released too early.
    ShortPortReset,
    /// UHCI-P2: PORTSC written with a change bit that was not read as set.
    PortscClearsUnseen,
    /// UHCI-T1: a TD at an address that is not 16-byte aligned.
    TdMisaligned,
    /// UHCI-T2: a TD whose MaxLen is above 1279 and not the null length.
    MaxLenIllegal,
    /// UHCI-T3: a SETUP TD with data toggle 1.
    SetupToggle1,
    /// UHCI-T4: two consecutive TDs of an endpoint with the same data toggle.
    ToggleNoFlip,
    /// UHCI-T5: a TD queued with a stale error bit in its status.
    StaleStatus,
    /// UHCI-T6: a TD with a PID that is not IN, OUT or SETUP.
    BadPid,
    /// UHCI-Q1: a queue head at an address that is not 16-byte aligned.
    QhMisaligned,
}

impl UhciFault {
    /// The driver defect named `s` (its variant name; "" and `None` are no defect).
    pub fn parse(s: &str) -> Option<UhciFault> {
        parse_fault(UhciFault::ALL, UhciFault::None, s)
    }
    pub const ALL: &'static [UhciFault] = &[
        UhciFault::FlbaseMisaligned, UhciFault::RunBeforeFlbase, UhciFault::FrnumWhileRunning, UhciFault::ShortPortReset, UhciFault::PortscClearsUnseen,
        UhciFault::TdMisaligned, UhciFault::MaxLenIllegal, UhciFault::SetupToggle1, UhciFault::ToggleNoFlip, UhciFault::StaleStatus, UhciFault::BadPid,
        UhciFault::QhMisaligned,
    ];
}

type Res<T> = Result<T, String>;

pub struct UhciDriver<H: HostIf> {
    pub h: H,
    pub fault: UhciFault,
    next: u64,
    qh: u64,
    toggles: HashMap<(u8, u8, bool), bool>,
    fired: bool,
    /// Clocks the driver holds a port reset (the minimum is `PR_MIN`).
    pub pr_hold: u64,
    /// MaxLen of the stray TD the `MaxLenIllegal` fault queues (a boundary probe: 0x4FF is legal).
    pub maxlen_probe: Option<u32>,
}

/// Minimum port reset time in controller clocks (the specification's 50 ms scaled to the model's frame of 200 clocks; defined here).
pub const PR_MIN: u64 = 400;

impl<H: HostIf> UhciDriver<H> {
    pub fn new(h: H, base: u64) -> Self {
        UhciDriver { h, fault: UhciFault::None, next: base, qh: 0, toggles: HashMap::new(), fired: false, pr_hold: PR_MIN + 100, maxlen_probe: None }
    }

    fn fire(&mut self, f: UhciFault) -> bool {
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

    async fn wait_for(&mut self, what: &str, off: u64, mask: u16, want: u16) -> Res<()> {
        for _ in 0..2000 {
            if self.h.r16(off).await? & mask == want {
                return Ok(());
            }
            self.h.wait(20).await;
        }
        Err(format!("timeout waiting for {what}"))
    }

    /// Reset and start the controller with a frame list that points every frame at one queue head (2.1, 3.1, 3.3).
    pub async fn init(&mut self) -> Res<()> {
        self.h.w16(reg::USBCMD, reg::CMD_GRESET).await?;
        self.h.wait(50).await;
        self.h.w16(reg::USBCMD, 0).await?;
        self.h.w16(reg::USBCMD, reg::CMD_HCRESET).await?;
        self.wait_for("HCRESET", reg::USBCMD, reg::CMD_HCRESET, 0).await?;
        if self.fire(UhciFault::RunBeforeFlbase) {
            self.h.w16(reg::USBCMD, reg::CMD_RS).await?;
            self.h.w16(reg::USBCMD, 0).await?;
            self.wait_for("HCH", reg::USBSTS, reg::STS_HCH, reg::STS_HCH).await?;
        }
        let fl = self.alloc(4096, 4096);
        self.qh = self.alloc(16, 16);
        if self.fire(UhciFault::QhMisaligned) {
            let a = self.alloc(32, 16) + 8;
            self.h.mwrite(a, &[td::T as u8, 0, 0, 0, td::T as u8, 0, 0, 0]);
        }
        self.h.mwrite(self.qh, &[td::T as u8, 0, 0, 0, td::T as u8, 0, 0, 0]);
        let entry = (self.qh as u32 & !0xf) | td::Q;
        let mut list = Vec::with_capacity(4096);
        for _ in 0..1024 {
            list.extend_from_slice(&entry.to_le_bytes());
        }
        self.h.mwrite(fl, &list);
        let mut base = fl as u32;
        if self.fire(UhciFault::FlbaseMisaligned) {
            base |= 0x400;
        }
        self.h.w32(reg::FLBASEADD, base).await?;
        if base != fl as u32 {
            self.h.w32(reg::FLBASEADD, fl as u32).await?;
        }
        self.h.w16(reg::FRNUM, 0).await?;
        self.h.w16(reg::USBINTR, 0xf).await?;
        self.h.w16(reg::USBCMD, reg::CMD_RS | reg::CMD_CF | reg::CMD_MAXP).await?;
        self.wait_for("HCH clear", reg::USBSTS, reg::STS_HCH, 0).await?;
        if self.fire(UhciFault::FrnumWhileRunning) {
            self.h.w16(reg::FRNUM, 5).await?;
        }
        Ok(())
    }

    pub async fn reset_port(&mut self, port: u8) -> Res<()> {
        let off = reg::PORTSC1 + 2 * u64::from(port - 1);
        for _ in 0..200 {
            if self.h.r16(off).await? & reg::PORT_CCS != 0 {
                break;
            }
            self.h.wait(20).await;
        }
        let v = self.h.r16(off).await?;
        if v & reg::PORT_CCS == 0 {
            return Err(format!("nothing on port {port}"));
        }
        let mut w = reg::PORT_PR;
        if self.fire(UhciFault::PortscClearsUnseen) {
            w |= reg::PORT_PEC;
        }
        self.h.w16(off, w).await?;
        let hold = if self.fire(UhciFault::ShortPortReset) { 10 } else { self.pr_hold };
        self.h.wait(hold).await;
        self.h.w16(off, 0).await?;
        // wait for the reset to finish, then enable the port and clear the change bits (the status bits are write-1-to-clear)
        self.h.wait(60).await;
        let v = self.h.r16(off).await?;
        self.h.w16(off, reg::PORT_PE | (v & reg::PORT_RW1C)).await?;
        self.h.wait(20).await;
        let v = self.h.r16(off).await?;
        if v & reg::PORT_PE == 0 {
            return Err(format!("port {port} not enabled after reset (PORTSC {v:#x})"));
        }
        Ok(())
    }

    fn toggle(&mut self, dev: u8, ep: u8, is_in: bool) -> bool {
        let t = self.toggles.entry((dev, ep, is_in)).or_insert(false);
        let v = *t;
        *t = !*t;
        v
    }

    async fn run_chain(&mut self, tds: Vec<[u8; 16]>, bufs_after: &[(u64, usize)]) -> Res<(Vec<u32>, Vec<Vec<u8>>)> {
        let n = tds.len();
        let mut addrs = Vec::new();
        for _ in 0..n {
            addrs.push(self.alloc(16, 16));
        }
        let sorry = |_: ()| ();
        sorry(());
        for (i, mut t) in tds.into_iter().enumerate() {
            let link = if i + 1 < n { (addrs[i + 1] as u32 & !0xf) | td::VF } else { td::T };
            t[0..4].copy_from_slice(&link.to_le_bytes());
            self.h.mwrite(addrs[i], &t);
        }
        // link the chain into the queue head's element pointer
        self.h.mwrite(self.qh + 4, &(addrs[0] as u32 & !0xf).to_le_bytes());
        let mut statuses = vec![0u32; n];
        for _ in 0..4000 {
            self.h.wait(20).await;
            let mut done = true;
            for i in 0..n {
                let b = self.h.mread(addrs[i] + 4, 4);
                statuses[i] = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if statuses[i] & td::ACTIVE != 0 {
                    done = false;
                }
            }
            if done {
                break;
            }
        }
        if statuses.iter().any(|s| s & td::ACTIVE != 0) {
            self.h.mwrite(self.qh + 4, &td::T.to_le_bytes());
            return Err(format!("a TD stayed active (statuses {statuses:x?}, TDs at {addrs:x?})"));
        }
        // the controller writes the queue head's element pointer back after it has retired the TDs, also after a stalled or failed one (UHCI 1.1
        // 3.3.2: the queue element link pointer is updated by the hardware): the driver must not link the next chain before that update, or
        // the stale write undoes the link
        for _ in 0..4000 {
            let q = self.h.mread(self.qh + 4, 4);
            if u32::from_le_bytes([q[0], q[1], q[2], q[3]]) & !0xf != addrs[0] as u32 & !0xf {
                break;
            }
            self.h.wait(20).await;
        }
        let datas = bufs_after.iter().map(|&(a, l)| self.h.mread(a, l)).collect();
        Ok((statuses, datas))
    }

    /// A control transfer on endpoint 0 of device `dev` (3.4.2): SETUP, data TDs of at most `mps` bytes, status TD.
    pub async fn control(&mut self, dev: u8, mps: usize, setup: [u8; 8], dir_in: bool, len: usize, out: &[u8]) -> Res<Vec<u8>> {
        let sb = self.alloc(8, 16);
        self.h.mwrite(sb, &setup);
        let db = self.alloc(len.max(1), 16);
        if !dir_in {
            self.h.mwrite(db, out);
        }
        let mut tds = Vec::new();
        let setup_d = self.fault == UhciFault::SetupToggle1 && !self.fired;
        if setup_d {
            self.fired = true;
        }
        tds.push(td::bytes(0, td::ACTIVE | (3 << 27), td::token(td::PID_SETUP, dev, 0, setup_d, td::enc_len(8)), sb as u32));
        self.toggles.insert((dev, 0, false), false);
        self.toggles.insert((dev, 0, true), false);
        let mut off = 0;
        let mut first = true;
        let mut dbuf = Vec::new();
        while off < len {
            let n = (len - off).min(mps);
            let d = if first { true } else { self.toggle(dev, 0, dir_in) };
            if first {
                first = false;
                self.toggles.insert((dev, 0, dir_in), false); // the next data TD flips from DATA1
            }
            let mut d = d;
            if self.fault == UhciFault::ToggleNoFlip && !first && off > 0 && !self.fired {
                self.fired = true;
                d = !d;
            }
            let pid = if dir_in { td::PID_IN } else { td::PID_OUT };
            tds.push(td::bytes(0, td::ACTIVE | (3 << 27) | td::SPD, td::token(pid, dev, 0, d, td::enc_len(n)), (db + off as u64) as u32));
            dbuf.push((db + off as u64, n));
            off += n;
        }
        let st_pid = if dir_in && len > 0 { td::PID_OUT } else { td::PID_IN };
        tds.push(td::bytes(0, td::ACTIVE | (3 << 27) | td::IOC, td::token(st_pid, dev, 0, true, td::NULL_LEN), 0));
        if let Some(t) = tds.get_mut(0) {
            if self.fault == UhciFault::StaleStatus && !self.fired {
                self.fired = true;
                let st = u32::from_le_bytes(t[4..8].try_into().unwrap()) | td::CRC;
                t[4..8].copy_from_slice(&st.to_le_bytes());
            }
        }
        let (st, _) = self.run_chain(tds, &[]).await?;
        if let Some(s) = st.iter().find(|s| *s & td::ERRORS != 0) {
            return Err(format!("control transfer failed: TD status {s:#x}"));
        }
        let mut got = Vec::new();
        if dir_in {
            for (i, &(a, n)) in dbuf.iter().enumerate() {
                let act = td::dec_len((st[i + 1] & 0x7ff) as u32).min(n);
                got.extend(self.h.mread(a, act));
            }
        }
        Ok(got)
    }

    /// One bulk / interrupt TD (at most the endpoint's max packet size).
    pub async fn bulk(&mut self, dev: u8, ep: u8, dir_in: bool, data: &[u8], len: usize) -> Res<Vec<u8>> {
        let b = self.alloc(len.max(data.len()).max(1), 16);
        if !dir_in {
            self.h.mwrite(b, data);
        }
        let mut d = self.toggle(dev, ep, dir_in);
        if self.fault == UhciFault::ToggleNoFlip && !self.fired {
            // the same toggle twice in a row
            self.fired = true;
            d = !d;
            self.toggles.insert((dev, ep, dir_in), !d);
        }
        let mut pid = if dir_in { td::PID_IN } else { td::PID_OUT };
        let mut ml = if dir_in { td::enc_len(len) } else { td::enc_len(data.len()) };
        if self.fire(UhciFault::BadPid) {
            // a stray TD with a PID that is none of IN / OUT / SETUP
            let a = self.alloc(16, 16);
            self.h.mwrite(a, &td::bytes(td::T, 0, td::token(0x5a, 99, 9, false, td::enc_len(8)), b as u32));
        }
        if self.fire(UhciFault::MaxLenIllegal) {
            let a = self.alloc(16, 16);
            self.h.mwrite(a, &td::bytes(td::T, 0, td::token(td::PID_OUT, 99, 9, false, self.maxlen_probe.unwrap_or(0x500)), b as u32));
        }
        if self.fire(UhciFault::TdMisaligned) {
            let a = self.alloc(32, 16) + 8;
            self.h.mwrite(a, &td::bytes(td::T, 0, td::token(td::PID_OUT, 99, 9, false, td::enc_len(8)), b as u32));
        }
        let _ = (&mut pid, &mut ml);
        let t = td::bytes(0, td::ACTIVE | (3 << 27) | td::IOC | td::SPD, td::token(pid, dev, ep, d, ml), b as u32);
        let (st, _) = self.run_chain(vec![t], &[]).await?;
        if st[0] & td::ERRORS != 0 {
            return Err(format!("bulk TD failed: status {:#x}", st[0]));
        }
        if dir_in {
            let n = td::dec_len(st[0] & 0x7ff).min(len);
            Ok(self.h.mread(b, n))
        } else {
            Ok(Vec::new())
        }
    }

    /// Enumerate the device on `port`, run a control write / read and a bulk loopback, an interrupt IN and a halted-endpoint recovery.
    pub async fn session(&mut self, port: u8) -> Res<()> {
        self.session_seeded(port, 0).await.map(|_| ())
    }

    /// The session with a seed (0 = the fixed session of the unit tests): the bulk loopback length and pattern follow the seed.
    pub async fn session_seeded(&mut self, port: u8, seed: u64) -> Res<Counts> {
        let mut c = Counts::default();
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let (n, mul) = if seed == 0 { (40usize, 9u8) } else { (1 + (rnd(&mut s) % 64) as usize, (rnd(&mut s) % 251) as u8 | 1) };
        self.init().await?;
        self.reset_port(port).await?;
        let d8 = self.control(0, 8, [0x80, 6, 0, 1, 0, 0, 8, 0], true, 8, &[]).await?;
        if d8.len() < 8 || d8[1] != 1 {
            return Err(format!("bad device descriptor {d8:02x?}"));
        }
        self.control(0, 8, [0, 5, 7, 0, 0, 0, 0, 0], false, 0, &[]).await?;
        let dev = self.control(7, 8, [0x80, 6, 0, 1, 0, 0, 18, 0], true, 18, &[]).await?;
        if dev.len() != 18 {
            return Err("short device descriptor".into());
        }
        self.control(7, 8, [0, 9, 1, 0, 0, 0, 0, 0], false, 0, &[]).await?;
        c.control += 4;
        let data: Vec<u8> = (0..n).map(|i| (i as u8).wrapping_mul(mul)).collect();
        self.bulk(7, 1, false, &data, 0).await?;
        c.bulk_out += n as u64;
        let back = self.bulk(7, 1, true, &[], 64).await?;
        if back != data {
            return Err(format!("bulk loopback differs: {back:02x?}"));
        }
        c.bulk_in += back.len() as u64;
        let i = self.bulk(7, 2, true, &[], 8).await?;
        if i.len() != 8 {
            return Err("interrupt IN length".into());
        }
        c.interrupt += 1;
        // a halted endpoint answers STALL: the TD retires with Stalled (4.1.5); CLEAR_FEATURE(ENDPOINT_HALT) recovers it
        self.control(7, 8, [0x02, 3, 0, 0, 1, 0, 0, 0], false, 0, &[]).await?;
        match self.bulk(7, 1, false, &data, 0).await {
            Err(e) if e.contains("status") => {}
            other => return Err(format!("a halted endpoint did not stall: {other:?}")),
        }
        c.stalls += 1;
        self.control(7, 8, [0x02, 1, 0, 0, 1, 0, 0, 0], false, 0, &[]).await?;
        c.control += 2;
        c.recoveries += 1;
        Ok(c)
    }
}

// =====================================================================================================================
// rule checker
// =====================================================================================================================

rule_enum! {
    /// A UHCI rule seen from the driver. `R`: registers; `P`: ports; `T`: transfer descriptors; `Q`: queue heads; `V`: controller behaviour.
    pub enum UhciRule {
        FlbaseAlign => ("UHCI-R1", "UHCI 1.1 2.1.5 (FLBASEADD)", "the Frame List Base Address is 4 KB aligned (bits 11:0 are zero)"),
        RunBeforeFlbase => ("UHCI-R2", "UHCI 1.1 2.1.1 (USBCMD Run/Stop), 2.1.5", "Run/Stop is set only after FLBASEADD has been programmed"),
        FrnumWhileRunning => ("UHCI-R3", "UHCI 1.1 2.1.4 (FRNUM)", "FRNUM is written only while the controller is halted (Run/Stop = 0): a write while it runs is ignored"),
        PortReset => ("UHCI-P1", "UHCI 1.1 2.1.7 (PORTSC, Port Reset); USB 2.0 7.1.7.5", "the port reset is held at least the minimum reset time (defined here: 400 controller clocks, the specification's 50 ms scaled to the model's 200-clock frame)"),
        PortscChange => ("UHCI-P2", "UHCI 1.1 2.1.7 (CSC, PEC are write-1-to-clear)", "a PORTSC write sets a status change bit only when the last read showed it set"),
        TdAlign => ("UHCI-T1", "UHCI 1.1 3.2, 3.2.1 (TD link pointer bits 31:4)", "a transfer descriptor is 16-byte aligned"),
        TdMaxLen => ("UHCI-T2", "UHCI 1.1 3.2.3 (TD token, MaxLen)", "MaxLen is the length minus one, at most 0x4FF (1280 bytes), or 0x7FF for a null data packet"),
        SetupToggle => ("UHCI-T3", "UHCI 1.1 3.2.3 (D), USB 2.0 8.5.3", "a SETUP TD has data toggle 0 and MaxLen 7 (8 bytes)"),
        ToggleFlip => ("UHCI-T4", "UHCI 1.1 3.2.3 (D), USB 2.0 8.6", "successive TDs of an endpoint alternate the data toggle"),
        StaleStatus => ("UHCI-T5", "UHCI 1.1 3.2.2 (TD control and status)", "a TD is queued with every status bit but Active clear: no stale error bits or actual length"),
        TdPid => ("UHCI-T6", "UHCI 1.1 3.2.3 (PID)", "the PID of a TD is IN (69h), OUT (E1h) or SETUP (2Dh)"),
        QhAlign => ("UHCI-Q1", "UHCI 1.1 3.3.1 (QH link pointer bits 31:4)", "a queue head is 16-byte aligned"),
        ActLen => ("UHCI-V1", "UHCI 1.1 3.2.2 (ActLen)", "a retired TD's actual length (ActLen, length minus one) is at most the MaxLen of its token"),
        StallActive => ("UHCI-V2", "UHCI 1.1 3.2.2 (Stalled), 4.1.5", "a TD that reports Stalled has Active cleared"),
    }
}

impl UhciRule {
    pub fn of_driver_fault(f: UhciFault) -> Option<UhciRule> {
        Some(match f {
            UhciFault::None => return None,
            UhciFault::FlbaseMisaligned => UhciRule::FlbaseAlign,
            UhciFault::RunBeforeFlbase => UhciRule::RunBeforeFlbase,
            UhciFault::FrnumWhileRunning => UhciRule::FrnumWhileRunning,
            UhciFault::ShortPortReset => UhciRule::PortReset,
            UhciFault::PortscClearsUnseen => UhciRule::PortscChange,
            UhciFault::TdMisaligned => UhciRule::TdAlign,
            UhciFault::MaxLenIllegal => UhciRule::TdMaxLen,
            UhciFault::SetupToggle1 => UhciRule::SetupToggle,
            UhciFault::ToggleNoFlip => UhciRule::ToggleFlip,
            UhciFault::StaleStatus => UhciRule::StaleStatus,
            UhciFault::BadPid => UhciRule::TdPid,
            UhciFault::QhMisaligned => UhciRule::QhAlign,
        })
    }
    pub fn of_model_fault(f: UhciModelFault) -> Option<UhciRule> {
        match f {
            UhciModelFault::None => None,
            UhciModelFault::ActLenTooBig => Some(UhciRule::ActLen),
            UhciModelFault::StallKeepsActive => Some(UhciRule::StallActive),
        }
    }
}

#[derive(Default)]
pub struct UhciChecker {
    pub viol: Vec<Violation<UhciRule>>,
    t: Ps,
    run: bool,
    flbase_set: bool,
    last_port: [u16; 2],
    pr_start: [Option<Ps>; 2],
    toggles: HashMap<(u8, u8, bool), bool>,
    tds: HashMap<u64, u32>,
}

impl UhciChecker {
    pub fn new() -> UhciChecker {
        UhciChecker::default()
    }
    pub fn rules(&self) -> Vec<UhciRule> {
        let mut v: Vec<UhciRule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
    fn v(&mut self, r: UhciRule, msg: String) {
        if crate::xhci::checker::rule_off_id(r.id()) {
            return;
        }
        self.viol.push(Violation { rule: r, t: self.t, msg });
    }
}

impl Observer for UhciChecker {
    fn set_time(&mut self, t: u64) {
        self.t = t;
    }
    fn rd(&mut self, off: u64, size: usize, v: u32) {
        if size == 2 && (reg::PORTSC1..=reg::PORTSC2).contains(&off) {
            self.last_port[((off - reg::PORTSC1) / 2) as usize] = v as u16;
        }
    }
    fn wr(&mut self, off: u64, size: usize, v: u32) {
        match off {
            reg::USBCMD => {
                let rs = v as u16 & reg::CMD_RS != 0;
                if rs && !self.run && !self.flbase_set {
                    self.v(UhciRule::RunBeforeFlbase, "Run/Stop set before FLBASEADD was written".into());
                }
                self.run = rs;
            }
            reg::FLBASEADD if size == 4 => {
                if v & 0xfff != 0 {
                    self.v(UhciRule::FlbaseAlign, format!("FLBASEADD {v:#x} is not 4 KB aligned"));
                } else {
                    self.flbase_set = true;
                }
            }
            reg::FRNUM if self.run => self.v(UhciRule::FrnumWhileRunning, format!("FRNUM written ({v:#x}) while the controller runs")),
            reg::PORTSC1 | reg::PORTSC2 => {
                let i = ((off - reg::PORTSC1) / 2) as usize;
                let w = v as u16;
                let bad = w & reg::PORT_RW1C & !self.last_port[i];
                if bad != 0 {
                    self.v(UhciRule::PortscChange, format!("PORTSC{} write {w:#x} sets change bits {bad:#x} not seen set", i + 1));
                }
                if w & reg::PORT_PR != 0 {
                    self.pr_start[i] = Some(self.t);
                } else if let Some(t0) = self.pr_start[i].take() {
                    let clocks = (self.t - t0) / 4000;
                    if (clocks as i64) < crate::xhci::checker::lim("uhci_pr_min", super::uhci::PR_MIN as i64) {
                        self.v(UhciRule::PortReset, format!("port reset held {clocks} clocks (minimum {})", PR_MIN));
                    }
                }
            }
            _ => {}
        }
    }
    fn mem_wr(&mut self, addr: u64, d: &[u8]) {
        if d.iter().all(|&b| b == 0) {
            return; // a freshly allocated, zeroed block
        }
        match d.len() {
            16 => {
                if addr & 0xf != 0 {
                    self.v(UhciRule::TdAlign, format!("TD at {addr:#x} is not 16-byte aligned"));
                }
                let st = u32::from_le_bytes(d[4..8].try_into().unwrap());
                let tok = u32::from_le_bytes(d[8..12].try_into().unwrap());
                let pid = tok & 0xff;
                let (dev, ep, dbit, ml) = (((tok >> 8) & 0x7f) as u8, ((tok >> 15) & 0xf) as u8, tok >> 19 & 1 != 0, tok >> 21);
                if !matches!(pid, 0x69 | 0xe1 | 0x2d) {
                    self.v(UhciRule::TdPid, format!("TD PID {pid:#x}"));
                    return;
                }
                if ml != td::NULL_LEN && ml > crate::xhci::checker::lim("uhci_maxlen", 0x4ff) as u32 {
                    self.v(UhciRule::TdMaxLen, format!("TD MaxLen {ml:#x}"));
                }
                if st & td::ACTIVE != 0 && st & (td::ERRORS | 0x7ff) != 0 {
                    self.v(UhciRule::StaleStatus, format!("TD queued with status {st:#x}"));
                }
                if addr & 0xf != 0 {
                    return;
                }
                let is_in = pid == 0x69;
                if pid == 0x2d {
                    if dbit || ml != 7 {
                        self.v(UhciRule::SetupToggle, format!("SETUP TD: D {} MaxLen {ml}", u8::from(dbit)));
                    }
                    self.toggles.insert((dev, ep, false), false);
                    self.toggles.insert((dev, ep, true), false);
                } else if ep == 0 && ml == td::NULL_LEN {
                    // the status stage always uses DATA1
                } else if ep == 0 && !self.toggles.contains_key(&(dev, ep, is_in)) {
                    // first data TD of a stage: DATA1
                    self.toggles.insert((dev, ep, is_in), true);
                } else {
                    let last = self.toggles.get(&(dev, ep, is_in)).copied();
                    if last.is_some_and(|l| l == dbit) {
                        self.v(UhciRule::ToggleFlip, format!("TD for device {dev} endpoint {ep}: data toggle {} repeats", u8::from(dbit)));
                    }
                    self.toggles.insert((dev, ep, is_in), dbit);
                }
                self.tds.insert(addr, tok);
            }
            8 => {
                if addr & 0xf != 0 {
                    self.v(UhciRule::QhAlign, format!("QH at {addr:#x} is not 16-byte aligned"));
                }
            }
            _ => {}
        }
    }
    fn mem_rd(&mut self, addr: u64, d: &[u8]) {
        if d.len() == 4 {
            if let Some(&tok) = self.tds.get(&(addr - 4)) {
                let st = u32::from_le_bytes(d[0..4].try_into().unwrap());
                if st & td::ACTIVE == 0 {
                    let act = st & 0x7ff;
                    let ml = tok >> 21;
                    if act != td::NULL_LEN && ml != td::NULL_LEN && act > ml {
                        self.v(UhciRule::ActLen, format!("TD at {:#x}: ActLen {act:#x} > MaxLen {ml:#x}", addr - 4));
                    }
                }
                if st & td::STALLED != 0 && st & td::ACTIVE != 0 {
                    self.v(UhciRule::StallActive, format!("TD at {:#x} is Stalled but still Active", addr - 4));
                }
            }
        }
    }
}

pub type UhciSim = LegacySim<Uhci>;

/// A controller model with the given devices on its two root ports.
pub fn sim(plugs: &[(u8, Plug)], fault: UhciModelFault) -> UhciSim {
    let mut m = Uhci::new();
    m.fault = fault;
    LegacySim::new(m, 2, plugs, |x, mut dma, mut hub| {
        Box::pin(async move {
            Uhci::run(&x, &mut dma, &mut hub).await;
        })
    })
}

/// Run the driver's session against a model with a full-speed device on port 1; returns the rules raised and the session result.
/// The seeded session (`session_seeded`) with devices on both root ports, the driver on `port`: rules raised, the result and the counters.
pub fn run_session_seeded(df: UhciFault, mf: UhciModelFault, seed: u64, port: u8) -> (Vec<UhciRule>, Result<Counts, String>) {
    let chk = Rc::new(RefCell::new(UhciChecker::new()));
    let mut d = UhciDriver::new(Observed::new(sim(&[(1, Plug::Fs), (2, Plug::Fs)], mf), chk.clone()), 0x10_0000);
    d.fault = df;
    let r = crate::mem::block_on(d.session_seeded(port, seed));
    let rules = chk.borrow().rules();
    (rules, r)
}

pub fn run_session(df: UhciFault, mf: UhciModelFault) -> (Vec<UhciRule>, Result<(), String>) {
    let chk = Rc::new(RefCell::new(UhciChecker::new()));
    let mut d = UhciDriver::new(Observed::new(sim(&[(1, Plug::Fs)], mf), chk.clone()), 0x10_0000);
    d.fault = df;
    let r = crate::mem::block_on(d.session(1));
    let rules = chk.borrow().rules();
    (rules, r)
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn td_codec() {
        assert_eq!(td::enc_len(8), 7);
        assert_eq!(td::dec_len(7), 8);
        assert_eq!(td::dec_len(td::NULL_LEN), 0);
        let b = td::bytes(5, 6, td::token(td::PID_IN, 3, 2, true, 7), 9);
        assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()) & 0xff, 0x69);
    }
}
