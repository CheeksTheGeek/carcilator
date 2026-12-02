// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Driver-visible xHCI rule checker. It sees what a driver sees: its register reads and writes and the host memory it reads and
//! writes (including what the controller wrote into memory, as far as the driver reads it). From that it keeps a shadow of the
//! driver's data structures (DCBAA, rings, contexts, ERST) and checks, at the register write or doorbell that makes a structure
//! visible to the controller, the rules software has to follow (`XHCI-R/D/T/C/P`), and, on every event and context the driver reads
//! back, the rules the controller has to follow towards the driver (`XHCI-V`). Source: xHCI 2.0, cited per rule.
//!
//! Numeric limits are written through [`lim`], which the mutation run (`USBHC_MUTATE`, feature `mutation`) can shift.

use super::ctx::{self, Geom, InputCtx, ept, speed, st};
use super::regs::*;
use super::trb::{Trb, cc, ty};
use crate::mem::{HostIf, Mem};
use crate::{Ps, Violation};
use periph::rule_enum;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

rule_enum! {
    /// An xHCI rule seen from the driver. `R`: registers and initialisation; `D`: doorbells; `T`: rings and TRBs; `C`: commands and
    /// contexts; `P`: ports; `V`: what the controller shows the driver.
    pub enum Rule {
        // ---- R: registers and initialisation ------------------------------------------------------------------------
        RunBeforeInit => ("XHCI-R1", "xHCI 2.0 4.2; 5.4.1 (R/S)", "Run/Stop is set only after MaxSlotsEn, DCBAAP, the command ring (CRCR) and the primary event ring (ERSTBA) are programmed"),
        WriteWhileNotReady => ("XHCI-R2", "xHCI 2.0 5.4.2 (CNR), 4.2", "no Doorbell or Operational register other than USBSTS is written while Controller Not Ready is set (after a reset until CNR reads 0)"),
        MaxSlotsEn => ("XHCI-R3", "xHCI 2.0 5.4.7 (CONFIG), 5.3.3 (HCSPARAMS1)", "CONFIG.MaxSlotsEn is not greater than HCSPARAMS1.MaxSlots"),
        DcbaapAlign => ("XHCI-R4", "xHCI 2.0 5.4.6 (DCBAAP), Table 6-1", "the DCBAAP pointer is 64-byte aligned"),
        CrcrAlign => ("XHCI-R5", "xHCI 2.0 5.4.5 (CRCR), 4.9.3, Table 6-1", "the Command Ring Pointer written to CRCR is 64-byte aligned"),
        ErstszMax => ("XHCI-R6", "xHCI 2.0 5.5.2.3.1 (ERSTSZ), 5.3.4 (ERST Max)", "ERSTSZ is not greater than 2^ERST Max"),
        ErstbaOrder => ("XHCI-R7", "xHCI 2.0 4.9.4 (rules for operation of an Event Ring)", "ERSTSZ and ERDP are written before ERSTBA, which starts the Event Ring"),
        ErstbaAlign => ("XHCI-R8", "xHCI 2.0 5.5.2.3.2 (ERSTBA), Table 6-1", "the ERST base address is 64-byte aligned"),
        ErstSegment => ("XHCI-R9", "xHCI 2.0 4.9.4, 6.5, Table 6-1", "every Event Ring segment holds at least 16 TRBs, is 64-byte aligned and does not cross a 64 KB boundary"),
        ErdpPastEvents => ("XHCI-R10", "xHCI 2.0 4.9.4, 5.5.2.3.3 (ERDP)", "ERDP points at the first Event TRB not yet processed: never past the Event Ring Enqueue Pointer (the first TRB whose cycle bit mismatches)"),
        // ---- D: doorbells ---------------------------------------------------------------------------------------------
        DoorbellTarget => ("XHCI-D1", "xHCI 2.0 5.6 (Doorbell Registers)", "the host controller doorbell (DB 0) is written with DB Target 0; a device slot doorbell with an endpoint DCI of 1..31"),
        DoorbellSlot => ("XHCI-D2", "xHCI 2.0 5.6, 4.6.3 (Enable Slot)", "a device slot doorbell is rung only for a slot that is enabled (Enable Slot completed, within MaxSlotsEn)"),
        // ---- T: rings and TRBs ----------------------------------------------------------------------------------------
        CycleBit => ("XHCI-T1", "xHCI 2.0 4.9.2, 4.9.3 (Cycle bit, Producer Cycle State)", "every TRB the driver hands over before a doorbell carries the ring's Producer Cycle State (a TRB with the wrong cycle bit is invisible to the xHC)"),
        LinkToggle => ("XHCI-T2", "xHCI 2.0 4.11.5.1 (Link TRB), 4.9.2.2", "the Link TRB that returns to the start of a ring has Toggle Cycle set"),
        Boundary64k => ("XHCI-T3", "xHCI 2.0 6.4.1 (Transfer TRBs, Note)", "a data buffer described by one Transfer TRB does not span a 64 KB boundary"),
        TrbLength => ("XHCI-T4", "xHCI 2.0 6.4.1.1 (Normal TRB, TRB Transfer Length)", "TRB Transfer Length is at most 64 KB (65536)"),
        TdSize => ("XHCI-T5", "xHCI 2.0 4.11.2.4 (TD Size), 6.4.1.1", "TD Size is the number of packets still to be sent after this TRB: ceil((TD length - bytes through this TRB) / Max Packet Size), at most 31, 0 on the last TRB"),
        SetupStage => ("XHCI-T6", "xHCI 2.0 6.4.1.2.1 (Setup Stage TRB)", "a Setup Stage TRB has IDT = 1 and TRB Transfer Length 8"),
        TransferType => ("XHCI-T7", "xHCI 2.0 6.4.1.2.1 (TRT), 4.11.2.2", "the Setup Stage Transfer Type is 0 without a Data Stage, 3 (IN) or 2 (OUT) with one, matching wLength and the direction bit of bmRequestType, and the Data Stage DIR agrees"),
        StatusDirection => ("XHCI-T8", "xHCI 2.0 6.4.1.2.3 (Status Stage TRB, DIR), 4.11.2.2", "the Status Stage DIR is opposite to the data stage direction (IN when there is no data stage)"),
        SetAddressOnRing => ("XHCI-T9", "xHCI 2.0 4.6.5 (Address Device, Note)", "no SET_ADDRESS request is queued on the Default Control Endpoint transfer ring"),
        // ---- C: commands and contexts ---------------------------------------------------------------------------------
        AddressFlags => ("XHCI-C1", "xHCI 2.0 4.6.5 (Address Device)", "an Address Device Input Control Context has A0 and A1 set and every other Add and Drop flag clear, and Slot Context Entries 1"),
        DropFlags => ("XHCI-C2", "xHCI 2.0 4.6.6 (Configure Endpoint), 6.2.5.1", "a Configure Endpoint Input Control Context never drops the Slot Context or EP0 (D0 and D1 are 0)"),
        ContextEntries => ("XHCI-C3", "xHCI 2.0 4.6.6, 6.2.2 (Context Entries)", "Slot Context Context Entries is at least the DCI of the highest endpoint added"),
        EpTypeDirection => ("XHCI-C4", "xHCI 2.0 6.2.3 (EP Type), 4.5.1", "an Endpoint Context's EP Type matches its DCI: even DCI is an OUT type, odd DCI an IN type, DCI 1 Control"),
        EpMaxPacket => ("XHCI-C5", "xHCI 2.0 6.2.3 (Max Packet Size), 4.8.2", "Max Packet Size of an added Endpoint Context is nonzero"),
        RootPort => ("XHCI-C6", "xHCI 2.0 4.3.3, 6.2.2 (Root Hub Port Number)", "Address Device's Slot Context names a Root Hub Port Number from 1 to MaxPorts"),
        Ep0Mps => ("XHCI-C7", "xHCI 2.0 4.3.3, 4.6.5, 4.6.7", "the Default Control Endpoint's Max Packet Size is legal for the slot's speed: 8 (low), 8 / 16 / 32 / 64 (full), 64 (high), 512 (SuperSpeed)"),
        InputCtxAlign => ("XHCI-C8", "xHCI 2.0 6.4.3.4 - 6.4.3.6, Table 6-1", "the Input Context Pointer of Address Device, Configure Endpoint and Evaluate Context is 64-byte aligned"),
        SlotIdValid => ("XHCI-C9", "xHCI 2.0 6.4.3, 4.6.3 - 4.6.11 (Slot ID)", "a command that operates on a slot carries the Slot ID of an enabled slot (1..MaxSlotsEn)"),
        ResetEpState => ("XHCI-C10", "xHCI 2.0 4.6.8 (Reset Endpoint)", "Reset Endpoint is issued only for an endpoint in the Halted state (after an error event)"),
        SetTrDeqState => ("XHCI-C11", "xHCI 2.0 4.6.10 (Set TR Dequeue Pointer)", "Set TR Dequeue Pointer is issued only for an endpoint in the Stopped or Error state"),
        SlotStateConfig => ("XHCI-C12", "xHCI 2.0 4.6.6, 4.5.3 (Slot States)", "Configure Endpoint and Evaluate Context are issued only for a slot that has been addressed"),
        CrcrWhileRunning => ("XHCI-C13", "xHCI 2.0 5.4.5 (CRCR, CRR)", "the Command Ring Pointer is not written while the command ring is running (only CS / CA are)"),
        // ---- P: ports -------------------------------------------------------------------------------------------------
        PortscChangeBits => ("XHCI-P1", "xHCI 2.0 5.4.8 (PORTSC, RW1C status change bits)", "a PORTSC write sets a status change bit (CSC, PEC, WRC, OCC, PRC, PLC, CEC) only when the last read showed it set (writing 1 clears it)"),
        AddressPortEnabled => ("XHCI-P2", "xHCI 2.0 4.3.1, 4.3.3", "Address Device is issued only for a root port that is enabled (PED = 1) after port reset"),
        // ---- V: what the controller shows the driver -----------------------------------------------------------------
        CmdEventPointer => ("XHCI-V1", "xHCI 2.0 6.4.2.2 (Command Completion Event), 4.9.3", "a Command Completion Event's Command TRB Pointer is the address of the oldest outstanding command (commands complete in ring order)"),
        XferEventPointer => ("XHCI-V2", "xHCI 2.0 6.4.2.1 (Transfer Event)", "a Transfer Event's TRB Pointer is the address of a TRB on the ring of the endpoint named by its Slot ID and Endpoint ID"),
        EventCode => ("XHCI-V3", "xHCI 2.0 6.4.5 (TRB Completion Codes), 6.4.6", "an event's TRB Type is an event type and its Completion Code is one of the defined codes"),
        PortEventId => ("XHCI-V4", "xHCI 2.0 6.4.2.3 (Port Status Change Event)", "a Port Status Change Event names a Port ID from 1 to MaxPorts"),
        EnableSlotId => ("XHCI-V5", "xHCI 2.0 4.6.3, 6.4.2.2", "a successful Enable Slot returns a Slot ID of 1..MaxSlotsEn that is not already in use"),
        AddressState => ("XHCI-V6", "xHCI 2.0 4.6.5, 6.2.2, 6.2.3", "after a successful Address Device the Output Slot Context is Addressed (Default with BSR) and the default control endpoint is Running"),
        ConfigState => ("XHCI-V7", "xHCI 2.0 4.6.6", "after a successful Configure Endpoint the added endpoints are Running, the dropped ones Disabled and the slot Configured"),
        HaltState => ("XHCI-V8", "xHCI 2.0 4.10.2.1 (Stall Error), 4.8.3", "an endpoint that reported a Stall Error, USB Transaction Error or Babble Detected Error is in the Halted state in its Output Endpoint Context"),
        ResidualLength => ("XHCI-V9", "xHCI 2.0 6.4.2.1 (TRB Transfer Length of a Transfer Event)", "the residual of a Transfer Event is at most the TRB Transfer Length of the TRB it names"),
        CapOffsets => ("XHCI-V10", "xHCI 2.0 5.3.7 (DBOFF), 5.3.8 (RTSOFF)", "DBOFF is 4-byte aligned and RTSOFF 32-byte aligned"),
        CapSanity => ("XHCI-V11", "xHCI 2.0 5.3.3 (HCSPARAMS1)", "MaxSlots, MaxIntrs and MaxPorts are at least 1"),
        // ---- S: streams ------------------------------------------------------------------------------------------------
        StreamsSsBulk => ("XHCI-S1", "xHCI 2.0 6.2.3 (Max Primary Streams)", "Max Primary Streams is nonzero only for a SuperSpeed Bulk endpoint (it is 0 for control, isochronous and interrupt endpoints and for every non-SuperSpeed endpoint)"),
        StreamsMax => ("XHCI-S2", "xHCI 2.0 6.2.3 (Max Primary Streams, LSA), 5.3.6 (MaxPSASize)", "Max Primary Streams is at most HCCPARAMS1.MaxPSASize, and at most 7 when the Linear Stream Array flag is 0"),
        StreamDoorbell => ("XHCI-S3", "xHCI 2.0 5.6 (DB Stream ID), 4.12", "a doorbell of a streams endpoint carries a Stream ID that is not 0, 65534 (Prime) or 65535 (No Stream) and that its Primary Stream Array can address; a doorbell of an endpoint without streams carries 0"),
        StreamContext => ("XHCI-S4", "xHCI 2.0 6.2.4 (Stream Context Type), 4.12.2", "the Stream Context a doorbell selects has a Stream Context Type its array allows: Primary Transfer Ring (1) in a linear array, Primary Transfer Ring or a Secondary Stream Array of 8 .. 256 entries (2 .. 7) otherwise, Secondary Transfer Ring (0) in a Secondary Stream Array"),
        StreamDeq => ("XHCI-V12", "xHCI 2.0 4.6.9 (Stop Endpoint), 4.12.1, 6.2.4 (Stream Context, TR Dequeue Pointer)", "once an endpoint is stopped (Stop Endpoint) after a TD of a stream completed, the TR Dequeue Pointer of the stream's Stream Context has moved past the TD"),
        // ---- H: hubs ---------------------------------------------------------------------------------------------------
        RouteString => ("XHCI-H1", "xHCI 2.0 6.2.2 (Route String), 4.3.3", "a Route String is a path of hub ports from the root: nibbles from the lowest up are nonzero until the path ends, with no nonzero nibble above a zero one"),
        HubPorts => ("XHCI-H2", "xHCI 2.0 6.2.2 (Hub, Number of Ports), 4.6.6", "a Slot Context that sets Hub = 1 has Number of Ports of at least 1"),
        TtFields => ("XHCI-H3", "xHCI 2.0 4.3.7 (Low-Speed/Full-Speed Device Support), 6.2.2 (Parent Hub Slot ID, Parent Port Number)", "Parent Hub Slot ID and Parent Port Number are nonzero for a Low- or Full-speed device behind a High-speed hub and zero for every other device"),
        ParentIsHub => ("XHCI-H4", "xHCI 2.0 4.3.7, 6.2.2 (Parent Hub Slot ID)", "a nonzero Parent Hub Slot ID names an enabled slot whose Slot Context has Hub = 1"),
        HubContext => ("XHCI-V13", "xHCI 2.0 4.6.6, 6.2.2 (Hub, Number of Ports)", "after a successful Configure Endpoint that sets Hub = 1 the Output Slot Context shows the Hub flag and the Number of Ports of the Input Slot Context"),
        // ---- L: link power management --------------------------------------------------------------------------------
        PlsStrobe => ("XHCI-L1", "xHCI 2.0 5.4.8 (PORTSC, LWS), 4.15.1", "a PORTSC write with a nonzero Port Link State field has the Port Link State Write Strobe set (without it the field is ignored)"),
        SuspendEnabled => ("XHCI-L2", "xHCI 2.0 4.15.1 (Port Suspend)", "a port is suspended (PLS = U3) only while it is enabled and not yet suspended (PED = 1, PLS < 3)"),
        U1Timeout => ("XHCI-L3", "xHCI 2.0 5.4.9.1 (Table 5-30, U1 Timeout)", "the U1 Timeout of a USB 3 port is 00h .. 7Fh or FFh; 80h .. FEh are reserved"),
        L1DeviceSlot => ("XHCI-L4", "xHCI 2.0 5.4.9.2 (Table 5-31, L1 Device Slot), 4.23.5.1", "an L1 request (PLS = 2 on a USB 2 port) is made with PORTPMSC.L1 Device Slot naming the slot of the device attached to the port"),
        SuspendStops => ("XHCI-L5", "xHCI 2.0 4.15.1.1 (Selective Suspend)", "every endpoint of the device is stopped (Stop Endpoint with SP = 1) before its port is suspended"),
        HleBesl => ("XHCI-L6", "xHCI 2.0 4.23.5.1.1.1 (Hardware Controlled LPM), 5.4.11 (HIRDM)", "with HIRD mode 1 (PORTHLPMC.HIRDM = 1) the BESL field of PORTPMSC is smaller than the BESLD field of PORTHLPMC"),
        HleNoL1 => ("XHCI-L7", "xHCI 2.0 4.23.5.1.1.1 (Hardware Controlled LPM)", "while Hardware LPM is enabled (HLE = 1) software does not request L1 (PORTSC write with PLS = 2 and LWS = 1)"),
        HleMaxExit => ("XHCI-L8", "xHCI 2.0 4.23.5.1.1.1 (Note), 4.23.5.2 (Max Exit Latency)", "Hardware LPM is enabled only when the Slot Context of the device named by L1 Device Slot has a nonzero Max Exit Latency"),
        SpontaneousL1 => ("XHCI-V19", "xHCI 2.0 4.23.5.1.1.1 (If Hardware LPM is disabled, the LPM Timer is disabled)", "a USB 2 port with HLE = 0 stays in U0 unless software requested L1 (the controller never starts L1 on its own)"),
        PlsReached => ("XHCI-V14", "xHCI 2.0 4.15.1, 4.23.5.1, 5.4.8 (PLS, PLC)", "a Port Link State request (U3, L1, U0 / Resume) has taken effect when PORTSC is read one frame later (defined here: 1000 clocks, 8 microframes): PLS shows the requested state"),
        // ---- E: TRB flags and events -------------------------------------------------------------------------------------
        BeiIoc => ("XHCI-E1", "xHCI 2.0 6.4.1.1 (BEI)", "a TRB with BEI also has IOC: BEI only blocks the interrupt of the Transfer Event IOC generates"),
        EntEventData => ("XHCI-E2", "xHCI 2.0 4.12.3 (Evaluate Next TRB), 6.4.1.1 (ENT)", "a TRB with ENT is chained to an Event Data TRB (defined here from 4.12.3: ENT forces the terminating Event Data TRB of a stream)"),
        BeiNoInterrupt => ("XHCI-V15", "xHCI 2.0 4.17.5 (Interrupt Blocking), 6.4.1.1 (BEI)", "a Transfer Event generated by a TRB with BEI does not set Interrupt Pending (IMAN.IP)"),
        StoppedEvent => ("XHCI-V16", "xHCI 2.0 4.6.9 (Stop Endpoint), 6.4.5 (Stopped completion codes)", "Stop Endpoint on an endpoint with a TD in progress is preceded by a Transfer Event with completion code Stopped (26), Stopped - Length Invalid (27) or Stopped - Short Packet (28)"),
        PaeEventData => ("XHCI-V17", "xHCI 2.0 4.10.1.1.1 (Short Transfers when using Event Data TRBs), 5.3.6 (PAE)", "with HCCPARAMS1.PAE = 1 an Event Data TRB with IOC behind a short packet generates its Event Data event"),
        // ---- I: interval scheduling ------------------------------------------------------------------------------------
        IntervalRange => ("XHCI-I1", "xHCI 2.0 6.2.3.6 (Interval), Table 6-12", "the Interval of an interrupt or isochronous endpoint is in the range of its type and speed: 3 - 10 for a Low- / Full-speed interrupt, 3 - 18 for a Full-speed isochronous, 0 - 15 for a High- / SuperSpeed interrupt or isochronous endpoint"),
        EsitPayload => ("XHCI-I2", "xHCI 2.0 6.2.3 (Max ESIT Payload), 6.2.3.8", "the Max ESIT Payload of an interrupt or isochronous endpoint is at least Max Packet Size x (Max Burst Size + 1) and at most 48 KB (HCCPARAMS2.LEC = 0)"),
        ServiceInterval => ("XHCI-V18", "xHCI 2.0 4.14.3 (Interrupt Transfer Ring Scheduling), 6.2.3.6", "an interrupt endpoint is served once per service interval: two Transfer Events of one interrupt endpoint are at least 2^Interval microframes apart (defined here: the microframe is the controller's CLK_PER_UFRAME clocks, the driver observes events with a granularity of 16 clocks)"),
    }
}

use super::driver::DrvFault;
use super::model::ModelFault;

impl Rule {
    /// The rule a driver defect breaks (every `DrvFault` but `None` breaks exactly one; exhaustive on purpose).
    pub fn of_driver_fault(f: DrvFault) -> Option<Rule> {
        use DrvFault as D;
        Some(match f {
            D::None => return None,
            D::RunBeforeInit => Rule::RunBeforeInit,
            D::WriteDuringReset => Rule::WriteWhileNotReady,
            D::MaxSlotsEnTooBig => Rule::MaxSlotsEn,
            D::DcbaapMisaligned => Rule::DcbaapAlign,
            D::CrcrMisaligned => Rule::CrcrAlign,
            D::ErstszTooBig => Rule::ErstszMax,
            D::ErstbaFirst => Rule::ErstbaOrder,
            D::ErstbaMisaligned => Rule::ErstbaAlign,
            D::ErstSegSmall => Rule::ErstSegment,
            D::ErdpAhead => Rule::ErdpPastEvents,
            D::DoorbellTarget | D::SlotDoorbellTarget0 => Rule::DoorbellTarget,
            D::DoorbellUnenabledSlot => Rule::DoorbellSlot,
            D::CmdCycleBad | D::XferCycleBad => Rule::CycleBit,
            D::LinkNoToggle => Rule::LinkToggle,
            D::Buf64kCross => Rule::Boundary64k,
            D::TrbLenTooBig => Rule::TrbLength,
            D::TdSizeWrong => Rule::TdSize,
            D::SetupNotIdt => Rule::SetupStage,
            D::TrtWrong => Rule::TransferType,
            D::StatusDirWrong => Rule::StatusDirection,
            D::SetAddressOnRing => Rule::SetAddressOnRing,
            D::AddrDevNoA1 => Rule::AddressFlags,
            D::ConfigDropEp0 => Rule::DropFlags,
            D::EntriesTooSmall => Rule::ContextEntries,
            D::EpTypeWrongDir => Rule::EpTypeDirection,
            D::EpMpsZero => Rule::EpMaxPacket,
            D::RootPortZero => Rule::RootPort,
            D::Ep0MpsIllegal => Rule::Ep0Mps,
            D::InCtxMisaligned => Rule::InputCtxAlign,
            D::SlotIdZero => Rule::SlotIdValid,
            D::ResetEpNotHalted => Rule::ResetEpState,
            D::SetTrDeqRunning => Rule::SetTrDeqState,
            D::ConfigBeforeAddress => Rule::SlotStateConfig,
            D::CrcrWhileRunning => Rule::CrcrWhileRunning,
            D::PortscClearsUnseen => Rule::PortscChangeBits,
            D::AddressBeforeEnable => Rule::AddressPortEnabled,
            D::StreamsNonSs => Rule::StreamsSsBulk,
            D::StreamsTooMany => Rule::StreamsMax,
            D::StreamIdReserved => Rule::StreamDoorbell,
            D::StreamCtxBadType => Rule::StreamContext,
            D::RouteHole => Rule::RouteString,
            D::HubNoPorts => Rule::HubPorts,
            D::TtMissing => Rule::TtFields,
            D::ParentNotHub => Rule::ParentIsHub,
            D::PlsNoStrobe => Rule::PlsStrobe,
            D::SuspendDisabledPort => Rule::SuspendEnabled,
            D::U1TimeoutReserved => Rule::U1Timeout,
            D::L1SlotZero => Rule::L1DeviceSlot,
            D::SuspendRunning => Rule::SuspendStops,
            D::BeiNoIoc => Rule::BeiIoc,
            D::EntNoEventData => Rule::EntEventData,
            D::IntervalOutOfRange => Rule::IntervalRange,
            D::EsitTooSmall => Rule::EsitPayload,
            D::HleBeslOrder => Rule::HleBesl,
            D::L1WhileHle => Rule::HleNoL1,
            D::HleNoLatency => Rule::HleMaxExit,
        })
    }

    /// The rule a controller defect breaks.
    pub fn of_model_fault(f: ModelFault) -> Option<Rule> {
        use ModelFault as M;
        Some(match f {
            M::None => return None,
            M::CmdEventPtr => Rule::CmdEventPointer,
            M::BadCode => Rule::EventCode,
            M::SlotIdZero => Rule::EnableSlotId,
            M::SlotStateWrong => Rule::AddressState,
            M::ResidualTooBig | M::ResidualOffByOne => Rule::ResidualLength,
            M::PortIdBad => Rule::PortEventId,
            M::DroppedStillRunning => Rule::ConfigState,
            M::DboffMisaligned => Rule::CapOffsets,
            M::MaxSlotsZero => Rule::CapSanity,
            M::HaltNotRecorded => Rule::HaltState,
            M::XferEventPtr => Rule::XferEventPointer,
            M::StreamDeqStale => Rule::StreamDeq,
            M::HubFieldsDropped => Rule::HubContext,
            M::PlsIgnored => Rule::PlsReached,
            M::BeiRaisesInterrupt => Rule::BeiNoInterrupt,
            M::StoppedEventMissing => Rule::StoppedEvent,
            M::PaeSkipsEventData => Rule::PaeEventData,
            M::IntervalIgnored => Rule::ServiceInterval,
            M::HwLpmWithoutHle => Rule::SpontaneousL1,
        })
    }
}

/// A numeric limit of a rule; `name` identifies it for the mutation run, which can shift it by +1 / -1.
pub fn lim(name: &'static str, v: i64) -> i64 {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("USBHC_MUTATE") {
            if let Some((n, d)) = s.split_once(':') {
                if n == name {
                    if let Ok(d) = d.parse::<i64>() {
                        mark();
                        return v + d;
                    }
                }
            }
        }
    }
    let _ = name;
    v
}

/// Record that the mutated code ran (the mutation run tells a surviving mutant from one no test reached).
#[cfg(feature = "mutation")]
fn mark() {
    if let Ok(p) = std::env::var("USBHC_MUTATE_MARK") {
        let _ = std::fs::write(p, "1");
    }
}

/// Mutation hook of a whole rule: true when the rule is switched off (`off:<id>`).
fn rule_off(r: Rule) -> bool {
    rule_off_id(r.id())
}

/// [`rule_off`] for any checker of this crate, by rule ID.
pub fn rule_off_id(id: &str) -> bool {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("USBHC_MUTATE") {
            let off = s == format!("off:{id}");
            if off {
                mark();
            }
            return off;
        }
    }
    let _ = id;
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EpS {
    Running,
    Halted,
    Stopped,
    Error,
}

struct XRing {
    base: u64,
    end: u64, // address of the Link TRB + 16
    scan: u64,
    ccs: bool,
}

/// The streams of an endpoint: the Primary Stream Array, and the rings the checker follows (by Stream ID) with the address of the Stream
/// Context that holds each ring's dequeue pointer and the pointer when the doorbell was rung.
struct StreamT {
    max_p: u8,
    lsa: bool,
    array: u64,
    rings: HashMap<u16, (XRing, u64, u64)>,
}

struct EpT {
    ring: XRing,
    mps: u16,
    state: EpS,
    ty: u8,
    interval: u8,
    streams: Option<StreamT>,
    /// TDs queued whose Transfer Events have not been seen, and whether a Stopped event came since the last Stop Endpoint.
    open: u32,
    stopped_ev: bool,
    last_event: Option<Ps>,
}

impl EpT {
    fn new(ring: XRing, mps: u16, ty: u8, interval: u8) -> EpT {
        EpT { ring, mps, state: EpS::Running, ty, interval, streams: None, open: 0, stopped_ev: false, last_event: None }
    }
}

#[derive(Default)]
struct SlT {
    enabled: bool,
    addressed: bool,
    port: u8,
    speed: u8,
    dev_ctx: u64,
    eps: HashMap<u8, EpT>,
    route: u32,
    hub: bool,
    /// Max Exit Latency of the Slot Context (last Input Slot Context that set it).
    mel: u16,
}

/// What the Output Device Context must show once the driver reads it (set by a completion, checked on the read).
#[derive(Default)]
struct Expect {
    slot_state: Option<u8>,
    ep_states: Vec<(u8, u8)>,
    /// A hub's Number of Ports the Output Slot Context must show.
    hub_ports: Option<u8>,
}

pub struct Checker {
    pub viol: Vec<Violation<Rule>>,
    t: Ps,
    shadow: Mem,
    // capabilities (learned from reads)
    caplength: u64,
    dboff: u64,
    rtsoff: u64,
    max_slots: u8,
    max_ports: u8,
    max_intrs: u64,
    erst_max: u8,
    csz64: bool,
    // operational state
    rs: bool,
    reset_wait: bool,
    cnr_seen: bool,
    config: Option<u32>,
    dcbaap: Option<u64>,
    crcr: Option<u64>,
    cmd_started: bool,
    // event ring (interrupter 0)
    erstsz: Option<u32>,
    erdp: Option<u64>,
    erstba: Option<u64>,
    ev_segs: Vec<(u64, u32)>,
    ev_total: u64,
    ev_seen: u64,
    erdp_abs: u64,
    // command ring
    cmd_ring: Option<XRing>,
    cmd_out: VecDeque<u64>,
    // slots
    slots: HashMap<u8, SlT>,
    expect: HashMap<u8, Expect>,
    // writes of 16 bytes since the last doorbell, per address
    wr_log: Vec<u64>,
    last_portsc: HashMap<u8, u32>,
    /// Commands in flight: address -> (type, slot, ptr, bsr, add flags, drop flags)
    cmd_info: HashMap<u64, (Trb, Option<InputCtx>)>,
    /// HCCPARAMS1.MaxPSASize and PAE.
    max_psa: u8,
    /// PORTPMSC as last written, per port.
    pmsc: HashMap<u8, u32>,
    /// Ports whose L1 software requested (PLS = 2 written with LWS) and not yet resumed.
    sw_l1: std::collections::HashSet<u8>,
    /// A Port Link State request in flight: port -> (state asked for, time of the write).
    pls_expect: HashMap<u8, (u32, Ps)>,
    /// Stream Contexts the driver is expected to read back: (address, dequeue pointer before the TD).
    stream_expect: Vec<(u64, u64)>,
    /// The same, until the endpoint is stopped: (slot, DCI, address, pointer before).
    stream_wait: Vec<(u8, u8, u64, u64)>,
    /// The last Transfer Event came from a TRB with BEI: IMAN.IP must not be set by it.
    bei_block: bool,
    /// Event Data TRBs queued with IOC whose event has not been seen (their Event Data value).
    ed_expect: std::collections::HashSet<u64>,
    /// Picoseconds per clock and clocks per microframe (defined here; the Carcilator host program sets 250).
    pub clk_ps: Ps,
    pub uframe_clk: u64,
    /// Clocks a Port Link State request may take (rule XHCI-V14): 1000 (defined here) for a transfer-level link; a link with real LFPS exit handshakes on pins takes as long as
    /// the handshake does (the host program sets the bound of USB 3.2 Table 6-30, U3 wakeup burst at most 10 ms).
    pub pls_wait: u64,
    pub events: u64,
    pub commands: u64,
    pub transfers: u64,
}

impl Default for Checker {
    fn default() -> Checker {
        Checker::new()
    }
}

impl Checker {
    pub fn new() -> Checker {
        Checker {
            viol: Vec::new(),
            t: 0,
            shadow: Mem::new(),
            caplength: CAPLENGTH_V,
            dboff: DBOFF_V,
            rtsoff: RTSOFF_V,
            max_slots: 0,
            max_ports: 0,
            max_intrs: 1,
            erst_max: 0,
            csz64: false,
            rs: false,
            reset_wait: false,
            cnr_seen: false,
            config: None,
            dcbaap: None,
            crcr: None,
            cmd_started: false,
            erstsz: None,
            erdp: None,
            erstba: None,
            ev_segs: Vec::new(),
            ev_total: 0,
            ev_seen: 0,
            erdp_abs: 0,
            cmd_ring: None,
            cmd_out: VecDeque::new(),
            slots: HashMap::new(),
            expect: HashMap::new(),
            wr_log: Vec::new(),
            last_portsc: HashMap::new(),
            cmd_info: HashMap::new(),
            max_psa: 0,
            pmsc: HashMap::new(),
            sw_l1: std::collections::HashSet::new(),
            pls_expect: HashMap::new(),
            stream_expect: Vec::new(),
            stream_wait: Vec::new(),
            bei_block: false,
            ed_expect: std::collections::HashSet::new(),
            clk_ps: 4000,
            uframe_clk: 125,
            pls_wait: 1000,
            events: 0,
            commands: 0,
            transfers: 0,
        }
    }

    pub fn set_time(&mut self, t: Ps) {
        self.t = t;
    }

    /// The end of the run: what the controller still owes the driver (Event Data events of TDs the driver queued with IOC).
    pub fn finish(&mut self) {
        let mut left: Vec<u64> = self.ed_expect.drain().collect();
        left.sort_unstable();
        for d in left {
            self.v(Rule::PaeEventData, format!("the Event Data TRB with value {d:#x} generated no Event Data event"));
        }
    }

    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn v(&mut self, r: Rule, msg: String) {
        if rule_off(r) {
            return;
        }
        self.viol.push(Violation { rule: r, t: self.t, msg });
    }

    fn g(&self) -> Geom {
        Geom::new(self.csz64)
    }

    // ---------------------------------------------------------------------------------------------------------------
    // registers
    // ---------------------------------------------------------------------------------------------------------------

    pub fn rd(&mut self, off: u64, v: u32) {
        match off {
            0 => self.caplength = u64::from(v & 0xff),
            cap::HCSPARAMS1 => {
                self.max_slots = v as u8;
                self.max_ports = (v >> 24) as u8;
                let intrs = (v >> 8) & 0x7ff;
                self.max_intrs = u64::from(intrs.max(1));
                if v as u8 == 0 || intrs == 0 || (v >> 24) == 0 {
                    self.v(Rule::CapSanity, format!("HCSPARAMS1 {v:#x}: MaxSlots {}, MaxIntrs {intrs}, MaxPorts {}", v as u8, v >> 24));
                }
            }
            cap::HCSPARAMS2 => self.erst_max = ((v >> 4) & 0xf) as u8,
            cap::HCCPARAMS1 => {
                self.csz64 = v & 4 != 0;
                self.max_psa = (v >> 12 & 0xf) as u8;
            }
            cap::DBOFF => {
                self.dboff = u64::from(v & !3);
                if v & 3 != 0 {
                    self.v(Rule::CapOffsets, format!("DBOFF {v:#x} is not 4-byte aligned"));
                }
            }
            cap::RTSOFF => {
                self.rtsoff = u64::from(v & !0x1f);
                if v & 0x1f != 0 {
                    self.v(Rule::CapOffsets, format!("RTSOFF {v:#x} is not 32-byte aligned"));
                }
            }
            o if o == self.caplength + op::USBSTS => {
                self.cnr_seen = v & usbsts::CNR != 0;
                if v & usbsts::CNR == 0 {
                    self.reset_wait = false;
                }
            }
            o if o >= self.caplength + op::PORT_BASE && o < self.caplength + op::PORT_BASE + 0x10 * u64::from(self.max_ports) => {
                let r = o - self.caplength - op::PORT_BASE;
                if r % 0x10 == 0 {
                    let port = (r / 0x10) as u8 + 1;
                    self.last_portsc.insert(port, v);
                    let hle = self.pmsc.get(&port).copied().unwrap_or(0) & (1 << 16) != 0;
                    let usb2 = (v & portsc::SPEED_MASK) >> portsc::SPEED_SHIFT < u32::from(speed::SUPER);
                    if usb2 && v & portsc::PED != 0 && (v >> portsc::PLS_SHIFT) & 0xf == 2 && !hle && !self.sw_l1.contains(&port) {
                        self.v(Rule::SpontaneousL1, format!("PORTSC{port} {v:#x}: the port is in L1 without Hardware LPM and without a software request"));
                    }
                    if let Some(&(want, t0)) = self.pls_expect.get(&port) {
                        if (v >> portsc::PLS_SHIFT) & 0xf == want {
                            self.pls_expect.remove(&port);
                        } else if self.t >= t0 + (lim("pls_wait", self.pls_wait as i64) as u64) * self.clk_ps {
                            self.pls_expect.remove(&port);
                            self.v(Rule::PlsReached, format!("PORTSC{port} {v:#x} still shows PLS {} one frame after the request for {want}", (v >> portsc::PLS_SHIFT) & 0xf));
                        }
                    }
                }
            }
            o if o == self.rtsoff + rt::IR_BASE + rt::IMAN => {
                if self.bei_block && v & iman::IP != 0 {
                    self.v(Rule::BeiNoInterrupt, format!("IMAN {v:#x}: Interrupt Pending set although the last Transfer Event came from a TRB with BEI"));
                }
            }
            _ => {}
        }
    }

    /// A PORTSC write with the Write Strobe: the link state requests (5.4.8, 4.15, 4.23.5.1).
    fn on_pls_write(&mut self, port: u8, new: u32, last: u32) {
        let old = (last >> portsc::PLS_SHIFT) & 0xf;
        let usb2 = (last & portsc::SPEED_MASK) >> portsc::SPEED_SHIFT < u32::from(speed::SUPER);
        let mut valid = true;
        if new == portsc::U3 {
            if last & portsc::PED == 0 || old >= portsc::U3 {
                valid = false;
                self.v(Rule::SuspendEnabled, format!("suspend request for port {port} with PORTSC {last:#x} (PED {}, PLS {old})", u8::from(last & portsc::PED != 0)));
            }
            let running: Vec<(u8, u8)> = self.slots.iter().filter(|(_, s)| s.port == port).flat_map(|(&id, s)| s.eps.iter().filter(|(_, e)| e.state == EpS::Running).map(move |(&d, _)| (id, d))).collect();
            if !running.is_empty() {
                self.v(Rule::SuspendStops, format!("port {port} suspended while endpoints {running:?} (slot, DCI) are not stopped"));
            }
        }
        if new == 2 && usb2 && self.pmsc.get(&port).copied().unwrap_or(0) & (1 << 16) != 0 {
            self.v(Rule::HleNoL1, format!("L1 request for port {port} while Hardware LPM is enabled"));
        }
        if new == 2 && usb2 {
            self.sw_l1.insert(port);
        } else if old == 2 && usb2 {
            self.sw_l1.remove(&port);
        }
        if new == 2 && usb2 {
            let l1 = ((self.pmsc.get(&port).copied().unwrap_or(0) >> 8) & 0xff) as u8;
            if !self.slots.get(&l1).is_some_and(|s| s.enabled && s.port == port) {
                self.v(Rule::L1DeviceSlot, format!("L1 request for port {port} with PORTPMSC L1 Device Slot {l1}, which is not a slot of a device on the port"));
            }
        }
        let target = if new == portsc::RESUME { portsc::U0 } else { new };
        if valid && last & portsc::PED != 0 && target != old && matches!(target, 0 | 2 | 3) {
            self.pls_expect.insert(port, (target, self.t));
        }
    }

    pub fn wr(&mut self, off: u64, v: u32) {
        let ob = self.caplength;
        let in_op = off >= ob && off < ob + op::PORT_BASE + 0x10 * u64::from(self.max_ports);
        let in_db = off >= self.dboff && off < self.dboff + 4 * (u64::from(self.max_slots) + 1);
        let not_ready = self.cnr_seen || self.reset_wait;
        if (in_op && off != ob + op::USBSTS || in_db) && not_ready {
            self.v(Rule::WriteWhileNotReady, format!("write {v:#x} to {off:#x} while USBSTS.CNR is set"));
        }
        if off >= ob && off < ob + op::PORT_BASE {
            self.op_write(off - ob, v);
        } else if off >= ob + op::PORT_BASE && in_op {
            let r = off - ob - op::PORT_BASE;
            if r % 0x10 == 0 {
                let port = (r / 0x10) as u8 + 1;
                let last = self.last_portsc.get(&port).copied().unwrap_or(0);
                let bad = v & portsc::CHANGE & !last;
                if bad != 0 {
                    self.v(Rule::PortscChangeBits, format!("PORTSC{port} write {v:#x} sets change bits {bad:#x} that the last read ({last:#x}) did not show"));
                }
                let new = (v >> portsc::PLS_SHIFT) & 0xf;
                if new != 0 && v & portsc::LWS == 0 {
                    self.v(Rule::PlsStrobe, format!("PORTSC{port} write {v:#x} has PLS {new} without the Write Strobe"));
                }
                if v & portsc::LWS != 0 {
                    self.on_pls_write(port, new, last);
                }
            } else if r % 0x10 == op::PORTHLPMC {
                let port = (r / 0x10) as u8 + 1;
                let besl = (self.pmsc.get(&port).copied().unwrap_or(0) >> 4) & 0xf;
                let besld = (v >> 10) & 0xf;
                if v & 3 == 1 && besl >= besld {
                    self.v(Rule::HleBesl, format!("PORTHLPMC{port} {v:#x}: HIRD mode 1 with BESLD {besld} not above BESL {besl}"));
                }
            } else if r % 0x10 == op::PORTPMSC {
                let port = (r / 0x10) as u8 + 1;
                self.pmsc.insert(port, v);
                if v & (1 << 16) != 0 {
                    let l1 = ((v >> 8) & 0xff) as u8;
                    let mel = self.slots.get(&l1).map_or(0, |s| s.mel);
                    if mel == 0 {
                        self.v(Rule::HleMaxExit, format!("PORTPMSC{port} {v:#x} enables Hardware LPM, Max Exit Latency of slot {l1} is 0"));
                    }
                }
                let sp = (self.last_portsc.get(&port).copied().unwrap_or(0) & portsc::SPEED_MASK) >> portsc::SPEED_SHIFT;
                let u1 = v & 0xff;
                if sp >= u32::from(speed::SUPER) && !(u1 <= 0x7f || u1 == 0xff) {
                    self.v(Rule::U1Timeout, format!("PORTPMSC{port} write {v:#x}: U1 Timeout {u1:#x} is reserved"));
                }
            }
        } else if off >= self.rtsoff && off < self.rtsoff + 0x20 + 0x20 * self.max_intrs {
            self.rt_write(off - self.rtsoff, v);
        } else if in_db {
            self.db_write(((off - self.dboff) / 4) as u8, v);
        }
    }

    fn op_write(&mut self, off: u64, v: u32) {
        match off {
            op::USBCMD => {
                if v & usbcmd::HCRST != 0 {
                    self.reset_wait = true;
                    self.cmd_started = false;
                    self.config = None;
                    self.dcbaap = None;
                    self.crcr = None;
                    self.erstsz = None;
                    self.erdp = None;
                    self.erstba = None;
                    self.slots.clear();
                }
                let rs = v & usbcmd::RS != 0;
                if rs && !self.rs {
                    let miss: Vec<&str> = [("CONFIG", self.config.is_none()), ("DCBAAP", self.dcbaap.is_none()), ("CRCR", self.crcr.is_none()), ("ERSTBA", self.erstba.is_none())]
                        .iter()
                        .filter(|x| x.1)
                        .map(|x| x.0)
                        .collect();
                    if !miss.is_empty() {
                        self.v(Rule::RunBeforeInit, format!("Run/Stop set while {} not programmed", miss.join(", ")));
                    }
                }
                if !rs {
                    self.cmd_started = false;
                }
                self.rs = rs;
            }
            op::CONFIG => {
                self.config = Some(v);
                if self.max_slots != 0 && i64::from(v & 0xff) > lim("maxslots", i64::from(self.max_slots)) {
                    self.v(Rule::MaxSlotsEn, format!("CONFIG.MaxSlotsEn {} > MaxSlots {}", v & 0xff, self.max_slots));
                }
            }
            op::DCBAAP => {
                self.dcbaap = Some(u64::from(v & !0x3f) | self.dcbaap.unwrap_or(0) & !0xffff_ffff);
                if v & 0x3f != 0 {
                    self.v(Rule::DcbaapAlign, format!("DCBAAP {v:#x} not 64-byte aligned"));
                }
            }
            o if o == op::DCBAAP + 4 => self.dcbaap = Some(self.dcbaap.unwrap_or(0) & 0xffff_ffff | (u64::from(v) << 32)),
            op::CRCR => {
                let ptr_bits = v & 0x30;
                if v & 6 == 0 {
                    // a pointer write (not CS / CA); while the ring runs the xHC ignores it (5.4.5)
                    let running = self.cmd_started && self.rs;
                    if running {
                        self.v(Rule::CrcrWhileRunning, format!("CRCR written ({v:#x}) while the command ring is running"));
                    }
                    if ptr_bits != 0 {
                        self.v(Rule::CrcrAlign, format!("Command Ring Pointer {v:#x} not 64-byte aligned"));
                    }
                    if !running {
                        self.crcr = Some(u64::from(v & 0xffff_ffc0) | u64::from(v & 1) << 63 | self.crcr.unwrap_or(0) & 0x7fff_ffff_0000_0000);
                        self.cmd_ring = None;
                    }
                }
            }
            o if o == op::CRCR + 4 => {
                if let Some(c) = self.crcr.as_mut() {
                    *c = (*c & 0x8000_0000_ffff_ffff) | (u64::from(v) << 32);
                }
            }
            _ => {}
        }
    }

    fn rt_write(&mut self, off: u64, v: u32) {
        if off < rt::IR_BASE || (off - rt::IR_BASE) / rt::IR_STRIDE != 0 {
            return;
        }
        match (off - rt::IR_BASE) % rt::IR_STRIDE {
            rt::ERSTSZ => {
                self.erstsz = Some(v & 0xffff);
                if let Some(ba) = self.erstba {
                    self.load_erst(ba);
                }
                if i64::from(v & 0xffff) > lim("erst_max", 1i64 << self.erst_max) && self.erst_max != 0 {
                    self.v(Rule::ErstszMax, format!("ERSTSZ {} > 2^ERSTMax ({})", v & 0xffff, 1u32 << self.erst_max));
                }
            }
            rt::ERDP => {
                let old = self.erdp.unwrap_or(0);
                let p = u64::from(v & 0xffff_fff0) | (old & !0xffff_ffff);
                self.erdp = Some(p);
                self.check_erdp(p);
            }
            o if o == rt::ERDP + 4 => {
                if let Some(e) = self.erdp.as_mut() {
                    *e = (*e & 0xffff_ffff) | (u64::from(v) << 32);
                }
            }
            rt::ERSTBA => {
                if self.erstsz.is_none() || self.erdp.is_none() {
                    self.v(Rule::ErstbaOrder, format!("ERSTBA written before {}", if self.erstsz.is_none() { "ERSTSZ" } else { "ERDP" }));
                }
                if v & 0x3f != 0 {
                    self.v(Rule::ErstbaAlign, format!("ERSTBA {v:#x} not 64-byte aligned"));
                }
                self.erstba = Some(u64::from(v & !0x3f));
                self.load_erst(u64::from(v & !0x3f));
            }
            o if o == rt::ERSTBA + 4 => {
                if let Some(e) = self.erstba.as_mut() {
                    *e |= u64::from(v) << 32;
                }
            }
            _ => {}
        }
    }

    fn load_erst(&mut self, ba: u64) {
        let n = self.erstsz.unwrap_or(0);
        self.ev_segs.clear();
        self.ev_total = 0;
        for i in 0..u64::from(n) {
            let e = self.shadow.vec(ba + 16 * i, 16);
            let base = u64::from_le_bytes(e[0..8].try_into().unwrap());
            let size = u32::from_le_bytes(e[8..12].try_into().unwrap()) & 0xffff;
            if i64::from(size) < lim("erst_seg_min", 16) {
                self.v(Rule::ErstSegment, format!("ERST entry {i}: segment of {size} TRBs (minimum 16)"));
            } else if base & 0x3f != 0 || (base & 0xffff) + 16 * u64::from(size) > 0x1_0000 {
                self.v(Rule::ErstSegment, format!("ERST entry {i}: segment {base:#x} x {size} not 64-byte aligned or crosses a 64 KB boundary"));
            }
            self.ev_segs.push((base, size));
            self.ev_total += u64::from(size);
        }
        self.ev_seen = 0;
        self.erdp_abs = 0;
    }

    /// Linear index of an event ring address (None if outside the ring).
    fn ev_index(&self, a: u64) -> Option<u64> {
        let mut base = 0u64;
        for &(b, n) in &self.ev_segs {
            if a >= b && a < b + 16 * u64::from(n) {
                return Some(base + (a - b) / 16);
            }
            base += u64::from(n);
        }
        None
    }

    fn check_erdp(&mut self, p: u64) {
        let Some(idx) = self.ev_index(p) else {
            if !self.ev_segs.is_empty() {
                self.v(Rule::ErdpPastEvents, format!("ERDP {p:#x} is outside the Event Ring"));
            }
            return;
        };
        let total = self.ev_total.max(1);
        let cur = self.erdp_abs % total;
        let step = (idx + total - cur) % total;
        self.erdp_abs += step;
        if self.erdp_abs as i64 > lim("erdp_seen", self.ev_seen as i64) {
            self.v(Rule::ErdpPastEvents, format!("ERDP {p:#x} is {} TRB(s) past the last Event TRB read as valid", self.erdp_abs - self.ev_seen));
            self.erdp_abs = self.ev_seen;
        }
    }

    fn db_write(&mut self, n: u8, v: u32) {
        if n == 0 {
            if v != 0 {
                self.v(Rule::DoorbellTarget, format!("DB 0 written with {v:#x} (DB Target must be 0)"));
                return;
            }
            self.cmd_started = true;
            self.scan_commands();
            return;
        }
        let dci = (v & 0xff) as u8;
        if dci == 0 || i64::from(dci) > lim("db_dci_max", 31) {
            self.v(Rule::DoorbellTarget, format!("DB {n} written with target {dci}"));
            return;
        }
        let en = self.slots.get(&n).is_some_and(|s| s.enabled) && self.config.is_some_and(|c| u32::from(n) <= (c & 0xff));
        if !en {
            self.v(Rule::DoorbellSlot, format!("doorbell of slot {n}, which is not enabled"));
            return;
        }
        let sid = (v >> 16) as u16;
        if let Some(e) = self.slots.get_mut(&n).and_then(|s| s.eps.get_mut(&dci)) {
            if e.state == EpS::Stopped {
                e.state = EpS::Running;
            }
        }
        if self.stream_doorbell(n, dci, sid) {
            self.scan_transfers(n, dci, sid);
        }
    }

    /// The Stream ID of a doorbell and the Stream Context it selects (5.6, 6.2.4, 4.12.2); false when the doorbell cannot name a ring.
    fn stream_doorbell(&mut self, slot: u8, dci: u8, sid: u16) -> bool {
        let Some(e) = self.slots.get(&slot).and_then(|s| s.eps.get(&dci)) else { return true };
        let Some(st) = &e.streams else {
            if sid != 0 {
                self.v(Rule::StreamDoorbell, format!("doorbell of slot {slot} DCI {dci} (no streams) with Stream ID {sid}"));
            }
            return true;
        };
        let (max_p, lsa, array) = (st.max_p, st.lsa, st.array);
        let np = 1u32 << (u32::from(max_p) + 1);
        if sid == 0 || sid >= 0xfffe || (lsa && u32::from(sid) >= np) {
            self.v(Rule::StreamDoorbell, format!("doorbell of slot {slot} DCI {dci} with Stream ID {sid} (Primary Stream Array of {np} entries, LSA {})", u8::from(lsa)));
            return false;
        }
        let (pidx, sidx) = if lsa { (u64::from(sid), 0) } else { (u64::from(sid) & u64::from(np - 1), u64::from(sid) >> (max_p + 1)) };
        let pa = array + 16 * pidx;
        let w = u64::from_le_bytes(self.shadow.vec(pa, 8).try_into().unwrap());
        let sct = (w >> 1 & 7) as u8;
        let (ctx_addr, deq_word) = if sct == 1 {
            (pa, w)
        } else if !lsa && (2..=7).contains(&sct) && sidx < (8u64 << (sct - 2)) {
            let sa = (w & !0xf) + 16 * sidx;
            let w2 = u64::from_le_bytes(self.shadow.vec(sa, 8).try_into().unwrap());
            if (w2 >> 1 & 7) != 0 {
                self.v(Rule::StreamContext, format!("Stream {sid}: the Secondary Stream Context at {sa:#x} has SCT {}", w2 >> 1 & 7));
                return false;
            }
            (sa, w2)
        } else {
            self.v(Rule::StreamContext, format!("Stream {sid}: the Stream Context at {pa:#x} has SCT {sct} (LSA {})", u8::from(lsa)));
            return false;
        };
        let (ring, deq, ccs) = (deq_word & !0xf, deq_word & !0xf, deq_word & 1 != 0);
        let key = sid;
        let st = self.slots.get_mut(&slot).and_then(|s| s.eps.get_mut(&dci)).and_then(|e| e.streams.as_mut()).unwrap();
        st.rings.entry(key).or_insert_with(|| (XRing { base: ring, end: ring + 16 * 64, scan: ring, ccs }, ctx_addr, deq)).2 = deq;
        true
    }

    // ---------------------------------------------------------------------------------------------------------------
    // memory
    // ---------------------------------------------------------------------------------------------------------------

    pub fn mem_wr(&mut self, addr: u64, data: &[u8]) {
        self.shadow.write(addr, data);
        if data.len() == 16 && addr & 0xf == 0 {
            self.wr_log.push(addr);
        }
        // a Device Context Base Address Array entry
        if let Some(d) = self.dcbaap {
            if data.len() == 8 && addr >= d + 8 && addr < d + 8 * 256 && (addr - d) % 8 == 0 {
                let s = ((addr - d) / 8) as u8;
                self.slots.entry(s).or_default().dev_ctx = u64::from_le_bytes(data.try_into().unwrap());
            }
        }
    }

    pub fn mem_rd(&mut self, addr: u64, data: &[u8]) {
        self.shadow.write(addr, data);
        if data.len() >= 8 {
            if let Some(i) = self.stream_expect.iter().position(|e| e.0 == addr) {
                let (_, before) = self.stream_expect.remove(i);
                let deq = u64::from_le_bytes(data[0..8].try_into().unwrap()) & !0xf;
                if deq == before {
                    self.v(Rule::StreamDeq, format!("the Stream Context at {addr:#x} still has TR Dequeue Pointer {deq:#x} after the TD completed"));
                }
            }
        }
        if data.len() == 16 {
            if let Some(i) = self.ev_index(addr) {
                let total = self.ev_total.max(1);
                let ccs = (self.ev_seen / total) % 2 == 0;
                let t = Trb::from_bytes(data);
                if i == self.ev_seen % total && t.cycle() == ccs {
                    self.ev_seen += 1;
                    self.on_event(t);
                }
                return;
            }
        }
        // the Output Device Context read back
        let g = self.g();
        let hits: Vec<(u8, u64)> = self.slots.iter().filter(|(_, s)| s.dev_ctx != 0).map(|(&k, s)| (k, s.dev_ctx)).collect();
        for (slot, dc) in hits {
            if addr <= dc && addr + data.len() as u64 >= dc + g.device_size() as u64 {
                self.check_dev_ctx(slot, &data[(dc - addr) as usize..(dc - addr) as usize + g.device_size()]);
            }
        }
    }

    fn check_dev_ctx(&mut self, slot: u8, b: &[u8]) {
        let Some(ex) = self.expect.remove(&slot) else { return };
        let dc = ctx::DevCtx::from_bytes(self.g(), b);
        if let Some(n) = ex.hub_ports {
            let sc = dc.slot();
            if !sc.hub || sc.num_ports != n {
                self.v(Rule::HubContext, format!("slot {slot} Output Slot Context: Hub {} Number of Ports {}, the Input Slot Context gave {n}", u8::from(sc.hub), sc.num_ports));
            }
        }
        if let Some(want) = ex.slot_state {
            let got = dc.slot().state;
            if got != want {
                let r = if ex.ep_states.iter().any(|e| e.0 == 1) { Rule::AddressState } else { Rule::ConfigState };
                self.v(r, format!("slot {slot} Output Slot Context state {got}, expected {want}"));
            }
        }
        for (d, want) in ex.ep_states {
            let got = dc.ep(d).state;
            if got != want {
                let r = if want == st::EP_HALTED {
                    Rule::HaltState
                } else if d == 1 {
                    Rule::AddressState
                } else {
                    Rule::ConfigState
                };
                self.v(r, format!("slot {slot} DCI {d} endpoint state {got}, expected {want}"));
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // rings
    // ---------------------------------------------------------------------------------------------------------------

    /// Find where a ring ends (the Link TRB) by walking the shadow from its first TRB; checks the Link TRB's Toggle Cycle.
    fn new_ring(&mut self, base: u64, ccs: bool, what: &str) -> XRing {
        let mut a = base;
        for _ in 0..4096 {
            let t = Trb::from_bytes(&self.shadow.vec(a, 16));
            if t.typ() == ty::LINK {
                if t.param & !0xf == base && !t.flag(1) {
                    self.v(Rule::LinkToggle, format!("{what}: the Link TRB at {a:#x} returns to {base:#x} without Toggle Cycle"));
                }
                return XRing { base, end: a + 16, scan: base, ccs };
            }
            a += 16;
        }
        XRing { base, end: base + 4096 * 16, scan: base, ccs }
    }

    /// Collect the new valid TRBs of a ring (cycle bit == ccs), following Link TRBs; returns them with their addresses.
    fn collect(&mut self, ring: &mut XRing) -> Vec<(u64, Trb)> {
        let mut out = Vec::new();
        for _ in 0..4096 {
            let t = Trb::from_bytes(&self.shadow.vec(ring.scan, 16));
            if t.cycle() != ring.ccs {
                break;
            }
            if t.typ() == ty::LINK {
                if t.flag(1) {
                    ring.ccs = !ring.ccs;
                }
                ring.scan = t.param & !0xf;
                continue;
            }
            out.push((ring.scan, t));
            ring.scan += 16;
        }
        out
    }

    /// Writes since the last doorbell inside a ring that the controller will not see (cycle bit mismatch): rule XHCI-T1.
    fn check_cycle(&mut self, ring_base: u64, ring_end: u64, scan_after: u64, ccs: bool, what: &str) {
        let log = std::mem::take(&mut self.wr_log);
        let mut keep = Vec::new();
        for a in log {
            if a >= ring_base && a < ring_end {
                let t = Trb::from_bytes(&self.shadow.vec(a, 16));
                if t.typ() == 0 {
                    continue;
                }
                // a TRB written at or after the scan position with the wrong cycle bit is invisible
                let at_front = a == scan_after;
                if at_front && t.cycle() != ccs {
                    self.v(Rule::CycleBit, format!("{what}: TRB {} at {a:#x} has cycle bit {} but the producer cycle state is {}", t.name(), u8::from(t.cycle()), u8::from(ccs)));
                }
            } else {
                keep.push(a);
            }
        }
        self.wr_log = keep;
    }

    /// The Endpoint Context rules of Configure Endpoint (6.2.3): streams (S1, S2) and the periodic parameters (I1, I2).
    fn endpoint_ctx_checks(&mut self, slot: u8, d: u8, e: &ctx::EpCtx) {
        let spd = self.slots.get(&slot).map_or(0, |s| s.speed);
        let bulk = matches!(e.ep_type, ept::BULK_IN | ept::BULK_OUT);
        let ss = spd >= speed::SUPER;
        if e.max_pstreams != 0 && !(ss && bulk) {
            self.v(Rule::StreamsSsBulk, format!("DCI {d}: Max Primary Streams {} on a {} endpoint of a speed ID {spd} device", e.max_pstreams, if bulk { "bulk" } else { "non-bulk" }));
        }
        if e.max_pstreams != 0 && (i64::from(e.max_pstreams) > lim("max_psa", i64::from(self.max_psa)) || !e.lsa && e.max_pstreams > 7) {
            self.v(Rule::StreamsMax, format!("DCI {d}: Max Primary Streams {} (MaxPSASize {}, LSA {})", e.max_pstreams, self.max_psa, u8::from(e.lsa)));
        }
        let periodic = matches!(e.ep_type, ept::INT_IN | ept::INT_OUT | ept::ISOCH_IN | ept::ISOCH_OUT);
        if periodic {
            let isoch = matches!(e.ep_type, ept::ISOCH_IN | ept::ISOCH_OUT);
            let (lo, hi) = match (spd, isoch) {
                (speed::FULL | speed::LOW, false) => (3, lim("int_max", 10)),
                (speed::FULL, true) => (3, 18),
                _ => (0, 15),
            };
            if i64::from(e.interval) < lo || i64::from(e.interval) > hi {
                self.v(Rule::IntervalRange, format!("DCI {d}: Interval {} outside {lo}..{hi} (speed ID {spd})", e.interval));
            }
            let esit = u32::from(e.max_esit_lo) | u32::from(e.max_esit_hi) << 16;
            let need = i64::from(e.max_packet) * (i64::from(e.max_burst) + 1);
            if i64::from(esit) < lim("esit_min", need) || esit > 48 * 1024 {
                self.v(Rule::EsitPayload, format!("DCI {d}: Max ESIT Payload {esit} (Max Packet Size {} x {} bursts)", e.max_packet, e.max_burst + 1));
            }
        }
    }

    /// The topology fields of a Slot Context (6.2.2): the Route String (H1), the hub flag (H2) and the Transaction Translator fields (H3, H4).
    fn topology_checks(&mut self, slot: u8, sl: &ctx::SlotCtx, address: bool) {
        let mut gap = false;
        for i in 0..5 {
            let n = (sl.route >> (4 * i)) & 0xf;
            if n == 0 {
                gap = true;
            } else if gap {
                self.v(Rule::RouteString, format!("Route String {:#x} has a zero nibble below nibble {i}", sl.route));
                break;
            }
        }
        if sl.hub {
            if sl.num_ports == 0 {
                self.v(Rule::HubPorts, format!("Slot {slot}: Hub = 1 with Number of Ports 0"));
            }
            self.slots.entry(slot).or_default().hub = true;
        }
        if !address {
            return;
        }
        // the device's parent in the topology: the slot on the same root port whose route is this route without its last tier
        let parent_route = if sl.route == 0 {
            None
        } else {
            let tiers = (0..5).take_while(|i| (sl.route >> (4 * i)) & 0xf != 0).count();
            if tiers == 0 { None } else { Some(sl.route & ((1u32 << (4 * (tiers - 1))) - 1)) }
        };
        let parent_speed = parent_route.and_then(|r| self.slots.iter().find(|(id, s)| **id != slot && s.port == sl.root_port && s.route == r && s.addressed).map(|(_, s)| s.speed));
        let behind_hs = parent_speed == Some(speed::HIGH);
        let ls_fs = matches!(sl.speed, speed::LOW | speed::FULL);
        let want = ls_fs && behind_hs;
        let have = sl.tt_hub_slot != 0 && sl.tt_port != 0;
        let any = sl.tt_hub_slot != 0 || sl.tt_port != 0;
        if want != have || (!want && any) {
            self.v(Rule::TtFields, format!("Slot {slot}: speed ID {}, route {:#x}, Parent Hub Slot ID {} Parent Port Number {} (behind a High-speed hub: {behind_hs})", sl.speed, sl.route, sl.tt_hub_slot, sl.tt_port));
        }
        if sl.tt_hub_slot != 0 && !self.slots.get(&sl.tt_hub_slot).is_some_and(|p| p.enabled && p.hub) && sl.tt_hub_slot != slot {
            self.v(Rule::ParentIsHub, format!("Slot {slot}: Parent Hub Slot ID {} is not an enabled hub slot", sl.tt_hub_slot));
        } else if sl.tt_hub_slot == slot {
            self.v(Rule::ParentIsHub, format!("Slot {slot}: Parent Hub Slot ID {} is the device's own slot", sl.tt_hub_slot));
        }
    }

    fn scan_commands(&mut self) {
        let Some(c) = self.crcr else { return };
        if self.cmd_ring.is_none() {
            let r = self.new_ring(c & 0x0000_ffff_ffff_ffc0, c >> 63 != 0, "command ring");
            self.cmd_ring = Some(r);
        }
        let mut ring = self.cmd_ring.take().unwrap();
        let new = self.collect(&mut ring);
        // writes that the xHC will not see: a TRB at the scan position with the wrong cycle bit
        let (b, e, s, ccs) = (ring.base, ring.end, ring.scan, ring.ccs);
        self.check_cycle(b, e, s, ccs, "command ring");
        self.cmd_ring = Some(ring);
        for (a, t) in new {
            self.commands += 1;
            self.on_command(a, t);
        }
    }

    fn slot_cmd_check(&mut self, t: &Trb) {
        let s = t.slot_id();
        let en = self.config.map_or(0, |c| c & 0xff);
        let ok = s != 0 && u32::from(s) <= en && self.slots.get(&s).is_some_and(|x| x.enabled);
        if !ok {
            self.v(Rule::SlotIdValid, format!("{} for slot {s}, which is not an enabled slot", t.name()));
        }
    }

    fn on_command(&mut self, addr: u64, t: Trb) {
        let g = self.g();
        self.cmd_out.push_back(addr);
        let mut info = None;
        match t.typ() {
            ty::ENABLE_SLOT | ty::NOOP_CMD => {}
            ty::ADDRESS_DEVICE | ty::CONFIGURE_EP | ty::EVALUATE_CTX => {
                if t.typ() == ty::CONFIGURE_EP && t.flag(9) {
                    self.slot_cmd_check(&t);
                } else {
                    self.slot_cmd_check(&t);
                    if t.param & 0x3f != 0 {
                        self.v(Rule::InputCtxAlign, format!("{} Input Context Pointer {:#x} not 64-byte aligned", t.name(), t.param));
                    }
                    let n = if t.typ() == ty::CONFIGURE_EP { 33 } else { 3 };
                    let ic = InputCtx::from_bytes(g, &self.shadow.vec(t.param & !0x3f, n * g.csz));
                    self.input_ctx_checks(&t, &ic);
                    info = Some(ic);
                }
            }
            ty::DISABLE_SLOT | ty::RESET_DEVICE => self.slot_cmd_check(&t),
            ty::RESET_EP | ty::STOP_EP | ty::SET_TR_DEQ => {
                self.slot_cmd_check(&t);
                let (s, d) = (t.slot_id(), t.ep_id());
                let state = self.slots.get(&s).and_then(|x| x.eps.get(&d)).map(|e| e.state);
                if t.typ() == ty::STOP_EP {
                    if let Some(e) = self.slots.get_mut(&s).and_then(|x| x.eps.get_mut(&d)) {
                        e.stopped_ev = false;
                    }
                }
                if t.typ() == ty::RESET_EP && state.is_some_and(|x| x != EpS::Halted) {
                    self.v(Rule::ResetEpState, format!("Reset Endpoint for slot {s} DCI {d} in state {state:?}"));
                }
                if t.typ() == ty::SET_TR_DEQ && state.is_some_and(|x| x != EpS::Stopped && x != EpS::Error) {
                    self.v(Rule::SetTrDeqState, format!("Set TR Dequeue Pointer for slot {s} DCI {d} in state {state:?}"));
                }
            }
            _ => {}
        }
        self.cmd_info.insert(addr, (t, info));
    }

    fn input_ctx_checks(&mut self, t: &Trb, ic: &InputCtx) {
        let ctl = ic.ctl();
        let slot = t.slot_id();
        let sl = ic.slot();
        if ctl.add & 1 != 0 {
            self.slots.entry(slot).or_default().mel = sl.max_exit_latency;
        }
        match t.typ() {
            ty::ADDRESS_DEVICE => {
                if ctl.add != 3 || ctl.drop != 0 || i64::from(sl.entries) != lim("addr_entries", 1) {
                    self.v(Rule::AddressFlags, format!("Address Device: Add flags {:#x}, Drop flags {:#x}, Context Entries {}", ctl.add, ctl.drop, sl.entries));
                }
                if sl.root_port == 0 || u32::from(sl.root_port) > u32::from(self.max_ports) && self.max_ports != 0 {
                    self.v(Rule::RootPort, format!("Address Device: Root Hub Port Number {} (MaxPorts {})", sl.root_port, self.max_ports));
                }
                let e0 = ic.ep(1);
                let ok = match sl.speed {
                    speed::LOW => e0.max_packet == 8,
                    speed::FULL => matches!(e0.max_packet, 8 | 16 | 32 | 64),
                    speed::HIGH => e0.max_packet == 64,
                    speed::SUPER | speed::SUPER_PLUS => e0.max_packet == 512,
                    _ => true,
                };
                if !ok {
                    self.v(Rule::Ep0Mps, format!("Address Device: EP0 Max Packet Size {} at speed {}", e0.max_packet, sl.speed));
                }
                let sc = self.last_portsc.get(&sl.root_port).copied();
                if sc.is_some_and(|v| v & portsc::PED == 0) {
                    self.v(Rule::AddressPortEnabled, format!("Address Device for root port {} whose last PORTSC {:#x} shows PED = 0", sl.root_port, sc.unwrap()));
                }
                let (port, spd) = (sl.root_port, sl.speed);
                self.topology_checks(slot, &sl, true);
                let s = self.slots.entry(slot).or_default();
                s.port = port;
                s.speed = spd;
                s.route = sl.route;
                let (a, m) = (ic.ep(1).tr_deq, ic.ep(1).max_packet);
                let (tr, dcs) = (a, ic.ep(1).dcs);
                let ring = self.new_ring(tr & !0xf, dcs, "default control ring");
                let s = self.slots.get_mut(&slot).unwrap();
                s.eps.insert(1, EpT::new(ring, m, ept::CONTROL, 0));
            }
            ty::CONFIGURE_EP => {
                if !self.slots.get(&slot).is_some_and(|s| s.addressed) {
                    self.v(Rule::SlotStateConfig, format!("Configure Endpoint for slot {slot} that has not been addressed"));
                }
                if ctl.drop & 3 != 0 {
                    self.v(Rule::DropFlags, format!("Configure Endpoint: Drop flags {:#x} include D0 / D1", ctl.drop));
                }
                let mut maxd = 0u8;
                for d in 2..32u8 {
                    if ctl.add >> d & 1 == 0 {
                        continue;
                    }
                    maxd = maxd.max(d);
                    let e = ic.ep(d);
                    let in_dir = d & 1 != 0;
                    let ok = match e.ep_type {
                        ept::ISOCH_OUT | ept::BULK_OUT | ept::INT_OUT => !in_dir,
                        ept::ISOCH_IN | ept::BULK_IN | ept::INT_IN => in_dir,
                        _ => false,
                    };
                    if !ok {
                        self.v(Rule::EpTypeDirection, format!("DCI {d}: EP Type {} does not match the direction", e.ep_type));
                    }
                    if e.max_packet == 0 {
                        self.v(Rule::EpMaxPacket, format!("DCI {d}: Max Packet Size 0"));
                    }
                    self.endpoint_ctx_checks(slot, d, &e);
                    let ring = if e.max_pstreams > 0 { XRing { base: 0, end: 0, scan: 0, ccs: false } } else { self.new_ring(e.tr_deq & !0xf, e.dcs, &format!("transfer ring of DCI {d}")) };
                    let s = self.slots.entry(slot).or_default();
                    let mut ept_ = EpT::new(ring, e.max_packet, e.ep_type, e.interval);
                    if e.max_pstreams > 0 {
                        ept_.streams = Some(StreamT { max_p: e.max_pstreams, lsa: e.lsa, array: e.tr_deq & !0xf, rings: HashMap::new() });
                    }
                    s.eps.insert(d, ept_);
                }
                if ctl.add & 1 != 0 {
                    self.topology_checks(slot, &sl, false);
                }
                if ctl.add & 1 != 0 && maxd > 0 && i64::from(sl.entries) < lim("entries_vs_dci", i64::from(maxd)) {
                    self.v(Rule::ContextEntries, format!("Context Entries {} < highest added DCI {maxd}", sl.entries));
                }
            }
            _ => {
                // Evaluate Context
                if !self.slots.get(&slot).is_some_and(|s| s.addressed) {
                    self.v(Rule::SlotStateConfig, format!("Evaluate Context for slot {slot} that has not been addressed"));
                }
                if ctl.add & 2 != 0 {
                    let e0 = ic.ep(1);
                    let spd = self.slots.get(&slot).map_or(0, |s| s.speed);
                    let ok = match spd {
                        speed::LOW => e0.max_packet == 8,
                        speed::FULL => matches!(e0.max_packet, 8 | 16 | 32 | 64),
                        speed::HIGH => e0.max_packet == 64,
                        speed::SUPER | speed::SUPER_PLUS => e0.max_packet == 512,
                        _ => true,
                    };
                    if !ok {
                        self.v(Rule::Ep0Mps, format!("Evaluate Context: EP0 Max Packet Size {} at speed {spd}", e0.max_packet));
                    }
                }
            }
        }
    }

    fn scan_transfers(&mut self, slot: u8, dci: u8, sid: u16) {
        let Some(mut ep) = self.slots.get_mut(&slot).and_then(|s| s.eps.remove(&dci)) else { return };
        let mut ring = match ep.streams.as_mut().and_then(|st| st.rings.remove(&sid)) {
            Some(r) => r,
            None => (std::mem::replace(&mut ep.ring, XRing { base: 0, end: 0, scan: 0, ccs: false }), 0, 0),
        };
        let new = self.collect(&mut ring.0);
        let (b, e, s, c) = (ring.0.base, ring.0.end, ring.0.scan, ring.0.ccs);
        self.check_cycle(b, e, s, c, &format!("transfer ring of slot {slot} DCI {dci}"));
        if let Some(st) = ep.streams.as_mut() {
            st.rings.insert(sid, ring);
        } else {
            ep.ring = ring.0;
        }
        ep.open += new.iter().filter(|(_, t)| matches!(t.typ(), ty::NORMAL | ty::ISOCH | ty::STATUS) && !t.chain()).count() as u32;
        self.transfers += new.len() as u64;
        self.check_tds(dci, &ep, &new);
        self.slots.get_mut(&slot).unwrap().eps.insert(dci, ep);
    }

    fn check_tds(&mut self, dci: u8, ep: &EpT, trbs: &[(u64, Trb)]) {
        let mps = usize::from(ep.mps.max(1));
        let mut i = 0;
        while i < trbs.len() {
            if dci == 1 {
                // a control TD: Setup, [Data...], [Event Data], Status
                let (_, s) = trbs[i];
                if s.typ() != ty::SETUP {
                    i += 1;
                    continue;
                }
                let setup = s.param.to_le_bytes();
                if !s.idt() || i64::from(s.len()) != lim("setup_len", 8) {
                    self.v(Rule::SetupStage, format!("Setup Stage TRB: IDT {}, length {}", u8::from(s.idt()), s.len()));
                }
                if setup[0] == 0 && setup[1] == 5 {
                    self.v(Rule::SetAddressOnRing, "SET_ADDRESS queued on the Default Control Endpoint ring".to_string());
                }
                let wlen = u16::from_le_bytes([setup[6], setup[7]]);
                let dir_in = setup[0] & 0x80 != 0;
                let trt = ((s.control >> 16) & 3) as u8;
                let mut j = i + 1;
                let mut datas = Vec::new();
                while j < trbs.len() && matches!(trbs[j].1.typ(), ty::DATA | ty::NORMAL | ty::EVENT_DATA) {
                    if trbs[j].1.typ() != ty::EVENT_DATA {
                        datas.push(trbs[j]);
                    }
                    j += 1;
                }
                if j >= trbs.len() || trbs[j].1.typ() != ty::STATUS {
                    i = j.max(i + 1);
                    continue;
                }
                let status = trbs[j].1;
                let want_trt = if wlen == 0 { 0 } else if dir_in { 3 } else { 2 };
                let data_dir_ok = datas.first().is_none_or(|d| d.1.typ() != ty::DATA || (d.1.control >> 16 & 1 != 0) == dir_in);
                if trt != want_trt || (wlen == 0) != datas.is_empty() || !data_dir_ok {
                    self.v(Rule::TransferType, format!("Setup Stage TRT {trt}, wLength {wlen}, direction {}, {} data TRB(s)", if dir_in { "IN" } else { "OUT" }, datas.len()));
                }
                let sdir = status.control >> 16 & 1 != 0;
                let want_dir = if wlen == 0 { true } else { !dir_in };
                if sdir != want_dir {
                    self.v(Rule::StatusDirection, format!("Status Stage DIR {} with a {} data stage", u8::from(sdir), if wlen == 0 { "missing" } else if dir_in { "IN" } else { "OUT" }));
                }
                self.td_checks(&datas.iter().map(|d| d.1).collect::<Vec<_>>(), mps, true);
                i = j + 1;
            } else {
                // a Normal TD: TRBs chained until one without CH
                let mut j = i;
                let mut td = Vec::new();
                while j < trbs.len() {
                    td.push(trbs[j].1);
                    let more = trbs[j].1.chain();
                    j += 1;
                    if !more {
                        break;
                    }
                }
                self.td_checks(&td, mps, false);
                self.flag_checks(&td);
                i = j;
            }
        }
    }

    /// BEI without IOC (E1), ENT without a following Event Data TRB (E2), and the Event Data events the controller now owes (V17).
    fn flag_checks(&mut self, td: &[Trb]) {
        let n = td.len();
        for (k, t) in td.iter().enumerate() {
            if t.bei() && !t.ioc() {
                self.v(Rule::BeiIoc, format!("{} TRB {k} of {n} has BEI without IOC", t.name()));
            }
            if t.ent() && !(k + 1 < n && td[k + 1].typ() == ty::EVENT_DATA) {
                self.v(Rule::EntEventData, format!("{} TRB {k} of {n} has ENT but no Event Data TRB follows", t.name()));
            }
            if t.typ() == ty::EVENT_DATA && t.ioc() {
                self.ed_expect.insert(t.param);
            }
        }
    }

    fn td_checks(&mut self, td: &[Trb], mps: usize, _control: bool) {
        let total: usize = td.iter().filter(|t| !t.idt()).map(|t| t.len() as usize).sum();
        let mut sent = 0usize;
        let n = td.len();
        for (k, t) in td.iter().enumerate() {
            if !matches!(t.typ(), ty::NORMAL | ty::DATA | ty::ISOCH) {
                continue;
            }
            if t.len() as i64 > lim("trb_len_max", 65536) {
                self.v(Rule::TrbLength, format!("{} TRB length {} > 64 KB", t.name(), t.len()));
            }
            if !t.idt() && !t.is_empty() && i64::from(t.len()) <= lim("trb_len_max", 65536) && (t.param & 0xffff) + u64::from(t.len()) > lim("boundary", 0x1_0000) as u64 {
                self.v(Rule::Boundary64k, format!("{} TRB buffer {:#x} + {} spans a 64 KB boundary", t.name(), t.param, t.len()));
            }
            sent += t.len() as usize;
            let want = if k + 1 == n { 0 } else { (total.saturating_sub(sent)).div_ceil(mps).min(31) as u32 };
            if t.typ() != ty::ISOCH && t.td_size() != want {
                self.v(Rule::TdSize, format!("{} TRB {k} of {n}: TD Size {}, expected {want}", t.name(), t.td_size()));
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // events (the controller towards the driver)
    // ---------------------------------------------------------------------------------------------------------------

    fn on_event(&mut self, t: Trb) {
        self.events += 1;
        let typ = t.typ();
        if typ != ty::TRANSFER_EVENT {
            self.bei_block = false;
        }
        if !(32..=39).contains(&typ) && !(48..=63).contains(&typ) {
            self.v(Rule::EventCode, format!("Event Ring holds a TRB of type {typ}, which is not an event"));
            return;
        }
        if matches!(typ, ty::CMD_COMPLETION | ty::TRANSFER_EVENT | ty::PORT_STATUS_CHANGE | ty::HC_EVENT) && !cc::defined(t.code()) {
            self.v(Rule::EventCode, format!("{} with undefined completion code {}", t.name(), t.code()));
        }
        match typ {
            ty::CMD_COMPLETION => self.on_cmd_event(t),
            ty::TRANSFER_EVENT => self.on_xfer_event(t),
            ty::PORT_STATUS_CHANGE => {
                let p = (t.param >> 24) as u8;
                if p == 0 || (self.max_ports != 0 && i64::from(p) > lim("ports_max", i64::from(self.max_ports))) {
                    self.v(Rule::PortEventId, format!("Port Status Change Event for Port ID {p} (MaxPorts {})", self.max_ports));
                }
            }
            _ => {}
        }
    }

    fn on_cmd_event(&mut self, t: Trb) {
        let code = t.code();
        if code == cc::COMMAND_RING_STOPPED || code == cc::COMMAND_ABORTED {
            self.cmd_out.clear();
            self.cmd_started = false;
            return;
        }
        let Some(front) = self.cmd_out.pop_front() else {
            self.v(Rule::CmdEventPointer, format!("Command Completion Event {:#x} with no command outstanding", t.param));
            return;
        };
        if t.param != front {
            self.v(Rule::CmdEventPointer, format!("Command Completion Event pointer {:#x}, the oldest outstanding command is at {front:#x}", t.param));
        }
        let Some((cmd, ic)) = self.cmd_info.remove(&front) else { return };
        let slot = cmd.slot_id();
        if code != cc::SUCCESS {
            return;
        }
        match cmd.typ() {
            ty::ENABLE_SLOT => {
                let id = t.slot_id();
                let dup = self.slots.get(&id).is_some_and(|s| s.enabled);
                if id == 0 || u32::from(id) > self.config.map_or(255, |c| c & 0xff) || dup {
                    self.v(Rule::EnableSlotId, format!("Enable Slot returned Slot ID {id}{}", if dup { " (already in use)" } else { "" }));
                }
                if id != 0 {
                    self.slots.entry(id).or_default().enabled = true;
                }
            }
            ty::DISABLE_SLOT => {
                self.slots.remove(&slot);
            }
            ty::ADDRESS_DEVICE => {
                if let Some(s) = self.slots.get_mut(&slot) {
                    s.addressed = true;
                }
                let want = if cmd.flag(9) { st::SLOT_DEFAULT } else { st::SLOT_ADDRESSED };
                self.expect.insert(slot, Expect { slot_state: Some(want), ep_states: vec![(1, st::EP_RUNNING)], hub_ports: None });
            }
            ty::CONFIGURE_EP => {
                if let Some(ic) = ic {
                    let ctl = ic.ctl();
                    let mut ex = Expect::default();
                    if ctl.add & 1 != 0 && ic.slot().hub {
                        ex.hub_ports = Some(ic.slot().num_ports);
                    }
                    let mut any = false;
                    for d in 2..32u8 {
                        if ctl.add >> d & 1 != 0 {
                            ex.ep_states.push((d, st::EP_RUNNING));
                            any = true;
                        } else if ctl.drop >> d & 1 != 0 {
                            ex.ep_states.push((d, st::EP_DISABLED));
                            if let Some(s) = self.slots.get_mut(&slot) {
                                s.eps.remove(&d);
                            }
                        }
                    }
                    if any {
                        ex.slot_state = Some(st::SLOT_CONFIGURED);
                    }
                    self.expect.insert(slot, ex);
                }
            }
            ty::RESET_EP => {
                if let Some(e) = self.slots.get_mut(&slot).and_then(|s| s.eps.get_mut(&cmd.ep_id())) {
                    e.state = EpS::Stopped;
                }
            }
            ty::STOP_EP => {
                let mut owed = false;
                if let Some(e) = self.slots.get_mut(&slot).and_then(|s| s.eps.get_mut(&cmd.ep_id())) {
                    e.state = EpS::Stopped;
                    owed = e.open > 0 && !e.stopped_ev;
                    e.open = 0;
                }
                let d = cmd.ep_id();
                let mut k = 0;
                while k < self.stream_wait.len() {
                    if self.stream_wait[k].0 == slot && self.stream_wait[k].1 == d {
                        let w = self.stream_wait.remove(k);
                        self.stream_expect.push((w.2, w.3));
                    } else {
                        k += 1;
                    }
                }
                if owed {
                    self.v(Rule::StoppedEvent, format!("Stop Endpoint for slot {slot} DCI {} completed with a TD in progress and no Stopped Transfer Event", cmd.ep_id()));
                }
            }
            ty::SET_TR_DEQ => {
                if let Some(e) = self.slots.get_mut(&slot).and_then(|s| s.eps.get_mut(&cmd.ep_id())) {
                    e.state = EpS::Stopped;
                    e.ring.scan = cmd.param & !0xf;
                    e.ring.ccs = cmd.param & 1 != 0;
                }
            }
            _ => {}
        }
    }

    fn on_xfer_event(&mut self, t: Trb) {
        let (slot, d) = (t.slot_id(), t.ep_id());
        let code = t.code();
        let ed = t.flag(2);
        let Some(ep) = self.slots.get(&slot).and_then(|s| s.eps.get(&d)) else {
            self.v(Rule::XferEventPointer, format!("Transfer Event for slot {slot} DCI {d}, which is not a configured endpoint"));
            return;
        };
        let (mut base, mut end) = (ep.ring.base, ep.ring.end);
        let mut stream_hit = None;
        if let Some(st) = &ep.streams {
            if let Some((&sid, r)) = st.rings.iter().find(|(_, r)| t.param >= r.0.base && t.param < r.0.end) {
                (base, end) = (r.0.base, r.0.end);
                stream_hit = Some((sid, r.1, r.2));
            }
        }
        let (ep_ty, ep_interval) = (ep.ty, ep.interval);
        let mut bei = false;
        if !ed {
            let p = t.param;
            let ok_ptr = p & 0xf == 0 && p >= base && p < end;
            if ok_ptr {
                let trb = Trb::from_bytes(&self.shadow.vec(p, 16));
                bei = trb.bei() && trb.ioc();
            }
            if !ok_ptr {
                self.v(Rule::XferEventPointer, format!("Transfer Event TRB Pointer {p:#x} is outside the ring {base:#x}..{end:#x} of slot {slot} DCI {d}"));
            } else {
                let trb = Trb::from_bytes(&self.shadow.vec(p, 16));
                if trb.is_transfer() && i64::from(t.status & 0xff_ffff) > lim("residual", i64::from(trb.len())) && code != cc::STOPPED {
                    self.v(Rule::ResidualLength, format!("Transfer Event residual {} exceeds the TRB length {}", t.status & 0xff_ffff, trb.len()));
                }
            }
        }
        self.bei_block = bei;
        if ed {
            self.ed_expect.remove(&t.param);
        }
        let stopped = matches!(code, cc::STOPPED | cc::STOPPED_LENGTH_INVALID | cc::STOPPED_SHORT_PACKET);
        let now = self.t;
        let (uf, cps) = (self.uframe_clk, self.clk_ps);
        let mut late = None;
        if let Some(e) = self.slots.get_mut(&slot).and_then(|s| s.eps.get_mut(&d)) {
            if stopped {
                e.stopped_ev = true;
            } else if !ed {
                e.open = e.open.saturating_sub(1);
            }
            if matches!(ep_ty, ept::INT_IN | ept::INT_OUT) && !ed && matches!(code, cc::SUCCESS | cc::SHORT_PACKET) {
                if let Some(prev) = e.last_event {
                    let need = (1u64 << ep_interval.min(15)) * uf * cps;
                    let slack = lim("sched_tol", 16) as u64 * cps;
                    if now - prev + slack < need {
                        late = Some((now - prev, need));
                    }
                }
                e.last_event = Some(now);
            }
        }
        if let Some((got, need)) = late {
            self.v(Rule::ServiceInterval, format!("two Transfer Events of slot {slot} DCI {d} {got} ps apart, the service interval is {need} ps"));
        }
        if let (Some((_, ctx_addr, before)), true) = (stream_hit, matches!(code, cc::SUCCESS | cc::SHORT_PACKET)) {
            self.stream_wait.push((slot, d, ctx_addr, before));
        }
        if code == cc::TRB_ERROR {
            if let Some(e) = self.slots.get_mut(&slot).and_then(|s| s.eps.get_mut(&d)) {
                e.state = EpS::Error;
            }
        }
        if matches!(code, cc::STALL | cc::USB_TRANSACTION | cc::BABBLE) {
            if let Some(e) = self.slots.get_mut(&slot).and_then(|s| s.eps.get_mut(&d)) {
                e.state = EpS::Halted;
            }
            self.expect.entry(slot).or_default().ep_states.push((d, st::EP_HALTED));
        }
    }

    /// The slot state the checker believes (for tests).
    pub fn ep_halted(&self, slot: u8, dci: u8) -> bool {
        self.slots.get(&slot).and_then(|s| s.eps.get(&dci)).is_some_and(|e| e.state == EpS::Halted)
    }
}

/// A [`HostIf`] that reports everything the driver does and sees to a shared [`Checker`].
pub struct Traced<H: HostIf> {
    pub h: H,
    pub chk: Rc<RefCell<Checker>>,
    /// Picoseconds per `wait` clock for the violation timestamps (defined here).
    pub ps_per_clock: u64,
    now: u64,
}

impl<H: HostIf> Traced<H> {
    pub fn new(h: H, chk: Rc<RefCell<Checker>>) -> Traced<H> {
        Traced { h, chk, ps_per_clock: 4000, now: 0 }
    }
}

impl<H: HostIf> HostIf for Traced<H> {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        let v = self.h.r32(off).await?;
        self.chk.borrow_mut().set_time(self.now * self.ps_per_clock);
        self.chk.borrow_mut().rd(off, v);
        Ok(v)
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.chk.borrow_mut().set_time(self.now * self.ps_per_clock);
        self.chk.borrow_mut().wr(off, v);
        self.h.w32(off, v).await
    }
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8> {
        let d = self.h.mread(addr, len);
        self.chk.borrow_mut().set_time(self.now * self.ps_per_clock);
        self.chk.borrow_mut().mem_rd(addr, &d);
        d
    }
    fn mwrite(&mut self, addr: u64, data: &[u8]) {
        self.chk.borrow_mut().mem_wr(addr, data);
        self.h.mwrite(addr, data)
    }
    async fn wait(&mut self, n: u64) {
        self.now += n;
        self.h.wait(n).await
    }
    async fn hook(&mut self, code: u64, v: u32) -> Result<(), String> {
        self.h.hook(code, v).await
    }
    async fn wait_irq(&mut self, n: u64) -> bool {
        self.now += n;
        self.h.wait_irq(n).await
    }
}
