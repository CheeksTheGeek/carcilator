// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OHCI (OpenHCI, Open Host Controller Interface Specification for USB, Release 1.0a): operational registers, HCCA / endpoint
//! descriptor / general transfer descriptor codecs, a behavioural controller (control, bulk and interrupt lists, done queue,
//! root hub), a driver and the driver-visible rule checker (`OHCI-*`). Sections cited are those of release 1.0a.

use crate::legacy::{Counts, LegacyHc, LegacySim, Observed, Observer, parse_fault, rnd};
use crate::mem::{Dma, HostIf, yield_now};
use crate::xhci::backend::{Kind, Plug, UsbBackend, UsbErr};
use crate::{Ps, Violation};
use periph::rule_enum;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

pub mod reg {
    pub const REVISION: u64 = 0x00;
    pub const CONTROL: u64 = 0x04;
    pub const CMDSTATUS: u64 = 0x08;
    pub const INTSTATUS: u64 = 0x0c;
    pub const INTENABLE: u64 = 0x10;
    pub const INTDISABLE: u64 = 0x14;
    pub const HCCA: u64 = 0x18;
    pub const PERIODCURED: u64 = 0x1c;
    pub const CTRLHEAD: u64 = 0x20;
    pub const CTRLCUR: u64 = 0x24;
    pub const BULKHEAD: u64 = 0x28;
    pub const BULKCUR: u64 = 0x2c;
    pub const DONEHEAD: u64 = 0x30;
    pub const FMINTERVAL: u64 = 0x34;
    pub const FMREMAINING: u64 = 0x38;
    pub const FMNUMBER: u64 = 0x3c;
    pub const PERIODICSTART: u64 = 0x40;
    pub const LSTHRESHOLD: u64 = 0x44;
    pub const RHDESCA: u64 = 0x48;
    pub const RHDESCB: u64 = 0x4c;
    pub const RHSTATUS: u64 = 0x50;
    pub const RHPORT1: u64 = 0x54;
    // HcControl
    pub const C_PLE: u32 = 1 << 2;
    pub const C_CLE: u32 = 1 << 4;
    pub const C_BLE: u32 = 1 << 5;
    pub const C_HCFS_SHIFT: u32 = 6;
    pub const HCFS_RESET: u32 = 0;
    pub const HCFS_OPERATIONAL: u32 = 2;
    // HcCommandStatus
    pub const S_HCR: u32 = 1;
    pub const S_CLF: u32 = 2;
    pub const S_BLF: u32 = 4;
    // interrupts
    pub const I_WDH: u32 = 1 << 1;
    pub const I_SF: u32 = 1 << 2;
    pub const I_RHSC: u32 = 1 << 6;
    pub const I_MIE: u32 = 1 << 31;
    // root hub port status
    pub const P_CCS: u32 = 1;
    pub const P_PES: u32 = 2;
    pub const P_PRS: u32 = 1 << 4;
    pub const P_PPS: u32 = 1 << 8;
    pub const P_CSC: u32 = 1 << 16;
    pub const P_PESC: u32 = 1 << 17;
    pub const P_PRSC: u32 = 1 << 20;
    pub const P_RW1C: u32 = 0x001f_0000;
    pub const FI_DEFAULT: u32 = 0x2edf;
    pub const MAX_OVERHEAD: u32 = 210;
    /// FSLargestDataPacket for a frame interval (5.1.1.4).
    pub fn fsmps(fi: u32) -> u32 {
        ((fi - MAX_OVERHEAD) * 6) / 7
    }
}

/// Completion codes (4.3.3).
pub mod cc {
    pub const NO_ERROR: u32 = 0;
    pub const STALL: u32 = 4;
    pub const DEVICE_NOT_RESPONDING: u32 = 5;
    pub const DATA_UNDERRUN: u32 = 9;
    pub const NOT_ACCESSED: u32 = 0xe;
}

/// Endpoint Descriptor (4.2.1): 16 bytes.
pub fn ed(fa: u8, en: u8, dir: u8, skip: bool, mps: u16, tail: u32, head: u32, next: u32) -> [u8; 16] {
    let d0 = u32::from(fa) | (u32::from(en) << 7) | (u32::from(dir) << 11) | (u32::from(skip) << 14) | (u32::from(mps) << 16);
    let mut b = [0u8; 16];
    b[0..4].copy_from_slice(&d0.to_le_bytes());
    b[4..8].copy_from_slice(&tail.to_le_bytes());
    b[8..12].copy_from_slice(&head.to_le_bytes());
    b[12..16].copy_from_slice(&next.to_le_bytes());
    b
}

/// General Transfer Descriptor (4.3.1): `dp` 0 SETUP, 1 OUT, 2 IN; `toggle`: None = from the ED, Some(b) = this TD's DATA0 / DATA1.
pub fn gtd(dp: u32, toggle: Option<bool>, round: bool, cbp: u32, next: u32, be: u32) -> [u8; 16] {
    let t = match toggle {
        None => 0,
        Some(false) => 2,
        Some(true) => 3,
    };
    let d0 = (u32::from(round) << 18) | (dp << 19) | (7 << 21) | (t << 24) | (cc::NOT_ACCESSED << 28);
    let mut b = [0u8; 16];
    b[0..4].copy_from_slice(&d0.to_le_bytes());
    b[4..8].copy_from_slice(&cbp.to_le_bytes());
    b[8..12].copy_from_slice(&next.to_le_bytes());
    b[12..16].copy_from_slice(&be.to_le_bytes());
    b
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OhciModelFault {
    #[default]
    None,
    /// HccaFrameNumber lags HcFmNumber by two frames (OHCI-V1).
    FrameNumberStale,
    /// HccaFrameNumber lags HcFmNumber by one frame: legal (4.4.2.2: the frame number is written at the start of the frame).
    FrameNumberLagsOne,
    /// A retired TD keeps the Not Accessed completion code (OHCI-V2).
    CcNotWritten,
}

impl OhciModelFault {
    /// The controller defect named `s` (its variant name; "" and `None` are no defect).
    pub fn parse(s: &str) -> Option<OhciModelFault> {
        parse_fault(OhciModelFault::ALL, OhciModelFault::None, s)
    }
    pub const ALL: &'static [OhciModelFault] = &[OhciModelFault::FrameNumberStale, OhciModelFault::CcNotWritten];
}

pub struct Ohci {
    control: u32,
    cmdstatus: u32,
    intstatus: u32,
    intenable: u32,
    hcca: u32,
    ctrl_head: u32,
    ctrl_cur: u32,
    bulk_head: u32,
    bulk_cur: u32,
    done_head: u32,
    fminterval: u32,
    fmnumber: u32,
    periodic_start: u32,
    ports: [u32; 2],
    port_addr: [u8; 2],
    reset_pending: [bool; 2],
    now: u64,
    acc: u64,
    pub clk_per_frame: u64,
    pub fault: OhciModelFault,
    pub retired: u64,
    pub irq: u32,
}

impl Default for Ohci {
    fn default() -> Self {
        Ohci::new()
    }
}

impl Ohci {
    pub fn new() -> Ohci {
        Ohci {
            control: 0,
            cmdstatus: 0,
            intstatus: 0,
            intenable: 0,
            hcca: 0,
            ctrl_head: 0,
            ctrl_cur: 0,
            bulk_head: 0,
            bulk_cur: 0,
            done_head: 0,
            fminterval: reg::FI_DEFAULT | (reg::fsmps(reg::FI_DEFAULT) << 16),
            fmnumber: 0,
            periodic_start: 0,
            ports: [reg::P_PPS; 2],
            port_addr: [0; 2],
            reset_pending: [false; 2],
            now: 0,
            acc: 0,
            clk_per_frame: 200,
            fault: OhciModelFault::None,
            retired: 0,
            irq: 0,
        }
    }

    fn hcfs(&self) -> u32 {
        (self.control >> reg::C_HCFS_SHIFT) & 3
    }

    fn port_of(&self, addr: u8) -> Option<u8> {
        (0..2).find(|&i| self.ports[i] & reg::P_PES != 0 && self.port_addr[i] == addr).map(|i| i as u8 + 1)
    }

    pub async fn run<D: Dma, U: UsbBackend>(x: &RefCell<Ohci>, dma: &mut D, usb: &mut U) {
        loop {
            for i in 0..2usize {
                let port = i as u8 + 1;
                let att = usb.attached(port).is_some();
                let rst = x.borrow().reset_pending[i];
                if rst {
                    let ok = usb.reset(port, false).await.is_some();
                    let mut s = x.borrow_mut();
                    s.reset_pending[i] = false;
                    s.port_addr[i] = 0;
                    s.ports[i] &= !reg::P_PRS;
                    s.ports[i] |= reg::P_PRSC | if ok { reg::P_PES } else { 0 };
                    s.intstatus |= reg::I_RHSC;
                }
                let mut s = x.borrow_mut();
                if att && s.ports[i] & reg::P_CCS == 0 {
                    s.ports[i] |= reg::P_CCS | reg::P_CSC;
                    s.intstatus |= reg::I_RHSC;
                }
                if !att && s.ports[i] & reg::P_CCS != 0 {
                    s.ports[i] &= !(reg::P_CCS | reg::P_PES);
                    s.ports[i] |= reg::P_CSC;
                    s.intstatus |= reg::I_RHSC;
                }
            }
            let frame = {
                let mut s = x.borrow_mut();
                s.acc += 1;
                if s.hcfs() == reg::HCFS_OPERATIONAL && s.acc >= s.clk_per_frame {
                    s.acc = 0;
                    s.fmnumber = (s.fmnumber + 1) & 0xffff;
                    Some((s.hcca, s.fmnumber))
                } else {
                    None
                }
            };
            if let Some((hcca, n)) = frame {
                if hcca != 0 {
                    let shown = match x.borrow().fault {
                        OhciModelFault::FrameNumberStale => n.wrapping_sub(2) & 0xffff,
                        OhciModelFault::FrameNumberLagsOne => n.wrapping_sub(1) & 0xffff,
                        _ => n,
                    };
                    dma.write(u64::from(hcca) + 0x80, &(shown as u16).to_le_bytes()).await;
                }
                x.borrow_mut().intstatus |= reg::I_SF;
                Ohci::lists(x, dma, usb).await;
                Ohci::write_done(x, dma).await;
            }
            yield_now().await;
        }
    }

    async fn lists<D: Dma, U: UsbBackend>(x: &RefCell<Ohci>, dma: &mut D, usb: &mut U) {
        let (ctl, st, ch, bh) = {
            let s = x.borrow();
            (s.control, s.cmdstatus, s.ctrl_head, s.bulk_head)
        };
        if ctl & reg::C_CLE != 0 && st & reg::S_CLF != 0 && ch != 0 {
            let empty = Ohci::walk(x, dma, usb, ch).await;
            if empty {
                x.borrow_mut().cmdstatus &= !reg::S_CLF;
            }
        }
        if ctl & reg::C_BLE != 0 && st & reg::S_BLF != 0 && bh != 0 {
            let empty = Ohci::walk(x, dma, usb, bh).await;
            if empty {
                x.borrow_mut().cmdstatus &= !reg::S_BLF;
            }
        }
    }

    /// Walk an endpoint list; true when every endpoint of it was empty or halted.
    async fn walk<D: Dma, U: UsbBackend>(x: &RefCell<Ohci>, dma: &mut D, usb: &mut U, head: u32) -> bool {
        let mut p = head;
        let mut empty = true;
        for _ in 0..32 {
            if p & !0xf == 0 {
                break;
            }
            let a = u64::from(p & !0xf);
            let mut b = [0u8; 16];
            dma.read(a, &mut b).await;
            let d0 = u32::from_le_bytes(b[0..4].try_into().unwrap());
            let tail = u32::from_le_bytes(b[4..8].try_into().unwrap());
            let headp = u32::from_le_bytes(b[8..12].try_into().unwrap());
            let next = u32::from_le_bytes(b[12..16].try_into().unwrap());
            let skip = d0 & (1 << 14) != 0;
            if !skip && headp & 1 == 0 && headp & !0xf != tail & !0xf {
                if !Ohci::endpoint(x, dma, usb, a, d0, tail & !0xf, headp).await {
                    empty = false;
                }
            }
            p = next;
        }
        empty
    }

    /// Run the TDs of one endpoint; true when nothing more is pending on it.
    async fn endpoint<D: Dma, U: UsbBackend>(x: &RefCell<Ohci>, dma: &mut D, usb: &mut U, ed_addr: u64, d0: u32, tail: u32, headp: u32) -> bool {
        let (fa, en) = ((d0 & 0x7f) as u8, ((d0 >> 7) & 0xf) as u8);
        let mps = ((d0 >> 16) & 0x7ff) as u16;
        let mut cur = headp & !0xf;
        let mut c = headp & 2;
        let read_td = async |dma: &mut D, a: u32| {
            let mut b = [0u8; 16];
            dma.read(u64::from(a), &mut b).await;
            (u32::from_le_bytes(b[0..4].try_into().unwrap()), u32::from_le_bytes(b[4..8].try_into().unwrap()), u32::from_le_bytes(b[8..12].try_into().unwrap()), u32::from_le_bytes(b[12..16].try_into().unwrap()))
        };
        let Some(port) = x.borrow().port_of(fa) else {
            // nobody there: device not responding, the endpoint halts
            let (t0, _, tn, _) = read_td(dma, cur).await;
            Ohci::retire(x, dma, u64::from(cur), t0, 0, cc::DEVICE_NOT_RESPONDING, tn).await;
            let h = (tn & !0xf) | 1 | c;
            dma.write(ed_addr + 8, &h.to_le_bytes()).await;
            return true;
        };
        let mut guard = 0;
        while cur != tail && cur != 0 && guard < 32 {
            guard += 1;
            let (t0, cbp, next, be) = read_td(dma, cur).await;
            let dp = (t0 >> 19) & 3;
            let len = if cbp == 0 { 0 } else { (be.wrapping_sub(cbp) as usize & 0x3fff) + 1 };
            if dp == 0 {
                // SETUP: gather the control transfer up to the tail
                let mut chain = vec![(cur, t0, cbp, next, be)];
                let mut n = next & !0xf;
                while n != tail && chain.len() < 40 {
                    let (a0, a1, a2, a3) = read_td(dma, n).await;
                    chain.push((n, a0, a1, a2, a3));
                    n = a2 & !0xf;
                }
                let mut s8 = [0u8; 8];
                dma.read(u64::from(cbp), &mut s8).await;
                let dir_in = s8[0] & 0x80 != 0;
                let datas: Vec<_> = chain[1..chain.len().saturating_sub(1)].to_vec();
                let mut out = Vec::new();
                if !dir_in {
                    for d in &datas {
                        let l = if d.2 == 0 { 0 } else { (d.4.wrapping_sub(d.2) as usize & 0x3fff) + 1 };
                        let mut v = vec![0u8; l];
                        if l > 0 {
                            dma.read(u64::from(d.2), &mut v).await;
                        }
                        out.extend(v);
                    }
                }
                let r = usb.control(port, fa, mps.max(8), s8, &out).await;
                let mut code = cc::NO_ERROR;
                let mut off = 0usize;
                match &r {
                    Ok(data) => {
                        if dir_in {
                            for d in &datas {
                                let l = if d.2 == 0 { 0 } else { (d.4.wrapping_sub(d.2) as usize & 0x3fff) + 1 };
                                let n = l.min(data.len().saturating_sub(off));
                                if n > 0 {
                                    dma.write(u64::from(d.2), &data[off..off + n]).await;
                                }
                                off += n;
                            }
                        }
                        if s8[0] == 0 && s8[1] == 5 {
                            x.borrow_mut().port_addr[usize::from(port - 1)] = s8[2];
                        }
                    }
                    Err(UsbErr::Stall) => code = cc::STALL,
                    Err(_) => code = cc::DEVICE_NOT_RESPONDING,
                }
                let last = chain.last().unwrap().3;
                for (k, t) in chain.iter().enumerate() {
                    let cbp_after = 0;
                    Ohci::retire(x, dma, u64::from(t.0), t.1, cbp_after, if k == 0 { code } else if code != cc::NO_ERROR { cc::NOT_ACCESSED } else { cc::NO_ERROR }, t.3).await;
                    if code != cc::NO_ERROR && k == 0 {
                        break;
                    }
                }
                let new_head = if code == cc::NO_ERROR { (last & !0xf) | c } else { (next & !0xf) | 1 | c };
                dma.write(ed_addr + 8, &new_head.to_le_bytes()).await;
                cur = new_head & !0xf;
                if code != cc::NO_ERROR {
                    return true;
                }
                continue;
            }
            // a bulk / interrupt TD: the whole buffer in one USB transfer
            let kind = if en == 2 { Kind::Interrupt } else { Kind::Bulk };
            usb.configure(port, &[(0x01, Kind::Bulk, mps.max(8), 0), (0x81, Kind::Bulk, mps.max(8), 0), (0x82, Kind::Interrupt, 8, 4)]);
            let mut code = cc::NO_ERROR;
            let mut left_cbp = 0u32;
            if dp == 1 {
                let mut v = vec![0u8; len];
                if len > 0 {
                    dma.read(u64::from(cbp), &mut v).await;
                }
                match usb.out(port, fa, en, kind, &v).await {
                    Ok(()) => {}
                    Err(UsbErr::Nak) => return false,
                    Err(UsbErr::Stall) => code = cc::STALL,
                    Err(_) => code = cc::DEVICE_NOT_RESPONDING,
                }
            } else {
                match usb.input(port, fa, en, kind, len).await {
                    Ok(d) => {
                        let n = d.len().min(len);
                        if n > 0 {
                            dma.write(u64::from(cbp), &d[..n]).await;
                        }
                        if n < len {
                            if t0 & (1 << 18) == 0 {
                                code = cc::DATA_UNDERRUN;
                            }
                            left_cbp = cbp + n as u32;
                        }
                    }
                    Err(UsbErr::Nak) => return false,
                    Err(UsbErr::Stall) => code = cc::STALL,
                    Err(_) => code = cc::DEVICE_NOT_RESPONDING,
                }
            }
            Ohci::retire(x, dma, u64::from(cur), t0, left_cbp, code, next).await;
            c = if code == cc::NO_ERROR { c ^ 2 } else { c };
            let h = (next & !0xf) | c | if code != cc::NO_ERROR { 1 } else { 0 };
            dma.write(ed_addr + 8, &h.to_le_bytes()).await;
            cur = next & !0xf;
            if code != cc::NO_ERROR {
                return true;
            }
        }
        true
    }

    /// Retire a TD: completion code and buffer pointer written back, the TD linked onto the done queue (4.3.1.3.5, 4.6.2).
    async fn retire<D: Dma>(x: &RefCell<Ohci>, dma: &mut D, a: u64, d0: u32, cbp: u32, code: u32, _next: u32) {
        let (done, f) = {
            let s = x.borrow();
            (s.done_head, s.fault)
        };
        let code = if f == OhciModelFault::CcNotWritten { cc::NOT_ACCESSED } else { code };
        let d0 = (d0 & 0x0fff_ffff) | (code << 28);
        dma.write(a, &d0.to_le_bytes()).await;
        dma.write(a + 4, &cbp.to_le_bytes()).await;
        dma.write(a + 8, &done.to_le_bytes()).await;
        let mut s = x.borrow_mut();
        s.done_head = a as u32;
        s.retired += 1;
    }

    /// HccaDoneHead and the WritebackDoneHead interrupt (4.4.2.3, 7.1.4): only when the HCD has cleared WDH.
    async fn write_done<D: Dma>(x: &RefCell<Ohci>, dma: &mut D) {
        let (hcca, dh, wdh) = {
            let s = x.borrow();
            (s.hcca, s.done_head, s.intstatus & reg::I_WDH != 0)
        };
        if dh != 0 && !wdh && hcca != 0 {
            dma.write(u64::from(hcca) + 0x84, &dh.to_le_bytes()).await;
            let mut s = x.borrow_mut();
            s.done_head = 0;
            s.intstatus |= reg::I_WDH;
            s.irq += 1;
        }
    }
}

impl LegacyHc for Ohci {
    fn read(&mut self, off: u64, _size: usize) -> u32 {
        match off {
            reg::REVISION => 0x10,
            reg::CONTROL => self.control,
            reg::CMDSTATUS => self.cmdstatus,
            reg::INTSTATUS => self.intstatus,
            reg::INTENABLE | reg::INTDISABLE => self.intenable,
            reg::HCCA => self.hcca,
            reg::PERIODCURED => 0,
            reg::CTRLHEAD => self.ctrl_head,
            reg::CTRLCUR => self.ctrl_cur,
            reg::BULKHEAD => self.bulk_head,
            reg::BULKCUR => self.bulk_cur,
            reg::DONEHEAD => self.done_head,
            reg::FMINTERVAL => self.fminterval,
            reg::FMREMAINING => 0,
            reg::FMNUMBER => self.fmnumber,
            reg::PERIODICSTART => self.periodic_start,
            reg::LSTHRESHOLD => 0x628,
            reg::RHDESCA => 2 | (1 << 9),
            reg::RHDESCB => 0,
            reg::RHSTATUS => 0,
            o if (reg::RHPORT1..reg::RHPORT1 + 8).contains(&o) => self.ports[((o - reg::RHPORT1) / 4) as usize],
            _ => 0,
        }
    }

    fn write(&mut self, off: u64, _size: usize, v: u32) {
        match off {
            reg::CONTROL => self.control = v & 0x7ff,
            reg::CMDSTATUS => {
                if v & reg::S_HCR != 0 {
                    *self = Ohci { fault: self.fault, clk_per_frame: self.clk_per_frame, now: self.now, ..Ohci::new() };
                    return;
                }
                self.cmdstatus |= v & (reg::S_CLF | reg::S_BLF);
            }
            reg::INTSTATUS => self.intstatus &= !v,
            reg::INTENABLE => self.intenable |= v,
            reg::INTDISABLE => self.intenable &= !v,
            reg::HCCA => self.hcca = v & !0xff,
            reg::CTRLHEAD => self.ctrl_head = v & !0xf,
            reg::BULKHEAD => self.bulk_head = v & !0xf,
            reg::FMINTERVAL => self.fminterval = v,
            reg::PERIODICSTART => self.periodic_start = v & 0x3fff,
            o if (reg::RHPORT1..reg::RHPORT1 + 8).contains(&o) => {
                let i = ((o - reg::RHPORT1) / 4) as usize;
                self.ports[i] &= !(v & reg::P_RW1C);
                if v & reg::P_PRS != 0 && self.ports[i] & reg::P_CCS != 0 {
                    self.ports[i] |= reg::P_PRS;
                    self.reset_pending[i] = true;
                }
                if v & reg::P_PES != 0 && self.ports[i] & reg::P_CCS != 0 {
                    self.ports[i] |= reg::P_PES;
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OhciFault {
    #[default]
    None,
    /// OHCI-R1: HcHCCA not 256-byte aligned.
    HccaMisaligned,
    /// OHCI-R2: HcFmInterval with an FSLargestDataPacket that does not match the frame interval.
    FsmpsWrong,
    /// OHCI-R3: HcPeriodicStart above the frame interval.
    PeriodicStartHigh,
    /// OHCI-R4: HCFS set to Operational before HcHCCA is programmed.
    OperationalBeforeHcca,
    /// OHCI-R5: ControlListFilled set while HcControlHeadED is 0.
    ClfWithoutHead,
    /// OHCI-P1: a status register write that sets a change bit not read as set.
    StatusClearsUnseen,
    /// OHCI-T1: an ED or TD at an address that is not 16-byte aligned (reachable from a list).
    TdMisaligned,
    /// OHCI-T2: an endpoint descriptor with MaximumPacketSize 0.
    MpsZero,
    /// OHCI-T3: a SETUP TD that does not carry an explicit DATA0 toggle.
    SetupToggle,
    /// OHCI-T4: a TD buffer that spans more than two 4 KB pages.
    BufferSpan,
    /// OHCI-T5: a TD chain that never reaches the ED's tail pointer.
    ChainMissesTail,
}

impl OhciFault {
    /// The driver defect named `s` (its variant name; "" and `None` are no defect).
    pub fn parse(s: &str) -> Option<OhciFault> {
        parse_fault(OhciFault::ALL, OhciFault::None, s)
    }
    pub const ALL: &'static [OhciFault] = &[
        OhciFault::HccaMisaligned, OhciFault::FsmpsWrong, OhciFault::PeriodicStartHigh, OhciFault::OperationalBeforeHcca, OhciFault::ClfWithoutHead,
        OhciFault::StatusClearsUnseen, OhciFault::TdMisaligned, OhciFault::MpsZero, OhciFault::SetupToggle, OhciFault::BufferSpan, OhciFault::ChainMissesTail,
    ];
}

type Res<T> = Result<T, String>;

pub struct OhciDriver<H: HostIf> {
    pub h: H,
    pub fault: OhciFault,
    next: u64,
    hcca: u64,
    ctrl_ed: u64,
    bulk_ed: u64,
    fired: bool,
    toggle: [[bool; 2]; 16],
    /// A HcPeriodicStart value to write once during init (a boundary probe), then the normal value is written again.
    pub ps_probe: Option<u32>,
}

impl<H: HostIf> OhciDriver<H> {
    pub fn new(h: H, base: u64) -> Self {
        OhciDriver { h, fault: OhciFault::None, next: base, hcca: 0, ctrl_ed: 0, bulk_ed: 0, fired: false, toggle: [[false; 2]; 16], ps_probe: None }
    }
    fn fire(&mut self, f: OhciFault) -> bool {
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
    /// Place the next allocation at `a` (to put a buffer across a page boundary).
    pub fn set_alloc(&mut self, a: u64) {
        self.next = a;
    }
    async fn rd(&mut self, off: u64) -> Res<u32> {
        self.h.r32(off).await
    }
    async fn wr(&mut self, off: u64, v: u32) -> Res<()> {
        self.h.w32(off, v).await
    }

    /// 5.1.1.4: reset, program the HCCA and list heads, frame interval, periodic start, then go operational.
    pub async fn init(&mut self) -> Res<()> {
        if self.rd(reg::REVISION).await? & 0xff != 0x10 {
            return Err("not an OHCI 1.0 controller".into());
        }
        self.wr(reg::CMDSTATUS, reg::S_HCR).await?;
        for _ in 0..50 * crate::legacy::slow() {
            if self.rd(reg::CMDSTATUS).await? & reg::S_HCR == 0 {
                break;
            }
            self.h.wait(2).await;
        }
        if self.fire(OhciFault::OperationalBeforeHcca) {
            self.wr(reg::CONTROL, reg::HCFS_OPERATIONAL << reg::C_HCFS_SHIFT).await?;
            self.wr(reg::CONTROL, 0).await?;
        }
        self.hcca = self.alloc(256, 256);
        let mut ha = self.hcca as u32;
        if self.fire(OhciFault::HccaMisaligned) {
            ha |= 0x40;
        }
        self.wr(reg::HCCA, ha).await?;
        if ha != self.hcca as u32 {
            self.wr(reg::HCCA, self.hcca as u32).await?;
        }
        // dummy list heads: skipped EDs
        self.ctrl_ed = self.alloc(16, 16);
        self.bulk_ed = self.alloc(16, 16);
        self.h.mwrite(self.ctrl_ed, &ed(0, 0, 0, true, 8, 0, 0, 0));
        self.h.mwrite(self.bulk_ed, &ed(0, 0, 0, true, 8, 0, 0, 0));
        self.wr(reg::CTRLHEAD, self.ctrl_ed as u32).await?;
        self.wr(reg::BULKHEAD, self.bulk_ed as u32).await?;
        let fi = reg::FI_DEFAULT;
        let mut fsmps = reg::fsmps(fi);
        if self.fire(OhciFault::FsmpsWrong) {
            fsmps = 0x1000;
        }
        let word = fi | (fsmps << 16) | (1 << 31);
        self.wr(reg::FMINTERVAL, word).await?;
        if fsmps != reg::fsmps(fi) {
            self.wr(reg::FMINTERVAL, fi | (reg::fsmps(fi) << 16) | (1 << 31)).await?;
        }
        let mut ps = fi * 9 / 10;
        if self.fire(OhciFault::PeriodicStartHigh) {
            ps = fi;
        }
        self.wr(reg::PERIODICSTART, ps).await?;
        if let Some(p) = self.ps_probe {
            self.wr(reg::PERIODICSTART, p).await?;
            self.wr(reg::PERIODICSTART, fi * 9 / 10).await?;
        }
        if ps != fi * 9 / 10 {
            self.wr(reg::PERIODICSTART, fi * 9 / 10).await?;
        }
        self.wr(reg::INTENABLE, reg::I_WDH | reg::I_RHSC | reg::I_MIE).await?;
        self.wr(reg::CONTROL, (reg::HCFS_OPERATIONAL << reg::C_HCFS_SHIFT) | reg::C_CLE | reg::C_BLE).await?;
        // power the ports (7.4.3 SetGlobalPower)
        self.wr(reg::RHSTATUS, 1 << 16).await?;
        // HcRhDescriptorA.PSM (bit 8) = 1: the ports are powered one by one (7.4.4 SetPortPower), global power alone leaves them off
        let a = self.rd(reg::RHDESCA).await?;
        if a & (1 << 8) != 0 {
            for p in 0..(a & 0xff).min(2) {
                self.wr(reg::RHPORT1 + 4 * u64::from(p), reg::P_PPS).await?;
            }
        }
        Ok(())
    }

    pub async fn reset_port(&mut self, port: u8) -> Res<()> {
        let off = reg::RHPORT1 + 4 * u64::from(port - 1);
        for _ in 0..200 * crate::legacy::slow() {
            if self.rd(off).await? & reg::P_CCS != 0 {
                break;
            }
            self.h.wait(10).await;
        }
        let v = self.rd(off).await?;
        if v & reg::P_CCS == 0 {
            return Err(format!("nothing on port {port}"));
        }
        // clear the connect status change that has been seen, then reset
        self.wr(off, v & reg::P_RW1C).await?;
        self.wr(off, reg::P_PRS).await?;
        for _ in 0..400 * crate::legacy::slow() {
            if self.rd(off).await? & reg::P_PRSC != 0 {
                break;
            }
            self.h.wait(10).await;
        }
        let v = self.rd(off).await?;
        if v & reg::P_PES == 0 {
            return Err(format!("port {port} not enabled after reset ({v:#x})"));
        }
        self.wr(off, v & reg::P_RW1C).await?;
        // the interrupt status: clear what has been seen
        let s = self.rd(reg::INTSTATUS).await?;
        let mut w = s & (reg::I_RHSC | reg::I_SF | reg::I_WDH);
        if self.fire(OhciFault::StatusClearsUnseen) {
            w |= 1 << 5; // FrameNumberOverflow, not read as set
        }
        self.wr(reg::INTSTATUS, w).await?;
        Ok(())
    }

    async fn run_list(&mut self, bulk: bool, tds: Vec<[u8; 16]>, dev: u8, ep: u8, dir: u8, mps: u16) -> Res<Vec<u64>> {
        let n = tds.len();
        let mut addrs = Vec::new();
        for _ in 0..=n {
            addrs.push(self.alloc(16, 16));
        }
        let misalign = self.fire(OhciFault::TdMisaligned);
        for (i, mut t) in tds.into_iter().enumerate() {
            let mut next = addrs[i + 1] as u32;
            if i + 1 == n && self.fault == OhciFault::ChainMissesTail && !self.fired {
                self.fired = true;
                next = 0;
            }
            if i == 0 && misalign {
                // a TD pointer with low bits set: not 16-byte aligned (the controller ignores bits 3:0)
                next |= 8;
            }
            t[8..12].copy_from_slice(&next.to_le_bytes());
            self.h.mwrite(addrs[i], &t);
        }
        let mut mps_v = mps;
        if self.fire(OhciFault::MpsZero) {
            mps_v = 0;
        }
        let e = self.alloc(16, 16);
        self.h.mwrite(e, &ed(dev, ep, dir, false, mps_v, addrs[n] as u32, addrs[0] as u32, 0));
        let head = if bulk { self.bulk_ed } else { self.ctrl_ed };
        // append the ED after the skipped list head
        self.h.mwrite(head + 12, &(e as u32).to_le_bytes());
        if self.fire(OhciFault::ClfWithoutHead) {
            self.wr(reg::CTRLHEAD, 0).await?;
            self.wr(reg::CMDSTATUS, reg::S_CLF).await?;
            self.wr(reg::CTRLHEAD, self.ctrl_ed as u32).await?;
        }
        self.wr(reg::CMDSTATUS, if bulk { reg::S_BLF } else { reg::S_CLF }).await?;
        let mut codes = vec![cc::NOT_ACCESSED; n];
        for _ in 0..400 * crate::legacy::slow() {
            self.h.wait(20).await;
            // a driver's interrupt handler: WDH set -> read HccaDoneHead, walk the done queue, acknowledge (4.4.2.3, 7.1.4)
            let s = self.rd(reg::INTSTATUS).await?;
            if s & reg::I_WDH != 0 {
                let dh = self.h.mread(self.hcca + 0x84, 4);
                let mut p = u32::from_le_bytes([dh[0], dh[1], dh[2], dh[3]]) & !0xf;
                for _ in 0..16 {
                    if p == 0 {
                        break;
                    }
                    let t = self.h.mread(u64::from(p), 16);
                    p = u32::from_le_bytes([t[8], t[9], t[10], t[11]]) & !0xf;
                }
                self.wr(reg::INTSTATUS, reg::I_WDH).await?;
            }
            let mut done = true;
            for i in 0..n {
                let b = self.h.mread(addrs[i], 4);
                codes[i] = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) >> 28;
                if codes[i] == cc::NOT_ACCESSED || codes[i] == 0xf {
                    done = false;
                }
            }
            // a halted ED ends the wait
            let hp = self.h.mread(e + 8, 4);
            if hp[0] & 1 != 0 || done {
                break;
            }
        }
        let _ = self.rd(reg::FMNUMBER).await?;
        let _ = self.h.mread(self.hcca + 0x80, 2);
        // unlink the ED again
        self.h.mwrite(head + 12, &0u32.to_le_bytes());
        if codes.iter().any(|&c| c == cc::NOT_ACCESSED || c == 0xf) && codes[0] == cc::NOT_ACCESSED {
            return Err("TDs did not complete".into());
        }
        if codes[0] != cc::NO_ERROR {
            return Err(format!("TD completion code {}", codes[0]));
        }
        Ok(addrs)
    }

    pub async fn control(&mut self, dev: u8, mps: u16, setup: [u8; 8], dir_in: bool, len: usize, out: &[u8]) -> Res<Vec<u8>> {
        let sb = self.alloc(8, 16);
        self.h.mwrite(sb, &setup);
        let db = self.alloc(len.max(1), 16);
        if !dir_in {
            self.h.mwrite(db, out);
        }
        let mut tds = Vec::new();
        let st = if self.fire(OhciFault::SetupToggle) { None } else { Some(false) };
        tds.push(gtd(0, st, false, sb as u32, 0, (sb + 7) as u32));
        if len > 0 {
            let mut cbp = db as u32;
            let mut be = (db + len as u64 - 1) as u32;
            if self.fire(OhciFault::BufferSpan) {
                be = cbp + 2 * 4096;
                cbp += 0;
            }
            tds.push(gtd(if dir_in { 2 } else { 1 }, Some(true), true, cbp, 0, be));
        }
        let sp = if dir_in && len > 0 { 1 } else { 2 };
        tds.push(gtd(sp, Some(true), false, 0, 0, 0));
        self.run_list(false, tds, dev, 0, 0, mps).await?;
        Ok(if dir_in { self.h.mread(db, len) } else { Vec::new() })
    }

    pub async fn bulk(&mut self, dev: u8, ep: u8, dir_in: bool, data: &[u8], len: usize) -> Res<Vec<u8>> {
        let n = if dir_in { len } else { data.len() };
        let b = self.alloc(n.max(1), 16);
        if !dir_in {
            self.h.mwrite(b, data);
        }
        let td = gtd(if dir_in { 2 } else { 1 }, None, true, b as u32, 0, (b + n as u64 - 1) as u32);
        let _ = &self.toggle;
        self.run_list(true, vec![td], dev, ep, if dir_in { 2 } else { 1 }, 64).await?;
        Ok(if dir_in {
            // the buffer pointer left in the TD shows how much arrived; the loopback returns what was sent
            self.h.mread(b, n)
        } else {
            Vec::new()
        })
    }

    pub async fn session(&mut self, port: u8) -> Res<()> {
        self.session_seeded(port, 0).await.map(|_| ())
    }

    /// The session with a seed (0 = the fixed session of the unit tests): the bulk loopback length and pattern follow the seed.
    pub async fn session_seeded(&mut self, port: u8, seed: u64) -> Res<Counts> {
        let mut c = Counts::default();
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let (n, mul) = if seed == 0 { (40usize, 11u8) } else { (1 + (rnd(&mut s) % 64) as usize, (rnd(&mut s) % 251) as u8 | 1) };
        self.init().await?;
        self.reset_port(port).await?;
        let d8 = self.control(0, 8, [0x80, 6, 0, 1, 0, 0, 8, 0], true, 8, &[]).await?;
        if d8.len() < 8 || d8[1] != 1 {
            return Err(format!("bad device descriptor {d8:02x?}"));
        }
        self.control(0, 8, [0, 5, 7, 0, 0, 0, 0, 0], false, 0, &[]).await?;
        let dev = self.control(7, 8, [0x80, 6, 0, 1, 0, 0, 18, 0], true, 18, &[]).await?;
        if dev[1] != 1 || dev.len() != 18 {
            return Err("bad device descriptor".into());
        }
        self.control(7, 8, [0, 9, 1, 0, 0, 0, 0, 0], false, 0, &[]).await?;
        c.control += 4;
        let data: Vec<u8> = (0..n).map(|i| (i as u8).wrapping_mul(mul)).collect();
        self.bulk(7, 1, false, &data, 0).await?;
        c.bulk_out += n as u64;
        let back = self.bulk(7, 1, true, &[], n).await?;
        if back != data {
            return Err(format!("bulk loopback differs: {back:02x?}"));
        }
        c.bulk_in += back.len() as u64;
        Ok(c)
    }
}

// =====================================================================================================================
// rule checker
// =====================================================================================================================

rule_enum! {
    /// An OHCI rule seen from the driver. `R`: registers; `P`: status registers; `T`: descriptors; `V`: controller behaviour.
    pub enum OhciRule {
        HccaAlign => ("OHCI-R1", "OHCI 1.0a 7.2.1 (HcHCCA), 4.4", "the HCCA is 256-byte aligned (HcHCCA bits 7:0 are zero)"),
        Fsmps => ("OHCI-R2", "OHCI 1.0a 5.1.1.4 (sample initialisation), 7.3.1 (HcFmInterval)", "FSLargestDataPacket is ((FrameInterval - 210) * 6) / 7 for the programmed FrameInterval"),
        PeriodicStart => ("OHCI-R3", "OHCI 1.0a 7.3.4 (HcPeriodicStart)", "HcPeriodicStart is below the frame interval"),
        OperationalBeforeHcca => ("OHCI-R4", "OHCI 1.0a 5.1.1.4, 7.1.2 (HcControl HCFS), 7.2.1", "the controller is put into USBOPERATIONAL only after HcHCCA is programmed"),
        ClfEmptyHead => ("OHCI-R5", "OHCI 1.0a 7.1.3 (ControlListFilled), 7.2.3", "ControlListFilled / BulkListFilled is set only when the list head register holds an endpoint descriptor"),
        StatusChange => ("OHCI-P1", "OHCI 1.0a 7.1.4 (HcInterruptStatus), 7.4.4 (HcRhPortStatus: change bits are write-1-to-clear)", "a write to HcInterruptStatus or a port status register sets a bit only when the last read showed it set"),
        DescriptorAlign => ("OHCI-T1", "OHCI 1.0a 4.2.1 (ED), 4.3.1.1 (TD)", "endpoint and transfer descriptors reachable from a list are 16-byte aligned"),
        EdMps => ("OHCI-T2", "OHCI 1.0a 4.2.2 (MPS)", "an endpoint descriptor that is not skipped has MaximumPacketSize greater than 0"),
        SetupToggle => ("OHCI-T3", "OHCI 1.0a 4.3.1.3.4 (sequence bits), USB 2.0 8.5.3", "the SETUP TD of a control transfer selects an explicit DATA0 toggle (T = 10b)"),
        BufferSpan => ("OHCI-T4", "OHCI 1.0a 4.3.1.3.1 (buffer address determination)", "a TD buffer (CurrentBufferPointer to BufferEnd) lies in at most two adjacent 4 KB pages"),
        ChainTail => ("OHCI-T5", "OHCI 1.0a 4.2.3, 4.6 (TailP)", "the TD chain of an endpoint descriptor, from HeadP, reaches TailP"),
        FrameNumber => ("OHCI-V1", "OHCI 1.0a 4.4.2.2 (HccaFrameNumber), 7.3.3", "HccaFrameNumber equals HcFmNumber (at most one frame behind)"),
        CompletionCode => ("OHCI-V2", "OHCI 1.0a 4.3.1.3.3 (condition codes), 4.6", "a TD on the done queue carries a completion code other than NOT ACCESSED"),
    }
}

impl OhciRule {
    pub fn of_driver_fault(f: OhciFault) -> Option<OhciRule> {
        Some(match f {
            OhciFault::None => return None,
            OhciFault::HccaMisaligned => OhciRule::HccaAlign,
            OhciFault::FsmpsWrong => OhciRule::Fsmps,
            OhciFault::PeriodicStartHigh => OhciRule::PeriodicStart,
            OhciFault::OperationalBeforeHcca => OhciRule::OperationalBeforeHcca,
            OhciFault::ClfWithoutHead => OhciRule::ClfEmptyHead,
            OhciFault::StatusClearsUnseen => OhciRule::StatusChange,
            OhciFault::TdMisaligned => OhciRule::DescriptorAlign,
            OhciFault::MpsZero => OhciRule::EdMps,
            OhciFault::SetupToggle => OhciRule::SetupToggle,
            OhciFault::BufferSpan => OhciRule::BufferSpan,
            OhciFault::ChainMissesTail => OhciRule::ChainTail,
        })
    }
    pub fn of_model_fault(f: OhciModelFault) -> Option<OhciRule> {
        match f {
            OhciModelFault::None | OhciModelFault::FrameNumberLagsOne => None,
            OhciModelFault::FrameNumberStale => Some(OhciRule::FrameNumber),
            OhciModelFault::CcNotWritten => Some(OhciRule::CompletionCode),
        }
    }
}

#[derive(Default)]
pub struct OhciChecker {
    pub viol: Vec<Violation<OhciRule>>,
    t: Ps,
    shadow: crate::mem::Mem,
    hcca: Option<u32>,
    ctrl_head: u32,
    bulk_head: u32,
    last_int: u32,
    last_port: [u32; 2],
    fm_number: u32,
    checked: HashSet<(u64, [u8; 16])>,
    done_seen: HashSet<u64>,
}

impl OhciChecker {
    pub fn new() -> OhciChecker {
        OhciChecker::default()
    }
    pub fn rules(&self) -> Vec<OhciRule> {
        let mut v: Vec<OhciRule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
    fn v(&mut self, r: OhciRule, msg: String) {
        if crate::xhci::checker::rule_off_id(r.id()) {
            return;
        }
        self.viol.push(Violation { rule: r, t: self.t, msg });
    }

    /// Check the endpoints reachable from a list head and their TD chains (done when the list is handed to the controller).
    fn check_list(&mut self, head: u32) {
        let mut p = head;
        for _ in 0..32 {
            if p == 0 {
                break;
            }
            if p & 0xf != 0 {
                self.v(OhciRule::DescriptorAlign, format!("endpoint descriptor pointer {p:#x} is not 16-byte aligned"));
            }
            let a = u64::from(p & !0xf);
            let b: [u8; 16] = self.shadow.vec(a, 16).try_into().unwrap();
            let d0 = u32::from_le_bytes(b[0..4].try_into().unwrap());
            let tail = u32::from_le_bytes(b[4..8].try_into().unwrap());
            let headp = u32::from_le_bytes(b[8..12].try_into().unwrap());
            let next = u32::from_le_bytes(b[12..16].try_into().unwrap());
            let skip = d0 >> 14 & 1 != 0;
            if !skip && self.checked.insert((a, b)) {
                if (d0 >> 16) & 0x7ff == 0 {
                    self.v(OhciRule::EdMps, format!("endpoint descriptor at {a:#x}: MaximumPacketSize 0"));
                }
                // the TD chain
                let mut t = headp & !0xf;
                let mut first = true;
                let mut reached = headp & !0xf == tail & !0xf;
                for _ in 0..40 {
                    if t == tail & !0xf {
                        reached = true;
                        break;
                    }
                    if t == 0 {
                        break;
                    }
                    let tb: [u8; 16] = self.shadow.vec(u64::from(t), 16).try_into().unwrap();
                    let t0 = u32::from_le_bytes(tb[0..4].try_into().unwrap());
                    let cbp = u32::from_le_bytes(tb[4..8].try_into().unwrap());
                    let tn = u32::from_le_bytes(tb[8..12].try_into().unwrap());
                    let be = u32::from_le_bytes(tb[12..16].try_into().unwrap());
                    if tn & 0xf != 0 {
                        self.v(OhciRule::DescriptorAlign, format!("TD pointer {tn:#x} is not 16-byte aligned"));
                    }
                    if first && (t0 >> 19) & 3 == 0 && (t0 >> 24) & 3 != 2 {
                        self.v(OhciRule::SetupToggle, format!("SETUP TD at {t:#x}: toggle field {}", (t0 >> 24) & 3));
                    }
                    if cbp != 0 && (i64::from(be >> 12) - i64::from(cbp >> 12) > crate::xhci::checker::lim("ohci_pages", 1) || be < cbp && be >> 12 == cbp >> 12) {
                        self.v(OhciRule::BufferSpan, format!("TD at {t:#x}: buffer {cbp:#x}..{be:#x}"));
                    }
                    first = false;
                    t = tn & !0xf;
                }
                if !reached {
                    self.v(OhciRule::ChainTail, format!("endpoint descriptor at {a:#x}: TD chain from {headp:#x} never reaches TailP {tail:#x}"));
                }
            }
            p = next;
        }
    }
}

impl Observer for OhciChecker {
    fn set_time(&mut self, t: u64) {
        self.t = t;
    }
    fn rd(&mut self, off: u64, _size: usize, v: u32) {
        match off {
            reg::INTSTATUS => self.last_int = v,
            reg::FMNUMBER => self.fm_number = v,
            o if (reg::RHPORT1..reg::RHPORT1 + 8).contains(&o) => self.last_port[((o - reg::RHPORT1) / 4) as usize] = v,
            _ => {}
        }
    }
    fn wr(&mut self, off: u64, _size: usize, v: u32) {
        match off {
            reg::HCCA => {
                if v & 0xff != 0 {
                    self.v(OhciRule::HccaAlign, format!("HcHCCA {v:#x} is not 256-byte aligned"));
                } else {
                    self.hcca = Some(v);
                }
            }
            reg::FMINTERVAL => {
                let (fi, fs) = (v & 0x3fff, (v >> 16) & 0x7fff);
                if fi > reg::MAX_OVERHEAD && fs != reg::fsmps(fi) {
                    self.v(OhciRule::Fsmps, format!("HcFmInterval {v:#x}: FSLargestDataPacket {fs:#x}, expected {:#x}", reg::fsmps(fi)));
                }
            }
            reg::PERIODICSTART => {
                if i64::from(v & 0x3fff) >= crate::xhci::checker::lim("ohci_ps", i64::from(reg::FI_DEFAULT)) {
                    self.v(OhciRule::PeriodicStart, format!("HcPeriodicStart {v:#x} is not below the frame interval"));
                }
            }
            reg::CONTROL => {
                if (v >> reg::C_HCFS_SHIFT) & 3 == reg::HCFS_OPERATIONAL && self.hcca.is_none() {
                    self.v(OhciRule::OperationalBeforeHcca, "HCFS set to USBOPERATIONAL before HcHCCA was programmed".into());
                }
            }
            reg::CTRLHEAD => self.ctrl_head = v,
            reg::BULKHEAD => self.bulk_head = v,
            reg::CMDSTATUS => {
                if v & reg::S_CLF != 0 {
                    if self.ctrl_head == 0 {
                        self.v(OhciRule::ClfEmptyHead, "ControlListFilled set with HcControlHeadED = 0".into());
                    } else {
                        let h = self.ctrl_head;
                        self.check_list(h);
                    }
                }
                if v & reg::S_BLF != 0 {
                    if self.bulk_head == 0 {
                        self.v(OhciRule::ClfEmptyHead, "BulkListFilled set with HcBulkHeadED = 0".into());
                    } else {
                        let h = self.bulk_head;
                        self.check_list(h);
                    }
                }
            }
            reg::INTSTATUS => {
                let bad = v & !self.last_int;
                if bad != 0 {
                    self.v(OhciRule::StatusChange, format!("HcInterruptStatus write {v:#x} clears bits {bad:#x} not seen set"));
                }
                self.last_int &= !v;
            }
            o if (reg::RHPORT1..reg::RHPORT1 + 8).contains(&o) => {
                let i = ((o - reg::RHPORT1) / 4) as usize;
                let bad = v & reg::P_RW1C & !self.last_port[i];
                if bad != 0 {
                    self.v(OhciRule::StatusChange, format!("HcRhPortStatus{} write {v:#x} clears change bits {bad:#x} not seen set", i + 1));
                }
            }
            _ => {}
        }
    }
    fn mem_wr(&mut self, addr: u64, d: &[u8]) {
        self.shadow.write(addr, d);
    }
    fn mem_rd(&mut self, addr: u64, d: &[u8]) {
        self.shadow.write(addr, d);
        if let Some(h) = self.hcca {
            let h = u64::from(h);
            if addr == h + 0x80 && d.len() == 2 {
                let n = u32::from(u16::from_le_bytes([d[0], d[1]]));
                let cur = self.fm_number;
                if cur != 0 && (cur.wrapping_sub(n) & 0xffff) as i64 > crate::xhci::checker::lim("ohci_fn_lag", 1) {
                    self.v(OhciRule::FrameNumber, format!("HccaFrameNumber {n} but HcFmNumber {cur}"));
                }
            }
        }
        if d.len() == 4 && addr & 0xf == 0 {
            let t0 = u32::from_le_bytes(d[0..4].try_into().unwrap());
            // a TD the driver polls: report once it has been retired with a completion code of NOT ACCESSED while on the done queue
            if self.done_seen.contains(&addr) && t0 >> 28 == cc::NOT_ACCESSED {
                self.v(OhciRule::CompletionCode, format!("TD at {addr:#x} was retired with completion code NOT ACCESSED"));
            }
        }
        if let Some(h) = self.hcca {
            if addr == u64::from(h) + 0x84 && d.len() == 4 {
                let mut p = u32::from_le_bytes(d[0..4].try_into().unwrap()) & !0xf;
                for _ in 0..16 {
                    if p == 0 {
                        break;
                    }
                    self.done_seen.insert(u64::from(p));
                    p = self.shadow.r32(u64::from(p) + 8) & !0xf;
                }
            }
        }
    }
}

pub type OhciSim = LegacySim<Ohci>;

pub fn sim(plugs: &[(u8, Plug)], fault: OhciModelFault) -> OhciSim {
    let mut m = Ohci::new();
    m.fault = fault;
    LegacySim::new(m, 2, plugs, |x, mut dma, mut hub| {
        Box::pin(async move {
            Ohci::run(&x, &mut dma, &mut hub).await;
        })
    })
}

/// The seeded session (`session_seeded`) with devices on both root ports, the driver on `port`: rules raised, the result and the counters.
pub fn run_session_seeded(df: OhciFault, mf: OhciModelFault, seed: u64, port: u8) -> (Vec<OhciRule>, Result<Counts, String>) {
    let chk = Rc::new(RefCell::new(OhciChecker::new()));
    let mut d = OhciDriver::new(Observed::new(sim(&[(1, Plug::Fs), (2, Plug::Fs)], mf), chk.clone()), 0x10_0000);
    d.fault = df;
    let r = crate::mem::block_on(d.session_seeded(port, seed));
    let rules = chk.borrow().rules();
    (rules, r)
}

pub fn run_session(df: OhciFault, mf: OhciModelFault) -> (Vec<OhciRule>, Result<(), String>) {
    let chk = Rc::new(RefCell::new(OhciChecker::new()));
    let mut d = OhciDriver::new(Observed::new(sim(&[(1, Plug::Fs)], mf), chk.clone()), 0x10_0000);
    d.fault = df;
    let r = crate::mem::block_on(d.session(1));
    let rules = chk.borrow().rules();
    (rules, r)
}
