// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Behavioural xHCI controller (xHCI 2.0): register file with extended capabilities (USB Legacy Support with BIOS hand-off,
//! Supported Protocol, Debug Capability registers), command ring, device slots with Device / Input Contexts, transfer rings (control,
//! bulk, interrupt, isochronous), event rings with interrupt moderation, and root ports with the port-status state machine, over a
//! [`UsbBackend`] (USB 2.0 and USB 3.x device-side models) and a [`Dma`] port.
//!
//! The register side ([`Xhc::mmio_read`], [`Xhc::mmio_write`]) is synchronous; the engine ([`Xhc::run`]) is an `async` loop that
//! awaits the DMA port and the bus and is polled once per controller clock. Register writes take effect at once; the engine sees
//! them at its next poll.

use super::backend::{Kind, UsbBackend, UsbErr};
use super::ctx::{self, DevCtx, EpCtx, Geom, InputCtx, ept, st};
use super::regs::*;
use super::trb::{Trb, cc, ty};
use crate::mem::{Dma, yield_now};
use std::cell::RefCell;
use std::collections::VecDeque;

impl ModelFault {
    pub const ALL: &'static [ModelFault] = &[
        ModelFault::CmdEventPtr, ModelFault::BadCode, ModelFault::SlotIdZero, ModelFault::SlotStateWrong, ModelFault::ResidualTooBig,
        ModelFault::ResidualOffByOne,
        ModelFault::PortIdBad, ModelFault::DroppedStillRunning, ModelFault::DboffMisaligned, ModelFault::MaxSlotsZero, ModelFault::HaltNotRecorded,
        ModelFault::XferEventPtr,
    ];
    pub fn parse(s: &str) -> Option<ModelFault> {
        if s.is_empty() || s == "None" {
            return Some(ModelFault::None);
        }
        ModelFault::ALL.iter().copied().find(|f| format!("{f:?}") == s)
    }
}

/// Controller defects for the negative runs of the controller-side rules (`checker.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelFault {
    #[default]
    None,
    /// Command Completion Event carries a TRB pointer that is not the command's address (XHCI-V1).
    CmdEventPtr,
    /// A completion code outside Table 6-90 (XHCI-V3).
    BadCode,
    /// Enable Slot completes with Slot ID 0 (XHCI-V6).
    SlotIdZero,
    /// Address Device leaves the output Slot Context in the Default state (XHCI-V8).
    SlotStateWrong,
    /// Transfer Event reports a residual larger than the TRB (XHCI-V11).
    ResidualTooBig,
    /// A Port Status Change Event for the port number just beyond MaxPorts (XHCI-V4).
    PortIdBad,
    /// A Transfer Event residual one byte larger than the TRB (XHCI-V9).
    ResidualOffByOne,
    /// Configure Endpoint leaves a dropped endpoint Running in the output context (XHCI-V9).
    DroppedStillRunning,
    /// DBOFF is not 4-byte aligned (XHCI-V12).
    DboffMisaligned,
    /// HCSPARAMS1.MaxSlots reads 0 (XHCI-V13).
    MaxSlotsZero,
    /// A transfer error halts the endpoint but the output Endpoint Context keeps the Running state (XHCI-V10).
    HaltNotRecorded,
    /// Transfer Event points to a TRB not on the endpoint's ring (XHCI-V2).
    XferEventPtr,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub commands: u64,
    pub transfers: u64,
    pub events: u64,
    pub bytes_out: u64,
    pub bytes_in: u64,
    pub interrupts: u64,
    pub short_packets: u64,
    pub errors: u64,
}

struct Port {
    proto: Proto,
    sc: u32,
    pmsc: u32,
    li: u32,
    hlpmc: u32,
    /// Speed ID of the attached device (0 none).
    dev_speed: u8,
    reset_req: Option<bool>,
    /// A change that still has to become a Port Status Change Event.
    notify: bool,
    attach_delay: u32,
}

struct Intr {
    iman: u32,
    imod: u32,
    erstsz: u32,
    erstba: u64,
    erdp: u64,
    // event ring state machine
    segs: Vec<(u64, u32)>,
    seg: usize,
    off: u32,
    ccs: bool,
    started: bool,
    full_reported: bool,
    // moderation
    imodc: u32,
    int_pending: bool,
    evq: VecDeque<Trb>,
}

#[derive(Clone, Copy)]
struct EpRt {
    ctx: EpCtx,
    /// Dequeue pointer and cycle state the xHC works on.
    deq: u64,
    dcs: bool,
    dirty: bool,
    /// A TD is pending (waiting for the device or for the rest of the TD).
    pending: bool,
}

struct SlotRt {
    enabled: bool,
    ctx_ptr: u64,
    dev: DevCtx,
    port: u8,
    addr: u8,
    mps0: u16,
    eps: [Option<EpRt>; 32],
    dirty_slot: bool,
}

/// The controller.
pub struct Xhc {
    pub cfg: XhciCfg,
    pub g: Geom,
    usbcmd: u32,
    usbsts: u32,
    dnctrl: u32,
    crcr_ptr: u64,
    crcr_rcs: bool,
    crr: bool,
    dcbaap: u64,
    config: u32,
    hcrst_cnt: u32,
    start_cnt: u32,
    cmd_deq: u64,
    cmd_ccs: bool,
    cmd_rung: bool,
    cs_req: bool,
    ca_req: bool,
    ports: Vec<Port>,
    intr: Vec<Intr>,
    mfindex: u32,
    tick: u64,
    now: u64,
    last_now: u64,
    uf_acc: u64,
    slots: Vec<SlotRt>,
    dbq: VecDeque<(u8, u32)>,
    legsup: u32,
    legctl: u32,
    bios_release_cnt: u32,
    dbc: [u32; 16],
    /// MSI requests raised (interrupter numbers), taken by the shell.
    pub irq: VecDeque<u16>,
    pub fault: ModelFault,
    pub stats: Stats,
    /// Clocks per microframe (MFINDEX tick; defined here).
    pub clk_per_uframe: u32,
    /// Clocks the HCRST / CNR window lasts (defined here).
    pub reset_clocks: u32,
    pub bios_hold: bool,
    /// Test hooks written at BAR offset `HOOK_BASE` (defined here, outside every register the specification defines): [0] = the
    /// endpoint number the device should STALL (0 none).
    pub hook: [u32; 4],
}

const CMD_FIELD_ERR: u8 = cc::TRB_ERROR;
/// Offset of the test hook register in the BAR (defined here).
pub const HOOK_BASE: u64 = 0xf00;

impl Xhc {
    pub fn new(cfg: XhciCfg) -> Xhc {
        let g = Geom::new(cfg.csz64);
        let ports = cfg
            .ports
            .iter()
            .map(|&p| Port { proto: p, sc: Xhc::port_default(p), pmsc: 0, li: 0, hlpmc: 0, dev_speed: 0, reset_req: None, notify: false, attach_delay: 0 })
            .collect();
        let intr = (0..cfg.max_intrs).map(|_| Intr::new()).collect();
        let slots = (0..=usize::from(cfg.max_slots))
            .map(|_| SlotRt { enabled: false, ctx_ptr: 0, dev: DevCtx::new(g), port: 0, addr: 0, mps0: 8, eps: [None; 32], dirty_slot: false })
            .collect();
        Xhc {
            cfg,
            g,
            usbcmd: 0,
            usbsts: usbsts::HCH,
            dnctrl: 0,
            crcr_ptr: 0,
            crcr_rcs: false,
            crr: false,
            dcbaap: 0,
            config: 0,
            hcrst_cnt: 0,
            start_cnt: 0,
            cmd_deq: 0,
            cmd_ccs: false,
            cmd_rung: false,
            cs_req: false,
            ca_req: false,
            ports,
            intr,
            mfindex: 0,
            tick: 0,
            now: 0,
            last_now: 0,
            uf_acc: 0,
            slots,
            dbq: VecDeque::new(),
            legsup: 1 | (4 << 8) | legsup::BIOS_OWNED,
            legctl: 0,
            bios_release_cnt: 0,
            dbc: [0; 16],
            irq: VecDeque::new(),
            fault: ModelFault::None,
            stats: Stats::default(),
            clk_per_uframe: 125,
            reset_clocks: 20,
            bios_hold: false,
            hook: [0; 4],
        }
    }

    fn port_default(_p: Proto) -> u32 {
        portsc::PP | (portsc::RXDETECT << portsc::PLS_SHIFT)
    }

    fn running(&self) -> bool {
        self.usbcmd & usbcmd::RS != 0 && self.usbsts & usbsts::HCH == 0
    }

    // ---------------------------------------------------------------------------------------------------------------
    // register file
    // ---------------------------------------------------------------------------------------------------------------

    fn xcap_layout(&self) -> (u64, u64, u64) {
        // USB Legacy Support at XECP_OFF (8 bytes), Supported Protocol (USB 2.0) 16 + 2 PSI dwords, Supported Protocol (USB 3.x), Debug Capability
        let leg = XECP_OFF;
        let p2 = leg + 0x10;
        let p3 = p2 + 0x20;
        (leg, p2, p3)
    }

    fn dbc_off(&self) -> u64 {
        self.xcap_layout().2 + 0x30
    }

    fn proto_ports(&self, p: Proto) -> (u8, u8) {
        let first = self.cfg.ports.iter().position(|&x| x == p).map_or(0, |i| i + 1);
        let n = self.cfg.ports.iter().filter(|&&x| x == p).count();
        (first as u8, n as u8)
    }

    pub fn mmio_read(&mut self, off: u64) -> u32 {
        let (leg, p2, p3) = self.xcap_layout();
        let dbc0 = self.dbc_off();
        match off {
            0x00 => CAPLENGTH_V as u32 | (HCIVERSION_V << 16),
            HOOK_BASE => self.hook[0],
            cap::HCSPARAMS1 => {
                if self.fault == ModelFault::MaxSlotsZero {
                    self.cfg.hcsparams1() & !0xff
                } else {
                    self.cfg.hcsparams1()
                }
            }
            cap::HCSPARAMS2 => self.cfg.hcsparams2(),
            cap::HCSPARAMS3 => 0,
            cap::HCCPARAMS1 => self.cfg.hccparams1(),
            cap::DBOFF => DBOFF_V as u32 + u32::from(self.fault == ModelFault::DboffMisaligned),
            cap::RTSOFF => RTSOFF_V as u32,
            cap::HCCPARAMS2 => 0,
            o if o >= CAPLENGTH_V && o < CAPLENGTH_V + op::PORT_BASE => self.op_read(o - CAPLENGTH_V),
            o if o >= CAPLENGTH_V + op::PORT_BASE && o < CAPLENGTH_V + op::PORT_BASE + op::PORT_STRIDE * self.ports.len() as u64 => {
                let r = o - CAPLENGTH_V - op::PORT_BASE;
                let p = &self.ports[(r / op::PORT_STRIDE) as usize];
                match r % op::PORT_STRIDE {
                    op::PORTSC => p.sc,
                    op::PORTPMSC => p.pmsc,
                    op::PORTLI => p.li,
                    _ => p.hlpmc,
                }
            }
            o if (RTSOFF_V..RTSOFF_V + 0x20 + rt::IR_STRIDE * u64::from(self.cfg.max_intrs)).contains(&o) => self.rt_read(o - RTSOFF_V),
            o if (DBOFF_V..DBOFF_V + 4 * (u64::from(self.cfg.max_slots) + 1)).contains(&o) => 0,
            o if o == leg => self.legsup,
            o if o == leg + 4 => self.legctl,
            // Supported Protocol capabilities (7.2)
            o if (p2..p2 + 0x20).contains(&o) => self.proto_cap(Proto::Usb2, o - p2, p3 - p2),
            o if (p3..p3 + 0x30).contains(&o) => self.proto_cap(Proto::Usb3, o - p3, dbc0 - p3),
            o if (dbc0..dbc0 + dbc::SIZE).contains(&o) => self.dbc_read(o - dbc0),
            _ => 0,
        }
    }

    fn proto_cap(&self, p: Proto, off: u64, next_bytes: u64) -> u32 {
        let (first, count) = self.proto_ports(p);
        let (rev, psic) = match p {
            Proto::Usb2 => (0x0200u32, 0u32),
            Proto::Usb3 => (0x0300u32, 2u32),
        };
        match off {
            // capability ID 2, next pointer (in dwords), revision minor / major
            0x00 => u32::from(xcap::PROTOCOL) | (((next_bytes / 4) as u32) << 8) | (rev << 16),
            0x04 => u32::from_le_bytes(*b"USB "),
            0x08 => u32::from(first) | (u32::from(count) << 8) | (psic << 28),
            0x0c => 0,
            // PSI dwords of USB 3: SuperSpeed 5 Gb/s (speed ID 4), SuperSpeedPlus 10 Gb/s (speed ID 5)
            0x10 if p == Proto::Usb3 => 4 | (3 << 4) | (5 << 16),
            0x14 if p == Proto::Usb3 => 5 | (3 << 4) | (10 << 16) | (1 << 14),
            _ => 0,
        }
    }

    fn dbc_read(&self, off: u64) -> u32 {
        match off {
            dbc::DCID => u32::from(xcap::DEBUG),
            _ => self.dbc.get((off / 4) as usize).copied().unwrap_or(0),
        }
    }

    fn op_read(&self, off: u64) -> u32 {
        match off {
            op::USBCMD => self.usbcmd,
            op::USBSTS => self.usbsts,
            op::PAGESIZE => 1,
            op::DNCTRL => self.dnctrl,
            o if o == op::CRCR => u32::from(self.crcr_rcs) | if self.crr { 8 } else { 0 },
            o if o == op::CRCR + 4 => 0,
            op::DCBAAP => self.dcbaap as u32,
            o if o == op::DCBAAP + 4 => (self.dcbaap >> 32) as u32,
            op::CONFIG => self.config,
            _ => 0,
        }
    }

    fn rt_read(&self, off: u64) -> u32 {
        if off == rt::MFINDEX {
            return self.mfindex & 0x3fff;
        }
        if off < rt::IR_BASE {
            return 0;
        }
        let n = ((off - rt::IR_BASE) / rt::IR_STRIDE) as usize;
        let r = (off - rt::IR_BASE) % rt::IR_STRIDE;
        let i = &self.intr[n];
        match r {
            rt::IMAN => i.iman,
            rt::IMOD => (i.imod & 0xffff) | ((i.imodc & 0xffff) << 16),
            rt::ERSTSZ => i.erstsz,
            rt::ERSTBA => i.erstba as u32,
            o if o == rt::ERSTBA + 4 => (i.erstba >> 32) as u32,
            rt::ERDP => i.erdp as u32,
            o if o == rt::ERDP + 4 => (i.erdp >> 32) as u32,
            _ => 0,
        }
    }

    pub fn mmio_write(&mut self, off: u64, v: u32) {
        if off == HOOK_BASE {
            self.hook[0] = v;
            return;
        }
        let (leg, _, _) = self.xcap_layout();
        let dbc0 = self.dbc_off();
        match off {
            o if o >= CAPLENGTH_V && o < CAPLENGTH_V + op::PORT_BASE => self.op_write(o - CAPLENGTH_V, v),
            o if o >= CAPLENGTH_V + op::PORT_BASE && o < CAPLENGTH_V + op::PORT_BASE + op::PORT_STRIDE * self.ports.len() as u64 => {
                let r = o - CAPLENGTH_V - op::PORT_BASE;
                let n = (r / op::PORT_STRIDE) as usize;
                self.port_write(n, r % op::PORT_STRIDE, v)
            }
            o if (RTSOFF_V..RTSOFF_V + 0x20 + rt::IR_STRIDE * u64::from(self.cfg.max_intrs)).contains(&o) => self.rt_write(o - RTSOFF_V, v),
            o if (DBOFF_V..DBOFF_V + 4 * (u64::from(self.cfg.max_slots) + 1)).contains(&o) => {
                self.dbq.push_back((((o - DBOFF_V) / 4) as u8, v));
            }
            o if o == leg + 4 => self.legctl = v,
            o if o == leg => {
                // the OS Owned Semaphore is the only writable bit (7.1.1); the BIOS releases ownership when it sees it
                let was = self.legsup & legsup::OS_OWNED != 0;
                self.legsup = (self.legsup & !legsup::OS_OWNED) | (v & legsup::OS_OWNED);
                if !was && v & legsup::OS_OWNED != 0 && self.legsup & legsup::BIOS_OWNED != 0 {
                    self.bios_release_cnt = if self.bios_hold { u32::MAX } else { 30 };
                }
            }
            o if (dbc0..dbc0 + dbc::SIZE).contains(&o) => {
                let r = o - dbc0;
                match r {
                    // DCCTRL: DCE (bit 1) and LSE (bit 0) writable; DCST read only (7.6.8)
                    dbc::DCCTRL => {
                        self.dbc[(r / 4) as usize] = v & 0x8000_0003;
                        if v & 2 != 0 {
                            self.dbc[(dbc::DCST / 4) as usize] |= 1 << 24;
                        }
                    }
                    dbc::DCERSTSZ | dbc::DCDB | dbc::DCERSTBA | dbc::DCERDP | dbc::DCCP | dbc::DCDDI1 | dbc::DCDDI2 | 0x14 | 0x1c | 0x34 => {
                        self.dbc[(r / 4) as usize] = v;
                    }
                    dbc::DCPORTSC => self.dbc[(r / 4) as usize] = (self.dbc[(r / 4) as usize] & !0x00ff_0000) & !(v & 0x00ee_0000) | (v & 0x10),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn op_write(&mut self, off: u64, v: u32) {
        match off {
            op::USBCMD => {
                if v & usbcmd::HCRST != 0 {
                    self.hc_reset();
                    return;
                }
                let was = self.usbcmd;
                self.usbcmd = v & (usbcmd::RS | usbcmd::INTE | usbcmd::HSEE | usbcmd::EWE | usbcmd::LHCRST | usbcmd::CSS | usbcmd::CRS);
                self.usbcmd &= !(usbcmd::CSS | usbcmd::CRS | usbcmd::LHCRST);
                if v & usbcmd::RS != 0 && was & usbcmd::RS == 0 && self.usbsts & usbsts::HCH != 0 {
                    self.start_cnt = 3;
                }
                if v & usbcmd::RS == 0 && was & usbcmd::RS != 0 {
                    self.usbsts |= usbsts::HCH;
                    self.crr = false;
                    self.cmd_rung = false;
                }
                if v & usbcmd::CSS != 0 {
                    self.usbsts |= usbsts::SSS;
                    self.usbsts &= !usbsts::RSS;
                }
                if v & usbcmd::CRS != 0 {
                    self.usbsts &= !usbsts::SSS;
                    self.usbsts |= usbsts::RSS;
                }
            }
            op::USBSTS => self.usbsts &= !(v & usbsts::RW1C),
            op::DNCTRL => self.dnctrl = v & 0xffff,
            op::CRCR => {
                if !self.crr {
                    self.crcr_rcs = v & 1 != 0;
                    self.crcr_ptr = (self.crcr_ptr & !0xffff_ffff) | u64::from(v & 0xffff_ffc0);
                    self.cmd_deq = self.crcr_ptr;
                    self.cmd_ccs = self.crcr_rcs;
                } else {
                    if v & 2 != 0 {
                        self.cs_req = true;
                    }
                    if v & 4 != 0 {
                        self.ca_req = true;
                    }
                }
            }
            o if o == op::CRCR + 4 => {
                if !self.crr {
                    self.crcr_ptr = (self.crcr_ptr & 0xffff_ffff) | (u64::from(v) << 32);
                    self.cmd_deq = self.crcr_ptr;
                }
            }
            op::DCBAAP => self.dcbaap = (self.dcbaap & !0xffff_ffff) | u64::from(v & !0x3f),
            o if o == op::DCBAAP + 4 => self.dcbaap = (self.dcbaap & 0xffff_ffff) | (u64::from(v) << 32),
            op::CONFIG => self.config = v & 0x3ff,
            _ => {}
        }
    }

    fn rt_write(&mut self, off: u64, v: u32) {
        if off < rt::IR_BASE {
            return;
        }
        let n = ((off - rt::IR_BASE) / rt::IR_STRIDE) as usize;
        let r = (off - rt::IR_BASE) % rt::IR_STRIDE;
        let i = &mut self.intr[n];
        match r {
            rt::IMAN => {
                i.iman = (i.iman & !iman::IE) | (v & iman::IE);
                if v & iman::IP != 0 {
                    i.iman &= !iman::IP;
                }
            }
            rt::IMOD => {
                i.imod = v & 0xffff_ffff;
                i.imodc = (v >> 16) & 0xffff;
            }
            rt::ERSTSZ => i.erstsz = v & 0xffff,
            rt::ERSTBA => {
                i.erstba = (i.erstba & !0xffff_ffff) | u64::from(v & !0x3f);
                i.started = false;
            }
            o if o == rt::ERSTBA + 4 => {
                i.erstba = (i.erstba & 0xffff_ffff) | (u64::from(v) << 32);
                i.started = false;
            }
            rt::ERDP => {
                let ehb = i.erdp & erdp::EHB != 0 && v & 8 == 0;
                i.erdp = (i.erdp & !0xffff_ffff) | u64::from(v & 0xffff_fff7) | if ehb { erdp::EHB } else { 0 };
            }
            o if o == rt::ERDP + 4 => i.erdp = (i.erdp & 0xffff_ffff) | (u64::from(v) << 32),
            _ => {}
        }
    }

    fn port_write(&mut self, n: usize, reg: u64, v: u32) {
        let p = &mut self.ports[n];
        match reg {
            op::PORTSC => {
                // RW1C change bits (5.4.8)
                p.sc &= !(v & portsc::CHANGE);
                // PED: write 1 disables the port
                if v & portsc::PED != 0 && p.sc & portsc::PED != 0 {
                    p.sc &= !portsc::PED;
                    p.sc = (p.sc & !portsc::PLS_MASK) | (portsc::DISABLED << portsc::PLS_SHIFT);
                    p.sc |= portsc::PEC;
                    p.notify = true;
                }
                if v & portsc::PR != 0 && p.sc & portsc::PP != 0 && p.sc & portsc::CCS != 0 {
                    p.sc |= portsc::PR;
                    p.reset_req = Some(false);
                }
                if v & portsc::WPR != 0 && p.proto == Proto::Usb3 && p.sc & portsc::CCS != 0 {
                    p.sc |= portsc::PR;
                    p.reset_req = Some(true);
                }
                p.sc = (p.sc & !(portsc::WCE | portsc::WDE | portsc::WOE)) | (v & (portsc::WCE | portsc::WDE | portsc::WOE));
                if v & portsc::LWS != 0 && p.sc & portsc::PED != 0 {
                    let new = (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT;
                    let old = (p.sc & portsc::PLS_MASK) >> portsc::PLS_SHIFT;
                    if new != old && matches!(new, portsc::U0 | portsc::U3) || new == portsc::RESUME {
                        let tgt = if new == portsc::RESUME { portsc::U0 } else { new };
                        p.sc = (p.sc & !portsc::PLS_MASK) | (tgt << portsc::PLS_SHIFT);
                        p.sc |= portsc::PLC;
                        p.notify = true;
                    }
                }
            }
            op::PORTPMSC => p.pmsc = v,
            op::PORTLI => {}
            _ => p.hlpmc = v,
        }
    }

    fn hc_reset(&mut self) {
        self.usbcmd = 0;
        self.usbsts = usbsts::HCH | usbsts::CNR;
        self.dnctrl = 0;
        self.crcr_ptr = 0;
        self.crcr_rcs = false;
        self.crr = false;
        self.dcbaap = 0;
        self.config = 0;
        self.cmd_rung = false;
        self.cs_req = false;
        self.ca_req = false;
        self.hcrst_cnt = self.reset_clocks;
        self.dbq.clear();
        for s in &mut self.slots {
            s.enabled = false;
            s.eps = [None; 32];
        }
        for i in &mut self.intr {
            *i = Intr::new();
        }
        for p in &mut self.ports {
            p.sc = Xhc::port_default(p.proto);
            p.pmsc = 0;
            p.reset_req = None;
            p.notify = false;
            p.attach_delay = 4;
        }
        self.irq.clear();
    }

    // ---------------------------------------------------------------------------------------------------------------
    // the engine
    // ---------------------------------------------------------------------------------------------------------------

    /// The controller's clocked process: never returns; poll once per clock.
    pub async fn run<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U) {
        loop {
            Xhc::step_timers(x);
            Xhc::step_ports(x, dma, usb).await;
            let running = x.borrow().running();
            if running {
                if x.borrow().cs_req || x.borrow().ca_req {
                    Xhc::stop_command_ring(x, dma).await;
                }
                if x.borrow().cmd_rung {
                    Xhc::step_commands(x, dma, usb).await;
                }
                loop {
                    let db = x.borrow_mut().dbq.pop_front();
                    let Some((n, v)) = db else { break };
                    if n == 0 {
                        // host controller doorbell: DB Target must be 0
                        if v & 0xff == 0 {
                            let mut s = x.borrow_mut();
                            s.cmd_rung = true;
                            s.crr = true;
                        }
                    } else {
                        let dci = (v & 0xff) as u8;
                        if (1..=31).contains(&dci) {
                            Xhc::run_endpoint(x, dma, usb, n, dci).await;
                        }
                    }
                }
                if x.borrow().tick % 16 == 0 {
                    Xhc::retry_pending(x, dma, usb).await;
                }
                Xhc::flush_events(x, dma).await;
            } else {
                x.borrow_mut().dbq.clear();
            }
            yield_now().await;
        }
    }

    /// One controller clock has passed (called by whoever clocks the controller; the engine's timers count these, not its own polls).
    pub fn clock(&mut self) {
        self.now += 1;
    }

    fn step_timers(x: &RefCell<Xhc>) {
        let mut s = x.borrow_mut();
        s.tick += 1;
        let dt = s.now - s.last_now;
        s.last_now = s.now;
        s.uf_acc += dt;
        while s.uf_acc >= u64::from(s.clk_per_uframe) {
            s.uf_acc -= u64::from(s.clk_per_uframe);
            s.mfindex = s.mfindex.wrapping_add(1);
        }
        let d32 = dt.min(u64::from(u32::MAX)) as u32;
        if s.hcrst_cnt > 0 {
            s.hcrst_cnt = s.hcrst_cnt.saturating_sub(d32);
            if s.hcrst_cnt == 0 {
                s.usbsts &= !usbsts::CNR;
            }
        }
        if s.start_cnt > 0 {
            s.start_cnt = s.start_cnt.saturating_sub(d32);
            if s.start_cnt == 0 && s.usbcmd & usbcmd::RS != 0 {
                s.usbsts &= !usbsts::HCH;
            }
        }
        if s.bios_release_cnt > 0 && s.bios_release_cnt != u32::MAX {
            s.bios_release_cnt = s.bios_release_cnt.saturating_sub(d32);
            if s.bios_release_cnt == 0 {
                s.legsup &= !legsup::BIOS_OWNED;
            }
        }
        // interrupt moderation (4.17.2): the counter runs down in clocks (the unit is defined here)
        let inte = s.usbcmd & usbcmd::INTE != 0;
        let mut fire = Vec::new();
        for (n, i) in s.intr.iter_mut().enumerate() {
            i.imodc = i.imodc.saturating_sub(d32);
            if i.int_pending && i.imodc == 0 && i.erdp & erdp::EHB == 0 {
                i.int_pending = false;
                i.iman |= iman::IP;
                i.erdp |= erdp::EHB;
                i.imodc = i.imod & 0xffff;
                fire.push((n as u16, i.iman & iman::IE != 0));
            }
        }
        for (n, ie) in fire {
            s.usbsts |= usbsts::EINT;
            s.stats.interrupts += 1;
            if ie && inte {
                s.irq.push_back(n);
            }
        }
    }

    async fn step_ports<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U) {
        let nports = x.borrow().ports.len();
        for n in 0..nports {
            let port = (n + 1) as u8;
            // attach / detach
            let (att, ccs, delay) = {
                let s = x.borrow();
                (usb.attached(port), s.ports[n].sc & portsc::CCS != 0, s.ports[n].attach_delay)
            };
            match (att, ccs) {
                (Some(sp), false) => {
                    let mut s = x.borrow_mut();
                    if delay > 0 {
                        s.ports[n].attach_delay -= 1;
                    } else {
                        let p = &mut s.ports[n];
                        p.dev_speed = sp;
                        p.sc |= portsc::CCS | portsc::CSC;
                        p.sc = (p.sc & !portsc::PLS_MASK) | (portsc::POLLING << portsc::PLS_SHIFT);
                        p.notify = true;
                        if p.proto == Proto::Usb3 {
                            // link training brings an SS port to U0 and enables it (4.19.1)
                            p.sc |= portsc::PED;
                            p.sc = (p.sc & !(portsc::PLS_MASK | portsc::SPEED_MASK)) | (u32::from(sp) << portsc::SPEED_SHIFT);
                            p.sc |= portsc::PRC;
                        }
                    }
                }
                (None, true) => {
                    let mut s = x.borrow_mut();
                    let p = &mut s.ports[n];
                    p.sc &= !(portsc::CCS | portsc::PED | portsc::SPEED_MASK | portsc::PLS_MASK);
                    p.sc |= portsc::CSC | (portsc::RXDETECT << portsc::PLS_SHIFT);
                    p.notify = true;
                }
                _ => {}
            }
            // reset
            let rq = x.borrow_mut().ports[n].reset_req.take();
            if let Some(warm) = rq {
                let r = usb.reset(port, warm).await;
                let mut s = x.borrow_mut();
                let p = &mut s.ports[n];
                p.sc &= !(portsc::PR | portsc::WPR);
                match r {
                    Some(sp) => {
                        p.sc |= portsc::PED | portsc::PRC | if warm { portsc::WRC } else { 0 };
                        p.sc = (p.sc & !(portsc::PLS_MASK | portsc::SPEED_MASK)) | (u32::from(sp) << portsc::SPEED_SHIFT);
                    }
                    None => p.sc |= portsc::PRC,
                }
                p.notify = true;
            }
            let notify = std::mem::take(&mut x.borrow_mut().ports[n].notify);
            if notify {
                let mut s = x.borrow_mut();
                s.usbsts |= usbsts::PCD;
                let id = if s.fault == ModelFault::PortIdBad { s.cfg.ports.len() as u8 + 1 } else { port };
                s.queue_event(0, Trb::port_status_change(id));
            }
        }
        Xhc::flush_events(x, dma).await;
    }

    // ---------------------------------------------------------------------------------------------------------------
    // event rings (4.9.4)
    // ---------------------------------------------------------------------------------------------------------------

    fn queue_event(&mut self, ir: usize, t: Trb) {
        self.stats.events += 1;
        let ir = ir.min(self.intr.len() - 1);
        self.intr[ir].evq.push_back(t);
    }

    async fn flush_events<D: Dma>(x: &RefCell<Xhc>, dma: &mut D) {
        let nint = x.borrow().intr.len();
        for ir in 0..nint {
            loop {
                if x.borrow().intr[ir].evq.is_empty() {
                    break;
                }
                // read the ERST once after ERSTBA is written (5.5.2.3.2)
                let need = {
                    let s = x.borrow();
                    let i = &s.intr[ir];
                    if !i.started && i.erstsz > 0 && i.erstba != 0 { Some((i.erstba, i.erstsz)) } else { None }
                };
                if let Some((ba, sz)) = need {
                    let mut raw = vec![0u8; 16 * sz as usize];
                    dma.read(ba, &mut raw).await;
                    let mut s = x.borrow_mut();
                    let i = &mut s.intr[ir];
                    i.segs = raw.chunks(16).map(|c| (u64::from_le_bytes(c[0..8].try_into().unwrap()), u32::from_le_bytes(c[8..12].try_into().unwrap()) & 0xffff)).collect();
                    i.seg = 0;
                    i.off = 0;
                    i.ccs = true;
                    i.started = true;
                    i.full_reported = false;
                }
                let wr = {
                    let mut s = x.borrow_mut();
                    s.next_event_slot(ir)
                };
                let Some((addr, trb)) = wr else { break };
                dma.write(addr, &trb.to_bytes()).await;
                let mut s = x.borrow_mut();
                let i = &mut s.intr[ir];
                i.int_pending = true;
            }
        }
    }

    /// Decide where the next queued event of interrupter `ir` goes; handles the Event Ring Full condition (4.9.4.1).
    fn next_event_slot(&mut self, ir: usize) -> Option<(u64, Trb)> {
        let fault = self.fault;
        let i = &mut self.intr[ir];
        if !i.started || i.segs.is_empty() || i.segs.iter().any(|s| s.1 == 0) {
            return None;
        }
        let total: u64 = i.segs.iter().map(|s| u64::from(s.1)).sum();
        let enq_idx: u64 = i.segs[..i.seg].iter().map(|s| u64::from(s.1)).sum::<u64>() + u64::from(i.off);
        let enq_addr = i.segs[i.seg].0 + 16 * u64::from(i.off);
        // the dequeue position: ERDP points into some segment
        let deq = i.erdp & erdp::PTR_MASK;
        let mut deq_idx = None;
        let mut base = 0u64;
        for s in &i.segs {
            let end = s.0 + 16 * u64::from(s.1);
            if deq >= s.0 && deq < end {
                deq_idx = Some(base + (deq - s.0) / 16);
            }
            base += u64::from(s.1);
        }
        let deq_idx = deq_idx.unwrap_or(enq_idx);
        let free = (deq_idx + total - enq_idx - 1) % total; // TRBs that can still be written without catching the dequeue pointer
        let used_all = i.erdp == 0 && !i.started;
        let _ = used_all;
        if free == 0 && deq_idx != enq_idx {
            return None;
        }
        let mut t;
        if free == 1 && deq_idx != enq_idx && !i.full_reported {
            // only one TRB left: post the Event Ring Full Error event in it (4.9.4.1)
            i.full_reported = true;
            t = Trb { param: 0, status: u32::from(cc::EVENT_RING_FULL) << 24, control: 0 }.with_type(ty::HC_EVENT);
        } else {
            t = i.evq.pop_front()?;
            if free > 1 || deq_idx == enq_idx {
                i.full_reported = false;
            }
        }
        if fault == ModelFault::BadCode && t.typ() == ty::CMD_COMPLETION && t.code() == cc::SUCCESS {
            t.status = (t.status & 0xff_ffff) | (30 << 24);
        }
        t.set_cycle(i.ccs);
        i.off += 1;
        if i.off >= i.segs[i.seg].1 {
            i.off = 0;
            i.seg += 1;
            if i.seg >= i.segs.len() {
                i.seg = 0;
                i.ccs = !i.ccs;
            }
        }
        Some((enq_addr, t))
    }

    async fn event_now<D: Dma>(x: &RefCell<Xhc>, dma: &mut D, ir: usize, t: Trb) {
        x.borrow_mut().queue_event(ir, t);
        Xhc::flush_events(x, dma).await;
    }

    // ---------------------------------------------------------------------------------------------------------------
    // command ring (4.9.3, 4.6)
    // ---------------------------------------------------------------------------------------------------------------

    async fn stop_command_ring<D: Dma>(x: &RefCell<Xhc>, dma: &mut D) {
        let (abort, ptr) = {
            let mut s = x.borrow_mut();
            let a = s.ca_req;
            s.cs_req = false;
            s.ca_req = false;
            s.crr = false;
            s.cmd_rung = false;
            (a, s.cmd_deq)
        };
        let _ = abort;
        let t = Trb::cmd_completion(ptr, cc::COMMAND_RING_STOPPED, 0, 0);
        Xhc::event_now(x, dma, 0, t).await;
    }

    async fn step_commands<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U) {
        for _ in 0..64 {
            let (addr, ccs) = {
                let s = x.borrow();
                if s.cs_req || s.ca_req {
                    return;
                }
                (s.cmd_deq, s.cmd_ccs)
            };
            let mut b = [0u8; 16];
            dma.read(addr, &mut b).await;
            let t = Trb::from_bytes(&b);
            if t.cycle() != ccs {
                x.borrow_mut().cmd_rung = false; // ring empty: the next doorbell restarts it (CRR stays 1, 5.4.5)
                return;
            }
            if t.typ() == ty::LINK {
                let mut s = x.borrow_mut();
                if t.flag(1) {
                    s.cmd_ccs = !s.cmd_ccs;
                }
                s.cmd_deq = t.param & !0xf;
                continue;
            }
            x.borrow_mut().cmd_deq = addr + 16;
            x.borrow_mut().stats.commands += 1;
            let (code, slot, par) = Xhc::exec_command(x, dma, usb, &t).await;
            let mut ev_ptr = addr;
            if x.borrow().fault == ModelFault::CmdEventPtr {
                ev_ptr = addr + 0x40;
            }
            let ev = Trb::cmd_completion(ev_ptr, code, par, slot);
            Xhc::event_now(x, dma, 0, ev).await;
        }
    }

    /// Execute one command; returns (completion code, slot id of the event, completion parameter).
    async fn exec_command<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U, t: &Trb) -> (u8, u8, u32) {
        let slot = t.slot_id();
        let max_en = (x.borrow().config & 0xff) as u8;
        let slot_ok = |s: &Xhc| slot != 0 && slot <= max_en && slot <= s.cfg.max_slots && s.slots[usize::from(slot)].enabled;
        match t.typ() {
            ty::NOOP_CMD => (cc::SUCCESS, 0, 0),
            ty::ENABLE_SLOT => {
                let mut s = x.borrow_mut();
                let mut found = None;
                for n in 1..=max_en.min(s.cfg.max_slots) {
                    if !s.slots[usize::from(n)].enabled {
                        found = Some(n);
                        break;
                    }
                }
                match found {
                    Some(n) => {
                        let g = s.g;
                        let sl = &mut s.slots[usize::from(n)];
                        *sl = SlotRt { enabled: true, ctx_ptr: 0, dev: DevCtx::new(g), port: 0, addr: 0, mps0: 8, eps: [None; 32], dirty_slot: false };
                        (cc::SUCCESS, if s.fault == ModelFault::SlotIdZero { 0 } else { n }, 0)
                    }
                    None => (cc::NO_SLOTS, 0, 0),
                }
            }
            ty::DISABLE_SLOT => {
                let mut s = x.borrow_mut();
                if !slot_ok(&s) {
                    return (cc::SLOT_NOT_ENABLED, slot, 0);
                }
                let g = s.g;
                let sl = &mut s.slots[usize::from(slot)];
                sl.eps = [None; 32];
                sl.dev = DevCtx::new(g);
                sl.enabled = false;
                (cc::SUCCESS, slot, 0)
            }
            ty::ADDRESS_DEVICE => Xhc::cmd_address(x, dma, usb, t).await,
            ty::CONFIGURE_EP => Xhc::cmd_configure(x, dma, usb, t).await,
            ty::EVALUATE_CTX => Xhc::cmd_evaluate(x, dma, t).await,
            ty::RESET_EP | ty::STOP_EP | ty::SET_TR_DEQ => {
                let dci = t.ep_id();
                {
                    let s = x.borrow();
                    if !slot_ok(&s) {
                        return (cc::SLOT_NOT_ENABLED, slot, 0);
                    }
                    if !(1..=31).contains(&dci) {
                        return (cc::TRB_ERROR, slot, 0);
                    }
                    if s.slots[usize::from(slot)].eps[usize::from(dci)].is_none() {
                        return (cc::EP_NOT_ENABLED, slot, 0);
                    }
                }
                let r = {
                    let mut s = x.borrow_mut();
                    s.ep_command(t, slot, dci, usb)
                };
                if let Some(ev) = r.1 {
                    Xhc::event_now(x, dma, 0, ev).await;
                }
                Xhc::flush_slot(x, dma, slot).await;
                (r.0, slot, 0)
            }
            ty::RESET_DEVICE => {
                let st_ = {
                    let s = x.borrow();
                    if !slot_ok(&s) {
                        return (cc::SLOT_NOT_ENABLED, slot, 0);
                    }
                    s.slots[usize::from(slot)].dev.slot().state
                };
                if !matches!(st_, st::SLOT_DEFAULT | st::SLOT_ADDRESSED | st::SLOT_CONFIGURED) {
                    return (cc::CONTEXT_STATE, slot, 0);
                }
                let port = x.borrow().slots[usize::from(slot)].port;
                let r = usb.reset(port, false).await;
                {
                    let mut s = x.borrow_mut();
                    let sl = &mut s.slots[usize::from(slot)];
                    for d in 2..32 {
                        sl.eps[d] = None;
                        let mut e = sl.dev.ep(d as u8);
                        e.state = st::EP_DISABLED;
                        sl.dev.set_ep(d as u8, e);
                    }
                    let mut sc = sl.dev.slot();
                    sc.state = st::SLOT_DEFAULT;
                    sc.dev_addr = 0;
                    sc.entries = 1;
                    sl.dev.set_slot(sc);
                    sl.addr = 0;
                    sl.dirty_slot = true;
                    for d in 0..32 {
                        if let Some(e) = &mut sl.eps[d] {
                            e.dirty = true;
                        }
                    }
                }
                let _ = r;
                Xhc::flush_slot(x, dma, slot).await;
                (cc::SUCCESS, slot, 0)
            }
            // optional commands this model does not implement answer TRB Error (4.6.12 - 4.6.18 are Optional Normative)
            ty::FORCE_EVENT | ty::NEGOTIATE_BW | ty::SET_LTV | ty::GET_PORT_BW | ty::FORCE_HEADER | 24 | 25 => (CMD_FIELD_ERR, slot, 0),
            _ => (CMD_FIELD_ERR, slot, 0),
        }
    }

    /// Stop / Reset Endpoint / Set TR Dequeue Pointer (4.6.8 - 4.6.10): returns the code and an optional extra event.
    fn ep_command(&mut self, t: &Trb, slot: u8, dci: u8, usb: &mut impl UsbBackend) -> (u8, Option<Trb>) {
        let sl = &mut self.slots[usize::from(slot)];
        let port = sl.port;
        let ep = sl.eps[usize::from(dci)].as_mut().unwrap();
        match t.typ() {
            ty::STOP_EP => {
                if ep.ctx.state != st::EP_RUNNING {
                    return (if ep.ctx.state == st::EP_DISABLED { cc::EP_NOT_ENABLED } else { cc::CONTEXT_STATE }, None);
                }
                ep.ctx.state = st::EP_STOPPED;
                ep.dirty = true;
                (cc::SUCCESS, None)
            }
            ty::RESET_EP => {
                if ep.ctx.state != st::EP_HALTED {
                    return (cc::CONTEXT_STATE, None);
                }
                ep.ctx.state = st::EP_STOPPED;
                ep.dirty = true;
                if !t.flag(9) {
                    usb.clear_toggle(port, ctx::dci_to_addr(dci));
                }
                (cc::SUCCESS, None)
            }
            _ => {
                if !matches!(ep.ctx.state, st::EP_STOPPED | st::EP_ERROR) {
                    return (cc::CONTEXT_STATE, None);
                }
                ep.deq = t.param & !0xf;
                ep.dcs = t.param & 1 != 0;
                ep.ctx.tr_deq = ep.deq;
                ep.ctx.dcs = ep.dcs;
                ep.ctx.state = st::EP_STOPPED;
                ep.dirty = true;
                (cc::SUCCESS, None)
            }
        }
    }

    async fn read_input<D: Dma>(x: &RefCell<Xhc>, dma: &mut D, ptr: u64, n: usize) -> InputCtx {
        let g = x.borrow().g;
        let mut b = vec![0u8; n * g.csz];
        dma.read(ptr, &mut b).await;
        InputCtx::from_bytes(g, &b)
    }

    async fn cmd_address<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U, t: &Trb) -> (u8, u8, u32) {
        let slot = t.slot_id();
        let bsr = t.flag(9);
        {
            let s = x.borrow();
            let max_en = (s.config & 0xff) as u8;
            if slot == 0 || slot > max_en || slot > s.cfg.max_slots || !s.slots[usize::from(slot)].enabled {
                return (cc::SLOT_NOT_ENABLED, slot, 0);
            }
        }
        let ic = Xhc::read_input(x, dma, t.param & !0x3f, 3).await;
        let ctl = ic.ctl();
        let ssc = ic.slot();
        let mut e0 = ic.ep(1);
        if ctl.add & 3 != 3 || ctl.drop != 0 || ssc.root_port == 0 || usize::from(ssc.root_port) > x.borrow().ports.len() || e0.max_packet == 0 {
            return (cc::PARAMETER, slot, 0);
        }
        let (cur, ctx_ptr) = {
            let s = x.borrow();
            let cur = s.slots[usize::from(slot)].dev.slot().state;
            (cur, s.dcbaap)
        };
        if !(cur == st::SLOT_DISABLED || cur == st::SLOT_DEFAULT && !bsr) {
            return (cc::CONTEXT_STATE, slot, 0);
        }
        if ctx_ptr == 0 {
            return (cc::PARAMETER, slot, 0);
        }
        let mut raw = [0u8; 8];
        dma.read(ctx_ptr + 8 * u64::from(slot), &mut raw).await;
        let dev_ptr = u64::from_le_bytes(raw) & !0x3f;
        if dev_ptr == 0 {
            return (cc::PARAMETER, slot, 0);
        }
        let port = ssc.root_port;
        let (pen, sp) = {
            let s = x.borrow();
            let p = &s.ports[usize::from(port) - 1];
            (p.sc & portsc::PED != 0, ((p.sc & portsc::SPEED_MASK) >> portsc::SPEED_SHIFT) as u8)
        };
        if !pen {
            return (cc::PARAMETER, slot, 0);
        }
        let addr = slot; // device address chosen by the xHC: the slot number (unique, 1..=127, defined here)
        let mut new_state = st::SLOT_DEFAULT;
        if !bsr {
            let setup = [0x00, 0x05, addr, 0, 0, 0, 0, 0];
            let r = usb.control(port, 0, e0.max_packet.min(64), setup, &[]).await;
            if r.is_err() {
                return (cc::USB_TRANSACTION, slot, 0);
            }
            new_state = st::SLOT_ADDRESSED;
        }
        {
            let mut s = x.borrow_mut();
            if s.fault == ModelFault::SlotStateWrong {
                new_state = st::SLOT_DEFAULT;
            }
            let g = s.g;
            let sl = &mut s.slots[usize::from(slot)];
            sl.ctx_ptr = dev_ptr;
            sl.dev = DevCtx::new(g);
            let mut sc = ssc;
            sc.speed = sp;
            sc.state = new_state;
            sc.dev_addr = if bsr { 0 } else { addr };
            sc.entries = sc.entries.max(1);
            sl.dev.set_slot(sc);
            e0.state = st::EP_RUNNING;
            e0.ep_type = ept::CONTROL;
            sl.dev.set_ep(1, e0);
            sl.port = port;
            sl.addr = if bsr { 0 } else { addr };
            sl.mps0 = e0.max_packet;
            sl.eps = [None; 32];
            sl.eps[1] = Some(EpRt { ctx: e0, deq: e0.tr_deq, dcs: e0.dcs, dirty: true, pending: false });
            sl.dirty_slot = true;
        }
        Xhc::flush_slot(x, dma, slot).await;
        (cc::SUCCESS, slot, 0)
    }

    async fn cmd_configure<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U, t: &Trb) -> (u8, u8, u32) {
        let slot = t.slot_id();
        {
            let s = x.borrow();
            let max_en = (s.config & 0xff) as u8;
            if slot == 0 || slot > max_en || slot > s.cfg.max_slots || !s.slots[usize::from(slot)].enabled {
                return (cc::SLOT_NOT_ENABLED, slot, 0);
            }
        }
        let cur = x.borrow().slots[usize::from(slot)].dev.slot().state;
        if t.flag(9) {
            // Deconfigure (DC): all endpoints but the default control endpoint are disabled, the slot returns to Addressed
            if cur != st::SLOT_CONFIGURED {
                return (cc::CONTEXT_STATE, slot, 0);
            }
            {
                let mut s = x.borrow_mut();
                let sl = &mut s.slots[usize::from(slot)];
                for d in 2..32usize {
                    if sl.eps[d].take().is_some() {
                        let mut e = sl.dev.ep(d as u8);
                        e.state = st::EP_DISABLED;
                        sl.dev.set_ep(d as u8, e);
                    }
                }
                let mut sc = sl.dev.slot();
                sc.state = st::SLOT_ADDRESSED;
                sc.entries = 1;
                sl.dev.set_slot(sc);
                sl.dirty_slot = true;
                sl.eps[1].as_mut().unwrap().dirty = true;
            }
            Xhc::flush_slot(x, dma, slot).await;
            return (cc::SUCCESS, slot, 0);
        }
        if !matches!(cur, st::SLOT_ADDRESSED | st::SLOT_CONFIGURED) {
            return (cc::CONTEXT_STATE, slot, 0);
        }
        let ic = Xhc::read_input(x, dma, t.param & !0x3f, 33).await;
        let ctl = ic.ctl();
        // D = A = 1 re-initialises the endpoint (4.6.6: release the old resources, copy the new context)
        if ctl.drop & 3 != 0 {
            return (cc::PARAMETER, slot, 0);
        }
        // validate the endpoints to add (6.2.3): a valid EP Type matching the DCI direction, nonzero Max Packet Size
        for d in 2..32u8 {
            if ctl.add >> d & 1 != 0 {
                let e = ic.ep(d);
                let want_in = d & 1 != 0;
                let ok = match e.ep_type {
                    ept::ISOCH_OUT | ept::BULK_OUT | ept::INT_OUT => !want_in,
                    ept::ISOCH_IN | ept::BULK_IN | ept::INT_IN => want_in,
                    _ => false,
                };
                if !ok || e.max_packet == 0 {
                    return (cc::PARAMETER, slot, 0);
                }
            }
        }
        let mut eps_for_usb = Vec::new();
        let mut added = Vec::new();
        let port;
        {
            let mut s = x.borrow_mut();
            let fault = s.fault;
            let sl = &mut s.slots[usize::from(slot)];
            port = sl.port;
            for d in 2..32u8 {
                if ctl.drop >> d & 1 != 0 && sl.eps[usize::from(d)].is_some() {
                    sl.eps[usize::from(d)] = None;
                    let mut e = sl.dev.ep(d);
                    e.state = if fault == ModelFault::DroppedStillRunning { st::EP_RUNNING } else { st::EP_DISABLED };
                    sl.dev.set_ep(d, e);
                    sl.dirty_slot = true;
                }
                if ctl.add >> d & 1 != 0 {
                    let mut e = ic.ep(d);
                    e.state = st::EP_RUNNING;
                    sl.dev.set_ep(d, e);
                    sl.eps[usize::from(d)] = Some(EpRt { ctx: e, deq: e.tr_deq, dcs: e.dcs, dirty: true, pending: false });
                    added.push(ctx::dci_to_addr(d));
                }
            }
            if ctl.add & 1 != 0 {
                let ssc = ic.slot();
                let mut sc = sl.dev.slot();
                sc.entries = ssc.entries;
                sc.max_exit_latency = ssc.max_exit_latency;
                sc.intr_target = ssc.intr_target;
                if ssc.hub {
                    sc.hub = true;
                    sc.num_ports = ssc.num_ports;
                    sc.ttt = ssc.ttt;
                    sc.mtt = ssc.mtt;
                }
                sl.dev.set_slot(sc);
            }
            let any = (2..32).any(|d| sl.eps[d].is_some());
            let mut sc = sl.dev.slot();
            sc.state = if any { st::SLOT_CONFIGURED } else { st::SLOT_ADDRESSED };
            sl.dev.set_slot(sc);
            sl.dirty_slot = true;
            for d in 2..32usize {
                if let Some(e) = &sl.eps[d] {
                    let c = e.ctx;
                    let kind = match c.ep_type {
                        ept::ISOCH_IN | ept::ISOCH_OUT => Kind::Isoch,
                        ept::BULK_IN | ept::BULK_OUT => Kind::Bulk,
                        _ => Kind::Interrupt,
                    };
                    eps_for_usb.push((ctx::dci_to_addr(d as u8), kind, c.max_packet, c.interval));
                }
            }
        }
        usb.configure(port, &eps_for_usb);
        // an added endpoint starts with data toggle DATA0 / sequence number 0 (xHCI 2.0 4.6.6 note on alternate settings, 4.6.8)
        for a in added {
            usb.clear_toggle(port, a);
        }
        Xhc::flush_slot(x, dma, slot).await;
        (cc::SUCCESS, slot, 0)
    }

    async fn cmd_evaluate<D: Dma>(x: &RefCell<Xhc>, dma: &mut D, t: &Trb) -> (u8, u8, u32) {
        let slot = t.slot_id();
        {
            let s = x.borrow();
            let max_en = (s.config & 0xff) as u8;
            if slot == 0 || slot > max_en || slot > s.cfg.max_slots || !s.slots[usize::from(slot)].enabled {
                return (cc::SLOT_NOT_ENABLED, slot, 0);
            }
            let cur = s.slots[usize::from(slot)].dev.slot().state;
            if !matches!(cur, st::SLOT_DEFAULT | st::SLOT_ADDRESSED | st::SLOT_CONFIGURED) {
                return (cc::CONTEXT_STATE, slot, 0);
            }
        }
        let ic = Xhc::read_input(x, dma, t.param & !0x3f, 3).await;
        let ctl = ic.ctl();
        if ctl.add & !3 != 0 {
            return (cc::PARAMETER, slot, 0);
        }
        {
            let mut s = x.borrow_mut();
            let sl = &mut s.slots[usize::from(slot)];
            if ctl.add & 1 != 0 {
                let mut sc = sl.dev.slot();
                sc.max_exit_latency = ic.slot().max_exit_latency;
                sc.intr_target = ic.slot().intr_target;
                sl.dev.set_slot(sc);
                sl.dirty_slot = true;
            }
            if ctl.add & 2 != 0 {
                let mut e = sl.dev.ep(1);
                e.max_packet = ic.ep(1).max_packet;
                sl.dev.set_ep(1, e);
                sl.mps0 = e.max_packet;
                if let Some(r) = &mut sl.eps[1] {
                    r.ctx.max_packet = e.max_packet;
                    r.dirty = true;
                }
            }
        }
        Xhc::flush_slot(x, dma, slot).await;
        (cc::SUCCESS, slot, 0)
    }

    /// Write the changed parts of the output Device Context to memory.
    async fn flush_slot<D: Dma>(x: &RefCell<Xhc>, dma: &mut D, slot: u8) {
        let mut writes: Vec<(u64, Vec<u8>)> = Vec::new();
        {
            let mut s = x.borrow_mut();
            let g = s.g;
            let sl = &mut s.slots[usize::from(slot)];
            if sl.ctx_ptr == 0 {
                return;
            }
            let ptr = sl.ctx_ptr;
            // sync the runtime endpoint state into the context image
            for d in 1..32usize {
                if let Some(e) = &mut sl.eps[d] {
                    if e.dirty {
                        let mut c = sl.dev.ep(d as u8);
                        c.state = e.ctx.state;
                        c.tr_deq = e.deq;
                        c.dcs = e.dcs;
                        sl.dev.set_ep(d as u8, c);
                        writes.push((ptr + g.ep_off(d as u8) as u64, sl.dev.bytes[g.ep_off(d as u8)..g.ep_off(d as u8) + 32].to_vec()));
                        e.dirty = false;
                    }
                }
            }
            if sl.dirty_slot {
                sl.dirty_slot = false;
                writes.push((ptr, sl.dev.bytes[0..32].to_vec()));
                for d in 2..32usize {
                    // endpoints dropped / disabled are written once with the slot
                    if sl.eps[d].is_none() {
                        let o = g.ep_off(d as u8);
                        let c = sl.dev.bytes[o..o + 32].to_vec();
                        if c.iter().any(|&b| b != 0) {
                            writes.push((ptr + o as u64, c));
                        }
                    }
                }
            }
        }
        for (a, d) in writes {
            dma.write(a, &d).await;
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // transfer rings (4.9.2, 4.10)
    // ---------------------------------------------------------------------------------------------------------------

    async fn retry_pending<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U) {
        let mut todo = Vec::new();
        {
            let s = x.borrow();
            for n in 1..s.slots.len() {
                for d in 1..32usize {
                    if let Some(e) = &s.slots[n].eps[d] {
                        if e.pending && e.ctx.state == st::EP_RUNNING {
                            todo.push((n as u8, d as u8));
                        }
                    }
                }
            }
        }
        for (n, d) in todo {
            Xhc::run_endpoint(x, dma, usb, n, d).await;
        }
    }

    /// Fetch the next TRB of a ring at (`addr`, `ccs`), following Link TRBs; None when the cycle bit says the ring is empty.
    async fn fetch<D: Dma>(dma: &mut D, cur: &mut (u64, bool)) -> Option<(u64, Trb)> {
        for _ in 0..8 {
            let mut b = [0u8; 16];
            dma.read(cur.0, &mut b).await;
            let t = Trb::from_bytes(&b);
            if t.cycle() != cur.1 {
                return None;
            }
            if t.typ() == ty::LINK {
                if t.flag(1) {
                    cur.1 = !cur.1;
                }
                cur.0 = t.param & !0xf;
                continue;
            }
            let a = cur.0;
            cur.0 += 16;
            return Some((a, t));
        }
        None
    }

    async fn run_endpoint<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U, slot: u8, dci: u8) {
        let (st0, deq, dcs, ept_, mps, port, addr) = {
            let s = x.borrow();
            let max_en = (s.config & 0xff) as u8;
            if slot > max_en || slot as usize >= s.slots.len() || !s.slots[usize::from(slot)].enabled {
                return;
            }
            let sl = &s.slots[usize::from(slot)];
            let Some(e) = &sl.eps[usize::from(dci)] else { return };
            (e.ctx.state, e.deq, e.dcs, e.ctx.ep_type, e.ctx.max_packet, sl.port, sl.addr)
        };
        if st0 == st::EP_STOPPED {
            // a doorbell moves a Stopped endpoint to Running (4.8.3)
            let mut s = x.borrow_mut();
            let e = s.slots[usize::from(slot)].eps[usize::from(dci)].as_mut().unwrap();
            e.ctx.state = st::EP_RUNNING;
            e.dirty = true;
        } else if st0 != st::EP_RUNNING {
            // a Halted endpoint ignores the doorbell (4.8.3)
            return;
        }
        let mut cur = (deq, dcs);
        let mut progressed = false;
        loop {
            let start = cur;
            let Some(first) = Xhc::fetch(dma, &mut cur).await else { break };
            let res = if dci == 1 {
                Xhc::do_control(x, dma, usb, slot, dci, port, addr, &mut cur, first).await
            } else {
                Xhc::do_td(x, dma, usb, slot, dci, port, addr, ept_, mps, &mut cur, first).await
            };
            match res {
                TdRes::Done => {
                    progressed = true;
                    let mut s = x.borrow_mut();
                    let e = s.slots[usize::from(slot)].eps[usize::from(dci)].as_mut().unwrap();
                    e.deq = cur.0;
                    e.dcs = cur.1;
                    e.ctx.tr_deq = cur.0;
                    e.dirty = true;
                    e.pending = false;
                    s.stats.transfers += 1;
                }
                TdRes::Pending => {
                    let mut s = x.borrow_mut();
                    let e = s.slots[usize::from(slot)].eps[usize::from(dci)].as_mut().unwrap();
                    // keep the dequeue pointer at the start of the TD (a Link TRB in front of it is followed again)
                    e.deq = start.0;
                    e.dcs = start.1;
                    e.pending = true;
                    break;
                }
                TdRes::Errored => {
                    let mut s = x.borrow_mut();
                    let e = s.slots[usize::from(slot)].eps[usize::from(dci)].as_mut().unwrap();
                    e.deq = start.0;
                    e.dcs = start.1;
                    e.ctx.state = st::EP_ERROR;
                    e.dirty = true;
                    e.pending = false;
                    s.stats.errors += 1;
                    break;
                }
                TdRes::Halted => {
                    let mut s = x.borrow_mut();
                    let fault = s.fault;
                    let e = s.slots[usize::from(slot)].eps[usize::from(dci)].as_mut().unwrap();
                    e.deq = start.0;
                    e.dcs = start.1;
                    e.ctx.state = if fault == ModelFault::HaltNotRecorded { st::EP_RUNNING } else { st::EP_HALTED };
                    e.dirty = true;
                    e.pending = false;
                    s.stats.errors += 1;
                    break;
                }
            }
        }
        let _ = progressed;
        Xhc::flush_slot(x, dma, slot).await;
    }

    async fn gather<D: Dma>(dma: &mut D, trbs: &[(u64, Trb)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (_, t) in trbs {
            if t.idt() {
                out.extend_from_slice(&t.param.to_le_bytes()[..t.len().min(8) as usize]);
            } else if !t.is_empty() {
                let mut b = vec![0u8; t.len() as usize];
                dma.read(t.param, &mut b).await;
                out.extend_from_slice(&b);
            }
        }
        out
    }

    /// Scatter received bytes over the TRBs; returns (bytes placed, index of the TRB where the data ended).
    async fn scatter<D: Dma>(dma: &mut D, trbs: &[(u64, Trb)], data: &[u8]) -> usize {
        let mut off = 0usize;
        let mut last = 0usize;
        for (i, (_, t)) in trbs.iter().enumerate() {
            let n = (t.len() as usize).min(data.len() - off);
            if n > 0 {
                dma.write(t.param, &data[off..off + n]).await;
                off += n;
                last = i;
            }
            if off >= data.len() {
                break;
            }
        }
        last
    }

    async fn xfer_event<D: Dma>(x: &RefCell<Xhc>, dma: &mut D, slot: u8, dci: u8, addr: u64, t: &Trb, code: u8, residual: u32, ed: Option<u64>) {
        let mut ptr = addr;
        let mut res = residual;
        let f = x.borrow().fault;
        if f == ModelFault::ResidualTooBig && code == cc::SUCCESS {
            res = t.len() + 8;
        }
        if f == ModelFault::ResidualOffByOne && code == cc::SUCCESS {
            res = t.len() + 1;
        }
        if f == ModelFault::XferEventPtr {
            ptr = 0x10;
        }
        // the endpoint's new state is in the Output Endpoint Context before the event is visible (4.10.2.1)
        if matches!(code, cc::STALL | cc::USB_TRANSACTION | cc::BABBLE | cc::TRB_ERROR) {
            {
                let mut s = x.borrow_mut();
                let fault = s.fault;
                if let Some(e) = s.slots[usize::from(slot)].eps[usize::from(dci)].as_mut() {
                    if code == cc::TRB_ERROR {
                        e.ctx.state = st::EP_ERROR;
                    } else if fault != ModelFault::HaltNotRecorded {
                        e.ctx.state = st::EP_HALTED;
                    }
                    e.dirty = true;
                }
            }
            Xhc::flush_slot(x, dma, slot).await;
        }
        let mut ev = Trb::transfer_event(ptr, code, res, slot, dci, false);
        if let Some(d) = ed {
            ev.param = d;
            ev.control |= 1 << 2;
            ev.status &= 0xff00_0000;
        }
        let ir = if t.is_transfer() { t.intr_target() as usize } else { 0 };
        Xhc::event_now(x, dma, ir, ev).await;
    }

    fn code_of(e: &UsbErr) -> u8 {
        match e {
            UsbErr::Stall => cc::STALL,
            UsbErr::Timeout => cc::USB_TRANSACTION,
            UsbErr::Nak => cc::SUCCESS,
            UsbErr::Protocol(_) => cc::USB_TRANSACTION,
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn do_control<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U, slot: u8, dci: u8, port: u8, addr: u8, cur: &mut (u64, bool), first: (u64, Trb)) -> TdRes {
        if first.1.typ() != ty::SETUP {
            // a control TD starts with a Setup Stage TRB (4.11.2.2)
            Xhc::xfer_event(x, dma, slot, dci, first.0, &first.1, cc::TRB_ERROR, 0, None).await;
            return TdRes::Errored;
        }
        let setup = first.1.param.to_le_bytes();
        if setup[0] == 0 && setup[1] == 5 {
            // the xHC never forwards SET_ADDRESS from the default control ring (4.6.5, Note): TRB Error
            Xhc::xfer_event(x, dma, slot, dci, first.0, &first.1, cc::TRB_ERROR, 0, None).await;
            // consume the rest of the TD so the ring stays consistent
            loop {
                let Some((_, t)) = Xhc::fetch(dma, cur).await else { break };
                if t.typ() == ty::STATUS {
                    break;
                }
            }
            return TdRes::Errored;
        }
        let mut data: Vec<(u64, Trb)> = Vec::new();
        let mut others: Vec<(u64, Trb)> = vec![first];
        let status;
        loop {
            let Some((a, t)) = Xhc::fetch(dma, cur).await else { return TdRes::Pending };
            match t.typ() {
                ty::DATA | ty::NORMAL => {
                    data.push((a, t));
                    others.push((a, t));
                }
                ty::EVENT_DATA => others.push((a, t)),
                ty::STATUS => {
                    status = (a, t);
                    others.push((a, t));
                    break;
                }
                _ => {
                    Xhc::xfer_event(x, dma, slot, dci, a, &t, cc::TRB_ERROR, 0, None).await;
                    return TdRes::Errored;
                }
            }
        }
        // a trailing Event Data TRB after the status stage is part of the TD
        let dir_in = setup[0] & 0x80 != 0;
        let wlen = u16::from_le_bytes([setup[6], setup[7]]);
        let mps0 = x.borrow().slots[usize::from(slot)].mps0;
        let out = if !dir_in { Xhc::gather(dma, &data).await } else { Vec::new() };
        let r = usb.control(port, addr, mps0, setup, &out).await;
        match r {
            Ok(got) => {
                let want = data.iter().map(|(_, t)| t.len() as usize).sum::<usize>().min(usize::from(wlen));
                let got = if dir_in { got[..got.len().min(want)].to_vec() } else { got };
                let mut st_data = cc::SUCCESS;
                let mut residual = 0u32;
                if dir_in {
                    Xhc::scatter(dma, &data, &got).await;
                    x.borrow_mut().stats.bytes_in += got.len() as u64;
                    if got.len() < want {
                        st_data = cc::SHORT_PACKET;
                        residual = (want - got.len()) as u32;
                        x.borrow_mut().stats.short_packets += 1;
                    }
                } else {
                    x.borrow_mut().stats.bytes_out += out.len() as u64;
                }
                // events: Data stage IOC (or ISP short packet), Status stage IOC, Event Data TRBs
                for (a, t) in &data {
                    if t.ioc() && (t.typ() == ty::DATA || t.typ() == ty::NORMAL) && !t.chain() {
                        let isp_short = st_data == cc::SHORT_PACKET;
                        Xhc::xfer_event(x, dma, slot, dci, *a, t, st_data, if isp_short { residual } else { 0 }, None).await;
                    } else if st_data == cc::SHORT_PACKET && t.isp() && t.typ() == ty::DATA && !t.ioc() {
                        Xhc::xfer_event(x, dma, slot, dci, *a, t, st_data, residual, None).await;
                    }
                }
                for (a, t) in &others {
                    if t.typ() == ty::EVENT_DATA && t.ioc() {
                        Xhc::xfer_event(x, dma, slot, dci, *a, t, cc::SUCCESS, 0, Some(t.param)).await;
                    }
                }
                if status.1.ioc() {
                    Xhc::xfer_event(x, dma, slot, dci, status.0, &status.1, cc::SUCCESS, 0, None).await;
                }
                TdRes::Done
            }
            Err(UsbErr::Nak) => TdRes::Pending,
            Err(e) => {
                let code = Xhc::code_of(&e);
                let bad = if data.is_empty() { first } else { data[0] };
                Xhc::xfer_event(x, dma, slot, dci, bad.0, &bad.1, code, bad.1.len(), None).await;
                TdRes::Halted
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn do_td<D: Dma, U: UsbBackend>(x: &RefCell<Xhc>, dma: &mut D, usb: &mut U, slot: u8, dci: u8, port: u8, addr: u8, ept_: u8, mps: u16, cur: &mut (u64, bool), first: (u64, Trb)) -> TdRes {
        let kind = match ept_ {
            ept::ISOCH_IN | ept::ISOCH_OUT => Kind::Isoch,
            ept::BULK_IN | ept::BULK_OUT => Kind::Bulk,
            _ => Kind::Interrupt,
        };
        let _ = mps;
        // collect the TD: TRBs up to the first one without the Chain bit
        let mut trbs = vec![first];
        let mut t = first.1;
        while t.chain() || t.typ() == ty::LINK {
            let Some(n) = Xhc::fetch(dma, cur).await else { return TdRes::Pending };
            trbs.push(n);
            t = n.1;
        }
        // an Event Data TRB following the chained buffers belongs to the TD
        let bad = trbs.iter().find(|(_, t)| !matches!(t.typ(), ty::NORMAL | ty::ISOCH | ty::EVENT_DATA));
        if let Some(&(a, tt)) = bad {
            Xhc::xfer_event(x, dma, slot, dci, a, &tt, cc::TRB_ERROR, 0, None).await;
            return TdRes::Errored;
        }
        let bufs: Vec<(u64, Trb)> = trbs.iter().copied().filter(|(_, t)| t.typ() != ty::EVENT_DATA).collect();
        let total: usize = bufs.iter().map(|(_, t)| t.len() as usize).sum();
        let ep_addr = ctx::dci_to_addr(dci);
        let is_in = ep_addr & 0x80 != 0;
        let last = *bufs.last().unwrap();
        let stall_hook = x.borrow().hook[0];
        usb.set_stall(if stall_hook != 0 { Some(stall_hook as u8) } else { None });
        let res: Result<Vec<u8>, UsbErr> = if is_in {
            usb.input(port, addr, ep_addr & 0xf, kind, total).await
        } else {
            let data = Xhc::gather(dma, &bufs).await;
            usb.out(port, addr, ep_addr & 0xf, kind, &data).await.map(|_| data)
        };
        match res {
            Ok(data) => {
                let mut code = cc::SUCCESS;
                let mut residual = 0u32;
                let mut ended_at = bufs.len() - 1;
                if is_in {
                    let data = if data.len() > total { data[..total].to_vec() } else { data };
                    ended_at = Xhc::scatter(dma, &bufs, &data).await;
                    x.borrow_mut().stats.bytes_in += data.len() as u64;
                    if data.len() < total {
                        code = cc::SHORT_PACKET;
                        residual = (total - data.len()) as u32;
                        x.borrow_mut().stats.short_packets += 1;
                    }
                } else {
                    x.borrow_mut().stats.bytes_out += data.len() as u64;
                }
                if code == cc::SHORT_PACKET {
                    // event on the TRB where the data ended if it has ISP, else on the last TRB if it has IOC (4.10.1.1)
                    let at = bufs[ended_at];
                    let used: usize = bufs[..ended_at].iter().map(|(_, t)| t.len() as usize).sum();
                    let sent = total - residual as usize;
                    let res_here = (at.1.len() as usize).saturating_sub(sent - used) as u32;
                    if at.1.isp() {
                        Xhc::xfer_event(x, dma, slot, dci, at.0, &at.1, code, res_here, None).await;
                    } else if last.1.ioc() {
                        Xhc::xfer_event(x, dma, slot, dci, last.0, &last.1, code, residual, None).await;
                    }
                } else if last.1.ioc() {
                    Xhc::xfer_event(x, dma, slot, dci, last.0, &last.1, code, residual, None).await;
                }
                for (a, t) in &trbs {
                    if t.typ() == ty::EVENT_DATA && t.ioc() {
                        Xhc::xfer_event(x, dma, slot, dci, *a, t, cc::SUCCESS, 0, Some(t.param)).await;
                    }
                }
                TdRes::Done
            }
            Err(UsbErr::Nak) => TdRes::Pending,
            Err(e) => {
                let code = Xhc::code_of(&e);
                Xhc::xfer_event(x, dma, slot, dci, first.0, &first.1, code, total as u32, None).await;
                TdRes::Halted
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // test / shell access
    // ---------------------------------------------------------------------------------------------------------------

    pub fn usbsts_hch(&self) -> bool {
        self.usbsts & usbsts::HCH != 0
    }
    pub fn slot_state(&self, slot: u8) -> u8 {
        self.slots[usize::from(slot)].dev.slot().state
    }
    pub fn ep_state(&self, slot: u8, dci: u8) -> u8 {
        self.slots[usize::from(slot)].eps[usize::from(dci)].as_ref().map_or(st::EP_DISABLED, |e| e.ctx.state)
    }
    pub fn portsc(&self, port: u8) -> u32 {
        self.ports[usize::from(port) - 1].sc
    }
    /// Level of interrupter `n`'s interrupt line (IP and IE and INTE).
    pub fn irq_level(&self, n: usize) -> bool {
        let i = &self.intr[n];
        i.iman & iman::IP != 0 && i.iman & iman::IE != 0 && self.usbcmd & usbcmd::INTE != 0
    }
}

enum TdRes {
    Done,
    Pending,
    Halted,
    /// A TRB Error: the endpoint goes to the Error state (4.8.3)
    Errored,
}

impl Intr {
    fn new() -> Intr {
        Intr { iman: 0, imod: 4000, erstsz: 0, erstba: 0, erdp: 0, segs: Vec::new(), seg: 0, off: 0, ccs: true, started: false, full_reported: false, imodc: 0, int_pending: false, evq: VecDeque::new() }
    }
}
