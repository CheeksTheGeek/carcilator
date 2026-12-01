// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! xHCI device data structures (xHCI 2.0 chapter 6.2): Slot Context, Endpoint Context, Input Control Context, Device and Input
//! Context layouts for 32-byte (HCCPARAMS1.CSZ = 0) and 64-byte contexts.

/// Endpoint types (xHCI 2.0 Table 6-9).
pub mod ept {
    pub const NOT_VALID: u8 = 0;
    pub const ISOCH_OUT: u8 = 1;
    pub const BULK_OUT: u8 = 2;
    pub const INT_OUT: u8 = 3;
    pub const CONTROL: u8 = 4;
    pub const ISOCH_IN: u8 = 5;
    pub const BULK_IN: u8 = 6;
    pub const INT_IN: u8 = 7;
}

/// Endpoint states (xHCI 2.0 Table 6-8) and slot states (Table 6-7).
pub mod st {
    pub const EP_DISABLED: u8 = 0;
    pub const EP_RUNNING: u8 = 1;
    pub const EP_HALTED: u8 = 2;
    pub const EP_STOPPED: u8 = 3;
    pub const EP_ERROR: u8 = 4;
    pub const SLOT_DISABLED: u8 = 0;
    pub const SLOT_DEFAULT: u8 = 1;
    pub const SLOT_ADDRESSED: u8 = 2;
    pub const SLOT_CONFIGURED: u8 = 3;
}

/// Port speed IDs of the default Protocol Speed ID mapping (xHCI 2.0 Table 7-13).
pub mod speed {
    pub const FULL: u8 = 1;
    pub const LOW: u8 = 2;
    pub const HIGH: u8 = 3;
    pub const SUPER: u8 = 4;
    pub const SUPER_PLUS: u8 = 5;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotCtx {
    pub route: u32,
    pub speed: u8,
    pub mtt: bool,
    pub hub: bool,
    pub entries: u8,
    pub max_exit_latency: u16,
    pub root_port: u8,
    pub num_ports: u8,
    pub tt_hub_slot: u8,
    pub tt_port: u8,
    pub ttt: u8,
    pub intr_target: u16,
    pub dev_addr: u8,
    pub state: u8,
}

impl SlotCtx {
    pub fn to_dw(&self) -> [u32; 8] {
        [
            (self.route & 0xf_ffff) | (u32::from(self.speed & 0xf) << 20) | (u32::from(self.mtt) << 25) | (u32::from(self.hub) << 26) | (u32::from(self.entries & 0x1f) << 27),
            u32::from(self.max_exit_latency) | (u32::from(self.root_port) << 16) | (u32::from(self.num_ports) << 24),
            u32::from(self.tt_hub_slot) | (u32::from(self.tt_port) << 8) | (u32::from(self.ttt & 3) << 16) | (u32::from(self.intr_target & 0x3ff) << 22),
            u32::from(self.dev_addr) | (u32::from(self.state & 0x1f) << 27),
            0,
            0,
            0,
            0,
        ]
    }
    pub fn from_dw(d: &[u32]) -> SlotCtx {
        SlotCtx {
            route: d[0] & 0xf_ffff,
            speed: (d[0] >> 20 & 0xf) as u8,
            mtt: d[0] >> 25 & 1 != 0,
            hub: d[0] >> 26 & 1 != 0,
            entries: (d[0] >> 27) as u8,
            max_exit_latency: d[1] as u16,
            root_port: (d[1] >> 16) as u8,
            num_ports: (d[1] >> 24) as u8,
            tt_hub_slot: d[2] as u8,
            tt_port: (d[2] >> 8) as u8,
            ttt: (d[2] >> 16 & 3) as u8,
            intr_target: (d[2] >> 22) as u16,
            dev_addr: d[3] as u8,
            state: (d[3] >> 27) as u8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EpCtx {
    pub state: u8,
    pub mult: u8,
    pub max_pstreams: u8,
    pub lsa: bool,
    pub interval: u8,
    pub max_esit_hi: u8,
    pub cerr: u8,
    pub ep_type: u8,
    pub hid: bool,
    pub max_burst: u8,
    pub max_packet: u16,
    /// TR Dequeue Pointer (bits 63:4) and Dequeue Cycle State.
    pub tr_deq: u64,
    pub dcs: bool,
    pub avg_trb_len: u16,
    pub max_esit_lo: u16,
}

impl EpCtx {
    pub fn to_dw(&self) -> [u32; 8] {
        [
            u32::from(self.state & 7) | (u32::from(self.mult & 3) << 8) | (u32::from(self.max_pstreams & 0x1f) << 10) | (u32::from(self.lsa) << 15) | (u32::from(self.interval) << 16) | (u32::from(self.max_esit_hi) << 24),
            (u32::from(self.cerr & 3) << 1) | (u32::from(self.ep_type & 7) << 3) | (u32::from(self.hid) << 7) | (u32::from(self.max_burst) << 8) | (u32::from(self.max_packet) << 16),
            (self.tr_deq & 0xffff_fff0) as u32 | u32::from(self.dcs),
            (self.tr_deq >> 32) as u32,
            u32::from(self.avg_trb_len) | (u32::from(self.max_esit_lo) << 16),
            0,
            0,
            0,
        ]
    }
    pub fn from_dw(d: &[u32]) -> EpCtx {
        EpCtx {
            state: (d[0] & 7) as u8,
            mult: (d[0] >> 8 & 3) as u8,
            max_pstreams: (d[0] >> 10 & 0x1f) as u8,
            lsa: d[0] >> 15 & 1 != 0,
            interval: (d[0] >> 16) as u8,
            max_esit_hi: (d[0] >> 24) as u8,
            cerr: (d[1] >> 1 & 3) as u8,
            ep_type: (d[1] >> 3 & 7) as u8,
            hid: d[1] >> 7 & 1 != 0,
            max_burst: (d[1] >> 8) as u8,
            max_packet: (d[1] >> 16) as u16,
            tr_deq: (u64::from(d[3]) << 32) | u64::from(d[2] & !0xf),
            dcs: d[2] & 1 != 0,
            avg_trb_len: d[4] as u16,
            max_esit_lo: (d[4] >> 16) as u16,
        }
    }
    pub fn is_in(&self) -> bool {
        matches!(self.ep_type, ept::ISOCH_IN | ept::BULK_IN | ept::INT_IN | ept::CONTROL)
    }
}

/// Device Context Index of an endpoint (xHCI 2.0 4.5.1): EP0 is 1, otherwise 2 * number + (1 for IN).
pub fn dci(ep_num: u8, dir_in: bool) -> u8 {
    if ep_num == 0 { 1 } else { 2 * ep_num + u8::from(dir_in) }
}

/// Endpoint address (number | 0x80 for IN) of a DCI.
pub fn dci_to_addr(dci: u8) -> u8 {
    if dci == 1 { 0 } else { (dci >> 1) | if dci & 1 != 0 { 0x80 } else { 0 } }
}

/// Context geometry: `csz` is the context size in bytes (32, or 64 when HCCPARAMS1.CSZ is set).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geom {
    pub csz: usize,
}

impl Geom {
    pub fn new(csz64: bool) -> Geom {
        Geom { csz: if csz64 { 64 } else { 32 } }
    }
    /// Device Context: Slot Context first, then endpoint DCI 1..=31 (xHCI 2.0 6.2.1): size of 32 contexts.
    pub fn device_size(&self) -> usize {
        32 * self.csz
    }
    /// Input Context: Input Control Context, then the Device Context layout (6.2.5): 33 contexts.
    pub fn input_size(&self) -> usize {
        33 * self.csz
    }
    pub fn slot_off(&self) -> usize {
        0
    }
    pub fn ep_off(&self, dci: u8) -> usize {
        usize::from(dci) * self.csz
    }
    pub fn in_slot_off(&self) -> usize {
        self.csz
    }
    pub fn in_ep_off(&self, dci: u8) -> usize {
        (usize::from(dci) + 1) * self.csz
    }
}

fn dws(b: &[u8]) -> Vec<u32> {
    b.chunks(4).take(8).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}

fn put(out: &mut [u8], off: usize, dw: &[u32; 8]) {
    for (i, d) in dw.iter().enumerate() {
        out[off + 4 * i..off + 4 * i + 4].copy_from_slice(&d.to_le_bytes());
    }
}

/// Input Control Context (xHCI 2.0 6.2.5.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputCtl {
    pub drop: u32,
    pub add: u32,
    pub config_value: u8,
    pub interface: u8,
    pub alt: u8,
}

impl InputCtl {
    pub fn to_dw(&self) -> [u32; 8] {
        [self.drop, self.add, 0, 0, 0, 0, 0, u32::from(self.config_value) | (u32::from(self.interface) << 8) | (u32::from(self.alt) << 16)]
    }
    pub fn from_dw(d: &[u32]) -> InputCtl {
        InputCtl { drop: d[0], add: d[1], config_value: d[7] as u8, interface: (d[7] >> 8) as u8, alt: (d[7] >> 16) as u8 }
    }
}

/// An Input Context image.
#[derive(Clone, Debug)]
pub struct InputCtx {
    pub g: Geom,
    pub bytes: Vec<u8>,
}

impl InputCtx {
    pub fn new(g: Geom) -> InputCtx {
        InputCtx { g, bytes: vec![0; g.input_size()] }
    }
    pub fn from_bytes(g: Geom, b: &[u8]) -> InputCtx {
        let mut bytes = b.to_vec();
        bytes.resize(g.input_size(), 0);
        InputCtx { g, bytes }
    }
    pub fn ctl(&self) -> InputCtl {
        InputCtl::from_dw(&dws(&self.bytes[0..32]))
    }
    pub fn set_ctl(&mut self, c: InputCtl) {
        put(&mut self.bytes, 0, &c.to_dw());
    }
    pub fn slot(&self) -> SlotCtx {
        let o = self.g.in_slot_off();
        SlotCtx::from_dw(&dws(&self.bytes[o..o + 32]))
    }
    pub fn set_slot(&mut self, s: SlotCtx) {
        put(&mut self.bytes, self.g.in_slot_off(), &s.to_dw());
    }
    pub fn ep(&self, dci: u8) -> EpCtx {
        let o = self.g.in_ep_off(dci);
        EpCtx::from_dw(&dws(&self.bytes[o..o + 32]))
    }
    pub fn set_ep(&mut self, dci: u8, e: EpCtx) {
        put(&mut self.bytes, self.g.in_ep_off(dci), &e.to_dw());
    }
}

/// A Device Context (output) image.
#[derive(Clone, Debug)]
pub struct DevCtx {
    pub g: Geom,
    pub bytes: Vec<u8>,
}

impl DevCtx {
    pub fn new(g: Geom) -> DevCtx {
        DevCtx { g, bytes: vec![0; g.device_size()] }
    }
    pub fn from_bytes(g: Geom, b: &[u8]) -> DevCtx {
        let mut bytes = b.to_vec();
        bytes.resize(g.device_size(), 0);
        DevCtx { g, bytes }
    }
    pub fn slot(&self) -> SlotCtx {
        SlotCtx::from_dw(&dws(&self.bytes[0..32]))
    }
    pub fn set_slot(&mut self, s: SlotCtx) {
        put(&mut self.bytes, 0, &s.to_dw());
    }
    pub fn ep(&self, dci: u8) -> EpCtx {
        let o = self.g.ep_off(dci);
        EpCtx::from_dw(&dws(&self.bytes[o..o + 32]))
    }
    pub fn set_ep(&mut self, dci: u8, e: EpCtx) {
        put(&mut self.bytes, self.g.ep_off(dci), &e.to_dw());
    }
}

#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn contexts_round_trip() {
        let s = SlotCtx { route: 0x12345, speed: 3, hub: true, entries: 5, root_port: 2, num_ports: 4, intr_target: 7, dev_addr: 9, state: 2, ..Default::default() };
        assert_eq!(SlotCtx::from_dw(&s.to_dw()), s);
        let e = EpCtx { state: 1, interval: 3, cerr: 3, ep_type: ept::BULK_IN, max_burst: 2, max_packet: 512, tr_deq: 0x1_2345_6780, dcs: true, avg_trb_len: 1024, ..Default::default() };
        assert_eq!(EpCtx::from_dw(&e.to_dw()), e);
        let mut ic = InputCtx::new(Geom::new(false));
        ic.set_ctl(InputCtl { add: 3, drop: 0x10, ..Default::default() });
        ic.set_ep(3, e);
        assert_eq!(ic.ep(3), e);
        assert_eq!(ic.ctl().add, 3);
        let mut ic64 = InputCtx::new(Geom::new(true));
        ic64.set_ep(31, e);
        assert_eq!(ic64.ep(31), e);
        assert_eq!((dci(0, false), dci(1, false), dci(1, true), dci(15, true)), (1, 2, 3, 31));
        assert_eq!((dci_to_addr(1), dci_to_addr(2), dci_to_addr(3)), (0, 1, 0x81));
    }
}
