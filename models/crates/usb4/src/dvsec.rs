// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 Designated Vendor Specific Extended Capability (USB4 DVSEC Specification Version 1.0, April 2021): the PCI Express extended capability that tells a PCIe-based Connection
//! Manager which Host Interface a tunneled PCIe / USB port belongs to. Header (Figure 3-1, Table 3-1) and the three port specific attribute layouts (Tables 4-1, 5-1, 6-1).

pub const CAP_ID: u16 = 0x0023;
pub const VENDOR_INTEL: u16 = 0x8086;
pub const VENDOR_USBIF: u16 = 0x1EC0;
/// DVSEC Length: the whole structure is 16 bytes (Table 3-1).
pub const LENGTH: u16 = 0x10;

/// Port Type (Table 3-1 bits 82:80).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortType {
    NativeHostInterface = 0,
    PcieTunneledPort = 1,
    UsbTunneledPort = 2,
}

/// A USB4 DVSEC as four DWs of the PCI Express extended configuration space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dvsec {
    pub next: u16,
    pub vendor: u16,
    pub port_type: u8,
    pub attrs: u32,
}

impl Dvsec {
    /// DVSEC ID that goes with a DVSEC Vendor ID (Table 3-1): 06h for 8086h, 01h for 1EC0h.
    pub fn id_of(vendor: u16) -> u16 {
        if vendor == VENDOR_INTEL { 0x06 } else { 0x01 }
    }

    pub fn nhi(vendor: u16, next: u16, instance: u8) -> Dvsec {
        Dvsec { next, vendor, port_type: PortType::NativeHostInterface as u8, attrs: instance as u32 & 7 }
    }

    /// PCIe port attributes (Table 5-1): Port_NHI# 2:0, Port_Expandability 17:16, Host_Router_Indication 19:18, D3Cold_Wake_Support 20, Bus_Number_Reservation_Hint 31:24.
    pub fn pcie_port(vendor: u16, next: u16, nhi: u8, expandability: u8, hri: u8, d3cold: bool, buses: u8) -> Dvsec {
        let attrs = (nhi as u32 & 7) | ((expandability as u32 & 3) << 16) | ((hri as u32 & 3) << 18) | ((d3cold as u32) << 20) | ((buses as u32) << 24);
        Dvsec { next, vendor, port_type: PortType::PcieTunneledPort as u8, attrs }
    }

    /// USB port attributes (Table 6-1): PortN_NHI# in bits 4N-2:4N-4 of the DW (Port1 2:0 ... Port8 30:28).
    pub fn usb_ports(vendor: u16, next: u16, nhi: [u8; 8]) -> Dvsec {
        let attrs = nhi.iter().enumerate().fold(0u32, |a, (i, n)| a | ((*n as u32 & 7) << (4 * i)));
        Dvsec { next, vendor, port_type: PortType::UsbTunneledPort as u8, attrs }
    }

    /// The four DWs: DW0 = Cap ID 15:0, Cap Version 19:16 (1h), Next Capability Offset 31:20; DW1 = Vendor ID 15:0, Rev 19:16 (0h), Length 31:20; DW2 = DVSEC ID 15:0, Port Type 18:16;
    /// DW3 = Port-Specific Attributes.
    pub fn dws(&self) -> [u32; 4] {
        [CAP_ID as u32 | (1 << 16) | ((self.next as u32 & 0xfff) << 20), self.vendor as u32 | ((LENGTH as u32) << 20), Self::id_of(self.vendor) as u32 | ((self.port_type as u32 & 7) << 16), self.attrs]
    }
}

/// What is wrong with four DWs read as a USB4 DVSEC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defect {
    CapId,
    CapVersion,
    /// Next Capability Offset is neither 000h nor above 0FFh.
    NextOffset,
    Vendor,
    Rev,
    Length,
    DvsecId,
    PortType,
    /// Reserved bits 95:83 of the header.
    HeaderReserved,
    /// Reserved bits or a reserved value of the port specific attributes.
    Attrs,
}

/// Defects of the header (DW0, DW1, DVSEC ID).
pub fn check_header(d: &[u32; 4]) -> Vec<Defect> {
    let mut v = vec![];
    if d[0] & 0xffff != CAP_ID as u32 {
        v.push(Defect::CapId);
    }
    if (d[0] >> 16) & 0xf != 1 {
        v.push(Defect::CapVersion);
    }
    let next = d[0] >> 20;
    if next != 0 && next <= 0xff {
        v.push(Defect::NextOffset);
    }
    let vendor = (d[1] & 0xffff) as u16;
    if vendor != VENDOR_INTEL && vendor != VENDOR_USBIF {
        v.push(Defect::Vendor);
    }
    if (d[1] >> 16) & 0xf != 0 {
        v.push(Defect::Rev);
    }
    if d[1] >> 20 != LENGTH as u32 {
        v.push(Defect::Length);
    }
    if (vendor == VENDOR_INTEL || vendor == VENDOR_USBIF) && d[2] & 0xffff != Dvsec::id_of(vendor) as u32 {
        v.push(Defect::DvsecId);
    }
    v
}

/// Defects of the Port Type, its reserved header bits and the port specific attributes.
pub fn check_attrs(d: &[u32; 4]) -> Vec<Defect> {
    let mut v = vec![];
    let pt = (d[2] >> 16) & 7;
    if pt > 2 {
        v.push(Defect::PortType);
    }
    if d[2] >> 19 != 0 {
        v.push(Defect::HeaderReserved);
    }
    let a = d[3];
    let bad = match pt {
        0 => a >> 3 != 0,
        // PCIe: reserved 15:3 and 23:21, Port_Expandability 3 is reserved, Host_Router_Indication 10b is reserved
        1 => (a >> 3) & 0x1fff != 0 || (a >> 21) & 7 != 0 || (a >> 16) & 3 == 3 || (a >> 18) & 3 == 2,
        2 => (0..8).any(|i| (a >> (4 * i + 3)) & 1 != 0),
        _ => false,
    };
    if bad {
        v.push(Defect::Attrs);
    }
    v
}
