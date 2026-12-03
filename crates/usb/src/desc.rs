// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Standard requests and descriptors (USB 2.0 chapter 9): setup packet, descriptor builders and the configurable descriptor set of a
//! device model.

/// bRequest codes (Table 9-4).
pub mod req {
    pub const GET_STATUS: u8 = 0;
    pub const CLEAR_FEATURE: u8 = 1;
    pub const SET_FEATURE: u8 = 3;
    pub const SET_ADDRESS: u8 = 5;
    pub const GET_DESCRIPTOR: u8 = 6;
    pub const SET_DESCRIPTOR: u8 = 7;
    pub const GET_CONFIGURATION: u8 = 8;
    pub const SET_CONFIGURATION: u8 = 9;
    pub const GET_INTERFACE: u8 = 10;
    pub const SET_INTERFACE: u8 = 11;
    pub const SYNCH_FRAME: u8 = 12;
}

/// Descriptor types (Table 9-5).
pub mod dtype {
    pub const DEVICE: u8 = 1;
    pub const CONFIGURATION: u8 = 2;
    pub const STRING: u8 = 3;
    pub const INTERFACE: u8 = 4;
    pub const ENDPOINT: u8 = 5;
    pub const DEVICE_QUALIFIER: u8 = 6;
    pub const OTHER_SPEED: u8 = 7;
    /// Binary device Object Store (LPM ECN section 3; USB 3.x chapter 9).
    pub const BOS: u8 = 15;
    /// Interface Association Descriptor (IAD ECN).
    pub const IAD: u8 = 11;
}

/// The eight bytes of a SETUP data stage (Table 9-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub bm_request_type: u8,
    pub b_request: u8,
    pub w_value: u16,
    pub w_index: u16,
    pub w_length: u16,
}

impl Setup {
    pub fn new(bm: u8, req: u8, value: u16, index: u16, length: u16) -> Setup {
        Setup { bm_request_type: bm, b_request: req, w_value: value, w_index: index, w_length: length }
    }

    pub fn bytes(&self) -> [u8; 8] {
        [
            self.bm_request_type,
            self.b_request,
            self.w_value as u8,
            (self.w_value >> 8) as u8,
            self.w_index as u8,
            (self.w_index >> 8) as u8,
            self.w_length as u8,
            (self.w_length >> 8) as u8,
        ]
    }

    pub fn parse(b: &[u8]) -> Option<Setup> {
        if b.len() != 8 {
            return None;
        }
        Some(Setup {
            bm_request_type: b[0],
            b_request: b[1],
            w_value: u16::from(b[2]) | (u16::from(b[3]) << 8),
            w_index: u16::from(b[4]) | (u16::from(b[5]) << 8),
            w_length: u16::from(b[6]) | (u16::from(b[7]) << 8),
        })
    }

    /// Bit 7 of bmRequestType: device to host.
    pub fn dir_in(&self) -> bool {
        self.bm_request_type & 0x80 != 0
    }

    /// Bits 6..5: 0 standard, 1 class, 2 vendor.
    pub fn kind(&self) -> u8 {
        (self.bm_request_type >> 5) & 3
    }

    /// Bits 4..0: 0 device, 1 interface, 2 endpoint.
    pub fn recipient(&self) -> u8 {
        self.bm_request_type & 0x1F
    }

    pub fn get_descriptor(dtype: u8, index: u8, length: u16) -> Setup {
        Setup::new(0x80, req::GET_DESCRIPTOR, (u16::from(dtype) << 8) | u16::from(index), 0, length)
    }

    pub fn set_address(addr: u8) -> Setup {
        Setup::new(0x00, req::SET_ADDRESS, u16::from(addr), 0, 0)
    }

    pub fn set_configuration(cfg: u8) -> Setup {
        Setup::new(0x00, req::SET_CONFIGURATION, u16::from(cfg), 0, 0)
    }
}

/// The transfer type of an endpoint (bmAttributes bits 1..0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EpType {
    Control,
    Isochronous,
    Bulk,
    Interrupt,
}

impl EpType {
    pub fn from_bits(b: u8) -> EpType {
        match b & 3 {
            0 => EpType::Control,
            1 => EpType::Isochronous,
            2 => EpType::Bulk,
            _ => EpType::Interrupt,
        }
    }

    pub fn bits(self) -> u8 {
        match self {
            EpType::Control => 0,
            EpType::Isochronous => 1,
            EpType::Bulk => 2,
            EpType::Interrupt => 3,
        }
    }
}

/// An endpoint of the function (address bit 7 = IN).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpDesc {
    pub address: u8,
    pub ty: EpType,
    pub max_packet: u16,
    pub interval: u8,
}

impl EpDesc {
    pub fn bytes(&self) -> [u8; 7] {
        [7, dtype::ENDPOINT, self.address, self.ty.bits(), self.max_packet as u8, (self.max_packet >> 8) as u8, self.interval]
    }
    pub fn number(&self) -> u8 {
        self.address & 0xF
    }
    pub fn is_in(&self) -> bool {
        self.address & 0x80 != 0
    }
}

/// A device's descriptor set.
#[derive(Clone, Debug)]
pub struct Descriptors {
    pub bcd_usb: u16,
    pub class: u8,
    pub max_packet0: u8,
    pub vid: u16,
    pub pid: u16,
    pub bcd_device: u16,
    /// Endpoints of alternate setting 0 of the interface (the default setting).
    pub endpoints: Vec<EpDesc>,
    /// Endpoints alternate setting 1 adds to those of setting 0 (isochronous endpoints with a payload are not allowed in the default
    /// setting, 5.6.3); empty: the interface has no alternate setting.
    pub alt1: Vec<EpDesc>,
    /// A second interface (number 1) with alternate settings (USB 2.0 9.4.10: SET_INTERFACE names the interface): when `two_if` is set the
    /// device model puts the isochronous endpoints into alternate setting 1 of interface 1 (`if1_alt1`) and interface 0 has no alternate
    /// setting; interface 1 setting 0 has no endpoints (5.6.3).
    pub two_if: bool,
    /// Endpoints of alternate setting 1 of interface 1 (only with `two_if`).
    pub if1_alt1: Vec<EpDesc>,
    /// Interface class / subclass / protocol of the single interface.
    pub if_class: [u8; 3],
    pub strings: Vec<String>,
    /// Fault injection: add this to wTotalLength.
    pub total_length_error: i32,
}

impl Descriptors {
    /// A vendor-specific bulk loopback function: bulk OUT 1 and bulk IN 1.
    pub fn bulk_loopback(max_packet: u16, hs: bool) -> Descriptors {
        Descriptors {
            bcd_usb: 0x0200,
            class: 0,
            max_packet0: if hs { 64 } else { 8 },
            vid: 0x1209,
            pid: 0x0001,
            bcd_device: 0x0100,
            endpoints: vec![
                EpDesc { address: 0x01, ty: EpType::Bulk, max_packet, interval: 0 },
                EpDesc { address: 0x81, ty: EpType::Bulk, max_packet, interval: 0 },
            ],
            alt1: Vec::new(),
            two_if: false,
            if1_alt1: Vec::new(),
            if_class: [0xFF, 0, 0],
            strings: vec!["carc-models".into(), "usb bulk loopback".into()],
            total_length_error: 0,
        }
    }

    pub fn device(&self) -> Vec<u8> {
        vec![
            18,
            dtype::DEVICE,
            self.bcd_usb as u8,
            (self.bcd_usb >> 8) as u8,
            self.class,
            0,
            0,
            self.max_packet0,
            self.vid as u8,
            (self.vid >> 8) as u8,
            self.pid as u8,
            (self.pid >> 8) as u8,
            self.bcd_device as u8,
            (self.bcd_device >> 8) as u8,
            1,
            2,
            0,
            1,
        ]
    }

    pub fn configuration(&self) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::new();
        let iface = |alt: u8, n: usize, c: [u8; 3]| vec![9, dtype::INTERFACE, 0, alt, n as u8, c[0], c[1], c[2], 0];
        let iface1 = |alt: u8, n: usize| vec![9, dtype::INTERFACE, 1, alt, n as u8, self.if_class[0], self.if_class[1], self.if_class[2], 0];
        body.extend(iface(0, self.endpoints.len(), self.if_class));
        for e in &self.endpoints {
            body.extend_from_slice(&e.bytes());
        }
        if !self.alt1.is_empty() {
            body.extend(iface(1, self.endpoints.len() + self.alt1.len(), self.if_class));
            for e in self.endpoints.iter().chain(&self.alt1) {
                body.extend_from_slice(&e.bytes());
            }
        }
        if self.two_if {
            body.extend(iface1(0, 0));
            if !self.if1_alt1.is_empty() {
                body.extend(iface1(1, self.if1_alt1.len()));
                for e in &self.if1_alt1 {
                    body.extend_from_slice(&e.bytes());
                }
            }
        }
        let total = (9 + body.len()) as i32 + self.total_length_error;
        let n_if = if self.two_if { 2 } else { 1 };
        // bmAttributes 0xA0: bus powered, remote wakeup supported (Table 9-10: D7 set, D5 remote wakeup)
        let mut v = vec![9, dtype::CONFIGURATION, total as u8, (total >> 8) as u8, n_if, 1, 0, 0xA0, 50];
        v.extend(body);
        v
    }

    pub fn device_qualifier(&self) -> Vec<u8> {
        vec![10, dtype::DEVICE_QUALIFIER, 0, 2, self.class, 0, 0, 64, 1, 0]
    }

    pub fn string(&self, idx: u8) -> Option<Vec<u8>> {
        if idx == 0 {
            return Some(vec![4, dtype::STRING, 0x09, 0x04]);
        }
        let s = self.strings.get(usize::from(idx) - 1)?;
        let u: Vec<u16> = s.encode_utf16().collect();
        let mut v = vec![(2 + 2 * u.len()) as u8, dtype::STRING];
        for c in u {
            v.push(c as u8);
            v.push((c >> 8) as u8);
        }
        Some(v)
    }

    /// The descriptor a GET_DESCRIPTOR(type, index) returns (full length, before truncation to wLength).
    pub fn get(&self, ty: u8, index: u8) -> Option<Vec<u8>> {
        match ty {
            dtype::DEVICE => Some(self.device()),
            dtype::CONFIGURATION if index == 0 => Some(self.configuration()),
            dtype::STRING => self.string(index),
            dtype::DEVICE_QUALIFIER if self.bcd_usb >= 0x0200 => Some(self.device_qualifier()),
            _ => None,
        }
    }
}

/// Walk a configuration descriptor set and return its endpoints; `None` if a bLength is zero or overruns.
pub fn parse_endpoints(cfg: &[u8]) -> Option<Vec<EpDesc>> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < cfg.len() {
        let l = usize::from(cfg[i]);
        if l < 2 || i + l > cfg.len() {
            return None;
        }
        if cfg[i + 1] == dtype::ENDPOINT && l >= 7 {
            v.push(EpDesc {
                address: cfg[i + 2],
                ty: EpType::from_bits(cfg[i + 3]),
                max_packet: u16::from(cfg[i + 4]) | (u16::from(cfg[i + 5]) << 8),
                interval: cfg[i + 6],
            });
        }
        i += l;
    }
    Some(v)
}

/// One interface setting of a configuration descriptor set: interface number, alternate setting, the endpoints that follow it.
pub type IfSetting = (u8, u8, Vec<EpDesc>);

/// Walk a configuration descriptor set and return its interface settings with their endpoints (USB 2.0 9.6.5, 9.6.6); `None` if a
/// bLength is zero or overruns. Checked arithmetic only.
pub fn parse_interfaces(cfg: &[u8]) -> Option<Vec<IfSetting>> {
    let mut v: Vec<IfSetting> = Vec::new();
    let mut i = 0usize;
    while i < cfg.len() {
        let l = usize::from(*cfg.get(i)?);
        let end = i.checked_add(l)?;
        if l < 2 || end > cfg.len() {
            return None;
        }
        let ty = *cfg.get(i + 1)?;
        if ty == dtype::INTERFACE && l >= 9 {
            v.push((*cfg.get(i + 2)?, *cfg.get(i + 3)?, Vec::new()));
        } else if ty == dtype::ENDPOINT && l >= 7 {
            let e = EpDesc {
                address: *cfg.get(i + 2)?,
                ty: EpType::from_bits(*cfg.get(i + 3)?),
                max_packet: u16::from(*cfg.get(i + 4)?) | (u16::from(*cfg.get(i + 5)?) << 8),
                interval: *cfg.get(i + 6)?,
            };
            if let Some(last) = v.last_mut() {
                last.2.push(e);
            }
        }
        i = end;
    }
    Some(v)
}
