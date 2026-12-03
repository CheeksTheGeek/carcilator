// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Configuration Spaces (USB4 Chapter 8): Router, Adapter (basic registers and the capabilities the connection manager flow uses: TMU, Lane, USB4 Port, PCIe, USB3, DP),
//! Path (Lane / Protocol / Path 0 entries) and Counters. A space is an array of DWs with an access type per bit (Table 8-1): RO, R/W, W/Clr, R/Clr. Where the specification leaves the
//! placement of a Capability open, this model chains them contiguously after the basic registers ("defined here", README section 3).

use crate::tlp::HOP_FIRST_TUNNEL;

/// Access types of a configuration register bit (Table 8-1) as masks over a DW: bits in none of the masks are RO / Rsvd / RsvdZ (writes have no effect).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Acc {
    pub rw: u32,
    pub wclr: u32,
    pub rclr: u32,
}

/// A configuration space: the DWs and their access types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Space {
    pub regs: Vec<u32>,
    pub acc: Vec<Acc>,
}

impl Space {
    pub fn new(n: usize) -> Space {
        Space { regs: vec![0; n], acc: vec![Acc::default(); n] }
    }

    pub fn len(&self) -> usize {
        self.regs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.regs.is_empty()
    }

    /// Define the writable / clearing bits of a DW.
    pub fn set_acc(&mut self, dw: usize, rw: u32, wclr: u32, rclr: u32) {
        self.acc[dw] = Acc { rw, wclr, rclr };
    }

    /// A read of one DW: R/Clr bits are cleared by the read (8.1).
    pub fn read(&mut self, dw: usize) -> Option<u32> {
        let v = *self.regs.get(dw)?;
        let a = self.acc[dw];
        self.regs[dw] &= !a.rclr;
        Some(v)
    }

    /// A read that does not clear (for the model's own use).
    pub fn peek(&self, dw: usize) -> u32 {
        self.regs.get(dw).copied().unwrap_or(0)
    }

    /// A write of one DW: R/W bits take the value, W/Clr bits are cleared when written (the written value does not matter), all other bits are unchanged. Returns the previous value.
    pub fn write(&mut self, dw: usize, val: u32) -> Option<u32> {
        let old = *self.regs.get(dw)?;
        let a = self.acc[dw];
        // W/Clr: "cleared to 0 after it is written to"
        self.regs[dw] = ((old & !a.rw) | (val & a.rw)) & !a.wclr;
        Some(old)
    }
}

/// Capability IDs (Tables 8-2, 8-8).
pub mod capid {
    pub const LANE: u8 = 0x01;
    pub const TMU: u8 = 0x03;
    pub const PROTOCOL: u8 = 0x04;
    pub const VENDOR: u8 = 0x05;
    pub const USB4_PORT: u8 = 0x06;
}

/// Router Configuration Space DW indices (Table 8-3).
pub mod rtr {
    pub const CS_0: usize = 0;
    pub const CS_1: usize = 1;
    pub const TOPO_LOW: usize = 2;
    pub const TOPO_HIGH: usize = 3;
    pub const CS_4: usize = 4;
    pub const CS_5: usize = 5;
    pub const CS_6: usize = 6;
    pub const UUID_HIGH: usize = 7;
    pub const UUID_LOW: usize = 8;
    pub const DATA0: usize = 9;
    pub const METADATA: usize = 25;
    pub const OPCODE: usize = 26;
    /// First DW of the TMU Router Configuration Capability in this model.
    pub const TMU_CAP: usize = 27;
    pub const LEN: usize = TMU_CAP + 26;

    pub const TOPO_VALID: u32 = 1 << 31;
    // ROUTER_CS_5
    pub const SLP: u32 = 1;
    pub const PTO: u32 = 1 << 24;
    pub const UTO: u32 = 1 << 25;
    pub const HCO: u32 = 1 << 26;
    pub const SWM: u32 = 1 << 27;
    pub const HSGT: u32 = 1 << 28;
    pub const CV: u32 = 1 << 31;
    // ROUTER_CS_6
    pub const SLPR: u32 = 1;
    pub const RR: u32 = 1 << 24;
    pub const CR: u32 = 1 << 25;
    // ROUTER_CS_26
    pub const ONS: u32 = 1 << 30;
    pub const OV: u32 = 1 << 31;
}

/// TMU Router Configuration Capability register offsets from `rtr::TMU_CAP` (Table 8-4).
pub mod tmur {
    pub const CS_0: usize = 0;
    pub const LOCAL_LOW: usize = 1;
    pub const LOCAL_MID: usize = 2;
    pub const LOCAL_HIGH_TSPI: usize = 3;
    pub const OFFSET_HR_LOW: usize = 4;
    pub const OFFSET_HR_HIGH: usize = 5;
    pub const OFFSET_DFP_LOW: usize = 6;
    pub const OFFSET_DFP_HIGH: usize = 7;
    pub const FREQ_HR: usize = 8;
    pub const FREQ_DFP: usize = 9;
    pub const PDELAY_LOW: usize = 10;
    pub const PDELAY_HIGH: usize = 11;
    pub const AVG: usize = 15;
    pub const ID_TS_LOW: usize = 16;
    pub const ID_OFFSET_LOW: usize = 19;
    pub const ID_FREQ: usize = 21;
    pub const POST_LOCAL_LOW: usize = 22;
    pub const POST_TIME_LOW: usize = 24;
    pub const LEN: usize = 26;
    /// TMU_RTR_CS_0 bits.
    pub const TD: u32 = 1 << 27;
    pub const NOT_SUPPORTED: u32 = 1 << 29;
    pub const UCAP: u32 = 1 << 30;
    pub const IDE: u32 = 1 << 31;
    pub const IDNS: u32 = 1 << 31;
}

/// Adapter Configuration Space basic registers (Table 8-9).
pub mod adp {
    pub const CS_0: usize = 0;
    pub const CS_1: usize = 1;
    pub const CS_2: usize = 2;
    pub const CS_3: usize = 3;
    pub const CS_4: usize = 4;
    pub const CS_5: usize = 5;
    pub const HEC_ERRORS: usize = 6;
    pub const INVALID_HOPID: usize = 7;
    pub const ECC_ERRORS: usize = 8;
    /// First capability DW.
    pub const CAPS: usize = 9;
    // ADP_CS_3
    pub const HE: u32 = 1 << 29;
    pub const FCE: u32 = 1 << 30;
    pub const SBC: u32 = 1 << 31;
    // ADP_CS_4
    pub const PLUGGED: u32 = 1 << 30;
    pub const LOCK: u32 = 1 << 31;
    // ADP_CS_5
    pub const HEE: u32 = 1 << 29;
    pub const FCEE: u32 = 1 << 30;
    pub const DHP: u32 = 1 << 31;
}

/// Lane Adapter Configuration Capability (Table 8-12 onward), DW offsets from the capability.
pub mod lane {
    pub const CS_0: usize = 0;
    pub const CS_1: usize = 1;
    pub const CS_2: usize = 2;
    pub const LEN: usize = 3;
    pub const CL0S_EN: u32 = 1 << 10;
    pub const CL1_EN: u32 = 1 << 11;
    pub const CL2_EN: u32 = 1 << 12;
    pub const LD: u32 = 1 << 14;
    pub const LB: u32 = 1 << 15;
    pub const PMS: u32 = 1 << 30;
    /// Adapter State field values (bits 29:26): CLd and CL0 as used here ("defined here": the full encoding table is the Logical Layer's, 4.2.3).
    pub const STATE_CL0: u32 = 0;
    pub const STATE_CLD: u32 = 7;
}

/// TMU Adapter Configuration Capability offsets (Table 8-11).
pub mod tmua {
    pub const CS_0: usize = 0;
    pub const TX_TIME: usize = 1;
    pub const RX_TIME: usize = 2;
    pub const CS_3: usize = 3;
    pub const CNT_TSNOS: usize = 4;
    pub const CNT_PKT: usize = 5;
    pub const CS_6: usize = 6;
    pub const LOST: usize = 7;
    pub const CS_8: usize = 8;
    pub const CS_9: usize = 9;
    pub const LEN: usize = 10;
    pub const UDM: u32 = 1 << 29;
    pub const IDTR: u32 = 1 << 30;
    pub const IDTI: u32 = 1 << 31;
    pub const DTS: u32 = 1 << 1;
    pub const EUDM: u32 = 1 << 15;
}

/// USB4 Port Capability offsets (Table 8-14 onward).
pub mod port {
    pub const CS_0: usize = 0;
    pub const CS_1: usize = 1;
    pub const CS_18: usize = 18;
    pub const CS_19: usize = 19;
    pub const LEN: usize = 20;
    pub const DPR: u32 = 1;
    pub const RS2: u32 = 1 << 1;
    pub const RS3: u32 = 1 << 2;
    pub const PC: u32 = 1 << 3;
    pub const PID: u32 = 1 << 4;
    pub const ROUTER_DETECTED: u32 = 1 << 13;
    pub const BE: u32 = 1 << 8;
}

/// Protocol Adapter capabilities: PCIe, USB3 Gen X / T, DP (Chapters 9 to 11); offsets from the capability.
pub mod pcie {
    pub const CS_0: usize = 0;
    pub const CS_1: usize = 1;
    pub const LEN: usize = 2;
    pub const LINK: u32 = 1 << 16;
    pub const EE: u32 = 1;
}

pub mod usb3 {
    pub const CS_0: usize = 0;
    pub const CS_1: usize = 1;
    pub const CS_2: usize = 2;
    pub const CS_3: usize = 3;
    pub const CS_4: usize = 4;
    pub const LEN: usize = 5;
    pub const VALID: u32 = 1 << 30;
    pub const PE: u32 = 1 << 31;
    /// ADP_USB3_GX_CS_1 bit 31: Host Controller Ack; bits 11:0 / 23:12 Consumed Upstream / Downstream Bandwidth.
    pub const HCA: u32 = 1 << 31;
    /// ADP_USB3_GX_CS_2 bit 31: Connection Manager Request; bits 11:0 / 23:12 Allocated Upstream / Downstream Bandwidth.
    pub const CMR: u32 = 1 << 31;
    pub const BW_MASK: u32 = 0xff_ffff;
    /// ADP_USB3_GX_CS_4 bits 18:12: Maximum Supported Link Rate (0: 10 Gbps, 1: 20 Gbps).
    pub fn max_rate(cs4: u32) -> u8 {
        ((cs4 >> 12) & 0x7f) as u8
    }
    /// Bytes per 1 ms USB3 frame a value of the bandwidth fields stands for: `units * 512 * 2^scale` (Table 8-14).
    pub fn bytes_per_ms(units: u32, scale: u32) -> u64 {
        (units as u64 * 512) << (scale & 0x3f)
    }
    /// The Link bandwidth in bytes per 1 ms frame of a Maximum Supported Link Rate value: 10 Gbps = 1 250 000, 20 Gbps = 2 500 000 ("defined here": the raw Link rate).
    pub fn rate_bytes_per_ms(rate: u8) -> u64 {
        if rate == 0 { 1_250_000 } else { 2_500_000 }
    }
}

pub mod dpa {
    pub const CS_0: usize = 0;
    pub const CS_1: usize = 1;
    pub const CS_2: usize = 2;
    pub const CS_3: usize = 3;
    pub const LOCAL_CAP: usize = 4;
    pub const REMOTE_CAP: usize = 5;
    pub const COMMON_CAP: usize = 6;
    pub const CS_7: usize = 7;
    pub const CS_8: usize = 8;
    pub const CS_9: usize = 9;
    pub const CS_13: usize = 13;
    pub const LEN: usize = 14;
    /// DP_STATUS (ADP_DP_CS_6): Allocated BW in bits 31:24 (Connection Manager, 10.7.3).
    pub const STATUS: usize = 6;
    /// ADP_DP_CS_2 of a DP IN Adapter: CM Ack bit 10, Granularity 12:11, Group_ID 15:13, CM BW Allocation Mode Support bit 20, Estimated BW 31:24.
    pub const ACK: u32 = 1 << 10;
    pub const CMMS: u32 = 1 << 20;
    pub const GR_SHIFT: u32 = 11;
    /// ADP_DP_CS_8: Requested BW 7:0, DPTX BW Allocation Mode Enable bit 30, DPTX Req bit 31.
    pub const DPME: u32 = 1 << 30;
    pub const DR: u32 = 1 << 31;
    pub const AE: u32 = 1 << 30;
    pub const VE: u32 = 1 << 31;
}

/// Adapter kinds with their Adapter Type encoding (Table 8-10): (protocol, version, sub-type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Control,
    Unsupported,
    Lane { upstream: bool, lane1: bool },
    HostInterface,
    PcieDown,
    PcieUp,
    DpIn,
    DpOut,
    DpOutAux,
    Usb3GxDown,
    Usb3GxUp,
    Usb3GtDown,
    Usb3GtUp,
}

impl Kind {
    /// ADP_CS_2 bits 23:0: (protocol, version, sub-type) packed as the register has them (sub-type 7:0, version 15:8, protocol 23:16), bits 31:24 = 01h.
    pub fn type_reg(self) -> u32 {
        let (p, v, s): (u32, u32, u32) = match self {
            Kind::Control | Kind::Unsupported => (0, 0, 0),
            Kind::Lane { .. } => (0, 0, 1),
            Kind::HostInterface => (0, 0, 2),
            Kind::PcieDown => (0x10, 1, 1),
            Kind::PcieUp => (0x10, 1, 2),
            Kind::DpIn => (0x0e, 1, 1),
            Kind::DpOut => (0x0e, 1, 2),
            Kind::DpOutAux => (0x0e, 1, 3),
            Kind::Usb3GxDown => (0x20, 1, 1),
            Kind::Usb3GxUp => (0x20, 1, 2),
            Kind::Usb3GtDown => (0x21, 1, 1),
            Kind::Usb3GtUp => (0x21, 1, 2),
        };
        0x0100_0000 | (p << 16) | (v << 8) | s
    }

    pub fn is_lane(self) -> bool {
        matches!(self, Kind::Lane { .. })
    }

    pub fn is_protocol(self) -> bool {
        !matches!(self, Kind::Control | Kind::Unsupported | Kind::Lane { .. } | Kind::HostInterface)
    }
}

/// Parameters of one Adapter Configuration Space.
#[derive(Clone, Copy, Debug)]
pub struct AdpParams {
    pub kind: Kind,
    pub number: u8,
    pub max_in_hopid: u8,
    pub max_out_hopid: u8,
    pub total_buffers: u16,
    pub counter_sets: u16,
    /// The Adapter belongs to a Host Router (the USB3 bandwidth fields are hardwired to 0 in a Device Router, 9.1.2).
    pub host: bool,
}

/// Build an Adapter Configuration Space (basic registers and capabilities).
pub fn adapter_space(p: &AdpParams) -> Space {
    let mut caps_len = 0;
    let lane_cap = p.kind.is_lane();
    let lane0 = matches!(p.kind, Kind::Lane { lane1: false, .. });
    if lane_cap {
        caps_len += lane::LEN + tmua::LEN + if lane0 { port::LEN } else { 0 };
    } else if p.kind.is_protocol() {
        caps_len += match p.kind {
            Kind::PcieDown | Kind::PcieUp => pcie::LEN,
            Kind::DpIn | Kind::DpOut | Kind::DpOutAux => dpa::LEN,
            _ => usb3::LEN,
        };
    }
    let mut s = Space::new(adp::CAPS + caps_len);
    let ccs = p.counter_sets > 0;
    s.regs[adp::CS_1] = (adp::CAPS as u32 * (caps_len > 0) as u32) | ((p.counter_sets as u32 & 0x7ff) << 8) | ((ccs as u32) << 19) | (1 << 20);
    s.set_acc(adp::CS_1, 1 << 21, 0, 0);
    s.regs[adp::CS_2] = p.kind.type_reg();
    s.regs[adp::CS_3] = ((p.number as u32 & 0x3f) << 20) | if lane0 { adp::SBC } else { 0 };
    s.set_acc(adp::CS_3, 0, 0, adp::HE | adp::FCE);
    s.regs[adp::CS_4] = (p.total_buffers as u32 & 0x3ff) << 20;
    s.set_acc(adp::CS_4, 0x3ff | adp::LOCK, 0, 0);
    s.regs[adp::CS_5] = (p.max_in_hopid as u32 & 0x7f) | ((p.max_out_hopid as u32 & 0x7f) << 11);
    s.set_acc(adp::CS_5, (0x7f << 22) | adp::HEE | adp::FCEE | adp::DHP, 0, 0);
    for dw in [adp::HEC_ERRORS, adp::INVALID_HOPID, adp::ECC_ERRORS] {
        s.set_acc(dw, 0, u32::MAX, 0);
    }
    // downstream facing lane adapters are locked after a disconnect: the default is locked (6.4.3.2, ADP_CS_4 Lock)
    if lane_cap {
        let mut at = adp::CAPS;
        let id_next = |s: &mut Space, at: usize, id: u8, next: usize| s.regs[at] = (next as u32) | ((id as u32) << 8);
        let lane_at = at;
        let tmu_at = lane_at + lane::LEN;
        let port_at = tmu_at + tmua::LEN;
        id_next(&mut s, lane_at, capid::LANE, tmu_at);
        id_next(&mut s, tmu_at, capid::TMU, if lane0 { port_at } else { 0 });
        // Lane Adapter capability: 3 speeds, widths 11b, CLx support, target link speed R/W, adapter state CLd
        s.regs[lane_at] |= (0xc << 16) | (3 << 20) | (1 << 26) | (1 << 27) | (1 << 28);
        s.regs[lane_at + lane::CS_1] = (1 << 4) | (lane::STATE_CLD << 26) | lane::PMS;
        s.set_acc(lane_at + lane::CS_1, 0xf | (3 << 4) | (3 << 6) | lane::CL0S_EN | lane::CL1_EN | lane::CL2_EN | lane::LD | lane::LB | lane::PMS, 0, 0);
        s.set_acc(lane_at + lane::CS_2, 0x7f << 16, 0, 0x7f);
        // TMU Adapter capability
        s.set_acc(tmu_at + tmua::CS_3, tmua::UDM | tmua::IDTR | tmua::IDTI, 0, 0);
        s.set_acc(tmu_at + tmua::CNT_TSNOS, 0, 0, u32::MAX);
        s.set_acc(tmu_at + tmua::CNT_PKT, 0, 0, u32::MAX);
        s.set_acc(tmu_at + tmua::CS_6, tmua::DTS, 0, 0);
        s.set_acc(tmu_at + tmua::LOST, 0, 0, u32::MAX >> 2);
        s.set_acc(tmu_at + tmua::CS_8, 0x7fff | tmua::EUDM | (0x3ff << 16), 0, 0);
        s.set_acc(tmu_at + tmua::CS_9, u32::MAX, 0, 0);
        if lane0 {
            id_next(&mut s, port_at, capid::USB4_PORT, 0);
            s.regs[port_at + port::CS_18] = 0x10;
            s.regs[port_at + port::CS_19] = port::RS2 | port::RS3 | (1 << 18);
            s.set_acc(port_at + port::CS_19, port::DPR | port::RS2 | port::RS3 | port::PC | port::PID | (0xff << 8) | (0xf << 16) | (1 << 24) | (1 << 31), 1 << 30, 0);
        }
        at += 0;
        let _ = at;
        if matches!(p.kind, Kind::Lane { upstream: false, .. }) {
            s.regs[adp::CS_4] |= adp::LOCK;
        }
    } else if p.kind.is_protocol() {
        let id = capid::PROTOCOL as u32;
        match p.kind {
            Kind::PcieDown | Kind::PcieUp => {
                s.regs[adp::CAPS] = id << 8;
                s.set_acc(adp::CAPS + pcie::CS_1, pcie::EE, 0, 0);
            }
            Kind::DpIn | Kind::DpOut | Kind::DpOutAux => {
                s.regs[adp::CAPS] = id << 8;
                s.set_acc(adp::CAPS + dpa::CS_0, dpa::AE | dpa::VE | (0x7f << 16), 0, 0);
                if p.kind == Kind::DpIn {
                    // the Connection Manager's bandwidth management fields (10.7.3, Table 8-16)
                    s.set_acc(adp::CAPS + dpa::CS_2, 0x7 | 8 | (7 << 7) | dpa::ACK | (3 << dpa::GR_SHIFT) | (7 << 13) | (0xf << 16) | dpa::CMMS | (0xff << 24), 0, 0);
                    s.set_acc(adp::CAPS + dpa::STATUS, 0xff << 24, 0, 0);
                }
                s.regs[adp::CAPS + dpa::CS_1] = 8 | (8 << 11);
            }
            _ => {
                s.regs[adp::CAPS] = id << 8;
                s.set_acc(adp::CAPS + usb3::CS_0, usb3::VALID | usb3::PE, 0, 0);
                if matches!(p.kind, Kind::Usb3GxDown | Kind::Usb3GxUp) {
                    // Maximum Supported Link Rate 1: 20 Gbps (Gen 2 aggregated), read only (Table 8-14)
                    s.regs[adp::CAPS + usb3::CS_4] = 1 << 12;
                }
                if matches!(p.kind, Kind::Usb3GxDown) && p.host {
                    // 9.1.2: the Connection Manager writes Scale, the Allocated Upstream / Downstream Bandwidth and the Request bit; Consumed Bandwidth and the Ack bit are read only
                    s.set_acc(adp::CAPS + usb3::CS_2, usb3::BW_MASK | usb3::CMR, 0, 0);
                    s.set_acc(adp::CAPS + usb3::CS_3, 0x3f, 0, 0);
                }
            }
        }
    }
    s
}

/// Parameters of the Router Configuration Space.
#[derive(Clone, Copy, Debug)]
pub struct RtrParams {
    pub vendor: u16,
    pub product: u16,
    pub revision: u8,
    pub upstream_adapter: u8,
    pub max_adapter: u8,
    pub uuid: u64,
    pub tmu_supported: bool,
    pub host: bool,
}

/// Build a Router Configuration Space (Table 8-3 and the TMU Router Configuration Capability).
pub fn router_space(p: &RtrParams) -> Space {
    let mut s = Space::new(rtr::LEN);
    s.regs[rtr::CS_0] = p.vendor as u32 | ((p.product as u32) << 16);
    s.regs[rtr::CS_1] = rtr::TMU_CAP as u32 | ((p.upstream_adapter as u32) << 8) | ((p.max_adapter as u32) << 14) | ((p.revision as u32) << 24);
    s.set_acc(rtr::CS_1, 0x7 << 20, 0, 0);
    s.set_acc(rtr::TOPO_LOW, u32::MAX, 0, 0);
    s.set_acc(rtr::TOPO_HIGH, 0x00ff_ffff | rtr::TOPO_VALID, 0, 0);
    s.regs[rtr::CS_4] = 0x0a | (0x40 << 24);
    s.set_acc(rtr::CS_4, 0xff | (0xff << 8), 0, 0);
    let cs5 = rtr::SLP | 2 | 4 | 8 | 16 | (1 << 23) | rtr::PTO | rtr::UTO | rtr::HCO | rtr::SWM | rtr::HSGT | rtr::CV;
    s.set_acc(rtr::CS_5, if p.host { 0 } else { cs5 } | if p.host { rtr::SLP } else { 0 }, 0, 0);
    s.regs[rtr::UUID_HIGH] = (p.uuid >> 32) as u32;
    s.regs[rtr::UUID_LOW] = p.uuid as u32;
    for dw in rtr::DATA0..=rtr::METADATA {
        s.set_acc(dw, u32::MAX, 0, 0);
    }
    s.set_acc(rtr::OPCODE, 0xffff | (0x3f << 24) | rtr::ONS | rtr::OV, 0, 0);
    let t = rtr::TMU_CAP;
    s.regs[t + tmur::CS_0] = ((capid::TMU as u32) << 8) | (800 << 16) | if p.tmu_supported { tmur::UCAP } else { tmur::NOT_SUPPORTED };
    s.set_acc(t + tmur::CS_0, (0x7ff << 16) | tmur::TD | tmur::IDE, 0, 0);
    s.set_acc(t + tmur::LOCAL_HIGH_TSPI, 0xffff << 16, 0, 0);
    s.regs[t + tmur::AVG] = 8 | (8 << 6) | (8 << 12) | (8 << 18);
    s.set_acc(t + tmur::AVG, u32::MAX, 0, 0);
    s.set_acc(t + 18, 0xff << 16, 0, 0);
    s.regs[t + 18] = if p.host { 0 } else { tmur::IDNS };
    for dw in [22, 23, 24, 25] {
        s.set_acc(t + dw, u32::MAX, 0, 0);
    }
    s
}

// ---- Path Configuration Space (8.2.3) --------------------------------------------------------------------------------

/// A Path Configuration Space entry (two DWs, Figures 8-18 to 8-20).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathEntry {
    pub out_hopid: u8,
    pub out_adapter: u8,
    pub credits: u8,
    pub pmps: bool,
    pub valid: bool,
    pub weight: u8,
    pub priority: u8,
    pub counter_id: u16,
    pub ce: bool,
    pub ifc: bool,
    pub efc: bool,
    pub ise: bool,
    pub ese: bool,
    pub pp: bool,
}

impl PathEntry {
    pub fn dws(&self) -> [u32; 2] {
        [
            (self.out_hopid as u32 & 0x7f) | ((self.out_adapter as u32 & 0x3f) << 11) | ((self.credits as u32 & 0x7f) << 17) | ((self.pmps as u32) << 24) | ((self.valid as u32) << 31),
            (self.weight as u32 & 0xf)
                | ((self.priority as u32 & 7) << 8)
                | ((self.counter_id as u32 & 0x7ff) << 12)
                | ((self.ce as u32) << 23)
                | ((self.ifc as u32) << 24)
                | ((self.efc as u32) << 25)
                | ((self.ise as u32) << 26)
                | ((self.ese as u32) << 27)
                | ((self.pp as u32) << 28),
        ]
    }

    pub fn from_dws(d: [u32; 2]) -> PathEntry {
        PathEntry {
            out_hopid: (d[0] & 0x7f) as u8,
            out_adapter: ((d[0] >> 11) & 0x3f) as u8,
            credits: ((d[0] >> 17) & 0x7f) as u8,
            pmps: (d[0] >> 24) & 1 == 1,
            valid: d[0] >> 31 == 1,
            weight: (d[1] & 0xf) as u8,
            priority: ((d[1] >> 8) & 7) as u8,
            counter_id: ((d[1] >> 12) & 0x7ff) as u16,
            ce: (d[1] >> 23) & 1 == 1,
            ifc: (d[1] >> 24) & 1 == 1,
            efc: (d[1] >> 25) & 1 == 1,
            ise: (d[1] >> 26) & 1 == 1,
            ese: (d[1] >> 27) & 1 == 1,
            pp: (d[1] >> 28) & 1 == 1,
        }
    }
}

/// The Path Configuration Space of one Adapter: entries for the HopIDs it supports. A Lane Adapter and a Host Interface Adapter have Path 0 at index 0 (the entry's DWs are
/// at addresses 0 and 1); a Lane / Protocol Adapter supports HopID 8..=max input, a Host Interface Adapter 1..=max input (8.2.3).
#[derive(Clone, Debug)]
pub struct PathSpace {
    pub first_hop: u8,
    pub max_in: u8,
    pub has_path0: bool,
    pub entries: Vec<PathEntry>,
}

/// Why a Path Configuration Space access is not allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathErr {
    /// The address is reserved / does not exist (HopIDs 1..7 of a Lane Adapter, above Max Input HopID).
    Addr,
}

impl PathSpace {
    pub fn new(kind: Kind, max_in: u8) -> PathSpace {
        let hi = matches!(kind, Kind::HostInterface);
        let first = if hi { 1 } else { HOP_FIRST_TUNNEL };
        PathSpace { first_hop: first, max_in, has_path0: kind.is_lane() || hi, entries: vec![PathEntry::default(); max_in as usize + 1] }
    }

    /// Number of addressable DWs (2 per HopID up to Max Input HopID).
    pub fn len_dws(&self) -> usize {
        2 * (self.max_in as usize + 1)
    }

    fn addressable(&self, hop: usize) -> bool {
        (hop == 0 && self.has_path0) || (hop >= self.first_hop as usize && hop <= self.max_in as usize)
    }

    pub fn read(&self, dw: usize) -> Result<u32, PathErr> {
        let hop = dw / 2;
        if !self.addressable(hop) {
            return Err(PathErr::Addr);
        }
        Ok(self.entries[hop].dws()[dw & 1])
    }

    /// Write DWs from `dw`; entries are updated one at a time. Fields that are read-only / reserved in an entry keep their value: Pending Packets is RO, Path 0 only takes the
    /// Counter ID and CE (8.2.3.4), a Protocol Adapter ignores IFC / ISE (VD, 0 recommended). Returns the (hop, old, new) of every entry whose Valid bit or other fields changed.
    pub fn write(&mut self, dw: usize, data: &[u32], protocol: bool) -> Result<Vec<(u8, PathEntry, PathEntry)>, PathErr> {
        let mut changed = vec![];
        let mut i = 0;
        while i < data.len() {
            let a = dw + i;
            let hop = a / 2;
            if !self.addressable(hop) {
                return Err(PathErr::Addr);
            }
            let old = self.entries[hop];
            let mut d = old.dws();
            let new_dw = data[i];
            if hop == 0 {
                if a & 1 == 1 {
                    // PATH_CS_1 of Path 0: Counter ID and CE only
                    d[1] = (d[1] & !((0x7ff << 12) | (1 << 23))) | (new_dw & ((0x7ff << 12) | (1 << 23)));
                }
            } else if a & 1 == 0 {
                d[0] = (new_dw & ((0x7f) | (0x3f << 11) | (0x7f << 17) | (1 << 24) | (1 << 31))) | (d[0] & !((0x7f) | (0x3f << 11) | (0x7f << 17) | (1 << 24) | (1 << 31)));
            } else {
                let mut m = 0xf | (7 << 8) | (0x7ff << 12) | (1 << 23) | (1 << 24) | (1 << 25) | (1 << 26) | (1 << 27);
                if protocol {
                    m &= !((1 << 24) | (1 << 26));
                }
                d[1] = (new_dw & m) | (d[1] & !m);
            }
            let new = PathEntry::from_dws(d);
            if new != old {
                self.entries[hop] = new;
                changed.push((hop as u8, old, new));
            }
            i += 1;
        }
        Ok(changed)
    }
}

/// Counters Configuration Space (8.2.4): three DWs per counter set (Received Low, Received High, Dropped Packets).
#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub sets: Vec<(u64, u32)>,
}

impl Counters {
    pub fn new(n: usize) -> Counters {
        Counters { sets: vec![(0, 0); n] }
    }

    pub fn len_dws(&self) -> usize {
        self.sets.len() * 3
    }

    pub fn read(&self, dw: usize) -> Option<u32> {
        let (s, f) = (dw / 3, dw % 3);
        let c = self.sets.get(s)?;
        Some(match f {
            0 => c.0 as u32,
            1 => (c.0 >> 32) as u32,
            _ => c.1,
        })
    }

    /// W/Clr: a write clears the register; writing the Low DW clears only the Low half.
    pub fn write(&mut self, dw: usize) -> Option<()> {
        let (s, f) = (dw / 3, dw % 3);
        let c = self.sets.get_mut(s)?;
        match f {
            0 => c.0 &= !0xffff_ffff,
            1 => c.0 &= 0xffff_ffff,
            _ => c.1 = 0,
        }
        Some(())
    }

    /// One packet (or `bytes` bytes when counting bytes) received on a Path that uses set `id`; saturates at all ones (Table 8-24).
    pub fn count(&mut self, id: usize, n: u64) {
        if let Some(c) = self.sets.get_mut(id) {
            c.0 = c.0.saturating_add(n);
        }
    }

    pub fn dropped(&mut self, id: usize) {
        if let Some(c) = self.sets.get_mut(id) {
            c.1 = c.1.saturating_add(1);
        }
    }
}
