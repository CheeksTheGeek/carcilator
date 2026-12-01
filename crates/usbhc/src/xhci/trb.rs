// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! xHCI Transfer Request Blocks (xHCI 2.0 chapter 6.4): the 16-byte codec, type and completion-code numbers, builders for every
//! TRB the driver and the controller exchange.

/// TRB type numbers (xHCI 2.0 Table 6-91).
pub mod ty {
    pub const NORMAL: u8 = 1;
    pub const SETUP: u8 = 2;
    pub const DATA: u8 = 3;
    pub const STATUS: u8 = 4;
    pub const ISOCH: u8 = 5;
    pub const LINK: u8 = 6;
    pub const EVENT_DATA: u8 = 7;
    pub const NOOP: u8 = 8;
    pub const ENABLE_SLOT: u8 = 9;
    pub const DISABLE_SLOT: u8 = 10;
    pub const ADDRESS_DEVICE: u8 = 11;
    pub const CONFIGURE_EP: u8 = 12;
    pub const EVALUATE_CTX: u8 = 13;
    pub const RESET_EP: u8 = 14;
    pub const STOP_EP: u8 = 15;
    pub const SET_TR_DEQ: u8 = 16;
    pub const RESET_DEVICE: u8 = 17;
    pub const FORCE_EVENT: u8 = 18;
    pub const NEGOTIATE_BW: u8 = 19;
    pub const SET_LTV: u8 = 20;
    pub const GET_PORT_BW: u8 = 21;
    pub const FORCE_HEADER: u8 = 22;
    pub const NOOP_CMD: u8 = 23;
    pub const TRANSFER_EVENT: u8 = 32;
    pub const CMD_COMPLETION: u8 = 33;
    pub const PORT_STATUS_CHANGE: u8 = 34;
    pub const BW_REQUEST: u8 = 35;
    pub const DOORBELL_EVENT: u8 = 36;
    pub const HC_EVENT: u8 = 37;
    pub const DEV_NOTIFICATION: u8 = 38;
    pub const MFINDEX_WRAP: u8 = 39;
}

/// Completion codes (xHCI 2.0 Table 6-90).
pub mod cc {
    pub const INVALID: u8 = 0;
    pub const SUCCESS: u8 = 1;
    pub const DATA_BUFFER: u8 = 2;
    pub const BABBLE: u8 = 3;
    pub const USB_TRANSACTION: u8 = 4;
    pub const TRB_ERROR: u8 = 5;
    pub const STALL: u8 = 6;
    pub const RESOURCE: u8 = 7;
    pub const BANDWIDTH: u8 = 8;
    pub const NO_SLOTS: u8 = 9;
    pub const INVALID_STREAM_TYPE: u8 = 10;
    pub const SLOT_NOT_ENABLED: u8 = 11;
    pub const EP_NOT_ENABLED: u8 = 12;
    pub const SHORT_PACKET: u8 = 13;
    pub const RING_UNDERRUN: u8 = 14;
    pub const RING_OVERRUN: u8 = 15;
    pub const VF_EVENT_RING_FULL: u8 = 16;
    pub const PARAMETER: u8 = 17;
    pub const BANDWIDTH_OVERRUN: u8 = 18;
    pub const CONTEXT_STATE: u8 = 19;
    pub const NO_PING_RESPONSE: u8 = 20;
    pub const EVENT_RING_FULL: u8 = 21;
    pub const INCOMPATIBLE_DEVICE: u8 = 22;
    pub const MISSED_SERVICE: u8 = 23;
    pub const COMMAND_RING_STOPPED: u8 = 24;
    pub const COMMAND_ABORTED: u8 = 25;
    pub const STOPPED: u8 = 26;
    pub const STOPPED_LENGTH_INVALID: u8 = 27;
    pub const STOPPED_SHORT_PACKET: u8 = 28;
    pub const MAX_EXIT_LATENCY: u8 = 29;
    pub const ISOCH_BUFFER_OVERRUN: u8 = 31;
    pub const EVENT_LOST: u8 = 32;
    pub const UNDEFINED: u8 = 33;
    pub const INVALID_STREAM_ID: u8 = 34;
    pub const SECONDARY_BANDWIDTH: u8 = 35;
    pub const SPLIT_TRANSACTION: u8 = 36;

    /// True for the codes xHCI 2.0 Table 6-90 defines (0 and 30 are Invalid / Reserved, 37..=191 reserved, 192..=223 vendor).
    pub fn defined(c: u8) -> bool {
        matches!(c, 1..=29 | 31..=36 | 192..=255)
    }
    pub fn name(c: u8) -> &'static str {
        match c {
            1 => "Success",
            2 => "Data Buffer Error",
            3 => "Babble Detected",
            4 => "USB Transaction Error",
            5 => "TRB Error",
            6 => "Stall Error",
            7 => "Resource Error",
            8 => "Bandwidth Error",
            9 => "No Slots Available",
            10 => "Invalid Stream Type",
            11 => "Slot Not Enabled",
            12 => "Endpoint Not Enabled",
            13 => "Short Packet",
            14 => "Ring Underrun",
            15 => "Ring Overrun",
            17 => "Parameter Error",
            19 => "Context State Error",
            24 => "Command Ring Stopped",
            25 => "Command Aborted",
            26 => "Stopped",
            27 => "Stopped - Length Invalid",
            28 => "Stopped - Short Packet",
            _ => "other",
        }
    }
}

/// One 16-byte TRB: parameter (DW0-1), status (DW2), control (DW3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trb {
    pub param: u64,
    pub status: u32,
    pub control: u32,
}

pub const TRB_SIZE: u64 = 16;

impl Trb {
    pub fn from_bytes(b: &[u8]) -> Trb {
        Trb {
            param: u64::from_le_bytes(b[0..8].try_into().unwrap()),
            status: u32::from_le_bytes(b[8..12].try_into().unwrap()),
            control: u32::from_le_bytes(b[12..16].try_into().unwrap()),
        }
    }
    pub fn to_bytes(&self) -> [u8; 16] {
        let mut o = [0u8; 16];
        o[0..8].copy_from_slice(&self.param.to_le_bytes());
        o[8..12].copy_from_slice(&self.status.to_le_bytes());
        o[12..16].copy_from_slice(&self.control.to_le_bytes());
        o
    }
    pub fn cycle(&self) -> bool {
        self.control & 1 != 0
    }
    pub fn set_cycle(&mut self, c: bool) {
        self.control = (self.control & !1) | u32::from(c);
    }
    pub fn typ(&self) -> u8 {
        ((self.control >> 10) & 0x3f) as u8
    }
    pub fn with_type(mut self, t: u8) -> Trb {
        self.control = (self.control & !(0x3f << 10)) | (u32::from(t) << 10);
        self
    }
    pub fn flag(&self, bit: u32) -> bool {
        self.control >> bit & 1 != 0
    }
    pub fn with_flag(mut self, bit: u32, v: bool) -> Trb {
        self.control = (self.control & !(1 << bit)) | (u32::from(v) << bit);
        self
    }
    // transfer TRB flags (xHCI 2.0 6.4.1)
    pub fn ent(&self) -> bool {
        self.flag(1)
    }
    pub fn isp(&self) -> bool {
        self.flag(2)
    }
    pub fn chain(&self) -> bool {
        self.flag(4)
    }
    pub fn ioc(&self) -> bool {
        self.flag(5)
    }
    pub fn idt(&self) -> bool {
        self.flag(6)
    }
    pub fn bei(&self) -> bool {
        self.flag(9)
    }
    /// TRB Transfer Length (bits 16:0 of the status DW).
    pub fn len(&self) -> u32 {
        self.status & 0x1_ffff
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn td_size(&self) -> u32 {
        (self.status >> 17) & 0x1f
    }
    pub fn intr_target(&self) -> u32 {
        self.status >> 22
    }
    pub fn slot_id(&self) -> u8 {
        (self.control >> 24) as u8
    }
    /// Endpoint ID field of command TRBs and transfer events (bits 20:16 of the control DW).
    pub fn ep_id(&self) -> u8 {
        ((self.control >> 16) & 0x1f) as u8
    }
    /// Completion code of an event TRB (status bits 31:24).
    pub fn code(&self) -> u8 {
        (self.status >> 24) as u8
    }

    // ---- builders (the cycle bit is left clear: the ring writer sets it) ----
    pub fn normal(buf: u64, len: u32, td_size: u32, ioc: bool, chain: bool, isp: bool) -> Trb {
        Trb { param: buf, status: (len & 0x1_ffff) | (td_size.min(31) << 17), control: 0 }
            .with_type(ty::NORMAL)
            .with_flag(5, ioc)
            .with_flag(4, chain)
            .with_flag(2, isp)
    }
    /// Setup Stage TRB: 8 bytes of setup data as the parameter, IDT set, length 8; `trt` 0 no data, 2 OUT, 3 IN.
    pub fn setup(setup: [u8; 8], trt: u8) -> Trb {
        let mut t = Trb { param: u64::from_le_bytes(setup), status: 8, control: u32::from(trt) << 16 };
        t = t.with_type(ty::SETUP).with_flag(6, true);
        t
    }
    pub fn data(buf: u64, len: u32, dir_in: bool, td_size: u32, chain: bool, ioc: bool, isp: bool) -> Trb {
        let mut t = Trb { param: buf, status: (len & 0x1_ffff) | (td_size.min(31) << 17), control: u32::from(dir_in) << 16 };
        t = t.with_type(ty::DATA).with_flag(4, chain).with_flag(5, ioc).with_flag(2, isp);
        t
    }
    pub fn status(dir_in: bool, ioc: bool) -> Trb {
        Trb { param: 0, status: 0, control: u32::from(dir_in) << 16 }.with_type(ty::STATUS).with_flag(5, ioc)
    }
    pub fn event_data(data: u64, ioc: bool) -> Trb {
        Trb { param: data, status: 0, control: 0 }.with_type(ty::EVENT_DATA).with_flag(5, ioc)
    }
    pub fn noop() -> Trb {
        Trb::default().with_type(ty::NOOP).with_flag(5, true)
    }
    pub fn link(next: u64, toggle: bool) -> Trb {
        Trb { param: next, status: 0, control: 0 }.with_type(ty::LINK).with_flag(1, toggle)
    }
    pub fn isoch(buf: u64, len: u32, frame_id: u32, sia: bool, ioc: bool, tlbpc: u8, tbc: u8) -> Trb {
        Trb { param: buf, status: len & 0x1_ffff, control: (u32::from(tbc & 3) << 7) | (u32::from(tlbpc & 0xf) << 16) | ((frame_id & 0x7ff) << 20) }
            .with_type(ty::ISOCH)
            .with_flag(5, ioc)
            .with_flag(31, sia)
    }
    // commands
    pub fn cmd(t: u8) -> Trb {
        Trb::default().with_type(t)
    }
    pub fn cmd_slot(t: u8, slot: u8) -> Trb {
        let mut c = Trb::cmd(t);
        c.control |= u32::from(slot) << 24;
        c
    }
    pub fn address_device(input_ctx: u64, slot: u8, bsr: bool) -> Trb {
        let mut c = Trb::cmd_slot(ty::ADDRESS_DEVICE, slot).with_flag(9, bsr);
        c.param = input_ctx;
        c
    }
    pub fn configure_ep(input_ctx: u64, slot: u8, dc: bool) -> Trb {
        let mut c = Trb::cmd_slot(ty::CONFIGURE_EP, slot).with_flag(9, dc);
        c.param = input_ctx;
        c
    }
    pub fn evaluate_ctx(input_ctx: u64, slot: u8) -> Trb {
        let mut c = Trb::cmd_slot(ty::EVALUATE_CTX, slot);
        c.param = input_ctx;
        c
    }
    pub fn ep_cmd(t: u8, slot: u8, dci: u8) -> Trb {
        let mut c = Trb::cmd_slot(t, slot);
        c.control |= u32::from(dci & 0x1f) << 16;
        c
    }
    pub fn reset_ep(slot: u8, dci: u8, tsp: bool) -> Trb {
        Trb::ep_cmd(ty::RESET_EP, slot, dci).with_flag(9, tsp)
    }
    pub fn stop_ep(slot: u8, dci: u8, sp: bool) -> Trb {
        Trb::ep_cmd(ty::STOP_EP, slot, dci).with_flag(23, sp)
    }
    pub fn set_tr_deq(slot: u8, dci: u8, ptr: u64, dcs: bool, stream: u16) -> Trb {
        let mut c = Trb::ep_cmd(ty::SET_TR_DEQ, slot, dci);
        c.param = (ptr & !0xf) | u64::from(dcs) | (u64::from(stream & 7) << 1);
        c.status = u32::from(stream) << 16;
        c
    }
    // events
    pub fn cmd_completion(trb_ptr: u64, code: u8, param: u32, slot: u8) -> Trb {
        Trb { param: trb_ptr, status: (u32::from(code) << 24) | (param & 0xff_ffff), control: u32::from(slot) << 24 }.with_type(ty::CMD_COMPLETION)
    }
    pub fn transfer_event(trb_ptr: u64, code: u8, residual: u32, slot: u8, ep_id: u8, ed: bool) -> Trb {
        Trb { param: trb_ptr, status: (u32::from(code) << 24) | (residual & 0xff_ffff), control: (u32::from(slot) << 24) | (u32::from(ep_id) << 16) }
            .with_type(ty::TRANSFER_EVENT)
            .with_flag(2, ed)
    }
    pub fn port_status_change(port: u8) -> Trb {
        Trb { param: u64::from(port) << 24, status: u32::from(cc::SUCCESS) << 24, control: 0 }.with_type(ty::PORT_STATUS_CHANGE)
    }
    pub fn name(&self) -> &'static str {
        match self.typ() {
            ty::NORMAL => "Normal",
            ty::SETUP => "Setup Stage",
            ty::DATA => "Data Stage",
            ty::STATUS => "Status Stage",
            ty::ISOCH => "Isoch",
            ty::LINK => "Link",
            ty::EVENT_DATA => "Event Data",
            ty::NOOP => "No Op",
            ty::ENABLE_SLOT => "Enable Slot",
            ty::DISABLE_SLOT => "Disable Slot",
            ty::ADDRESS_DEVICE => "Address Device",
            ty::CONFIGURE_EP => "Configure Endpoint",
            ty::EVALUATE_CTX => "Evaluate Context",
            ty::RESET_EP => "Reset Endpoint",
            ty::STOP_EP => "Stop Endpoint",
            ty::SET_TR_DEQ => "Set TR Dequeue Pointer",
            ty::RESET_DEVICE => "Reset Device",
            ty::FORCE_EVENT => "Force Event",
            ty::NOOP_CMD => "No Op Command",
            ty::TRANSFER_EVENT => "Transfer Event",
            ty::CMD_COMPLETION => "Command Completion Event",
            ty::PORT_STATUS_CHANGE => "Port Status Change Event",
            ty::HC_EVENT => "Host Controller Event",
            ty::MFINDEX_WRAP => "MFINDEX Wrap Event",
            _ => "TRB",
        }
    }
    pub fn is_command(&self) -> bool {
        matches!(self.typ(), 9..=25)
    }
    pub fn is_transfer(&self) -> bool {
        matches!(self.typ(), 1..=8)
    }
    pub fn is_event(&self) -> bool {
        matches!(self.typ(), 32..=39)
    }
}

#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn codec_round_trips() {
        let t = Trb::normal(0x1234_5670, 100, 3, true, false, true).with_type(ty::NORMAL);
        let r = Trb::from_bytes(&t.to_bytes());
        assert_eq!(r, t);
        assert_eq!(r.len(), 100);
        assert_eq!(r.td_size(), 3);
        assert!(r.ioc() && r.isp() && !r.chain());
        assert_eq!(Trb::setup([0x80, 6, 0, 1, 0, 0, 18, 0], 3).control >> 16 & 3, 3);
        let e = Trb::cmd_completion(0x1000, cc::SUCCESS, 0, 5);
        assert_eq!((e.code(), e.slot_id(), e.typ()), (1, 5, ty::CMD_COMPLETION));
    }
}
