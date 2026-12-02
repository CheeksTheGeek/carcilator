// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB Type-C Bridge Class (USB Type-C Bridge Class Specification 1.1, "Bridge"): the part of it that defines digital behaviour of a PPM carried over USB: the descriptors
//! (3.1), the class-specific request that carries a PPM command (3.2.1.1), the PPM notification on the Interrupt IN endpoint (3.2.1.2) and the reception rules of the PPM (5.2).
//! [`Bridge`] is the golden model (it wraps the UCSI PPM of [`crate::ucsi`]), [`BridgeChecker`] judges a recorded exchange (rules `UPD-X7 .. X13`). There is no CC pin: the Bridge
//! is a USB device, the events are the USB transfers a PDUSB Host sees (the control transfers, the interrupt transfers, the stalls). Not modelled: the PAM, PFUM and Billboard
//! functions (3.2.2 .. 3.2.4, 5.3 .. 5.5), suspend and resume (5.8).

use crate::cc::{MS, Ps};
use crate::mutation::limu;
use crate::rules::Rule;
use crate::ucsi::{self, Cci, Control, cmd};
use periph::rules::Violation;

pub mod code {
    /// bRequest of the Send PPM Command Request (Appendix A).
    pub const SEND_PPM_COMMAND: u8 = 0x01;
    /// bNotificationType of a PPM Notification (Appendix A).
    pub const PPM_NOTIFICATION: u8 = 0x01;
    /// bDescriptorType of the Bridge Capability descriptor (Appendix A).
    pub const BRIDGE_CAPABILITY: u8 = 0x21;
    pub const ENDPOINT: u8 = 0x05;
    /// bmRequestType of a class request to an interface, host to device (00100001B).
    pub const CLASS_INTERFACE_OUT: u8 = 0x21;
}

/// The Bridge Capability descriptor (Table 3-1).
pub fn capability_descriptor(connector_mask: u16, attributes: u8) -> Vec<u8> {
    let m = connector_mask.to_le_bytes();
    vec![7, code::BRIDGE_CAPABILITY, 0x00, 0x01, m[0], m[1], attributes]
}

/// The Notification endpoint descriptor (Table 3-2): Interrupt, 64 bytes, bInterval 4 (the table counts 9 bytes: two reserved bytes follow bInterval).
pub fn notification_endpoint(addr: u8) -> Vec<u8> {
    vec![9, code::ENDPOINT, addr, 0x03, 0x40, 0x00, 0x04, 0x00, 0x00]
}

/// A PPM Notification (Table 3-5): the CCI and the data of the response.
pub fn ppm_notification(cci: u32, data: &[u8]) -> Vec<u8> {
    let mut v = vec![code::PPM_NOTIFICATION, 0, 0, 0];
    v.extend_from_slice(&cci.to_le_bytes());
    v.extend_from_slice(data);
    v
}

/// The setup packet of a Send PPM Command Request (Table 3-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub bm_request_type: u8,
    pub b_request: u8,
    pub w_value: u16,
    pub w_index: u16,
    pub w_length: u16,
}

pub fn send_ppm_command_setup(iface: u8, data: &[u8]) -> Setup {
    Setup { bm_request_type: code::CLASS_INTERFACE_OUT, b_request: code::SEND_PPM_COMMAND, w_value: 0, w_index: u16::from(iface), w_length: data.len() as u16 }
}

/// A USB transfer of the exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BEv {
    /// The Bridge Capability descriptor as returned in the configuration descriptor.
    Capability { t: Ps, bytes: Vec<u8> },
    /// The descriptor of the Notification endpoint.
    Endpoint { t: Ps, bytes: Vec<u8> },
    /// A class request of the host: the setup packet and its data.
    Request { t: Ps, setup: Setup, data: Vec<u8> },
    /// The Bridge stalled the request just made (a Request Error).
    Stall { t: Ps },
    /// The Bridge completed the request just made.
    Done { t: Ps },
    /// A notification on the Interrupt IN endpoint.
    Notification { t: Ps, bytes: Vec<u8> },
}

impl BEv {
    pub fn t(&self) -> Ps {
        match *self {
            BEv::Capability { t, .. } | BEv::Endpoint { t, .. } | BEv::Request { t, .. } | BEv::Stall { t } | BEv::Done { t } | BEv::Notification { t, .. } => t,
        }
    }
}

/// The golden Bridge: a PPM that executes a command in `exec` and answers it with a notification when the Command Completed notification is enabled.
pub struct Bridge {
    pub ppm: ucsi::Ppm,
    /// The command being processed and when it completes.
    busy: Option<(Control, Ps)>,
    last_cmd: u8,
    exec: Ps,
    pub events: Vec<BEv>,
}

impl Default for Bridge {
    fn default() -> Self {
        Bridge::new()
    }
}

impl Bridge {
    pub fn new() -> Bridge {
        let mut b = Bridge { ppm: ucsi::Ppm::default(), busy: None, last_cmd: 0, exec: 5 * MS, events: vec![] };
        b.events.push(BEv::Capability { t: 0, bytes: capability_descriptor(0x0002, 0x01) });
        b.events.push(BEv::Endpoint { t: 0, bytes: notification_endpoint(0x81) });
        b
    }

    fn cc_enabled(&self) -> bool {
        self.ppm.notifications & 1 != 0
    }

    /// The host sends a PPM command.
    pub fn send(&mut self, t: Ps, data: &[u8]) {
        let setup = send_ppm_command_setup(0, data);
        self.request(t, setup, data);
    }

    pub fn request(&mut self, t: Ps, setup: Setup, data: &[u8]) {
        self.poll(t);
        self.events.push(BEv::Request { t, setup, data: data.to_vec() });
        let mut b = [0u8; 8];
        for (i, x) in data.iter().take(8).enumerate() {
            b[i] = *x;
        }
        let c = Control { command: b[0], data_length: b[1], data: [b[2], b[3], b[4], b[5], b[6], b[7]] };
        match c.command {
            cmd::PPM_RESET => {
                // 5.2.3: disable the notifications, reset, set the Reset Completed Indicator, send the response
                self.busy = None;
                let (cci, d) = self.ppm.execute(&c);
                self.last_cmd = c.command;
                self.events.push(BEv::Done { t });
                self.events.push(BEv::Notification { t: t + MS, bytes: ppm_notification(cci.pack(), &d) });
            }
            cmd::CANCEL => {
                // 5.2.2
                if matches!(self.last_cmd, cmd::ACK_CC_CI | cmd::PPM_RESET | cmd::CANCEL) {
                    self.events.push(BEv::Stall { t });
                    return;
                }
                self.busy = None;
                self.last_cmd = c.command;
                let (cci, d) = self.ppm.execute(&c);
                self.events.push(BEv::Done { t });
                if self.cc_enabled() {
                    self.events.push(BEv::Notification { t: t + MS, bytes: ppm_notification(Cci { cancel_completed: true, ..cci }.pack(), &d) });
                }
            }
            _ => {
                // 5.2.1: a different command is being processed: Request Error, nothing else
                if self.busy.is_some() {
                    self.events.push(BEv::Stall { t });
                    return;
                }
                self.last_cmd = c.command;
                self.busy = Some((c, t + self.exec));
                self.events.push(BEv::Done { t });
            }
        }
    }

    /// Complete the commands that finished by `t`.
    pub fn poll(&mut self, t: Ps) {
        if let Some((c, at)) = self.busy {
            if t >= at {
                self.busy = None;
                let (cci, d) = self.ppm.execute(&c);
                if self.cc_enabled() || c.command == cmd::SET_NOTIFICATION_ENABLE && self.cc_enabled() {
                    self.events.push(BEv::Notification { t: at, bytes: ppm_notification(cci.pack(), &d) });
                }
            }
        }
    }
}

/// The rule checker of a Bridge exchange.
pub struct BridgeChecker {
    pub viol: Vec<Violation<Rule>>,
    /// The command being processed (code): between its accepted request and its response.
    proc_: Option<u8>,
    /// The request just made: command code, a different command was being processed, the data of a SET_NOTIFICATION_ENABLE enabled Command Completed.
    last_req: Option<(u8, bool, bool)>,
    /// The last accepted command was an ACK_CC_CI, a PPM_RESET or a CANCEL.
    last_was_cancel_or_reset: bool,
    notif_cc: bool,
    cancelled: bool,
    reset_due: Option<Ps>,
}

impl Default for BridgeChecker {
    fn default() -> Self {
        BridgeChecker::new()
    }
}

impl BridgeChecker {
    pub fn new() -> BridgeChecker {
        BridgeChecker { viol: vec![], proc_: None, last_req: None, last_was_cancel_or_reset: false, notif_cc: false, cancelled: false, reset_due: None }
    }

    fn flag(&mut self, rule: Rule, t: Ps, msg: impl Into<String>) {
        if crate::mutation::off(rule.id()) {
            return;
        }
        self.viol.push(Violation { rule, t, msg: msg.into() });
    }

    pub fn rules(&self) -> std::collections::BTreeSet<Rule> {
        self.viol.iter().map(|v| v.rule).collect()
    }

    pub fn run(&mut self, evs: &[BEv], t_end: Ps) {
        for e in evs {
            self.event(e);
        }
        self.finish(t_end);
    }

    pub fn finish(&mut self, t_end: Ps) {
        if let Some(d) = self.reset_due {
            if t_end > d {
                self.flag(Rule::BridgeReset, d, "no PPM Command Response to PPM_RESET");
                self.reset_due = None;
            }
        }
    }

    pub fn event(&mut self, e: &BEv) {
        self.finish(e.t());
        match e {
            BEv::Capability { t, bytes } => {
                let ok = bytes.len() == 7
                    && bytes[0] == 7
                    && bytes[1] == code::BRIDGE_CAPABILITY
                    && u16::from_le_bytes([bytes[2], bytes[3]]) == limu("bcdBridgeVersion", 0x0100) as u16
                    && bytes[4] & 1 == 0
                    && bytes[6] & 0xf0 == 0;
                if !ok {
                    self.flag(Rule::BridgeCapability, *t, format!("Bridge Capability descriptor {bytes:02x?}"));
                }
            }
            BEv::Endpoint { t, bytes } => {
                let ok = bytes.len() == 9
                    && bytes[0] as usize == limu("bEndpointLength", 9) as usize
                    && bytes[1] == code::ENDPOINT
                    && bytes[3] == 0x03
                    && u16::from_le_bytes([bytes[4], bytes[5]]) == limu("wMaxPacketSize", 0x40) as u16
                    && bytes[6] == limu("bInterval", 4) as u8;
                if !ok {
                    self.flag(Rule::BridgeEndpoint, *t, format!("Notification endpoint descriptor {bytes:02x?}"));
                }
            }
            BEv::Request { t, setup, data } => {
                let ok = setup.bm_request_type == code::CLASS_INTERFACE_OUT && setup.b_request == code::SEND_PPM_COMMAND && setup.w_value == 0 && setup.w_index >> 8 == 0 && usize::from(setup.w_length) == data.len();
                if !ok {
                    self.flag(Rule::BridgeRequest, *t, format!("Send PPM Command Request {setup:?} with {} data bytes", data.len()));
                }
                let c = data.first().copied().unwrap_or(0);
                let different = self.proc_.is_some() && c != cmd::CANCEL && c != cmd::PPM_RESET;
                let enables = c == cmd::SET_NOTIFICATION_ENABLE && data.get(2).is_some_and(|b| b & 1 != 0);
                self.last_req = Some((c, different, enables));
            }
            BEv::Stall { t } => {
                let Some((c, different, _)) = self.last_req.take() else { return };
                if c == cmd::CANCEL {
                    if !self.last_was_cancel_or_reset {
                        self.flag(Rule::BridgeCancel, *t, "CANCEL stalled although the last command was not ACK_CC_CI, PPM_RESET or CANCEL");
                    }
                } else if !different {
                    self.flag(Rule::BridgeBusy, *t, format!("command {c:#04x} stalled without a different command being processed"));
                }
            }
            BEv::Done { t } => {
                let Some((c, different, enables)) = self.last_req.take() else { return };
                if different {
                    self.flag(Rule::BridgeBusy, *t, format!("command {c:#04x} accepted while a different command is being processed"));
                    return;
                }
                match c {
                    cmd::CANCEL => {
                        if self.last_was_cancel_or_reset {
                            self.flag(Rule::BridgeCancel, *t, "CANCEL accepted after ACK_CC_CI, PPM_RESET or CANCEL");
                        }
                        self.proc_ = None;
                        self.cancelled = true;
                        self.last_was_cancel_or_reset = true;
                    }
                    cmd::PPM_RESET => {
                        self.proc_ = None;
                        self.notif_cc = false;
                        self.last_was_cancel_or_reset = true;
                        self.reset_due = Some(*t + limu("tResetResponse_ms", 10) * MS);
                    }
                    _ => {
                        self.proc_ = Some(c);
                        self.cancelled = false;
                        self.last_was_cancel_or_reset = c == cmd::ACK_CC_CI;
                        if c == cmd::SET_NOTIFICATION_ENABLE {
                            self.notif_cc = enables;
                        }
                    }
                }
            }
            BEv::Notification { t, bytes } => {
                let ok = bytes.len() >= 8 && bytes.len() <= 64 && bytes[0] == code::PPM_NOTIFICATION && bytes[1..4] == [0, 0, 0];
                if !ok {
                    self.flag(Rule::BridgeNotification, *t, format!("PPM Notification {bytes:02x?}"));
                    self.proc_ = None;
                    return;
                }
                let cci = Cci::unpack(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]));
                if cci.reset_completed {
                    if self.reset_due.take().is_none() {
                        self.flag(Rule::BridgeReset, *t, "Reset Completed without a PPM_RESET");
                    }
                    self.notif_cc = false;
                    return;
                }
                if (cci.command_completed || cci.cancel_completed) && !self.notif_cc {
                    self.flag(Rule::BridgeReset, *t, "a notification while the Command Completed notification is not enabled (disabled by PPM_RESET, or never enabled)");
                    return;
                }
                if cci.cancel_completed {
                    if !self.cancelled {
                        self.flag(Rule::BridgeCancel, *t, "Cancel Completed without a CANCEL");
                    }
                    self.cancelled = false;
                } else if cci.command_completed {
                    if self.cancelled {
                        self.flag(Rule::BridgeCancel, *t, "a command response for a command that was cancelled");
                    }
                    if self.proc_.take().is_none() && !self.cancelled {
                        self.flag(Rule::BridgeNotification, *t, "a command response without a command");
                    }
                }
            }
        }
    }
}
