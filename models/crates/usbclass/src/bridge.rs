// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB Type-C Bridge class 1.1 (`/mnt/ssd/carc-models-specs/usbpd/USB-C_Bridge_Rev_1_1_-_Clean.txt`; compliance assertions
//! `usbcts/USBTypeCBridge-ComplianceTestSpec-v1.02.txt`): a USB 2.0 function that carries the PPM commands of UCSI, USB PD authentication
//! and firmware update messages and Billboard notifications between a USB host and the Type-C connectors of a device container.
//!
//! The CCI and COMMAND structures are the bit layouts of `usbpd::ucsi` ([`Cci`], [`Control`], the command codes and change bits; the
//! Bridge reuses them with fewer fields: bit 0 and bits 16 .. 24 of the CCI are reserved here). Everything else of the class is here: the
//! descriptors (Tables 3-1, 3-2), the class requests (Tables 3-4 .. 3-12), the notification structure (Table 3-3) and the data
//! structures of the commands (Tables 4-14 .. 4-29), a device model ([`BridgeFn`]) that implements the operational model of chapter 5,
//! the checker ([`BridgeCheck`], rules `BRG-*`) and the host driver ([`bridge_session`]).
//!
//! Bounded: every length read from the device is checked against the 0x40 bytes of the notification endpoint and MAX_DATA_LENGTH (0x38)
//! before it is used, the checker keeps O(1) state and the driver polls a bounded number of times.

use crate::Ps;
use crate::bytes::{B, Prng};
use crate::cdc::{ep_desc, iface_desc};
use crate::dev::{Ctl, DevInfo, Function, In};
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::walk::{Cfg, Iface};
use crate::xfer::{Ev, Pipe, R, Rate, XErr, class_if_in, class_if_out};
use periph::Violation;
use std::collections::VecDeque;
use usb::desc::Setup;
use usbpd::ucsi::{Cci, Control, change, cmd};

/// Class, subclass and protocol of the interface (Table A-1).
pub const CLS_BRIDGE: u8 = 0x12;
/// BRIDGE_CAPABILITY descriptor type (Table A-4).
pub const T_BRIDGE_CAP: u8 = 0x21;
/// MAX_DATA_LENGTH (Table A-4); a notification is 4 bytes + the 4 bytes of the CCI + at most this many.
pub const MAX_DATA_LENGTH: u8 = 0x38;
/// The notification endpoint's wMaxPacketSize (Table 3-2).
pub const NOTIF_MPS: u16 = 0x40;

/// Request codes (Table A-2).
pub mod req {
    pub const SEND_PPM_COMMAND: u8 = 1;
    pub const SEND_PD_DATA: u8 = 2;
    pub const GET_PD_DATA: u8 = 3;
    pub const ENABLE_BB_NOTIFICATION: u8 = 4;
}

/// Notification types (Table A-3) and the AUTH / FWU codes (Table A-4).
pub mod ntf {
    pub const PPM: u8 = 1;
    pub const PD: u8 = 2;
    pub const BILLBOARD: u8 = 3;
    pub const AUTH: u8 = 1;
    pub const FWU: u8 = 2;
    pub const SUCCESS: u8 = 0;
    pub const NOT_SUPPORTED: u8 = 1;
    pub const ERROR: u8 = 0x80;
}

/// The command codes the Bridge allows (Table 4-3).
pub fn command_allowed(c: u8) -> bool {
    matches!(
        c,
        cmd::PPM_RESET
            | cmd::CANCEL
            | cmd::ACK_CC_CI
            | cmd::SET_NOTIFICATION_ENABLE
            | cmd::GET_CAPABILITY
            | cmd::GET_CONNECTOR_CAPABILITY
            | cmd::GET_PDOS
            | cmd::GET_CONNECTOR_STATUS
            | cmd::GET_ERROR_STATUS
    )
}

/// The Notification Enable bits that are not reserved (Table 4-10 / 4-11).
pub const NOTIF_BITS: u16 = 1 | change::POWER_OPERATION_MODE | change::SUPPORTED_PROVIDER_CAPABILITIES | change::NEGOTIATED_POWER_LEVEL | change::PD_RESET_COMPLETE
    | change::CONNECTOR_PARTNER | change::POWER_DIRECTION | change::CONNECT | change::ERROR;

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptors
// ---------------------------------------------------------------------------------------------------------------------------------

/// A Bridge Capability descriptor (Table 3-1).
pub fn bridge_cap(version: u16, mask: u16, attrs: u8) -> Vec<u8> {
    let mut v = vec![7, T_BRIDGE_CAP];
    v.extend_from_slice(&version.to_le_bytes());
    v.extend_from_slice(&mask.to_le_bytes());
    v.push(attrs);
    v
}

/// The Bridge interfaces of a configuration (class 12h).
pub fn bridge_ifaces(cfg: &Cfg) -> Vec<&Iface> {
    cfg.ifaces.iter().filter(|f| f.class == CLS_BRIDGE && f.alt == 0).collect()
}

/// bmAttributes of a capability descriptor: PPM, PAM, PFUM and Billboard bits.
pub mod capattr {
    pub const PPM: u8 = 1;
    pub const PAM: u8 = 2;
    pub const PFUM: u8 = 4;
    pub const BILLBOARD: u8 = 8;
}

/// The descriptor rules: the interface (BRG-1), the capability descriptor (BRG-2) and its attribute combinations (BRG-3).
pub fn validate(cfg: &Cfg, vs: &mut Vs) {
    for f in bridge_ifaces(cfg) {
        let n = f.num;
        if f.sub != 0 || f.proto != 0 {
            vs.viol(Rule::BrgIface, format!("interface {n}: subclass {} protocol {}", f.sub, f.proto));
        }
        if f.iad.is_some() {
            vs.viol(Rule::BrgIface, format!("interface {n} is part of an interface association: the Bridge function is a single interface"));
        }
        let ok_ep = f.eps.len() == 1
            && f.eps.iter().all(|e| e.ty() == 3 && e.is_in() && e.mps == NOTIF_MPS && e.interval == 4);
        if !ok_ep {
            let d: Vec<String> = f.eps.iter().map(|e| format!("addr {:#04x} type {} mps {} interval {}", e.addr, e.ty(), e.mps, e.interval)).collect();
            vs.viol(Rule::BrgIface, format!("interface {n}: the one endpoint must be Interrupt IN, 64 bytes, bInterval 4: {d:?}"));
        }
        let caps: Vec<&Vec<u8>> = f.extra_of(T_BRIDGE_CAP).collect();
        let first = f.extra.first();
        match (caps.as_slice(), first) {
            ([c], Some(d)) if std::ptr::eq(*c, d) => cap_rules(c, vs, n),
            _ => vs.viol(Rule::BrgCap, format!("interface {n}: {} Bridge Capability descriptors, the first descriptor after the interface is {:?}", caps.len(), first.map(|d| B(d).u8(1)))),
        }
    }
}

fn cap_rules(c: &[u8], vs: &mut Vs, n: u8) {
    let b = B(c);
    if b.len() != 7 || b.u8(0) != 7 {
        vs.viol(Rule::BrgCap, format!("interface {n}: Bridge Capability descriptor of {} bytes, bLength {}", b.len(), b.u8(0)));
    }
    if b.u16(2) != 0x0100 {
        vs.viol(Rule::BrgCap, format!("interface {n}: bcdVersion {:#06x}", b.u16(2)));
    }
    let (mask, attrs) = (b.u16(4), b.u8(6));
    if mask & 1 != 0 {
        vs.viol(Rule::BrgCap, format!("interface {n}: bmConnectorMask {mask:#06x} has the reserved bit 0 set"));
    }
    if attrs & 0xF0 != 0 {
        vs.viol(Rule::BrgCap, format!("interface {n}: bmAttributes {attrs:#04x} has reserved bits set"));
    }
    let bb_only = attrs & capattr::BILLBOARD != 0 && attrs & capattr::PPM == 0;
    if attrs & capattr::PPM == 0 && !bb_only {
        vs.viol(Rule::BrgAttr, format!("interface {n}: bmAttributes {attrs:#04x} has no PPM functionality and is not a Billboard-only Bridge"));
    }
    if bb_only && (attrs & (capattr::PAM | capattr::PFUM) != 0 || mask != 0) {
        vs.viol(Rule::BrgAttr, format!("interface {n}: a Billboard-only Bridge (bmAttributes {attrs:#04x}) has PAM / PFUM or connectors (mask {mask:#06x})"));
    }
}

/// The capability of a Bridge interface: (bmConnectorMask, bmAttributes).
pub fn bridge_caps(f: &Iface) -> Option<(u16, u8)> {
    let c = f.extra_of(T_BRIDGE_CAP).next()?;
    Some((B(c).u16(4), B(c).u8(6)))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the data structures of the commands
// ---------------------------------------------------------------------------------------------------------------------------------

/// GET_CAPABILITY data (Table 4-14, 16 bytes).
pub fn capability_data(attrs: u32, n_conn: u8, bc: u16, pd: u16, typec: u16) -> Vec<u8> {
    let mut v = attrs.to_le_bytes().to_vec();
    v.push(n_conn & 0x7F);
    v.extend_from_slice(&[0, 0, 0, 0, 0]);
    v.extend_from_slice(&bc.to_le_bytes());
    v.extend_from_slice(&pd.to_le_bytes());
    v.extend_from_slice(&typec.to_le_bytes());
    v
}

/// The state of one connector the model reports (Table 4-24).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnState {
    pub change: u16,
    /// 0 none, 1 default, 2 BC, 3 PD, 4 1.5 A, 5 3 A.
    pub power_mode: u8,
    pub connected: bool,
    pub provider: bool,
    /// Connector Partner Flags (bit 0 USB, bit 1 Alternate Mode).
    pub flags: u8,
    /// 1 DFP, 2 UFP, 3 powered cable without UFP, 4 powered cable with UFP, 5 debug, 6 audio adapter.
    pub partner: u8,
    pub rdo: u32,
    pub limited: u8,
}

/// GET_CONNECTOR_STATUS data (Table 4-24, 9 bytes).
pub fn status_data(s: &ConnState) -> Vec<u8> {
    let lo: u32 = u32::from(s.change)
        | (u32::from(s.power_mode & 7) << 16)
        | (u32::from(s.connected) << 19)
        | (u32::from(s.provider) << 20)
        | (u32::from(s.flags) << 21)
        | (u32::from(s.partner & 7) << 29);
    let mut v = lo.to_le_bytes().to_vec();
    v.extend_from_slice(&s.rdo.to_le_bytes());
    v.push((s.limited & 0xF) << 2);
    v
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the device model
// ---------------------------------------------------------------------------------------------------------------------------------

/// Defects of the device model; each is caught by the rule named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BridgeFault {
    #[default]
    None,
    /// Interface subclass 1 (BRG-1).
    BadSubclass,
    /// wMaxPacketSize of the notification endpoint 8 (BRG-1).
    BadMps,
    /// Capability descriptor bLength 8 (BRG-2).
    CapLength,
    /// bcdVersion 0x0110 (BRG-2).
    CapVersion,
    /// bmConnectorMask bit 0 set (BRG-2).
    CapMaskBit0,
    /// bmAttributes without the PPM bit (BRG-3).
    CapNoPpm,
    /// A reserved bit of the CCI set in every response (BRG-6).
    CciReserved,
    /// The PPM_RESET response also sets Command Completed (BRG-6).
    ResetWithCompleted,
    /// An asynchronous notification with Data Length 2 (BRG-6).
    AsyncWithData,
    /// GET_CAPABILITY answers with Data Length 0Fh and 15 bytes (BRG-7).
    CapabilityShort,
    /// GET_CONNECTOR_STATUS answers Error Indicator on a good connector (BRG-7).
    StatusError,
    /// GET_CAPABILITY data with a reserved bit set in bmAttributes (BRG-8).
    CapabilityReserved,
    /// GET_CONNECTOR_STATUS data with Power Operation Mode while no device is attached (BRG-8).
    StatusModeWhileDisconnected,
    /// The PPM notification carries bParam1 = 1 (BRG-9).
    NotifParam,
    /// Notifications are sent although Command Completed is not enabled (BRG-10).
    RespondWhenDisabled,
    /// A second command is accepted while one waits for its acknowledge (BRG-11).
    AcceptsSecondCommand,
    /// A Billboard notification without ENABLE_BB_NOTIFICATION (BRG-12).
    BillboardUnasked,
    /// A PD notification (Success) with nothing for GET_PD_DATA to return (BRG-12).
    PdNothing,
}

#[derive(Clone, Copy, Debug)]
struct Event {
    at_ms: u64,
    conn: u8,
}

/// The Bridge function with two connectors: 1 is attached to a DFP and negotiates a PD contract as a consumer; 2 is free and gets a UFP
/// attached at 4 ms.
pub struct BridgeFn {
    pub fault: BridgeFault,
    /// bmAttributes of the capability descriptor.
    pub attrs: u8,
    conns: [ConnState; 2],
    enabled: u16,
    pending: Option<u8>,
    last: u8,
    wait_ci: bool,
    queue: VecDeque<Vec<u8>>,
    events: Vec<Event>,
    unreported: Vec<u8>,
    more: VecDeque<u8>,
    error_bits: u16,
    bb_on: bool,
    pd_data: Option<Vec<u8>>,
    ms: u64,
}

impl BridgeFn {
    pub fn new() -> BridgeFn {
        let c1 = ConnState { power_mode: 3, connected: true, flags: 1, partner: 1, rdo: 0x1304_B12C, ..Default::default() };
        BridgeFn {
            fault: BridgeFault::None,
            attrs: capattr::PPM | capattr::PAM | capattr::BILLBOARD,
            conns: [c1, ConnState::default()],
            enabled: 0,
            pending: None,
            last: 0,
            wait_ci: false,
            queue: VecDeque::new(),
            events: vec![Event { at_ms: 200, conn: 2 }],
            unreported: Vec::new(),
            more: VecDeque::new(),
            error_bits: 0,
            bb_on: false,
            pd_data: None,
            ms: 0,
        }
    }

    fn mask(&self) -> u16 {
        0b110
    }

    fn conn(&self, n: u8) -> Option<&ConnState> {
        if n == 0 { None } else { self.conns.get(usize::from(n) - 1) }
    }

    fn notify(&mut self, cci: Cci, data: &[u8]) {
        let mut raw = cci.pack();
        if self.fault == BridgeFault::CciReserved {
            raw |= 1 << 16;
        }
        let mut v = vec![ntf::PPM, u8::from(self.fault == BridgeFault::NotifParam), 0, 0];
        v.extend_from_slice(&raw.to_le_bytes());
        v.extend_from_slice(data);
        self.queue.push_back(v);
    }

    fn respond(&mut self, cci: Cci, data: &[u8]) {
        if self.enabled & 1 != 0 || self.fault == BridgeFault::RespondWhenDisabled {
            self.notify(cci, data);
        }
    }

    /// An asynchronous event on connector `c` (Connect Change).
    fn event(&mut self, c: u8) {
        if let Some(s) = self.conns.get_mut(usize::from(c).wrapping_sub(1)) {
            s.change |= change::CONNECT;
            s.connected = true;
            s.power_mode = 1;
            s.provider = true;
            s.flags = 1;
            s.partner = 2;
        }
        if self.enabled & change::CONNECT == 0 {
            // the event waits until the OSPM enables it (the status change bit stays set)
            self.unreported.push(c);
            return;
        }
        if self.wait_ci {
            self.more.push_back(c);
        } else {
            self.wait_ci = true;
            let data: &[u8] = if self.fault == BridgeFault::AsyncWithData { &[0, 0] } else { &[] };
            self.notify(Cci { connector_change: c, data_length: data.len() as u8, ..Default::default() }, data);
        }
    }

    fn execute(&mut self, c: &Control) -> (Cci, Vec<u8>) {
        let done = Cci { command_completed: true, ..Default::default() };
        let fail = |bits: u16, me: &mut BridgeFn| {
            me.error_bits |= bits;
            Cci { error: true, ..done }
        };
        match c.command {
            cmd::SET_NOTIFICATION_ENABLE => {
                let v = u16::from_le_bytes([c.data[0], c.data[1]]);
                if v & !NOTIF_BITS != 0 {
                    return (fail(1 << 2, self), vec![]);
                }
                self.enabled = v;
                (done, vec![])
            }
            cmd::GET_CAPABILITY => {
                let attrs = if self.fault == BridgeFault::CapabilityReserved { 0x4104 | (1 << 4) } else { 0x4104 };
                let mut d = capability_data(attrs, 2, 0, 0x0300, 0x0120);
                if self.fault == BridgeFault::CapabilityShort {
                    d.pop();
                }
                (Cci { data_length: d.len() as u8, ..done }, d)
            }
            cmd::GET_CONNECTOR_CAPABILITY => {
                let n = c.data[0] & 0x7F;
                if self.conn(n).is_none() {
                    return (fail(1 << 1, self), vec![]);
                }
                // Rp / Rd / DRP, USB 2.0, USB 3.2; provider and consumer; swaps to DFP / UFP / SRC / SNK
                let d = vec![0b0110_0100, 0b0011_1111];
                (Cci { data_length: 2, ..done }, d)
            }
            cmd::GET_CONNECTOR_STATUS => {
                let n = c.data[0] & 0x7F;
                let Some(&s) = self.conn(n) else {
                    return (fail(1 << 1, self), vec![]);
                };
                if self.fault == BridgeFault::StatusError {
                    return (fail(1 << 8, self), vec![]);
                }
                let mut s = s;
                if self.fault == BridgeFault::StatusModeWhileDisconnected && !s.connected {
                    s.power_mode = 3;
                }
                if let Some(x) = self.conns.get_mut(usize::from(n) - 1) {
                    x.change = 0;
                }
                let d = status_data(&s);
                (Cci { data_length: d.len() as u8, ..done }, d)
            }
            cmd::GET_PDOS => {
                let n = c.data[0] & 0x7F;
                let (off, cnt) = (usize::from(c.data[1]), (usize::from(c.data[2] >> 5) | (usize::from(c.data[3] & 0x1F) << 3)) + 1);
                if self.conn(n).is_none() {
                    return (fail(1 << 1, self), vec![]);
                }
                let all = [usbpd::msg::Pdo::fixed(5000, 3000).to_u32(), usbpd::msg::Pdo::fixed(9000, 3000).to_u32(), usbpd::msg::Pdo::fixed(15000, 3000).to_u32()];
                let mut d = Vec::new();
                for p in all.iter().skip(off).take(cnt) {
                    d.extend_from_slice(&p.to_le_bytes());
                }
                (Cci { data_length: d.len() as u8, ..done }, d)
            }
            cmd::GET_ERROR_STATUS => {
                let mut d = self.error_bits.to_le_bytes().to_vec();
                d.extend_from_slice(&[0; 14]);
                (Cci { data_length: 0x10, ..done }, d)
            }
            _ => (Cci { not_supported: true, ..done }, vec![]),
        }
    }

    /// SEND_PPM_COMMAND: Section 5.2 (Figures 5-5 .. 5-7).
    fn ppm_command(&mut self, c: &Control) -> Ctl {
        let ok = Ctl::Data(Vec::new());
        match c.command {
            cmd::PPM_RESET => {
                self.enabled = 0;
                self.pending = None;
                self.wait_ci = false;
                self.queue.clear();
                self.more.clear();
                self.error_bits = 0;
                self.last = c.command;
                let cci = Cci { reset_completed: true, command_completed: self.fault == BridgeFault::ResetWithCompleted, ..Default::default() };
                self.notify(cci, &[]);
                ok
            }
            cmd::CANCEL => {
                if self.pending.is_none() || matches!(self.last, cmd::ACK_CC_CI | cmd::PPM_RESET | cmd::CANCEL) {
                    return Ctl::Stall;
                }
                self.pending = None;
                self.queue.clear();
                self.last = c.command;
                self.respond(Cci { cancel_completed: true, command_completed: true, ..Default::default() }, &[]);
                ok
            }
            cmd::ACK_CC_CI => {
                let (conn_ack, cmd_ack) = (c.data[0] & 1 != 0, c.data[0] & 2 != 0);
                if (!conn_ack && !cmd_ack) || (conn_ack && !self.wait_ci) || (cmd_ack && self.pending.is_none()) {
                    return Ctl::Stall;
                }
                if cmd_ack {
                    self.pending = None;
                }
                let mut next = 0;
                if conn_ack {
                    self.wait_ci = false;
                    if let Some(n) = self.more.pop_front() {
                        next = n;
                    }
                }
                self.last = c.command;
                self.respond(Cci { ack_completed: true, connector_change: next, ..Default::default() }, &[]);
                if next != 0 {
                    self.wait_ci = true;
                }
                ok
            }
            _ if !command_allowed(c.command) => Ctl::Stall,
            _ => {
                if self.pending.is_some() && self.fault != BridgeFault::AcceptsSecondCommand {
                    return Ctl::Stall;
                }
                self.pending = Some(c.command);
                self.last = c.command;
                let (cci, data) = self.execute(c);
                self.respond(cci, &data);
                if c.command == cmd::SET_NOTIFICATION_ENABLE && !cci.error {
                    for n in std::mem::take(&mut self.unreported) {
                        self.event(n);
                    }
                }
                ok
            }
        }
    }
}

impl Default for BridgeFn {
    fn default() -> Self {
        BridgeFn::new()
    }
}

impl Function for BridgeFn {
    fn info(&self) -> DevInfo {
        DevInfo { class: 0, sub: 0, proto: 0, vid: 0x1209, pid: 0xBC11, bcd_usb: 0x0200 }
    }
    fn body(&self, _rate: Rate) -> (Vec<u8>, u8) {
        let sub = u8::from(self.fault == BridgeFault::BadSubclass);
        let mut v = iface_desc(0, 0, 1, CLS_BRIDGE, sub, 0);
        let (len, ver, mask, attrs) = match self.fault {
            BridgeFault::CapLength => (8, 0x0100, self.mask(), self.attrs),
            BridgeFault::CapVersion => (7, 0x0110, self.mask(), self.attrs),
            BridgeFault::CapMaskBit0 => (7, 0x0100, self.mask() | 1, self.attrs),
            BridgeFault::CapNoPpm => (7, 0x0100, self.mask(), self.attrs & !capattr::PPM),
            _ => (7, 0x0100, self.mask(), self.attrs),
        };
        let mut cap = bridge_cap(ver, mask, attrs);
        if len != 7 {
            cap.push(0);
            if let Some(l) = cap.first_mut() {
                *l = len;
            }
        }
        v.extend(cap);
        v.extend(ep_desc(0x81, 3, if self.fault == BridgeFault::BadMps { 8 } else { NOTIF_MPS }, 4));
        (v, 1)
    }
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        if s.w_index as u8 != 0 {
            return Ctl::Stall;
        }
        match (s.bm_request_type, s.b_request) {
            (0x21, req::SEND_PPM_COMMAND) => {
                if out.len() != 8 {
                    return Ctl::Stall;
                }
                let c = Control::unpack(u64::from_le_bytes([
                    B(out).u8(0),
                    B(out).u8(1),
                    B(out).u8(2),
                    B(out).u8(3),
                    B(out).u8(4),
                    B(out).u8(5),
                    B(out).u8(6),
                    B(out).u8(7),
                ]));
                self.ppm_command(&c)
            }
            (0x21, req::SEND_PD_DATA) if self.attrs & capattr::PAM != 0 && s.w_value as u8 == ntf::AUTH => {
                let conn = (s.w_index >> 8) as u8;
                if self.conn(conn).is_none() || s.w_value >> 8 > 2 {
                    return Ctl::Stall;
                }
                // the attached PD product answers: the message comes back
                let echo = if self.fault == BridgeFault::PdNothing { Vec::new() } else { out.iter().map(|b| !b).collect() };
                self.pd_data = Some(echo);
                self.queue.push_back(vec![ntf::PD, conn, ntf::AUTH, ntf::SUCCESS]);
                Ctl::Data(Vec::new())
            }
            (0xA1, req::GET_PD_DATA) if self.attrs & capattr::PAM != 0 && s.w_value as u8 == ntf::AUTH => match self.pd_data.take() {
                Some(d) => Ctl::Data(d),
                None => Ctl::Stall,
            },
            (0x21, req::ENABLE_BB_NOTIFICATION) if self.attrs & capattr::BILLBOARD != 0 && s.w_value <= 1 && s.w_length == 0 => {
                self.bb_on = s.w_value == 1;
                if self.bb_on || self.fault == BridgeFault::BillboardUnasked {
                    self.queue.push_back(vec![ntf::BILLBOARD, 0, 0, 0]);
                }
                Ctl::Data(Vec::new())
            }
            _ => Ctl::Stall,
        }
    }
    fn int_in(&mut self, ep: u8) -> In {
        if ep & 0xF != 1 {
            return In::Stall;
        }
        match self.queue.pop_front() {
            Some(d) => In::Data(d),
            None => In::Nak,
        }
    }
    fn tick(&mut self, ps: Ps) {
        self.ms += ps / 1_000_000_000;
        let due: Vec<Event> = self.events.iter().copied().filter(|e| e.at_ms <= self.ms).collect();
        self.events.retain(|e| e.at_ms > self.ms);
        for e in due {
            self.event(e.conn);
        }
        if self.fault == BridgeFault::BillboardUnasked && self.ms == 6 {
            self.queue.push_back(vec![ntf::BILLBOARD, 0, 0, 0]);
        }
    }
    fn reset(&mut self) {
        self.enabled = 0;
        self.pending = None;
        self.wait_ci = false;
        self.queue.clear();
        self.more.clear();
        self.bb_on = false;
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker
// ---------------------------------------------------------------------------------------------------------------------------------

fn control_of(out: &[u8]) -> Control {
    let mut a = [0u8; 8];
    for (i, d) in a.iter_mut().enumerate() {
        *d = B(out).u8(i);
    }
    Control::unpack(u64::from_le_bytes(a))
}

/// What a successful command's response must carry: (Data Length, Not Supported, Cancel, Reset, Ack).
fn expected_len(c: u8) -> Option<u8> {
    match c {
        cmd::GET_CAPABILITY => Some(0x10),
        cmd::GET_CONNECTOR_CAPABILITY => Some(2),
        cmd::GET_CONNECTOR_STATUS => Some(9),
        cmd::GET_ERROR_STATUS => Some(0x10),
        _ => None,
    }
}

pub struct BridgeCheck {
    vs: Vs,
    ifnum: u8,
    ep: u8,
    mask: u16,
    attrs: u8,
    /// The Notification Enable bits in force (PPM_RESET clears them).
    enabled: u16,
    /// The command that waits for its acknowledge (5.2.1).
    pending: Option<u8>,
    last: u8,
    /// A response the PPM owes: the command it answers.
    awaiting: Option<Control>,
    /// An asynchronous notification waits for its acknowledge.
    wait_ci: bool,
    bb_enabled: bool,
    pd_success: bool,
    n_polls_nak: u32,
}

impl BridgeCheck {
    pub fn new(cfg: &Cfg) -> BridgeCheck {
        let f = bridge_ifaces(cfg).into_iter().next();
        let (mask, attrs) = f.and_then(bridge_caps).unwrap_or((0, 0));
        BridgeCheck {
            vs: Vs::default(),
            ifnum: f.map_or(0, |f| f.num),
            ep: f.and_then(|f| f.eps.first()).map_or(1, |e| e.number()),
            mask,
            attrs,
            enabled: 0,
            pending: None,
            last: 0,
            awaiting: None,
            wait_ci: false,
            bb_enabled: false,
            pd_success: false,
            n_polls_nak: 0,
        }
    }

    fn max_conn(&self) -> u8 {
        (16 - self.mask.leading_zeros()) as u8
    }

    fn conn_ok(&self, n: u8) -> bool {
        n != 0 && n < 16 && self.mask >> n & 1 != 0
    }

    fn ctl(&mut self, s: &Setup, out: &[u8], ok: bool) {
        if s.bm_request_type & 0x60 != 0x20 || s.w_index as u8 != self.ifnum || s.bm_request_type & 0x1F != 1 {
            return;
        }
        match s.b_request {
            req::SEND_PPM_COMMAND => self.ppm(s, out, ok),
            req::SEND_PD_DATA | req::GET_PD_DATA => self.pd(s, out, ok),
            req::ENABLE_BB_NOTIFICATION => {
                if s.bm_request_type != 0x21 || s.w_value > 1 || s.w_length != 0 || s.w_index >> 8 != 0 {
                    self.vs.viol(Rule::BrgRequest, format!("ENABLE_BB_NOTIFICATION {:#04x} wValue {} wIndex {:#06x} wLength {}", s.bm_request_type, s.w_value, s.w_index, s.w_length));
                }
                if ok {
                    self.bb_enabled = s.w_value == 1;
                }
            }
            _ => {}
        }
    }

    fn pd(&mut self, s: &Setup, out: &[u8], ok: bool) {
        let send = s.b_request == req::SEND_PD_DATA;
        let want_type = if send { 0x21 } else { 0xA1 };
        let (kind, target, conn) = (s.w_value as u8, (s.w_value >> 8) as u8, (s.w_index >> 8) as u8);
        if s.bm_request_type != want_type || !matches!(kind, ntf::AUTH | ntf::FWU) || target > 2 || !self.conn_ok(conn) || (send && usize::from(s.w_length) != out.len()) {
            self.vs.viol(
                Rule::BrgRequest,
                format!("{} type {:#04x} wValue {:#06x} wIndex {:#06x} wLength {}: AUTH / FWU, target 0 .. 2, an existing connector, wLength = the data", if send { "SEND_PD_DATA" } else { "GET_PD_DATA" }, s.bm_request_type, s.w_value, s.w_index, s.w_length),
            );
        }
        if !send && ok && kind == ntf::AUTH && !self.pd_success {
            self.vs.viol(Rule::BrgPd, "GET_PD_DATA answered without a Success PD notification before it".into());
        }
        if !send && ok && kind == ntf::AUTH && self.pd_success {
            self.pd_success = false;
            if s.w_length > 0 && out.is_empty() {
                // the data came back in the response, the checker sees it as the (empty) out of the event: checked in the Ev::Ctl arm
            }
        }
    }

    fn ppm(&mut self, s: &Setup, out: &[u8], ok: bool) {
        if s.bm_request_type != 0x21 || s.w_value != 0 || s.w_index >> 8 != 0 || usize::from(s.w_length) != out.len() {
            self.vs.viol(Rule::BrgRequest, format!("SEND_PPM_COMMAND {:#04x} wValue {:#06x} wIndex {:#06x} wLength {} for {} bytes", s.bm_request_type, s.w_value, s.w_index, s.w_length, out.len()));
        }
        if out.len() != 8 {
            self.vs.viol(Rule::BrgCommand, format!("COMMAND structure of {} bytes, 8 expected", out.len()));
            return;
        }
        let c = control_of(out);
        let code = c.command;
        if !command_allowed(code) {
            self.vs.viol(Rule::BrgCommand, format!("command code {code:#04x} is reserved or not defined for the Bridge"));
            return;
        }
        if c.data_length != 0 {
            self.vs.viol(Rule::BrgCommand, format!("command {code:#04x}: Data Length {} (shall be 0)", c.data_length));
        }
        self.command_fields(&c);
        // the device must complete a command that arrives while another one waits for its acknowledge with a request error (5.2.1)
        match code {
            cmd::PPM_RESET => {
                if !ok {
                    self.vs.viol(Rule::BrgSeq, "PPM_RESET answered with a request error: it may be sent at any time".into());
                    return;
                }
                self.enabled = 0;
                self.pending = None;
                self.wait_ci = false;
                self.awaiting = Some(c);
                self.last = code;
            }
            cmd::CANCEL => {
                let want_ok = self.pending.is_some() && !matches!(self.last, cmd::ACK_CC_CI | cmd::PPM_RESET | cmd::CANCEL);
                if want_ok != ok {
                    self.vs.viol(Rule::BrgSeq, format!("CANCEL {} (last command {:#04x}, pending {:?})", if ok { "accepted" } else { "refused" }, self.last, self.pending));
                }
                if !self.pending.is_some() || matches!(self.last, cmd::ACK_CC_CI | cmd::PPM_RESET | cmd::CANCEL) {
                    self.vs.viol(Rule::BrgHostSeq, "CANCEL of a command that is complete, or of PPM_RESET / ACK_PCR_PAN / CANCEL".into());
                }
                if ok {
                    self.pending = None;
                    self.awaiting = (self.enabled & 1 != 0).then_some(c);
                    self.last = code;
                }
            }
            cmd::ACK_CC_CI => {
                let (conn_ack, cmd_ack) = (c.data[0] & 1 != 0, c.data[0] & 2 != 0);
                let want_ok = (conn_ack || cmd_ack) && (!conn_ack || self.wait_ci) && (!cmd_ack || self.pending.is_some());
                if want_ok != ok && (conn_ack || cmd_ack) {
                    self.vs.viol(Rule::BrgSeq, format!("ACK_PCR_PAN (connector {conn_ack}, command {cmd_ack}) {} with wait_ci {} pending {:?}", if ok { "accepted" } else { "refused" }, self.wait_ci, self.pending));
                }
                if (conn_ack && !self.wait_ci) || (cmd_ack && self.pending.is_none()) {
                    self.vs.viol(Rule::BrgHostSeq, "ACK_PCR_PAN of something that is not waiting for an acknowledge".into());
                }
                if ok {
                    if cmd_ack {
                        self.pending = None;
                    }
                    if conn_ack {
                        self.wait_ci = false;
                    }
                    self.awaiting = (self.enabled & 1 != 0).then_some(c);
                    self.last = code;
                }
            }
            _ => {
                let want_ok = self.pending.is_none();
                if want_ok != ok {
                    self.vs.viol(Rule::BrgSeq, format!("command {code:#04x} {} while {:?} waits for its acknowledge", if ok { "accepted" } else { "refused" }, self.pending));
                }
                if !want_ok {
                    self.vs.viol(Rule::BrgHostSeq, format!("command {code:#04x} sent while {:?} waits for its acknowledge", self.pending));
                }
                if ok {
                    if code == cmd::SET_NOTIFICATION_ENABLE {
                        self.enabled = u16::from_le_bytes([c.data[0], c.data[1]]);
                    }
                    self.pending = Some(code);
                    self.awaiting = (self.enabled & 1 != 0).then_some(c);
                    self.last = code;
                }
            }
        }
    }

    fn command_fields(&mut self, c: &Control) {
        let d = c.data;
        match c.command {
            cmd::PPM_RESET | cmd::CANCEL | cmd::GET_CAPABILITY | cmd::GET_ERROR_STATUS => {
                if d.iter().any(|b| *b != 0) {
                    self.vs.viol(Rule::BrgCommand, format!("command {:#04x}: reserved bits {d:02x?} are not zero", c.command));
                }
            }
            cmd::ACK_CC_CI => {
                if d[0] & 3 == 0 || d[0] & !3 != 0 || d[1..].iter().any(|b| *b != 0) {
                    self.vs.viol(Rule::BrgCommand, format!("ACK_PCR_PAN data {d:02x?}: bit 16 / 17 acknowledge, the rest is reserved"));
                }
            }
            cmd::SET_NOTIFICATION_ENABLE => {
                let v = u16::from_le_bytes([d[0], d[1]]);
                if v & !NOTIF_BITS != 0 || d[2..].iter().any(|b| *b != 0) {
                    self.vs.viol(Rule::BrgCommand, format!("SET_NOTIFICATION_ENABLE with reserved bits set: {d:02x?}"));
                }
                if v & !1 != 0 && v & 1 == 0 {
                    self.vs.viol(Rule::BrgCommand, format!("SET_NOTIFICATION_ENABLE {v:#06x} enables an asynchronous notification without Command Completed"));
                }
            }
            cmd::GET_CONNECTOR_CAPABILITY | cmd::GET_CONNECTOR_STATUS => {
                if d[0] == 0 || d[0] & 0x80 != 0 || d[1..].iter().any(|b| *b != 0) {
                    self.vs.viol(Rule::BrgCommand, format!("command {:#04x}: connector number {} (not zero), reserved bits {d:02x?}", c.command, d[0] & 0x7F));
                }
            }
            cmd::GET_PDOS if d[0] & 0x7F == 0 || d[2] & 3 != 0 || d[2] >> 3 & 3 == 3 || d[3] & 0xE0 != 0 || d[4] != 0 || d[5] != 0 => {
                self.vs.viol(Rule::BrgCommand, format!("GET_PDOS: connector {} (not zero), reserved bits or Source Capabilities Type 3 in {d:02x?}", d[0] & 0x7F));
            }
            _ => {}
        }
    }

    fn notification(&mut self, d: &[u8]) {
        let b = B(d);
        if d.len() < 4 || d.len() > usize::from(NOTIF_MPS) {
            self.vs.viol(Rule::BrgNotify, format!("notification of {} bytes: 4 .. {NOTIF_MPS} expected", d.len()));
            return;
        }
        match b.u8(0) {
            ntf::PPM => {
                if b.u8(1) != 0 || b.u8(2) != 0 || b.u8(3) != 0 {
                    self.vs.viol(Rule::BrgNotify, format!("PPM notification with bParam {:#04x} {:#04x} {:#04x}", b.u8(1), b.u8(2), b.u8(3)));
                }
                self.ppm_notification(d.get(4..).unwrap_or(&[]));
            }
            ntf::PD => {
                let (conn, kind, status) = (b.u8(1), b.u8(2), b.u8(3));
                if !self.conn_ok(conn) || !matches!(kind, ntf::AUTH | ntf::FWU) || !matches!(status, ntf::SUCCESS | ntf::NOT_SUPPORTED | ntf::ERROR) {
                    self.vs.viol(Rule::BrgNotify, format!("PD notification connector {conn} type {kind} status {status:#04x}"));
                }
                if (kind == ntf::AUTH || status != ntf::SUCCESS) && d.len() != 4 {
                    self.vs.viol(Rule::BrgNotify, format!("PD notification of {} bytes: no payload expected", d.len()));
                }
                if self.attrs & capattr::PAM == 0 && kind == ntf::AUTH {
                    self.vs.viol(Rule::BrgPd, "Authentication notification from a Bridge without PAM".into());
                }
                self.pd_success = kind == ntf::AUTH && status == ntf::SUCCESS;
            }
            ntf::BILLBOARD => {
                if d.len() != 4 || b.u8(1) != 0 || b.u8(2) != 0 || b.u8(3) != 0 {
                    self.vs.viol(Rule::BrgNotify, format!("Billboard notification {d:02x?}: parameters and payload shall be empty"));
                }
                if !self.bb_enabled || self.attrs & capattr::BILLBOARD == 0 {
                    self.vs.viol(Rule::BrgPd, "Billboard notification although ENABLE_BB_NOTIFICATION did not enable it".into());
                }
            }
            t => self.vs.viol(Rule::BrgNotify, format!("notification type {t:#04x} is reserved")),
        }
    }

    fn ppm_notification(&mut self, p: &[u8]) {
        let b = B(p);
        if p.len() < 4 {
            self.vs.viol(Rule::BrgNotify, format!("PPM notification payload of {} bytes: the 4 bytes of the CCI are missing", p.len()));
            return;
        }
        let raw = b.u32(0);
        let cci = Cci::unpack(raw);
        if raw & 1 != 0 || raw & 0x01FF_0000 != 0 {
            self.vs.viol(Rule::BrgCci, format!("CCI {raw:#010x}: reserved bits set (bit 0, bits 16 .. 24)"));
        }
        if let Err(e) = cci.consistent() {
            self.vs.viol(Rule::BrgCci, format!("CCI {raw:#010x}: {e}"));
        }
        if cci.data_length > MAX_DATA_LENGTH || p.len() != 4 + usize::from(cci.data_length) {
            self.vs.viol(Rule::BrgCci, format!("CCI Data Length {} (at most {MAX_DATA_LENGTH}) with {} bytes of data", cci.data_length, p.len() - 4));
        }
        if cci.connector_change > self.max_conn() {
            self.vs.viol(Rule::BrgCci, format!("Connector Change Indicator {} above the highest connector {}", cci.connector_change, self.max_conn()));
        }
        let completion = cci.command_completed || cci.reset_completed || cci.cancel_completed || cci.ack_completed;
        if !completion {
            // an asynchronous notification (4.1.2: Data Length 0)
            if cci.connector_change == 0 {
                self.vs.viol(Rule::BrgCci, "a PPM notification that is neither a response nor a connector change".into());
            }
            if cci.data_length != 0 {
                self.vs.viol(Rule::BrgCci, format!("asynchronous notification with Data Length {}", cci.data_length));
            }
            if self.enabled & !1 == 0 {
                self.vs.viol(Rule::BrgEnable, format!("asynchronous notification of connector {} while none is enabled (Notification Enable {:#06x})", cci.connector_change, self.enabled));
            }
            if self.wait_ci {
                self.vs.viol(Rule::BrgSeq, "an asynchronous notification before the previous one was acknowledged".into());
            }
            self.wait_ci = true;
            return;
        }
        let Some(c) = self.awaiting.take() else {
            let rule = if self.enabled & 1 == 0 && !cci.reset_completed { Rule::BrgEnable } else { Rule::BrgSeq };
            self.vs.viol(rule, format!("a response {raw:#010x} to no command (Notification Enable {:#06x})", self.enabled));
            return;
        };
        self.response(&c, &cci, p.get(4..).unwrap_or(&[]));
    }

    /// The response of command `c` against Tables 4-5 .. 4-29.
    fn response(&mut self, ctl: &Control, cci: &Cci, data: &[u8]) {
        let c = ctl.command;
        let bad = |me: &mut BridgeCheck, why: String| me.vs.viol(Rule::BrgResponse, format!("response to command {c:#04x}: {why}"));
        match c {
            cmd::PPM_RESET => {
                if !cci.reset_completed || cci.connector_change != 0 || cci.data_length != 0 {
                    bad(self, format!("{cci:?}: Reset Completed with Connector Change 0 and Data Length 0 expected"));
                }
            }
            cmd::CANCEL => {
                if !cci.cancel_completed || !cci.command_completed || cci.data_length != 0 || cci.error || cci.not_supported {
                    bad(self, format!("{cci:?}: Cancel Completed and Command Completed expected"));
                }
            }
            cmd::ACK_CC_CI => {
                if !cci.ack_completed || cci.data_length != 0 {
                    bad(self, format!("{cci:?}: Acknowledge Command Completed with Data Length 0 expected"));
                }
            }
            _ => {
                if !cci.command_completed || cci.reset_completed || cci.cancel_completed || cci.ack_completed {
                    bad(self, format!("{cci:?}: Command Completed expected"));
                }
                if cci.error != self.error_expected(ctl) {
                    bad(self, format!("Error Indicator {} for {:02x?}", cci.error, ctl.data));
                }
                if cci.error {
                    if cci.data_length != 0 {
                        bad(self, format!("Error Indicator with Data Length {}", cci.data_length));
                    }
                } else if let Some(n) = expected_len(c) {
                    if cci.data_length != n {
                        bad(self, format!("Data Length {} for a successful command, {n} expected", cci.data_length));
                    }
                } else if c == cmd::GET_PDOS && (!cci.data_length.is_multiple_of(4) || cci.data_length == 0) {
                    bad(self, format!("GET_PDOS Data Length {} is not four times the number of PDOs", cci.data_length));
                } else if c == cmd::SET_NOTIFICATION_ENABLE && cci.data_length != 0 {
                    bad(self, format!("SET_NOTIFICATION_ENABLE Data Length {}", cci.data_length));
                }
                if !cci.error {
                    self.data(c, data);
                }
            }
        }
    }

    /// Does the command carry a parameter the PPM must reject (a connector that does not exist, reserved notification bits)?
    fn error_expected(&self, c: &Control) -> bool {
        match c.command {
            cmd::GET_CONNECTOR_CAPABILITY | cmd::GET_CONNECTOR_STATUS | cmd::GET_PDOS => !self.conn_ok(c.data[0] & 0x7F),
            cmd::SET_NOTIFICATION_ENABLE => u16::from_le_bytes([c.data[0], c.data[1]]) & !NOTIF_BITS != 0,
            _ => false,
        }
    }

    fn data(&mut self, c: u8, d: &[u8]) {
        let b = B(d);
        let bad = |me: &mut BridgeCheck, why: String| me.vs.viol(Rule::BrgData, format!("data of command {c:#04x}: {why}"));
        match c {
            cmd::GET_CAPABILITY if d.len() == 16 => {
                let attrs = b.u32(0);
                let n = b.u8(4);
                if attrs & 0xF8 != 0 || attrs & 0x0000_BE00 != 0 || attrs >> 16 != 0 || attrs >> 8 & 0xFF == 0 {
                    bad(self, format!("bmAttributes {attrs:#010x}: reserved bits set or no power source"));
                }
                if n & 0x7F == 0 || n & 0x80 != 0 || u32::from(n) < (self.mask & !1).count_ones() {
                    bad(self, format!("bNumConnectors byte {n:#04x} with {} connectors in bmConnectorMask", (self.mask & !1).count_ones()));
                }
                if b.u8(5) != 0 || b.u8(6) != 0 || b.u8(7) != 0 || b.u8(8) != 0 || b.u8(9) != 0 {
                    bad(self, "bmOptionalFeatures / bNumAltModes / reserved are not zero".into());
                }
                if attrs & 2 == 0 && b.u16(10) != 0 || attrs & 4 == 0 && b.u16(12) != 0 {
                    bad(self, "bcdBCVersion / bcdPDVersion set without the matching bmAttributes bit".into());
                }
            }
            cmd::GET_CONNECTOR_CAPABILITY if d.len() == 2 => {
                if b.u8(1) & 0xC0 != 0 {
                    bad(self, format!("reserved bits of byte 1 set: {:#04x}", b.u8(1)));
                }
            }
            cmd::GET_CONNECTOR_STATUS if d.len() == 9 => {
                let lo = b.u32(0);
                let connected = lo >> 19 & 1 != 0;
                let mode = lo >> 16 & 7;
                if mode > 5 {
                    bad(self, format!("Power Operation Mode {mode} is reserved"));
                }
                if !connected && (mode != 0 || lo >> 20 != 0 && lo >> 20 & 1 != 0 || lo >> 21 & 0xFF != 0 || lo >> 29 != 0 || b.u32(4) != 0) {
                    bad(self, format!("status {lo:#010x} with no device attached carries mode / direction / partner / RDO fields"));
                }
                if lo & 0x0000_0003 != 0 || lo & 0x0000_0013 != 0 && false || lo >> 13 & 1 != 0 || lo >> 8 & 7 != 0 {
                    bad(self, format!("Connector Status Change {:#06x} has reserved bits set", lo & 0xFFFF));
                }
                if b.u8(8) & 0xC3 != 0 || b.u8(8) >> 2 & 0xC != 0 {
                    bad(self, format!("byte 8 {:#04x}: reserved bits or reserved limited-reason bits set", b.u8(8)));
                }
            }
            cmd::GET_PDOS if d.len().is_multiple_of(4) => {
                for k in 0..d.len() / 4 {
                    if let Err(e) = usbpd::msg::Pdo::from_u32(b.u32(4 * k)).valid() {
                        bad(self, format!("PDO {k}: {e}"));
                    }
                }
            }
            cmd::GET_ERROR_STATUS if d.len() == 16 && b.u16(0) >> 13 != 0 => {
                bad(self, format!("Error Information {:#06x} has reserved bits set", b.u16(0)));
            }
            _ => {}
        }
    }
}

impl ClassCheck for BridgeCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Ctl { s, out, res } => {
                let before = self.pd_success;
                self.ctl(s, out, res.is_ok());
                if s.b_request == req::GET_PD_DATA && s.bm_request_type == 0xA1 && s.w_index as u8 == self.ifnum {
                    if let Ok(d) = res {
                        if before && d.is_empty() {
                            self.vs.viol(Rule::BrgPd, "GET_PD_DATA after a Success notification returned no data".into());
                        }
                    }
                }
            }
            Ev::IntIn { ep, res: Ok(d) } if *ep & 0xF == self.ep & 0xF => {
                self.n_polls_nak = 0;
                self.notification(d);
            }
            Ev::IntIn { ep, res: Err(XErr::Nak) } if *ep & 0xF == self.ep & 0xF => {
                self.n_polls_nak = self.n_polls_nak.saturating_add(1);
            }
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {
        if let Some(c) = self.awaiting.map(|c| c.command) {
            self.vs.viol(Rule::BrgResponse, format!("command {c:#04x} was accepted with Command Completed enabled and no response notification followed"));
        }
    }
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the host driver
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct BridgeRun {
    pub seed: u64,
    /// Host defect: 1 a command with a reserved bit set (BRG-5), 2 wValue 1 in SEND_PPM_COMMAND (BRG-4), 3 a connector that does not
    /// exist (BRG-5), 4 SET_NOTIFICATION_ENABLE with an asynchronous bit but without Command Completed (BRG-5), 5 a second command
    /// before the acknowledge (BRG-13), 6 CANCEL after the acknowledge (BRG-13).
    pub hfault: u32,
    /// A stimulus run: probe the device's request errors (a command while one waits, CANCEL with nothing to cancel).
    pub probe: bool,
}

struct Drv<'a, P: Pipe> {
    p: &'a mut P,
    ifnum: u16,
    ep: u8,
    /// wValue of SEND_PPM_COMMAND (0; the host defect 2 sends 1).
    value: u16,
    /// Connectors of asynchronous notifications that arrived between a command and its response.
    asyncs: Vec<u8>,
}

const POLLS: u32 = 16;

impl<P: Pipe> Drv<'_, P> {
    async fn send(&mut self, c: Control) -> R<Vec<u8>> {
        let v = c.pack().to_le_bytes();
        self.p.control(class_if_out(req::SEND_PPM_COMMAND, self.value, self.ifnum, 8), &v).await
    }

    /// Poll the notification endpoint; `Ok(None)` when nothing arrived within the bound.
    async fn poll(&mut self) -> R<Option<Vec<u8>>> {
        self.poll_n(POLLS).await
    }

    async fn poll_n(&mut self, n: u32) -> R<Option<Vec<u8>>> {
        for _ in 0..n {
            match self.p.int_in(self.ep).await {
                Ok(d) => return Ok(Some(d)),
                Err(XErr::Nak) => self.p.wait(1_000_000_000).await,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// One command and its response: the CCI and the data.
    async fn cmd(&mut self, c: Control) -> Result<(Cci, Vec<u8>), String> {
        self.send(c).await.map_err(|e| format!("SEND_PPM_COMMAND {:#04x}: {e:?}", c.command))?;
        // an asynchronous notification can come first: it is noted and acknowledged by the caller
        for _ in 0..4 {
            let n = self.poll().await.map_err(|e| format!("notification: {e:?}"))?.ok_or(format!("no response to command {:#04x}", c.command))?;
            let (cci, data) = parse_ppm(&n)?;
            if cci.command_completed || cci.reset_completed || cci.cancel_completed || cci.ack_completed {
                return Ok((cci, data));
            }
            self.asyncs.push(cci.connector_change);
        }
        Err(format!("four asynchronous notifications and no response to command {:#04x}", c.command))
    }

    /// The next notification that is not an asynchronous PPM notification (those are noted).
    async fn poll_other(&mut self) -> Result<Option<Vec<u8>>, String> {
        for _ in 0..4 {
            let Some(n) = self.poll().await.map_err(|e| format!("poll: {e:?}"))? else { return Ok(None) };
            if B(&n).u8(0) == ntf::PPM {
                if let Ok((cci, _)) = parse_ppm(&n) {
                    if !(cci.command_completed || cci.reset_completed || cci.cancel_completed || cci.ack_completed) {
                        self.asyncs.push(cci.connector_change);
                        continue;
                    }
                }
            }
            return Ok(Some(n));
        }
        Ok(None)
    }

    /// Acknowledge the asynchronous notifications noted so far (the connector change acknowledge); returns how many.
    async fn drain_asyncs(&mut self) -> Result<u32, String> {
        let mut n = 0;
        while let Some(c) = self.asyncs.pop() {
            let (cci, st) = self.cmd(conn_cmd(cmd::GET_CONNECTOR_STATUS, c)).await?;
            if cci.error || st.len() != 9 {
                return Err(format!("the status of connector {c} after its notification: {cci:?}"));
            }
            self.ack(true, true).await?;
            n += 1;
        }
        Ok(n)
    }

    async fn ack(&mut self, conn: bool, cmd_done: bool) -> Result<Cci, String> {
        let c = Control { command: cmd::ACK_CC_CI, data_length: 0, data: [u8::from(conn) | (u8::from(cmd_done) << 1), 0, 0, 0, 0, 0] };
        let (cci, _) = self.cmd(c).await?;
        Ok(cci)
    }
}

fn parse_ppm(n: &[u8]) -> Result<(Cci, Vec<u8>), String> {
    let b = B(n);
    if n.len() < 8 || b.u8(0) != ntf::PPM {
        return Err(format!("not a PPM notification: {n:02x?}"));
    }
    let cci = Cci::unpack(b.u32(4));
    let dl = usize::from(cci.data_length);
    if n.len() != 8 + dl {
        return Err(format!("PPM notification of {} bytes for Data Length {dl}", n.len()));
    }
    Ok((cci, n.get(8..).unwrap_or(&[]).to_vec()))
}

fn conn_cmd(code: u8, conn: u8) -> Control {
    Control { command: code, data_length: 0, data: [conn, 0, 0, 0, 0, 0] }
}

/// The session: PPM_RESET, silence while notifications are off, SET_NOTIFICATION_ENABLE, GET_CAPABILITY, every connector of the mask
/// (capability, status, PDOs), a failing command and GET_ERROR_STATUS, CANCEL, an asynchronous connect event, PAM and Billboard.
pub async fn bridge_session<P: Pipe>(p: &mut P, o: &BridgeRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let f = bridge_ifaces(&cfg).into_iter().next().ok_or("no Bridge interface")?;
    let (mask, attrs) = bridge_caps(f).ok_or("no Bridge Capability descriptor")?;
    let ep = f.eps.first().map_or(1, |e| e.number());
    let mut rng = Prng::new(o.seed.wrapping_mul(7).wrapping_add(3));
    let mut d = Drv { p, ifnum: u16::from(f.num), ep, value: u16::from(o.hfault == 2), asyncs: Vec::new() };
    let mut n_cmds = 0u32;
    // reset
    let (cci, _) = d.cmd(Control { command: cmd::PPM_RESET, ..Default::default() }).await?;
    if !cci.reset_completed {
        return Err(format!("PPM_RESET answered {cci:?}"));
    }
    n_cmds += 1;
    // the PPM processes commands but stays silent until Command Completed is enabled (5.2)
    d.send(Control { command: cmd::GET_CAPABILITY, ..Default::default() }).await.map_err(|e| format!("GET_CAPABILITY: {e:?}"))?;
    if d.poll().await.map_err(|e| format!("poll: {e:?}"))?.is_some() {
        return Err("a response although Command Completed was not enabled".into());
    }
    n_cmds += 1;
    let ack = Control { command: cmd::ACK_CC_CI, data: [2, 0, 0, 0, 0, 0], ..Default::default() };
    d.send(ack).await.map_err(|e| format!("ACK: {e:?}"))?;
    let en = if o.hfault == 4 { change::CONNECT } else { 1 | change::CONNECT | change::POWER_OPERATION_MODE };
    let mut set = Control { command: cmd::SET_NOTIFICATION_ENABLE, data: [en as u8, (en >> 8) as u8, 0, 0, 0, 0], ..Default::default() };
    if o.hfault == 1 {
        set.data[5] = 0x40;
    }
    let (cci, _) = d.cmd(set).await?;
    if !cci.command_completed || cci.error {
        return Err(format!("SET_NOTIFICATION_ENABLE answered {cci:?}"));
    }
    d.ack(false, true).await?;
    let (cci, cap) = d.cmd(Control { command: cmd::GET_CAPABILITY, ..Default::default() }).await?;
    if cci.error || cap.len() != 16 {
        return Err(format!("GET_CAPABILITY answered {cci:?} with {} bytes", cap.len()));
    }
    let n_conn = B(&cap).u8(4) & 0x7F;
    n_cmds += 3;
    d.ack(false, true).await?;
    let mut shown = 0u32;
    for c in 1..16u8 {
        if mask >> c & 1 == 0 {
            continue;
        }
        let (cci, cc) = d.cmd(conn_cmd(cmd::GET_CONNECTOR_CAPABILITY, c)).await?;
        if cci.error || cc.len() != 2 {
            return Err(format!("GET_CONNECTOR_CAPABILITY {c}: {cci:?}"));
        }
        d.ack(false, true).await?;
        let (cci, st) = d.cmd(conn_cmd(cmd::GET_CONNECTOR_STATUS, c)).await?;
        if cci.error || st.len() != 9 {
            return Err(format!("GET_CONNECTOR_STATUS {c}: {cci:?}"));
        }
        d.ack(false, true).await?;
        n_cmds += 4;
        if B(&st).u32(0) >> 19 & 1 != 0 {
            let n = 1 + (rng.below(2) as u8);
            // source PDOs of the connector (Partner PDO 0, source 1, type 2: maximum supported)
            let pdos = Control { command: cmd::GET_PDOS, data_length: 0, data: [c, 0, 0x04 | (2 << 3) | (((n - 1) & 7) << 5), (n - 1) >> 3, 0, 0] };
            let (cci, pd) = d.cmd(pdos).await?;
            if cci.error {
                return Err(format!("GET_PDOS {c}: {cci:?}"));
            }
            shown += (pd.len() / 4) as u32;
            d.ack(false, true).await?;
            n_cmds += 2;
        }
    }
    // a command that fails (a connector that does not exist; connector 0 is a host defect), and GET_ERROR_STATUS
    if o.hfault == 3 || o.probe {
        let bad_conn = if o.hfault == 3 { 0 } else { 9 };
        let (cci, _) = d.cmd(conn_cmd(cmd::GET_CONNECTOR_STATUS, bad_conn)).await?;
        if !cci.error {
            return Err("GET_CONNECTOR_STATUS of a connector that does not exist did not fail".into());
        }
        d.ack(false, true).await?;
        let (cci, es) = d.cmd(Control { command: cmd::GET_ERROR_STATUS, ..Default::default() }).await?;
        if cci.error || es.len() != 16 {
            return Err(format!("GET_ERROR_STATUS answered {cci:?}"));
        }
        d.ack(false, true).await?;
        n_cmds += 4;
    }
    // CANCEL: a command, then CANCEL before its acknowledge: the response is dropped
    d.send(Control { command: cmd::GET_CAPABILITY, ..Default::default() }).await.map_err(|e| format!("GET_CAPABILITY: {e:?}"))?;
    if o.hfault == 5 {
        // host defect: a second command before the acknowledge (the device answers with a request error)
        let _ = d.send(Control { command: cmd::GET_ERROR_STATUS, ..Default::default() }).await;
    }
    let (cci, _) = d.cmd(Control { command: cmd::CANCEL, ..Default::default() }).await?;
    if !cci.cancel_completed {
        return Err(format!("CANCEL answered {cci:?}"));
    }
    n_cmds += 2;
    if o.hfault == 6 {
        // CANCEL when nothing is pending
        let _ = d.send(Control { command: cmd::CANCEL, ..Default::default() }).await;
        while d.poll().await.map_err(|e| format!("poll: {e:?}"))?.is_some() {}
    }
    if o.probe {
        // a command while another waits (request error), CANCEL with nothing to cancel (request error)
        d.send(Control { command: cmd::GET_CAPABILITY, ..Default::default() }).await.map_err(|e| format!("{e:?}"))?;
        let r = d.send(Control { command: cmd::GET_ERROR_STATUS, ..Default::default() }).await;
        if r.is_ok() {
            return Err("a second command was accepted while the first waits for its acknowledge".into());
        }
        while d.poll().await.map_err(|e| format!("poll: {e:?}"))?.is_some() {}
        d.send(ack).await.map_err(|e| format!("ACK: {e:?}"))?;
        while d.poll().await.map_err(|e| format!("poll: {e:?}"))?.is_some() {}
        if d.send(Control { command: cmd::CANCEL, ..Default::default() }).await.is_ok() {
            return Err("CANCEL with nothing to cancel was accepted".into());
        }
    }
    // the asynchronous connect event (the device raises it 200 ms after reset)
    let mut events = d.drain_asyncs().await?;
    if events == 0 {
        if let Some(n) = d.poll_n(400).await.map_err(|e| format!("poll: {e:?}"))? {
            let (cci, _) = parse_ppm(&n)?;
            if cci.connector_change == 0 || cci.command_completed {
                return Err(format!("expected a connector change notification, got {cci:?}"));
            }
            d.asyncs.push(cci.connector_change);
            events = d.drain_asyncs().await?;
        }
    }
    n_cmds += 2 * events;
    // PAM: send an authentication message, the notification, get it back
    let mut pam = 0;
    if attrs & capattr::PAM != 0 {
        let msg: Vec<u8> = (0..(8 + rng.below(8) as usize)).map(|_| rng.next_u64() as u8).collect();
        let c = (mask & !1).trailing_zeros().min(15) as u16;
        d.p.control(class_if_out(req::SEND_PD_DATA, u16::from(ntf::AUTH), (c << 8) | d.ifnum, msg.len() as u16), &msg).await.map_err(|e| format!("SEND_PD_DATA: {e:?}"))?;
        let n = d.poll_other().await?.ok_or("no PD notification")?;
        if B(&n).u8(0) != ntf::PD || B(&n).u8(3) != ntf::SUCCESS {
            return Err(format!("PD notification {n:02x?}"));
        }
        let back = d.p.control(class_if_in(req::GET_PD_DATA, u16::from(ntf::AUTH), (c << 8) | d.ifnum, 64), &[]).await.map_err(|e| format!("GET_PD_DATA: {e:?}"))?;
        let want: Vec<u8> = msg.iter().map(|b| !b).collect();
        if back != want && !back.is_empty() {
            return Err(format!("GET_PD_DATA returned {back:02x?}, {want:02x?} expected"));
        }
        pam = 1;
    }
    // Billboard notifications on
    let mut bb = 0;
    if attrs & capattr::BILLBOARD != 0 {
        d.p.control(class_if_out(req::ENABLE_BB_NOTIFICATION, 1, d.ifnum, 0), &[]).await.map_err(|e| format!("ENABLE_BB_NOTIFICATION: {e:?}"))?;
        let n = d.poll_other().await?.ok_or("no Billboard notification")?;
        if B(&n).u8(0) != ntf::BILLBOARD {
            return Err(format!("Billboard notification {n:02x?}"));
        }
        d.p.control(class_if_out(req::ENABLE_BB_NOTIFICATION, 0, d.ifnum, 0), &[]).await.map_err(|e| format!("ENABLE_BB_NOTIFICATION: {e:?}"))?;
        bb = 1;
    }
    Ok(format!("bridge commands={n_cmds} connectors={n_conn} pdos={shown} events={events} pam={pam} billboard={bb}"))
}
