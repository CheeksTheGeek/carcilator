// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An xHCI host-controller driver written the way a system software driver follows xHCI 2.0 chapter 4: capability walk and BIOS
//! hand-off, controller reset, DCBAA / scratchpads / command ring / event ring set-up, root port reset, device slot enabling and
//! addressing, configuration, control / bulk / interrupt / isochronous transfers, endpoint error recovery. It talks to the controller
//! only through [`HostIf`] (BAR register accesses, host memory, time), so the same program runs against the behavioural model and,
//! as a Carcilator host program, over a PCIe BAR to controller RTL.
//!
//! [`DrvFault`] makes the driver break exactly one driver-visible rule (see `checker.rs`); the negative tests and the fault runs of
//! `tools/usbhc/run_all.sh` use it.

use super::ctx::{self, EpCtx, Geom, InputCtl, InputCtx, SlotCtx, dci, ept, speed};
use super::regs::*;
use super::trb::{Trb, cc, ty};
use crate::mem::HostIf;
use std::collections::{HashMap, VecDeque};

pub mod ext;
pub use ext::Topo;

/// One driver defect (at most one is active per run); each makes the driver break the named rule of `checker.rs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrvFault {
    #[default]
    None,
    /// XHCI-R1: set Run/Stop before DCBAAP, CRCR and the event ring are programmed.
    RunBeforeInit,
    /// XHCI-R2: write an operational register right after HCRST, before CNR clears.
    WriteDuringReset,
    /// XHCI-R3: CONFIG.MaxSlotsEn above MaxSlots.
    MaxSlotsEnTooBig,
    /// XHCI-R4: DCBAAP not 64-byte aligned.
    DcbaapMisaligned,
    /// XHCI-R5: command ring pointer not 64-byte aligned.
    CrcrMisaligned,
    /// XHCI-R6: ERSTSZ above the controller's ERST maximum.
    ErstszTooBig,
    /// XHCI-R7: ERSTBA written before ERSTSZ and ERDP.
    ErstbaFirst,
    /// XHCI-R8: ERSTBA not 64-byte aligned.
    ErstbaMisaligned,
    /// XHCI-R9: an ERST entry whose segment holds fewer than 16 TRBs.
    ErstSegSmall,
    /// XHCI-R10: ERDP advanced past events the driver has not read.
    ErdpAhead,
    /// XHCI-D1: the host controller doorbell written with a nonzero target.
    DoorbellTarget,
    /// XHCI-D1: a device slot doorbell written with target 0.
    SlotDoorbellTarget0,
    /// XHCI-D2: a doorbell of a slot the driver never enabled.
    DoorbellUnenabledSlot,
    /// XHCI-T1: a command TRB written with the wrong cycle bit before the doorbell.
    CmdCycleBad,
    /// XHCI-T1: a transfer TRB written with the wrong cycle bit before the doorbell.
    XferCycleBad,
    /// XHCI-T2: the Link TRB of a transfer ring without Toggle Cycle.
    LinkNoToggle,
    /// XHCI-T3: a data buffer that spans a 64 KB boundary in one TRB.
    Buf64kCross,
    /// XHCI-T4: a TRB Transfer Length above 64 KB.
    TrbLenTooBig,
    /// XHCI-T5: a wrong TD Size.
    TdSizeWrong,
    /// XHCI-T6: a Setup Stage TRB without IDT.
    SetupNotIdt,
    /// XHCI-T7: a Transfer Type that does not match the data stage.
    TrtWrong,
    /// XHCI-T8: a Status Stage in the direction of the data stage.
    StatusDirWrong,
    /// XHCI-C1: Address Device without the A1 (EP0) add flag.
    AddrDevNoA1,
    /// XHCI-C2: Configure Endpoint with the D1 drop flag set.
    ConfigDropEp0,
    /// XHCI-C3: Slot Context Entries below the highest endpoint added.
    EntriesTooSmall,
    /// XHCI-C4: an Endpoint Context type of the wrong direction for its DCI.
    EpTypeWrongDir,
    /// XHCI-C5: an Endpoint Context with Max Packet Size 0.
    EpMpsZero,
    /// XHCI-C6: Address Device with Root Hub Port Number 0.
    RootPortZero,
    /// XHCI-C7: an illegal EP0 Max Packet Size for the speed.
    Ep0MpsIllegal,
    /// XHCI-C8: Input Context Pointer not 64-byte aligned.
    InCtxMisaligned,
    /// XHCI-C9: a slot command with Slot ID 0.
    SlotIdZero,
    /// XHCI-C10: Reset Endpoint on an endpoint that is not Halted.
    ResetEpNotHalted,
    /// XHCI-C11: Set TR Dequeue Pointer on a Running endpoint.
    SetTrDeqRunning,
    /// XHCI-C12: Configure Endpoint on a slot that was never addressed.
    ConfigBeforeAddress,
    /// XHCI-C13: CRCR written while the command ring is running.
    CrcrWhileRunning,
    /// XHCI-T9: SET_ADDRESS queued on the Default Control Endpoint ring.
    SetAddressOnRing,
    /// XHCI-P1: PORTSC written with a change bit set that was not read as set.
    PortscClearsUnseen,
    /// XHCI-P2: Address Device before the root port is enabled.
    AddressBeforeEnable,
    /// XHCI-S1: Max Primary Streams in the Endpoint Context of an endpoint of a device that is not SuperSpeed.
    StreamsNonSs,
    /// XHCI-S2: Max Primary Streams above HCCPARAMS1.MaxPSASize.
    StreamsTooMany,
    /// XHCI-S3: a doorbell of a streams endpoint with the reserved Stream ID 65535.
    StreamIdReserved,
    /// XHCI-S4: a doorbell that selects a Stream Context whose Stream Context Type is not valid for its array.
    StreamCtxBadType,
    /// XHCI-H1: a Route String with a hole (a zero nibble below a nonzero one).
    RouteHole,
    /// XHCI-H2: a hub Slot Context with Hub = 1 and Number of Ports 0.
    HubNoPorts,
    /// XHCI-H3: a Full-speed device behind a High-speed hub without the hub's slot and port in its Slot Context.
    TtMissing,
    /// XHCI-H4: Parent Hub Slot ID naming a slot that is not a hub.
    ParentNotHub,
    /// XHCI-L1: a Port Link State request written without the Write Strobe.
    PlsNoStrobe,
    /// XHCI-L2: a suspend request for a port that is not enabled.
    SuspendDisabledPort,
    /// XHCI-L3: a U1 Timeout in the reserved range 80h - FEh.
    U1TimeoutReserved,
    /// XHCI-L4: an L1 request with PORTPMSC.L1 Device Slot 0.
    L1SlotZero,
    /// XHCI-L5: a port suspended with its endpoints still running.
    SuspendRunning,
    /// XHCI-E1: a TRB with BEI and without IOC.
    BeiNoIoc,
    /// XHCI-E2: a TRB with ENT that is not followed by an Event Data TRB.
    EntNoEventData,
    /// XHCI-I1: an interrupt endpoint with an Interval outside the range of Table 6-12.
    IntervalOutOfRange,
    /// XHCI-I2: an interrupt endpoint with a Max ESIT Payload below its Max Packet Size.
    EsitTooSmall,
    /// XHCI-L6: Hardware LPM with HIRD mode 1 and a BESL not smaller than BESLD.
    HleBeslOrder,
    /// XHCI-L7: an L1 request written while Hardware LPM is enabled.
    L1WhileHle,
    /// XHCI-L8: Hardware LPM enabled while the slot's Max Exit Latency is 0.
    HleNoLatency,
}

impl DrvFault {
    pub const ALL: &'static [DrvFault] = &[
        DrvFault::RunBeforeInit, DrvFault::WriteDuringReset, DrvFault::MaxSlotsEnTooBig, DrvFault::DcbaapMisaligned, DrvFault::CrcrMisaligned,
        DrvFault::ErstszTooBig, DrvFault::ErstbaFirst, DrvFault::ErstbaMisaligned, DrvFault::ErstSegSmall, DrvFault::ErdpAhead, DrvFault::DoorbellTarget,
        DrvFault::SlotDoorbellTarget0, DrvFault::DoorbellUnenabledSlot, DrvFault::CmdCycleBad, DrvFault::XferCycleBad, DrvFault::LinkNoToggle,
        DrvFault::Buf64kCross, DrvFault::TrbLenTooBig, DrvFault::TdSizeWrong, DrvFault::SetupNotIdt, DrvFault::TrtWrong, DrvFault::StatusDirWrong,
        DrvFault::AddrDevNoA1, DrvFault::ConfigDropEp0, DrvFault::EntriesTooSmall, DrvFault::EpTypeWrongDir, DrvFault::EpMpsZero, DrvFault::RootPortZero,
        DrvFault::Ep0MpsIllegal, DrvFault::InCtxMisaligned, DrvFault::SlotIdZero, DrvFault::ResetEpNotHalted, DrvFault::SetTrDeqRunning,
        DrvFault::ConfigBeforeAddress, DrvFault::CrcrWhileRunning, DrvFault::SetAddressOnRing, DrvFault::PortscClearsUnseen, DrvFault::AddressBeforeEnable,
        DrvFault::StreamsNonSs, DrvFault::StreamsTooMany, DrvFault::StreamIdReserved, DrvFault::StreamCtxBadType, DrvFault::RouteHole, DrvFault::HubNoPorts,
        DrvFault::TtMissing, DrvFault::ParentNotHub, DrvFault::PlsNoStrobe, DrvFault::SuspendDisabledPort, DrvFault::U1TimeoutReserved, DrvFault::L1SlotZero,
        DrvFault::SuspendRunning, DrvFault::BeiNoIoc, DrvFault::EntNoEventData, DrvFault::IntervalOutOfRange, DrvFault::EsitTooSmall,
        DrvFault::HleBeslOrder, DrvFault::L1WhileHle, DrvFault::HleNoLatency,
    ];
    /// The fault named `s` (its variant name; `None` and the empty string are no fault).
    pub fn parse(s: &str) -> Option<DrvFault> {
        if s.is_empty() || s == "None" {
            return Some(DrvFault::None);
        }
        DrvFault::ALL.iter().copied().find(|f| format!("{f:?}") == s)
    }
}

/// A command completion.
#[derive(Clone, Copy, Debug)]
pub struct CmdDone {
    pub code: u8,
    pub slot: u8,
    pub param: u32,
    pub ptr: u64,
}

/// A transfer event.
#[derive(Clone, Copy, Debug)]
pub struct XferEv {
    pub slot: u8,
    pub ep_id: u8,
    pub code: u8,
    pub residual: u32,
    pub ptr: u64,
    pub ed: bool,
}

/// Result of a transfer.
#[derive(Clone, Debug)]
pub struct XferDone {
    pub code: u8,
    pub residual: u32,
    /// Data read (IN transfers).
    pub data: Vec<u8>,
}

/// A TRB ring the driver produces into (command and transfer rings).
#[derive(Clone, Debug)]
pub struct Ring {
    pub base: u64,
    /// TRBs including the Link TRB at the end.
    pub size: usize,
    pub enq: usize,
    pub pcs: bool,
}

impl Ring {
    pub fn addr(&self, i: usize) -> u64 {
        self.base + 16 * i as u64
    }
}

#[derive(Clone, Debug)]
pub struct EpInfo {
    pub ring: Ring,
    pub mps: u16,
    pub ep_type: u8,
    pub interval: u8,
    pub addr: u8,
}

#[derive(Clone, Debug)]
pub struct SlotInfo {
    pub id: u8,
    pub port: u8,
    pub speed: u8,
    pub dev_ctx: u64,
    pub in_ctx: u64,
    pub eps: Vec<Option<EpInfo>>,
    pub mps0: u16,
}

/// Capabilities read from the controller.
#[derive(Clone, Debug, Default)]
pub struct Caps {
    pub caplength: u64,
    pub hciversion: u32,
    pub max_slots: u8,
    pub max_intrs: u16,
    pub max_ports: u8,
    pub erst_max: u8,
    pub scratchpads: u32,
    pub csz64: bool,
    pub ac64: bool,
    pub dboff: u64,
    pub rtsoff: u64,
    pub xecp: u64,
    pub legacy: Option<u64>,
    pub dbc: Option<u64>,
    /// (first port, count, major revision) per Supported Protocol capability.
    pub protocols: Vec<(u8, u8, u8)>,
}

pub type Res<T> = Result<T, String>;

/// The driver.
pub struct XhciDriver<H: HostIf> {
    pub h: H,
    pub fault: DrvFault,
    pub caps: Caps,
    pub g: Geom,
    alloc_next: u64,
    pub cmd: Ring,
    ev_base: u64,
    ev_size: usize,
    ev_deq: usize,
    ev_ccs: bool,
    dcbaa: u64,
    pub slots: Vec<Option<SlotInfo>>,
    pub xfer_events: VecDeque<XferEv>,
    pub port_events: VecDeque<u8>,
    pub cmd_events: VecDeque<CmdDone>,
    fault_done: bool,
    pub poll_clocks: u64,
    pub events_seen: u64,
    /// Wait for the interrupt (MSI) between event polls instead of just letting time pass.
    pub use_irq: bool,
    pub irqs: u32,
    /// Do not update ERDP while polling events (a test of the Event Ring Full condition, 4.9.4.1).
    pub defer_erdp: bool,
    /// Interrupt moderation interval written to IMOD (250 ns units).
    pub imod: u32,
    /// The Transfer Rings of the streams set up by `configure_streams`, by (slot, DCI, Stream ID).
    pub stream_rings: HashMap<(u8, u8, u16), ext::StreamInfo>,
    /// Event polls a command or a transfer is waited for before the driver gives up (a pin-level link makes a bus reset take 150000 controller clocks and more).
    pub poll_limit: u32,
}

const CMD_RING_TRBS: usize = 64;
const XFER_RING_TRBS: usize = 64;
const EV_RING_TRBS: usize = 256;

/// The endpoints of alternate setting `alt` of the first interface in a configuration descriptor, as `(address, USB transfer type,
/// max packet size, interval)`. Setting 1 lists only the endpoints it adds to setting 0 (the isochronous ones).
pub fn alt_endpoints(cfg: &[u8], alt: u8) -> Vec<(u8, u8, u16, u8)> {
    let mut out = Vec::new();
    let mut cur_alt = 0u8;
    let mut i = 0;
    while i + 2 <= cfg.len() {
        let (l, t) = (usize::from(cfg[i]), cfg[i + 1]);
        if l < 2 || i + l > cfg.len() {
            break;
        }
        if t == 4 && l >= 9 {
            cur_alt = cfg[i + 3];
        } else if t == 5 && l >= 7 && cur_alt == alt {
            out.push((cfg[i + 2], cfg[i + 3] & 3, u16::from_le_bytes([cfg[i + 4], cfg[i + 5]]) & 0x7ff, cfg[i + 6]));
        }
        i += l;
    }
    out
}

fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

impl<H: HostIf> XhciDriver<H> {
    /// `dma_base`: start of the host memory the driver may use for its structures and buffers.
    pub fn new(h: H, dma_base: u64) -> XhciDriver<H> {
        XhciDriver {
            h,
            fault: DrvFault::None,
            caps: Caps::default(),
            g: Geom::new(false),
            alloc_next: dma_base,
            cmd: Ring { base: 0, size: 0, enq: 0, pcs: true },
            ev_base: 0,
            ev_size: 0,
            ev_deq: 0,
            ev_ccs: true,
            dcbaa: 0,
            slots: Vec::new(),
            xfer_events: VecDeque::new(),
            port_events: VecDeque::new(),
            cmd_events: VecDeque::new(),
            fault_done: false,
            poll_clocks: 8,
            events_seen: 0,
            use_irq: false,
            irqs: 0,
            defer_erdp: false,
            imod: 0,
            stream_rings: HashMap::new(),
            poll_limit: 60000,
        }
    }

    /// True once for the active fault `f` (a defect is injected at its first opportunity only).
    fn fire(&mut self, f: DrvFault) -> bool {
        if self.fault == f && !self.fault_done {
            self.fault_done = true;
            true
        } else {
            false
        }
    }

    /// Allocate zeroed host memory (never across a 64 KB boundary when it fits in 64 KB, Table 6-1).
    pub fn alloc(&mut self, size: usize, align: u64) -> u64 {
        let mut a = align_up(self.alloc_next, align.max(16));
        if size <= 0x10000 && (a & 0xffff) + size as u64 > 0x10000 {
            a = align_up(a, 0x10000);
        }
        self.alloc_next = a + size as u64;
        self.h.mwrite(a, &vec![0u8; size]);
        a
    }

    /// Let time pass while waiting for the controller: until its interrupt in IRQ mode (a driver sleeps on the MSI), else a poll interval.
    async fn idle(&mut self) {
        if self.use_irq {
            if self.h.wait_irq(self.poll_clocks * 16).await {
                self.irqs += 1;
            }
        } else {
            self.h.wait(self.poll_clocks).await;
        }
    }

    async fn rd(&mut self, off: u64) -> Res<u32> {
        self.h.r32(off).await
    }
    async fn wr(&mut self, off: u64, v: u32) -> Res<()> {
        self.h.w32(off, v).await
    }
    async fn wr64(&mut self, off: u64, v: u64) -> Res<()> {
        self.wr(off, v as u32).await?;
        self.wr(off + 4, (v >> 32) as u32).await
    }
    fn op(&self, r: u64) -> u64 {
        self.caps.caplength + r
    }
    fn ir(&self, n: u16, r: u64) -> u64 {
        self.caps.rtsoff + rt::IR_BASE + rt::IR_STRIDE * u64::from(n) + r
    }

    async fn wait_for(&mut self, what: &str, off: u64, mask: u32, want: u32) -> Res<u32> {
        for _ in 0..4000 {
            let v = self.rd(off).await?;
            if v & mask == want {
                return Ok(v);
            }
            self.h.wait(self.poll_clocks).await;
        }
        Err(format!("timeout waiting for {what} (register {off:#x} & {mask:#x} == {want:#x})"))
    }

    // ---------------------------------------------------------------------------------------------------------------
    // 4.2 initialisation
    // ---------------------------------------------------------------------------------------------------------------

    /// Read the capability registers and walk the extended capability list (7).
    pub async fn probe(&mut self) -> Res<()> {
        let w0 = self.rd(0).await?;
        let c = &mut self.caps;
        c.caplength = u64::from(w0 & 0xff);
        c.hciversion = w0 >> 16;
        let h1 = self.rd(cap::HCSPARAMS1).await?;
        let h2 = self.rd(cap::HCSPARAMS2).await?;
        let cp1 = self.rd(cap::HCCPARAMS1).await?;
        let db = self.rd(cap::DBOFF).await?;
        let rtsoff = self.rd(cap::RTSOFF).await?;
        let c = &mut self.caps;
        c.max_slots = h1 as u8;
        c.max_intrs = ((h1 >> 8) & 0x7ff) as u16;
        c.max_ports = (h1 >> 24) as u8;
        c.erst_max = ((h2 >> 4) & 0xf) as u8;
        c.scratchpads = ((h2 >> 21) & 0x1f) << 5 | ((h2 >> 27) & 0x1f);
        c.ac64 = cp1 & 1 != 0;
        c.csz64 = cp1 & 4 != 0;
        c.xecp = u64::from(cp1 >> 16) * 4;
        c.dboff = u64::from(db & !3);
        c.rtsoff = u64::from(rtsoff & !0x1f);
        self.g = Geom::new(self.caps.csz64);
        // extended capabilities: each has ID in bits 7:0 and the offset of the next in dwords in bits 15:8 (7)
        let mut off = self.caps.xecp;
        for _ in 0..32 {
            if off == 0 {
                break;
            }
            let w = self.rd(off).await?;
            let id = (w & 0xff) as u8;
            match id {
                xcap::LEGACY => self.caps.legacy = Some(off),
                xcap::DEBUG => self.caps.dbc = Some(off),
                xcap::PROTOCOL => {
                    let rev = (w >> 24) as u8;
                    let w2 = self.rd(off + 8).await?;
                    self.caps.protocols.push(((w2 & 0xff) as u8, ((w2 >> 8) & 0xff) as u8, rev));
                }
                _ => {}
            }
            let next = u64::from((w >> 8) & 0xff) * 4;
            if next == 0 {
                break;
            }
            off += next;
        }
        Ok(())
    }

    /// BIOS to OS hand-off (4.22.1): set the OS Owned Semaphore, wait for the BIOS Owned Semaphore to clear.
    pub async fn bios_handoff(&mut self) -> Res<()> {
        let Some(l) = self.caps.legacy else { return Ok(()) };
        let v = self.rd(l).await?;
        if v & legsup::BIOS_OWNED != 0 {
            self.wr(l, v | legsup::OS_OWNED).await?;
            self.wait_for("BIOS hand-off", l, legsup::BIOS_OWNED, 0).await?;
        }
        Ok(())
    }

    /// Bring the controller from reset to running with the command ring and event ring 0 set up (4.2).
    pub async fn init(&mut self) -> Res<()> {
        self.probe().await?;
        self.bios_handoff().await?;
        let usbcmd = self.op(op::USBCMD);
        let usbsts = self.op(op::USBSTS);
        // halt, reset
        let c = self.rd(usbcmd).await?;
        if c & usbcmd::RS != 0 {
            self.wr(usbcmd, c & !usbcmd::RS).await?;
        }
        self.wait_for("HCH", usbsts, usbsts::HCH, usbsts::HCH).await?;
        self.wr(usbcmd, usbcmd::HCRST).await?;
        if self.fire(DrvFault::WriteDuringReset) {
            // too early: CNR is still set
            self.wr(self.op(op::DNCTRL), 2).await?;
        }
        self.wait_for("HCRST", usbcmd, usbcmd::HCRST, 0).await?;
        self.wait_for("CNR", usbsts, usbsts::CNR, 0).await?;

        let early = self.fault == DrvFault::RunBeforeInit && !self.fault_done;
        if early {
            self.fault_done = true;
            self.wr(usbcmd, usbcmd::RS).await?;
        }
        let max_en = if self.fire(DrvFault::MaxSlotsEnTooBig) { self.caps.max_slots.wrapping_add(1) } else { self.caps.max_slots };
        let cfg_slots = self.caps.max_slots;
        self.wr(self.op(op::CONFIG), u32::from(max_en)).await?;
        if max_en != cfg_slots {
            // put the legal value back
            self.wr(self.op(op::CONFIG), u32::from(cfg_slots)).await?;
        }
        self.slots = vec![None; usize::from(cfg_slots) + 1];

        // DCBAA and scratchpads (6.1, 6.6)
        self.dcbaa = self.alloc((usize::from(cfg_slots) + 1) * 8, 64);
        let sp = self.caps.scratchpads;
        if sp > 0 {
            let arr = self.alloc(sp as usize * 8, 64);
            for i in 0..sp {
                let pg = self.alloc(4096, 4096);
                self.h.mwrite(arr + 8 * u64::from(i), &pg.to_le_bytes());
            }
            self.h.mwrite(self.dcbaa, &arr.to_le_bytes());
        }
        let mut dcb = self.dcbaa;
        if self.fire(DrvFault::DcbaapMisaligned) {
            dcb |= 0x20;
        }
        self.wr64(self.op(op::DCBAAP), dcb).await?;

        // command ring (4.9.3)
        let cmd_base = self.alloc(CMD_RING_TRBS * 16, 64);
        self.cmd = self.new_ring(cmd_base, CMD_RING_TRBS, true);
        let mut crcr = cmd_base | 1;
        if self.fire(DrvFault::CrcrMisaligned) {
            crcr |= 0x10;
        }
        self.wr64(self.op(op::CRCR), crcr).await?;

        // event ring 0 (4.9.4)
        let ev_size = EV_RING_TRBS;
        let ev_base = self.alloc(ev_size * 16, 64);
        let erst = self.alloc(16, 64);
        let seg_trbs = if self.fault == DrvFault::ErstSegSmall && !self.fault_done { 8 } else { ev_size as u32 };
        let mut e = [0u8; 16];
        e[0..8].copy_from_slice(&ev_base.to_le_bytes());
        e[8..12].copy_from_slice(&seg_trbs.to_le_bytes());
        self.h.mwrite(erst, &e);
        self.ev_base = ev_base;
        self.ev_size = if seg_trbs == 8 { 8 } else { ev_size };
        self.ev_deq = 0;
        self.ev_ccs = true;
        if self.fault == DrvFault::ErstSegSmall {
            self.fault_done = true;
        }
        let ir0 = |o: u64| self.caps.rtsoff + rt::IR_BASE + o;
        let (o_sz, o_ba, o_dp, o_iman, o_imod) = (ir0(rt::ERSTSZ), ir0(rt::ERSTBA), ir0(rt::ERDP), ir0(rt::IMAN), ir0(rt::IMOD));
        if self.fire(DrvFault::ErstbaFirst) {
            self.wr64(o_ba, erst).await?;
            self.wr(o_sz, 1).await?;
            self.wr64(o_dp, ev_base).await?;
        } else {
            if self.fire(DrvFault::ErstszTooBig) {
                self.wr(o_sz, (1u32 << self.caps.erst_max) + 1).await?;
            }
            self.wr(o_sz, 1).await?;
            self.wr64(o_dp, ev_base).await?;
            let mut ba = erst;
            if self.fire(DrvFault::ErstbaMisaligned) {
                ba |= 0x20;
            }
            self.wr64(o_ba, ba).await?;
        }
        self.wr(o_imod, self.imod).await?;
        self.wr(o_iman, iman::IE | iman::IP).await?;
        self.wr(usbcmd, usbcmd::RS | usbcmd::INTE | usbcmd::HSEE).await?;
        self.wait_for("HCH clear", usbsts, usbsts::HCH, 0).await?;
        Ok(())
    }

    fn new_ring(&mut self, base: u64, size: usize, toggle: bool) -> Ring {
        // the Link TRB at the end points back to the start; Toggle Cycle set so the cycle state flips at the wrap (4.9.2.2)
        let link = Trb::link(base, toggle).with_type(ty::LINK);
        let mut l = link;
        l.set_cycle(true);
        self.h.mwrite(base + 16 * (size as u64 - 1), &l.to_bytes());
        // the Link TRB's cycle bit is rewritten at each wrap (4.9.2.2); written as 1 so the first pass can not see it as stale
        Ring { base, size, enq: 0, pcs: true }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // rings, doorbells, events
    // ---------------------------------------------------------------------------------------------------------------

    fn ring_push(h: &mut H, r: &mut Ring, mut t: Trb, cycle_override: Option<bool>) -> u64 {
        let addr = r.addr(r.enq);
        t.set_cycle(cycle_override.unwrap_or(r.pcs));
        h.mwrite(addr, &t.to_bytes());
        r.enq += 1;
        if r.enq == r.size - 1 {
            // hand the Link TRB to the xHC: set its cycle to the producer state, then toggle (4.9.2.2)
            let mut l = Trb::from_bytes(&h.mread(r.addr(r.enq), 16));
            l.set_cycle(r.pcs);
            h.mwrite(r.addr(r.enq), &l.to_bytes());
            r.enq = 0;
            r.pcs = !r.pcs;
        }
        addr
    }

    pub async fn ring_db(&mut self, n: u8, target: u32) -> Res<()> {
        let off = self.caps.dboff + 4 * u64::from(n);
        self.wr(off, target).await
    }

    /// Process every valid event on the event ring: sort into the command / transfer / port queues, update ERDP.
    pub async fn poll_events(&mut self) -> Res<usize> {
        let mut n = 0;
        loop {
            let a = self.ev_base + 16 * self.ev_deq as u64;
            let t = Trb::from_bytes(&self.h.mread(a, 16));
            if t.cycle() != self.ev_ccs {
                break;
            }
            n += 1;
            self.events_seen += 1;
            self.ev_deq += 1;
            if self.ev_deq == self.ev_size {
                self.ev_deq = 0;
                self.ev_ccs = !self.ev_ccs;
            }
            match t.typ() {
                ty::CMD_COMPLETION => self.cmd_events.push_back(CmdDone { code: t.code(), slot: t.slot_id(), param: t.status & 0xff_ffff, ptr: t.param }),
                ty::TRANSFER_EVENT => self.xfer_events.push_back(XferEv { slot: t.slot_id(), ep_id: t.ep_id(), code: t.code(), residual: t.status & 0xff_ffff, ptr: t.param, ed: t.flag(2) }),
                ty::PORT_STATUS_CHANGE => self.port_events.push_back((t.param >> 24) as u8),
                _ => {}
            }
        }
        if n > 0 && !self.defer_erdp {
            let mut p = self.ev_base + 16 * self.ev_deq as u64;
            if self.fire(DrvFault::ErdpAhead) {
                p += 16;
            }
            // EHB is cleared by writing 1 (5.5.2.3.3)
            let o = self.ir(0, rt::ERDP);
            self.wr64(o, p | erdp::EHB).await?;
            if self.fault == DrvFault::ErdpAhead && self.fault_done && p != self.ev_base + 16 * self.ev_deq as u64 {
                // put it right again (the next event write still lands where the driver reads)
                let q = self.ev_base + 16 * self.ev_deq as u64;
                self.wr64(o, q | erdp::EHB).await?;
            }
        }
        Ok(n)
    }

    /// Run one command and wait for its completion event.
    pub async fn command(&mut self, mut t: Trb) -> Res<CmdDone> {
        if t.typ() == ty::DISABLE_SLOT && self.fire(DrvFault::SlotIdZero) {
            t.control &= 0x00ff_ffff;
        }
        let addr;
        if self.fire(DrvFault::CmdCycleBad) {
            // the TRB goes onto the ring with the wrong cycle bit; the doorbell is rung (the xHC sees nothing), then it is fixed
            let wrong = !self.cmd.pcs;
            let mut r = self.cmd.clone();
            addr = Self::ring_push(&mut self.h, &mut r, t, Some(wrong));
            self.ring_db(0, 0).await?;
            self.h.wait(self.poll_clocks).await;
            t.set_cycle(self.cmd.pcs);
            self.h.mwrite(addr, &t.to_bytes());
            self.cmd = r;
        } else {
            let mut r = std::mem::replace(&mut self.cmd, Ring { base: 0, size: 0, enq: 0, pcs: true });
            addr = Self::ring_push(&mut self.h, &mut r, t, None);
            self.cmd = r;
        }
        if self.fire(DrvFault::DoorbellTarget) {
            self.ring_db(0, 1).await?;
        }
        self.ring_db(0, 0).await?;
        for _ in 0..self.poll_limit {
            self.poll_events().await?;
            if let Some(i) = self.cmd_events.iter().position(|e| e.ptr == addr) {
                return Ok(self.cmd_events.remove(i).unwrap());
            }
            self.idle().await;
        }
        Err(format!("command {} at {addr:#x} never completed", t.name()))
    }

    async fn ok_cmd(&mut self, t: Trb) -> Res<CmdDone> {
        let name = t.name();
        let d = self.command(t).await?;
        if d.code != cc::SUCCESS {
            return Err(format!("{name} completed with {} ({})", d.code, cc::name(d.code)));
        }
        Ok(d)
    }

    // ---------------------------------------------------------------------------------------------------------------
    // ports (4.3.1)
    // ---------------------------------------------------------------------------------------------------------------

    pub async fn portsc(&mut self, port: u8) -> Res<u32> {
        self.rd(self.op(op::PORT_BASE + op::PORT_STRIDE * u64::from(port - 1))).await
    }

    async fn wr_portsc(&mut self, port: u8, v: u32) -> Res<()> {
        self.wr(self.op(op::PORT_BASE + op::PORT_STRIDE * u64::from(port - 1)), v).await
    }

    /// The bits of PORTSC a read-modify-write keeps: everything except the write-1-to-clear change bits, PED (write 1 disables) and
    /// the reset bits.
    fn portsc_keep(v: u32) -> u32 {
        v & (portsc::PP | portsc::PIC_MASK | portsc::WCE | portsc::WDE | portsc::WOE)
    }

    /// Find ports with a connected device (waiting a little for the controller to detect them).
    pub async fn connected_ports(&mut self) -> Res<Vec<u8>> {
        let mut found = Vec::new();
        for _ in 0..200 {
            found.clear();
            for p in 1..=self.caps.max_ports {
                let v = self.portsc(p).await?;
                if v & portsc::CCS != 0 {
                    found.push(p);
                }
            }
            if !found.is_empty() {
                break;
            }
            self.h.wait(self.poll_clocks).await;
        }
        Ok(found)
    }

    /// Reset a port and wait until it is enabled; returns the PORTSC after clearing the change bits.
    pub async fn reset_port(&mut self, port: u8) -> Res<u32> {
        let v = self.portsc(port).await?;
        let mut w = Self::portsc_keep(v) | portsc::PR;
        if self.fire(DrvFault::PortscClearsUnseen) {
            // writes a change bit that the last read showed as 0 (it would clear a change the driver has not seen)
            w |= portsc::PEC;
        }
        let usb3 = self.caps.protocols.iter().any(|&(f, n, r)| r == 3 && port >= f && port < f + n);
        if usb3 {
            w = Self::portsc_keep(v) | portsc::PR;
        }
        self.wr_portsc(port, w).await?;
        let mut v = 0;
        for _ in 0..40000 {
            v = self.portsc(port).await?;
            if v & portsc::PRC != 0 {
                break;
            }
            self.h.wait(self.poll_clocks).await;
        }
        if v & portsc::PRC == 0 {
            return Err(format!("port {port} reset did not complete (PORTSC {v:#x})"));
        }
        // clear the change bits that are set (write 1 to each), keeping the rest
        self.wr_portsc(port, Self::portsc_keep(v) | (v & portsc::CHANGE)).await?;
        let v = self.portsc(port).await?;
        if v & portsc::PED == 0 {
            return Err(format!("port {port} not enabled after reset (PORTSC {v:#x})"));
        }
        Ok(v)
    }

    pub fn port_speed(sc: u32) -> u8 {
        ((sc & portsc::SPEED_MASK) >> portsc::SPEED_SHIFT) as u8
    }

    // ---------------------------------------------------------------------------------------------------------------
    // slots and contexts (4.3, 4.5, 4.6)
    // ---------------------------------------------------------------------------------------------------------------

    pub async fn enable_slot(&mut self) -> Res<u8> {
        let d = self.ok_cmd(Trb::cmd(ty::ENABLE_SLOT)).await?;
        if d.slot == 0 || usize::from(d.slot) >= self.slots.len() {
            return Err(format!("Enable Slot returned Slot ID {}", d.slot));
        }
        Ok(d.slot)
    }

    fn ep0_mps(sp: u8) -> u16 {
        match sp {
            speed::LOW => 8,
            speed::FULL => 64,
            speed::HIGH => 64,
            _ => 512,
        }
    }

    /// Set up the slot's contexts and the default control endpoint ring and issue Address Device (4.3.3, 4.3.4).
    pub async fn address_device(&mut self, slot: u8, port: u8, sp: u8) -> Res<()> {
        self.address_device_ex(slot, port, sp, Topo::default()).await
    }

    /// Address Device for a device at `topo` of the hub tree below root port `port` (4.3.3, 4.3.7, 6.2.2).
    pub async fn address_device_ex(&mut self, slot: u8, port: u8, sp: u8, topo: Topo) -> Res<()> {
        let dev_ctx = self.alloc(self.g.device_size(), 64);
        let in_ctx = self.alloc(self.g.input_size(), 64);
        let ring_base = self.alloc(XFER_RING_TRBS * 16, 16);
        let toggle = !self.fire(DrvFault::LinkNoToggle);
        let ring = self.new_ring(ring_base, XFER_RING_TRBS, toggle);
        self.h.mwrite(self.dcbaa + 8 * u64::from(slot), &dev_ctx.to_le_bytes());
        let mut ic = InputCtx::new(self.g);
        let mut ctl = InputCtl { add: 3, ..Default::default() };
        if self.fire(DrvFault::AddrDevNoA1) {
            ctl.add = 1;
        }
        ic.set_ctl(ctl);
        let mut sc = SlotCtx { speed: sp, entries: 1, root_port: if self.fault == DrvFault::RootPortZero && !self.fault_done { 0 } else { port }, route: topo.route, tt_hub_slot: topo.parent_slot, tt_port: topo.parent_port, mtt: topo.mtt, ..Default::default() };
        if self.fire(DrvFault::RootPortZero) {
            sc.root_port = 0;
        }
        ic.set_slot(sc);
        let mut mps = Self::ep0_mps(sp);
        if self.fire(DrvFault::Ep0MpsIllegal) {
            mps = 24;
        }
        let e0 = EpCtx { ep_type: ept::CONTROL, max_packet: mps, cerr: 3, tr_deq: ring_base, dcs: true, avg_trb_len: 8, ..Default::default() };
        ic.set_ep(1, e0);
        self.h.mwrite(in_ctx, &ic.bytes);
        let mut p = in_ctx;
        if self.fire(DrvFault::InCtxMisaligned) {
            p |= 0x20;
        }
        let t = Trb::address_device(p, slot, false);
        let mut d = self.command(t).await?;
        if d.code != cc::SUCCESS && self.fault != DrvFault::None && self.fault_done && matches!(self.fault, DrvFault::AddrDevNoA1 | DrvFault::RootPortZero | DrvFault::Ep0MpsIllegal) {
            // the controller refused the faulty command: do it right
            ic.set_ctl(InputCtl { add: 3, ..Default::default() });
            ic.set_slot(SlotCtx { speed: sp, entries: 1, root_port: port, route: topo.route, tt_hub_slot: topo.parent_slot, tt_port: topo.parent_port, mtt: topo.mtt, ..Default::default() });
            ic.set_ep(1, EpCtx { max_packet: Self::ep0_mps(sp), ..e0 });
            self.h.mwrite(in_ctx, &ic.bytes);
            d = self.command(Trb::address_device(in_ctx, slot, false)).await?;
        }
        if d.code != cc::SUCCESS {
            return Err(format!("Address Device completed with {} ({})", d.code, cc::name(d.code)));
        }
        self.slots[usize::from(slot)] = Some(SlotInfo {
            id: slot,
            port,
            speed: sp,
            dev_ctx,
            in_ctx,
            eps: (0..32).map(|_| None).collect(),
            mps0: e0.max_packet,
        });
        self.slots[usize::from(slot)].as_mut().unwrap().eps[1] = Some(EpInfo { ring, mps: e0.max_packet, ep_type: ept::CONTROL, interval: 0, addr: 0 });
        // a driver reads the Output Device Context back to see the state the xHC put the slot in
        self.read_dev_ctx(slot).await;
        Ok(())
    }

    fn fault_is(&self, f: DrvFault) -> bool {
        self.fault == f
    }

    pub fn slot(&self, id: u8) -> &SlotInfo {
        self.slots[usize::from(id)].as_ref().expect("slot not set up")
    }

    pub async fn read_dev_ctx(&mut self, slot: u8) -> ctx::DevCtx {
        let (p, n) = (self.slot(slot).dev_ctx, self.g.device_size());
        ctx::DevCtx::from_bytes(self.g, &self.h.mread(p, n))
    }

    /// Evaluate Context: set the default control endpoint's Max Packet Size (4.6.7, 4.3.5).
    pub async fn evaluate_ep0_mps(&mut self, slot: u8, mps: u16) -> Res<()> {
        let s = self.slot(slot).clone();
        let mut ic = InputCtx::new(self.g);
        ic.set_ctl(InputCtl { add: 2, ..Default::default() });
        let mut e = ic.ep(1);
        e.max_packet = mps;
        ic.set_ep(1, e);
        self.h.mwrite(s.in_ctx, &ic.bytes);
        self.ok_cmd(Trb::evaluate_ctx(s.in_ctx, slot)).await?;
        self.slots[usize::from(slot)].as_mut().unwrap().mps0 = mps;
        Ok(())
    }

    /// The Interval of an Endpoint Context from the endpoint descriptor's bInterval (6.2.3.6, Table 6-12): a Full- / Low-speed interrupt endpoint's
    /// bInterval milliseconds rounded down to a power of two of microframes (3-10), a Full-speed isochronous one 2^(bInterval-1) milliseconds
    /// (3-18), High- / SuperSpeed interrupt and isochronous endpoints bInterval - 1 (0-15); bulk and control endpoints: 0.
    pub fn ctx_interval(sp: u8, usb_ty: u8, b: u8) -> u8 {
        let b = b.max(1);
        match (usb_ty, sp) {
            (3, speed::FULL | speed::LOW) => (31 - (u32::from(b) * 8).leading_zeros()).clamp(3, 10) as u8,
            (1, speed::FULL | speed::LOW) => (2 + b).clamp(3, 18),
            (1 | 3, _) => (b - 1).min(15),
            _ => 0,
        }
    }

    /// Configure Endpoint for a list of `(endpoint address, type 0..3 as USB, max packet, interval)`; creates the transfer rings.
    pub async fn configure_endpoints(&mut self, slot: u8, eps: &[(u8, u8, u16, u8)]) -> Res<()> {
        let s = self.slot(slot).clone();
        let mut ic = InputCtx::new(self.g);
        let mut ctl = InputCtl { add: 1, ..Default::default() };
        let mut maxd = 1u8;
        let mut rings = Vec::new();
        for (i, &(addr, usb_ty, mps, interval)) in eps.iter().enumerate() {
            let is_in = addr & 0x80 != 0;
            let d = dci(addr & 0xf, is_in);
            maxd = maxd.max(d);
            let et = match (usb_ty, is_in) {
                (1, false) => ept::ISOCH_OUT,
                (1, true) => ept::ISOCH_IN,
                (2, false) => ept::BULK_OUT,
                (2, true) => ept::BULK_IN,
                (3, false) => ept::INT_OUT,
                _ => ept::INT_IN,
            };
            let base = self.alloc(XFER_RING_TRBS * 16, 16);
            let ring = self.new_ring(base, XFER_RING_TRBS, true);
            let mut e = EpCtx { ep_type: et, max_packet: mps, interval: Self::ctx_interval(s.speed, usb_ty, interval), cerr: 3, tr_deq: base, dcs: true, avg_trb_len: mps.min(1024), ..Default::default() };
            if matches!(usb_ty, 1 | 3) {
                // periodic endpoints: Max ESIT Payload = what one service interval can carry (6.2.3.8)
                e.max_esit_lo = mps;
            }
            if i == 0 && self.fire(DrvFault::EpTypeWrongDir) {
                e.ep_type = if is_in { ept::BULK_OUT } else { ept::BULK_IN };
            }
            if i == 0 && self.fire(DrvFault::EpMpsZero) {
                e.max_packet = 0;
            }
            ic.set_ep(d, e);
            ctl.add |= 1 << d;
            // an endpoint of the previous setting that is used again is dropped and added (xHCI 2.0 4.6.6 note: reused endpoints are reset)
            if s.eps.get(usize::from(d)).is_some_and(|e| e.is_some()) {
                ctl.drop |= 1 << d;
            }
            rings.push((d, EpInfo { ring, mps, ep_type: et, interval, addr }));
        }
        if self.fire(DrvFault::ConfigDropEp0) {
            ctl.drop |= 2;
        }
        ic.set_ctl(ctl);
        let mut entries = maxd;
        if self.fire(DrvFault::EntriesTooSmall) {
            entries = maxd - 1;
        }
        ic.set_slot(SlotCtx { speed: s.speed, entries, root_port: s.port, ..Default::default() });
        self.h.mwrite(s.in_ctx, &ic.bytes);
        let mut d = self.command(Trb::configure_ep(s.in_ctx, slot, false)).await?;
        if d.code != cc::SUCCESS && self.fault_done && matches!(self.fault, DrvFault::ConfigDropEp0 | DrvFault::EpTypeWrongDir | DrvFault::EpMpsZero) {
            // refused: repeat with a clean input context
            let mut ic2 = InputCtx::new(self.g);
            let mut c2 = InputCtl { add: 1, ..Default::default() };
            for (dc, ri) in &rings {
                let mut e = ic.ep(*dc);
                e.ep_type = ri.ep_type;
                e.max_packet = ri.mps;
                ic2.set_ep(*dc, e);
                c2.add |= 1 << dc;
            }
            ic2.set_ctl(c2);
            ic2.set_slot(SlotCtx { speed: s.speed, entries: maxd, root_port: s.port, ..Default::default() });
            self.h.mwrite(s.in_ctx, &ic2.bytes);
            d = self.command(Trb::configure_ep(s.in_ctx, slot, false)).await?;
        }
        if d.code != cc::SUCCESS {
            return Err(format!("Configure Endpoint completed with {} ({})", d.code, cc::name(d.code)));
        }
        let si = self.slots[usize::from(slot)].as_mut().unwrap();
        for (dc, ri) in rings {
            si.eps[usize::from(dc)] = Some(ri);
        }
        self.read_dev_ctx(slot).await;
        Ok(())
    }

    /// Enumerate the device on a connected port: reset, enable slot, address, read descriptors, configure endpoints, SET_CONFIGURATION.
    /// Returns the slot ID and the device and configuration descriptors.
    pub async fn enumerate(&mut self, port: u8) -> Res<(u8, Vec<u8>, Vec<u8>)> {
        if self.fault == DrvFault::AddressBeforeEnable && !self.fault_done {
            // Address Device while the port is still disabled: the controller refuses it
            self.fault_done = true;
            let slot = self.enable_slot().await?;
            let sc = self.portsc(port).await?;
            let sp = Self::port_speed(sc).max(1);
            let dev_ctx = self.alloc(self.g.device_size(), 64);
            let in_ctx = self.alloc(self.g.input_size(), 64);
            let rb = self.alloc(XFER_RING_TRBS * 16, 16);
            let _ring = self.new_ring(rb, XFER_RING_TRBS, true);
            self.h.mwrite(self.dcbaa + 8 * u64::from(slot), &dev_ctx.to_le_bytes());
            let mut ic = InputCtx::new(self.g);
            ic.set_ctl(InputCtl { add: 3, ..Default::default() });
            ic.set_slot(SlotCtx { speed: sp, entries: 1, root_port: port, ..Default::default() });
            ic.set_ep(1, EpCtx { ep_type: ept::CONTROL, max_packet: 8, cerr: 3, tr_deq: rb, dcs: true, avg_trb_len: 8, ..Default::default() });
            self.h.mwrite(in_ctx, &ic.bytes);
            let _ = self.command(Trb::address_device(in_ctx, slot, false)).await?;
            let _ = self.command(Trb::cmd_slot(ty::DISABLE_SLOT, slot)).await?;
        }
        let sc = self.reset_port(port).await?;
        let sp = Self::port_speed(sc);
        self.enumerate_after_reset(port, sp, Topo::default()).await
    }

    /// The rest of the enumeration once the device's bus is reset (the root port, or the hub port behind which it sits): slot, Address Device
    /// at `topo`, descriptors, endpoints, SET_CONFIGURATION.
    pub async fn enumerate_after_reset(&mut self, port: u8, sp: u8, topo: Topo) -> Res<(u8, Vec<u8>, Vec<u8>)> {
        let slot = self.enable_slot().await?;
        if self.fire(DrvFault::ConfigBeforeAddress) {
            // Configure Endpoint before the slot is addressed: the xHC answers Context State Error
            let in_ctx = self.alloc(self.g.input_size(), 64);
            let mut ic = InputCtx::new(self.g);
            ic.set_ctl(InputCtl { add: 1, ..Default::default() });
            self.h.mwrite(in_ctx, &ic.bytes);
            let _ = self.command(Trb::configure_ep(in_ctx, slot, false)).await?;
        }
        self.address_device_ex(slot, port, sp, topo).await?;
        // the first 8 bytes of the device descriptor give bMaxPacketSize0 (4.3.5)
        let d8 = self.control_in(slot, [0x80, 6, 0, 1, 0, 0, 8, 0], 8).await?;
        if d8.len() < 8 {
            return Err(format!("short device descriptor ({} bytes)", d8.len()));
        }
        if d8[1] != 1 {
            return Err(format!("bad device descriptor header {d8:02x?}"));
        }
        let m0 = if sp >= speed::SUPER { 1u16 << d8[7].min(15) } else { u16::from(d8[7]) };
        if m0 != self.slot(slot).mps0 && m0 != 0 {
            self.evaluate_ep0_mps(slot, m0).await?;
        }
        let dev = self.control_in(slot, [0x80, 6, 0, 1, 0, 0, 18, 0], 18).await?;
        if dev.len() < 18 {
            return Err(format!("short device descriptor ({} bytes)", dev.len()));
        }
        let c9 = self.control_in(slot, [0x80, 6, 0, 2, 0, 0, 9, 0], 9).await?;
        if c9.len() < 9 || c9[1] != 2 {
            return Err(format!("bad configuration descriptor header {c9:02x?}"));
        }
        let total = usize::from(u16::from_le_bytes([c9[2], c9[3]]));
        let cfg = self.control_in(slot, [0x80, 6, 0, 2, 0, 0, total as u8, (total >> 8) as u8], total).await?;
        let list = alt_endpoints(&cfg, 0);
        self.configure_endpoints(slot, &list).await?;
        self.control_nodata(slot, [0x00, 9, 1, 0, 0, 0, 0, 0]).await?;
        Ok((slot, dev, cfg))
    }

    // ---------------------------------------------------------------------------------------------------------------
    // transfers (4.11.2, 4.11.7)
    // ---------------------------------------------------------------------------------------------------------------

    fn ep_ring(&mut self, slot: u8, d: u8) -> Ring {
        self.slot(slot).eps[usize::from(d)].as_ref().expect("endpoint not configured").ring.clone()
    }
    fn set_ep_ring(&mut self, slot: u8, d: u8, r: Ring) {
        self.slots[usize::from(slot)].as_mut().unwrap().eps[usize::from(d)].as_mut().unwrap().ring = r;
    }

    /// Queue a TD: the first TRB's cycle bit is written last so the xHC never sees a partial TD (4.9.2.2); then ring the doorbell.
    /// Returns the addresses of the TRBs.
    async fn queue_td(&mut self, slot: u8, d: u8, trbs: Vec<Trb>) -> Res<Vec<u64>> {
        let mut r = self.ep_ring(slot, d);
        let mut addrs = Vec::new();
        let first_pcs = r.pcs;
        let first_is_last_on_ring = false;
        let _ = first_is_last_on_ring;
        let cycle_bad = !trbs.is_empty() && self.fire(DrvFault::XferCycleBad);
        for (i, t) in trbs.iter().enumerate() {
            // later TRBs are valid at once; the first one is held back
            let ov = if i == 0 { Some(!first_pcs) } else { None };
            addrs.push(Self::ring_push(&mut self.h, &mut r, *t, ov));
        }
        let mut first = trbs[0];
        if cycle_bad {
            // doorbell with the first TRB still invalid, then make it valid
            if self.fault_is(DrvFault::XferCycleBad) {
                self.ring_db(slot, u32::from(d)).await?;
                self.h.wait(self.poll_clocks).await;
            }
        }
        first.set_cycle(first_pcs);
        self.h.mwrite(addrs[0], &first.to_bytes());
        self.set_ep_ring(slot, d, r);
        if self.fire(DrvFault::DoorbellUnenabledSlot) {
            let other = (self.caps.max_slots).min(7);
            if self.slots[usize::from(other)].is_none() {
                self.ring_db(other, 1).await?;
            }
        }
        if self.fire(DrvFault::SlotDoorbellTarget0) {
            self.ring_db(slot, 0).await?;
        }
        self.ring_db(slot, u32::from(d)).await?;
        Ok(addrs)
    }

    /// Wait for the transfer event of the TRB at `addr` (or an error event of the endpoint).
    async fn wait_xfer(&mut self, slot: u8, d: u8, addr: u64, extra: &[u64]) -> Res<XferEv> {
        for _ in 0..self.poll_limit {
            self.poll_events().await?;
            if let Some(i) = self.xfer_events.iter().position(|e| e.slot == slot && e.ep_id == d && (e.ptr == addr || extra.contains(&e.ptr) || e.code != cc::SUCCESS && e.code != cc::SHORT_PACKET)) {
                let ev = self.xfer_events.remove(i).unwrap();
                if matches!(ev.code, cc::STALL | cc::USB_TRANSACTION | cc::BABBLE) {
                    // the endpoint is Halted: look at its Endpoint Context (4.10.2.1)
                    self.read_dev_ctx(slot).await;
                }
                return Ok(ev);
            }
            self.idle().await;
        }
        Err(format!("transfer on slot {slot} DCI {d} never completed (TRB {addr:#x})"))
    }

    /// Split a buffer into TRBs: no TRB crosses a 64 KB boundary (6.4.1) and TD Size is the number of packets still to come (4.11.2.4).
    fn split(&mut self, buf: u64, len: usize, mps: usize) -> Vec<(u64, u32)> {
        let mut v = Vec::new();
        let mut a = buf;
        let mut left = len;
        let cross = self.fault == DrvFault::Buf64kCross && !self.fault_done && (buf & 0xffff) + len as u64 > 0x1_0000 && self.fire(DrvFault::Buf64kCross);
        while left > 0 {
            let to_boundary = if cross { left } else { (0x1_0000 - (a & 0xffff)) as usize };
            let n = left.min(to_boundary).min(0x1_0000);
            v.push((a, n as u32));
            a += n as u64;
            left -= n;
        }
        if v.is_empty() {
            v.push((buf, 0));
        }
        let _ = mps;
        v
    }

    fn td_sizes(&self, parts: &[(u64, u32)], mps: usize) -> Vec<u32> {
        let total: usize = parts.iter().map(|p| p.1 as usize).sum();
        let mut sent = 0usize;
        parts
            .iter()
            .map(|p| {
                sent += p.1 as usize;
                (total - sent).div_ceil(mps.max(1)).min(31) as u32
            })
            .collect()
    }

    /// A control transfer with an IN data stage (or none when `len` is 0).
    pub async fn control_in(&mut self, slot: u8, setup: [u8; 8], len: usize) -> Res<Vec<u8>> {
        let r = self.control(slot, setup, if len > 0 { Some((true, len)) } else { None }, &[]).await?;
        if r.code != cc::SUCCESS && r.code != cc::SHORT_PACKET {
            return Err(format!("control IN failed: {} ({})", r.code, cc::name(r.code)));
        }
        Ok(r.data)
    }

    pub async fn control_nodata(&mut self, slot: u8, setup: [u8; 8]) -> Res<()> {
        let r = self.control(slot, setup, None, &[]).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("control request failed: {} ({})", r.code, cc::name(r.code)));
        }
        Ok(())
    }

    pub async fn control_out(&mut self, slot: u8, setup: [u8; 8], data: &[u8]) -> Res<()> {
        let r = self.control(slot, setup, Some((false, data.len())), data).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("control OUT failed: {} ({})", r.code, cc::name(r.code)));
        }
        Ok(())
    }

    /// A control transfer: Setup, optional Data stage (`(dir_in, length)`), Status stage (4.11.2.2).
    pub async fn control(&mut self, slot: u8, setup: [u8; 8], data: Option<(bool, usize)>, out: &[u8]) -> Res<XferDone> {
        let mut trt = match data {
            None => 0,
            Some((true, _)) => 3,
            Some((false, _)) => 2,
        };
        if self.fire(DrvFault::TrtWrong) {
            trt = if data.is_none() { 3 } else { 0 };
        }
        let mut st = Trb::setup(setup, trt);
        if self.fire(DrvFault::SetupNotIdt) {
            st = st.with_flag(6, false);
        }
        let mut trbs = vec![st];
        let mut buf = 0u64;
        let mut data_addr_idx = None;
        if let Some((dir_in, len)) = data {
            buf = self.alloc(len.max(1), 64);
            if !dir_in {
                self.h.mwrite(buf, out);
            }
            // a single Data Stage TRB is the last of its TD: TD Size 0 (4.11.2.4)
            let mut d = Trb::data(buf, len as u32, dir_in, 0, false, false, false);
            if self.fire(DrvFault::TdSizeWrong) {
                d.status |= 5 << 17;
            }
            data_addr_idx = Some(trbs.len());
            trbs.push(d);
        }
        // status stage: opposite direction of the data stage, IN when there is no data (4.11.2.2)
        let mut status_in = match data {
            Some((dir_in, _)) => !dir_in,
            None => true,
        };
        if self.fire(DrvFault::StatusDirWrong) {
            status_in = !status_in;
        }
        trbs.push(Trb::status(status_in, true));
        let addrs = self.queue_td(slot, 1, trbs).await?;
        let status_addr = *addrs.last().unwrap();
        let ev = self.wait_xfer(slot, 1, status_addr, &[]).await?;
        let mut residual = ev.residual;
        let mut code = ev.code;
        let mut got = Vec::new();
        if let (Some((true, len)), Some(_)) = (data, data_addr_idx) {
            // a short data stage is reported on the Data Stage TRB when ISP is set; here the transfer event of the status stage ends
            let n = len.saturating_sub(residual as usize);
            let n = if code == cc::SUCCESS { len } else { n.min(len) };
            got = self.h.mread(buf, n);
        }
        if code == cc::SHORT_PACKET {
            code = cc::SUCCESS;
        }
        if ev.ptr != status_addr {
            residual = ev.residual;
        }
        Ok(XferDone { code, residual, data: got })
    }

    /// Build the TD of a Normal-TRB transfer on a bulk / interrupt endpoint and wait for it.
    async fn normal_td(&mut self, slot: u8, ep_addr: u8, buf: u64, len: usize, ioc_last: bool) -> Res<XferDone> {
        let d = dci(ep_addr & 0xf, ep_addr & 0x80 != 0);
        let mps = usize::from(self.slot(slot).eps[usize::from(d)].as_ref().ok_or("endpoint not configured")?.mps);
        let parts = self.split(buf, len, mps);
        let mut sizes = self.td_sizes(&parts, mps);
        if self.fire(DrvFault::TdSizeWrong) && parts.len() > 1 {
            sizes[0] = 31;
        }
        let n = parts.len();
        let mut trbs = Vec::new();
        for (i, (a, l)) in parts.iter().enumerate() {
            let last = i + 1 == n;
            let mut l = *l;
            if ep_addr & 0x80 != 0 && self.fire(DrvFault::TrbLenTooBig) {
                l = 0x1_0001;
            }
            let t = Trb::normal(*a, l, sizes[i], last && ioc_last, !last, false).with_flag(2, ep_addr & 0x80 != 0);
            trbs.push(t);
        }
        let addrs = self.queue_td(slot, d, trbs).await?;
        let ev = self.wait_xfer(slot, d, *addrs.last().unwrap(), &addrs).await?;
        let mut code = ev.code;
        let mut data = Vec::new();
        if ep_addr & 0x80 != 0 {
            let got = len.saturating_sub(ev.residual as usize);
            data = self.h.mread(buf, got.min(len));
            if code == cc::SHORT_PACKET {
                code = cc::SUCCESS;
            }
        }
        Ok(XferDone { code, residual: ev.residual, data })
    }

    pub async fn bulk_out(&mut self, slot: u8, ep: u8, data: &[u8]) -> Res<XferDone> {
        let buf = self.alloc(data.len().max(1), 64);
        self.h.mwrite(buf, data);
        self.normal_td(slot, ep & 0x7f, buf, data.len(), true).await
    }

    pub async fn bulk_in(&mut self, slot: u8, ep: u8, len: usize) -> Res<XferDone> {
        let buf = self.alloc(len.max(1), 64);
        self.normal_td(slot, ep | 0x80, buf, len, true).await
    }

    /// A bulk OUT whose single buffer is placed at `buf` (the caller chooses the address, for example to cross a 64 KB boundary).
    pub async fn bulk_out_at(&mut self, slot: u8, ep: u8, buf: u64, data: &[u8]) -> Res<XferDone> {
        self.h.mwrite(buf, data);
        self.normal_td(slot, ep & 0x7f, buf, data.len(), true).await
    }

    pub async fn interrupt_in(&mut self, slot: u8, ep: u8, len: usize) -> Res<XferDone> {
        self.bulk_in(slot, ep, len).await
    }

    /// Isochronous OUT of one packet (Isoch TRB with SIA, 4.11.2.5).
    pub async fn isoch_out(&mut self, slot: u8, ep: u8, data: &[u8]) -> Res<XferDone> {
        let d = dci(ep & 0xf, false);
        let buf = self.alloc(data.len().max(1), 64);
        self.h.mwrite(buf, data);
        let t = Trb::isoch(buf, data.len() as u32, 0, true, true, 0, 0);
        let addrs = self.queue_td(slot, d, vec![t]).await?;
        let ev = self.wait_xfer(slot, d, addrs[0], &[]).await?;
        Ok(XferDone { code: ev.code, residual: ev.residual, data: Vec::new() })
    }

    pub async fn isoch_in(&mut self, slot: u8, ep: u8, len: usize) -> Res<XferDone> {
        let d = dci(ep & 0xf, true);
        let buf = self.alloc(len.max(1), 64);
        let t = Trb::isoch(buf, len as u32, 0, true, true, 0, 0).with_flag(2, true);
        let addrs = self.queue_td(slot, d, vec![t]).await?;
        let ev = self.wait_xfer(slot, d, addrs[0], &[]).await?;
        let got = len.saturating_sub(ev.residual as usize);
        let data = if ev.code == cc::SUCCESS || ev.code == cc::SHORT_PACKET { self.h.mread(buf, got) } else { Vec::new() };
        Ok(XferDone { code: ev.code, residual: ev.residual, data })
    }

    // ---------------------------------------------------------------------------------------------------------------
    // endpoint management commands (4.6.8 - 4.6.10)
    // ---------------------------------------------------------------------------------------------------------------

    pub async fn reset_endpoint(&mut self, slot: u8, d: u8) -> Res<CmdDone> {
        self.command(Trb::reset_ep(slot, d, false)).await
    }

    pub async fn stop_endpoint(&mut self, slot: u8, d: u8) -> Res<CmdDone> {
        self.command(Trb::stop_ep(slot, d, false)).await
    }

    /// Set TR Dequeue Pointer to the ring's current enqueue position (skips whatever is queued).
    pub async fn set_tr_dequeue(&mut self, slot: u8, d: u8) -> Res<CmdDone> {
        let r = self.ep_ring(slot, d);
        self.command(Trb::set_tr_deq(slot, d, r.addr(r.enq), r.pcs, 0)).await
    }

    /// Recover a halted endpoint (4.6.8): Reset Endpoint, then Set TR Dequeue Pointer past the failed TD.
    pub async fn recover_endpoint(&mut self, slot: u8, d: u8) -> Res<()> {
        let r = self.reset_endpoint(slot, d).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("Reset Endpoint failed: {}", cc::name(r.code)));
        }
        let r = self.set_tr_dequeue(slot, d).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("Set TR Dequeue Pointer failed: {}", cc::name(r.code)));
        }
        Ok(())
    }

    /// Issue the commands and requests a faulty driver would (`ResetEpNotHalted`, `SetTrDeqRunning`, `SetAddressOnRing`) against a
    /// running endpoint of `slot`; a correct driver does nothing here.
    pub async fn misuse(&mut self, slot: u8, d: u8) -> Res<()> {
        if self.fire(DrvFault::ResetEpNotHalted) {
            let r = self.reset_endpoint(slot, d).await?;
            if r.code != cc::CONTEXT_STATE {
                return Err(format!("Reset Endpoint on a running endpoint completed with {}", cc::name(r.code)));
            }
        }
        if self.fire(DrvFault::SetTrDeqRunning) {
            let r = self.set_tr_dequeue(slot, d).await?;
            if r.code != cc::CONTEXT_STATE {
                return Err(format!("Set TR Dequeue Pointer on a running endpoint completed with {}", cc::name(r.code)));
            }
        }
        if self.fire(DrvFault::SetAddressOnRing) {
            let r = self.control(slot, [0x00, 5, 9, 0, 0, 0, 0, 0], None, &[]).await?;
            if r.code != cc::TRB_ERROR {
                return Err(format!("SET_ADDRESS on the control ring completed with {}", cc::name(r.code)));
            }
            // a TRB Error leaves the endpoint in the Error state: Set TR Dequeue Pointer moves it to Stopped (4.8.3)
            let r = self.set_tr_dequeue(slot, 1).await?;
            if r.code != cc::SUCCESS {
                return Err(format!("Set TR Dequeue Pointer after a TRB Error: {}", cc::name(r.code)));
            }
        }
        Ok(())
    }

    /// Drop endpoints (Configure Endpoint with Drop Context flags, 4.6.6).
    pub async fn drop_endpoints(&mut self, slot: u8, dcis: &[u8]) -> Res<()> {
        let s = self.slot(slot).clone();
        let mut ic = InputCtx::new(self.g);
        let mut ctl = InputCtl::default();
        for &d in dcis {
            ctl.drop |= 1 << d;
        }
        ic.set_ctl(ctl);
        self.h.mwrite(s.in_ctx, &ic.bytes);
        self.ok_cmd(Trb::configure_ep(s.in_ctx, slot, false)).await?;
        let si = self.slots[usize::from(slot)].as_mut().unwrap();
        for &d in dcis {
            si.eps[usize::from(d)] = None;
        }
        self.read_dev_ctx(slot).await;
        Ok(())
    }

    pub async fn noop(&mut self) -> Res<()> {
        self.ok_cmd(Trb::cmd(ty::NOOP_CMD)).await.map(|_| ())
    }

    /// Reset Device (4.6.11): the slot goes back to the Default state, its endpoints (but EP0) are disabled.
    pub async fn reset_device(&mut self, slot: u8) -> Res<()> {
        self.ok_cmd(Trb::cmd_slot(ty::RESET_DEVICE, slot)).await?;
        let si = self.slots[usize::from(slot)].as_mut().unwrap();
        for d in 2..32 {
            si.eps[d] = None;
        }
        self.read_dev_ctx(slot).await;
        Ok(())
    }

    /// Stop the command ring (CRCR.CS or CA, 4.6.1.1): waits for the Command Ring Stopped event and CRR = 0; the next command's doorbell
    /// restarts it.
    pub async fn command_ring_stop(&mut self, abort: bool) -> Res<()> {
        let bit = if abort { 4 } else { 2 };
        self.wr(self.op(op::CRCR), bit).await?;
        let mut stopped = false;
        for _ in 0..40000 {
            self.poll_events().await?;
            if let Some(i) = self.cmd_events.iter().position(|e| e.code == cc::COMMAND_RING_STOPPED) {
                self.cmd_events.remove(i);
                stopped = true;
                break;
            }
            self.h.wait(self.poll_clocks).await;
        }
        if !stopped {
            return Err("no Command Ring Stopped event".into());
        }
        let v = self.rd(self.op(op::CRCR)).await?;
        if v & 8 != 0 {
            return Err(format!("CRR still set after the command ring stopped (CRCR {v:#x})"));
        }
        // the xHC keeps its dequeue pointer: the next doorbell restarts the ring where it stopped
        Ok(())
    }

    /// SET_INTERFACE to alternate setting `alt` and Configure Endpoint for the endpoints that setting adds (4.3.6).
    pub async fn set_alt(&mut self, slot: u8, cfg: &[u8], alt: u8) -> Res<()> {
        self.control_nodata(slot, [0x01, 11, alt, 0, 0, 0, 0, 0]).await?;
        let eps = alt_endpoints(cfg, alt);
        if !eps.is_empty() {
            self.configure_endpoints(slot, &eps).await?;
        }
        Ok(())
    }

    pub async fn disable_slot(&mut self, slot: u8) -> Res<()> {
        let d = self.command(Trb::cmd_slot(ty::DISABLE_SLOT, slot)).await?;
        if d.code != cc::SUCCESS && self.fault == DrvFault::SlotIdZero {
            self.ok_cmd(Trb::cmd_slot(ty::DISABLE_SLOT, slot)).await?;
        } else if d.code != cc::SUCCESS {
            return Err(format!("Disable Slot completed with {}", cc::name(d.code)));
        }
        self.slots[usize::from(slot)] = None;
        Ok(())
    }

    /// Write the CRCR while the command ring may be running (a driver defect: 5.4.5 says the pointer is read-only then).
    pub async fn crcr_poke(&mut self) -> Res<()> {
        if self.fire(DrvFault::CrcrWhileRunning) {
            let v = self.cmd.base | u64::from(self.cmd.pcs);
            self.wr64(self.op(op::CRCR), v).await?;
        }
        Ok(())
    }

    /// Stop the controller (R/S = 0) and wait for HCH.
    pub async fn stop(&mut self) -> Res<()> {
        let c = self.rd(self.op(op::USBCMD)).await?;
        self.wr(self.op(op::USBCMD), c & !usbcmd::RS).await?;
        self.wait_for("HCH", self.op(op::USBSTS), usbsts::HCH, usbsts::HCH).await?;
        Ok(())
    }
}
