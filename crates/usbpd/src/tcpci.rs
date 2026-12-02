// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A USB Type-C Port Controller (USB Type-C Port Controller Interface Specification Revision 2.0 Version 1.3, "TCPCI"): the register file behind an I2C target
//! (`periph::i2c::Behavior`), the CC terminations and status, the BMC transmitter and receiver with the automatic GoodCRC and retries, the receive and transmit buffers and the
//! ALERT interrupt. An RTL TCPM talks to it over I2C; the CC side talks to a port partner. The model also judges the TCPM's use of the interface (rules `UPD-T*`).

use crate::bmc::{self, Sop};
use crate::cc::{Line, MS, PinDrive, Ps, RpLevel, Sense, Snk, Src, Term, US};
use crate::msg::{Hdr, Msg, ctl};
use crate::mutation::{limu, off};
use crate::rules::Rule;
use periph::i2c::target::Behavior;
use periph::rules::Violation;

pub mod reg {
    pub const VENDOR_ID: u8 = 0x00;
    pub const PRODUCT_ID: u8 = 0x02;
    pub const DEVICE_ID: u8 = 0x04;
    pub const USBTYPEC_REV: u8 = 0x06;
    pub const PD_INT_REV: u8 = 0x08;
    pub const ALERT: u8 = 0x10;
    pub const ALERT_MASK: u8 = 0x12;
    pub const POWER_STATUS_MASK: u8 = 0x14;
    pub const FAULT_STATUS_MASK: u8 = 0x15;
    pub const EXTENDED_STATUS_MASK: u8 = 0x16;
    pub const ALERT_EXTENDED_MASK: u8 = 0x17;
    pub const CONFIG_STANDARD_OUTPUT: u8 = 0x18;
    pub const TCPC_CONTROL: u8 = 0x19;
    pub const ROLE_CONTROL: u8 = 0x1A;
    pub const FAULT_CONTROL: u8 = 0x1B;
    pub const POWER_CONTROL: u8 = 0x1C;
    pub const CC_STATUS: u8 = 0x1D;
    pub const POWER_STATUS: u8 = 0x1E;
    pub const FAULT_STATUS: u8 = 0x1F;
    pub const EXTENDED_STATUS: u8 = 0x20;
    pub const ALERT_EXTENDED: u8 = 0x21;
    pub const COMMAND: u8 = 0x23;
    pub const DEVICE_CAP_1: u8 = 0x24;
    pub const DEVICE_CAP_2: u8 = 0x26;
    pub const STD_INPUT_CAP: u8 = 0x28;
    pub const STD_OUTPUT_CAP: u8 = 0x29;
    pub const CONFIG_EXTENDED1: u8 = 0x2A;
    pub const MESSAGE_HEADER_INFO: u8 = 0x2E;
    pub const RECEIVE_DETECT: u8 = 0x2F;
    pub const RX_BUFFER: u8 = 0x30;
    pub const TRANSMIT: u8 = 0x50;
    pub const TX_BUFFER: u8 = 0x51;
    pub const VBUS_NONDEFAULT_TARGET: u8 = 0x7A;
}

pub mod alert {
    pub const CC_STATUS: u16 = 1 << 0;
    pub const POWER_STATUS: u16 = 1 << 1;
    pub const RX_SOP: u16 = 1 << 2;
    pub const RX_HARD_RESET: u16 = 1 << 3;
    pub const TX_FAILED: u16 = 1 << 4;
    pub const TX_DISCARDED: u16 = 1 << 5;
    pub const TX_SUCCESS: u16 = 1 << 6;
    pub const RX_OVERFLOW: u16 = 1 << 10;
}

pub mod cmd {
    pub const WAKE_I2C: u8 = 0x11;
    pub const DISABLE_VBUS_DETECT: u8 = 0x22;
    pub const ENABLE_VBUS_DETECT: u8 = 0x33;
    pub const DISABLE_SINK_VBUS: u8 = 0x44;
    pub const SINK_VBUS: u8 = 0x55;
    pub const DISABLE_SOURCE_VBUS: u8 = 0x66;
    pub const SOURCE_VBUS_DEFAULT: u8 = 0x77;
    pub const SOURCE_VBUS_NONDEFAULT: u8 = 0x88;
    pub const LOOK4CONNECTION: u8 = 0x99;
    pub const RX_ONE_MORE: u8 = 0xAA;
    pub const SEND_FR_SWAP: u8 = 0xCC;
    pub const RESET_TRANSMIT_BUFFER: u8 = 0xDD;
    pub const RESET_RECEIVE_BUFFER: u8 = 0xEE;
}

/// The register addresses of Table 4-1 that a TCPM may access (the start address of every register, `(address, length, writable)`).
pub const REGISTERS: &[(u8, u8, bool)] = &[
    (0x00, 2, false),
    (0x02, 2, false),
    (0x04, 2, false),
    (0x06, 2, false),
    (0x08, 2, false),
    (0x10, 2, true),
    (0x12, 2, true),
    (0x14, 1, true),
    (0x15, 1, true),
    (0x16, 1, true),
    (0x17, 1, true),
    (0x18, 1, true),
    (0x19, 1, true),
    (0x1A, 1, true),
    (0x1B, 1, true),
    (0x1C, 1, true),
    (0x1D, 1, false),
    (0x1E, 1, false),
    (0x1F, 1, true),
    (0x20, 1, false),
    (0x21, 1, true),
    (0x23, 1, true),
    (0x24, 2, false),
    (0x26, 2, false),
    (0x28, 1, false),
    (0x29, 1, false),
    (0x2A, 1, true),
    (0x2E, 1, true),
    (0x2F, 1, true),
    (0x30, 1, false),
    (0x50, 1, true),
    (0x51, 1, true),
    (0x7A, 2, true),
];

/// The size of the TRANSMIT_BUFFER when DEVICE_CAPABILITIES_2.LongMessage is 0 (TCPCI 4.4.16).
pub const TX_BUF_MAX: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TxPhase {
    Idle,
    /// Waiting for the bus to be idle.
    Start,
    Sending,
    /// Waiting for the GoodCRC until the time.
    WaitCrc(Ps),
}

struct TxJob {
    sop: Sop,
    payload: Vec<u8>,
    retries_left: u8,
}

pub struct Tcpc {
    regs: [u8; 256],
    ptr: u8,
    first_write: bool,
    // I2C transfer state
    write_buf: Vec<u8>,
    rx_pos: usize,
    // the CC / power side
    pub vbus_out: u32,
    pub sinking: bool,
    pub vconn_on: bool,
    sense: [Sense; 2],
    vbus_mv: u32,
    looking: bool,
    drp_phase_at: Ps,
    drp_src: bool,
    // buffers
    rx_buf: Vec<u8>,
    rx_type: u8,
    rx_one_more: bool,
    tx_buf: Vec<u8>,
    tx: TxPhase,
    job: Option<TxJob>,
    cur: Option<(Vec<(Ps, bool)>, Ps, Ps)>,
    last_busy: Ps,
    edges_rx: Vec<(Ps, bool)>,
    rx_level: bool,
    rx_last: Ps,
    pending_gc: Option<(Ps, u8, Sop)>,
    pub viol: Vec<Violation<Rule>>,
    now: Ps,
    ui: Ps,
    next_wake: Option<Ps>,
    pub log: Vec<String>,
}

impl Tcpc {
    pub fn new(ui: Ps) -> Tcpc {
        let mut r = [0u8; 256];
        r[reg::VENDOR_ID as usize] = 0x18;
        r[reg::VENDOR_ID as usize + 1] = 0xd1;
        r[reg::USBTYPEC_REV as usize] = 0x23; // 2.3 (BCD)
        r[reg::PD_INT_REV as usize] = 0x20;
        r[reg::PD_INT_REV as usize + 1] = 0x13;
        r[reg::ALERT_MASK as usize] = 0xff;
        r[reg::ALERT_MASK as usize + 1] = 0x7f;
        r[reg::POWER_STATUS_MASK as usize] = 0xff;
        r[reg::FAULT_STATUS_MASK as usize] = 0xff;
        r[reg::EXTENDED_STATUS_MASK as usize] = 0x01;
        r[reg::ALERT_EXTENDED_MASK as usize] = 0x07;
        r[reg::POWER_CONTROL as usize] = 0x60;
        r[reg::DEVICE_CAP_1 as usize] = 0x00;
        r[reg::DEVICE_CAP_2 as usize] = 0x00; // LongMessage = 0
        r[reg::ROLE_CONTROL as usize] = 0x0a; // Rd / Rd
        let open = Sense { src: Src::Open, snk: Snk::Open, line: Line::Idle };
        Tcpc {
            regs: r,
            ptr: 0,
            first_write: true,
            write_buf: vec![],
            rx_pos: 0,
            vbus_out: 0,
            sinking: false,
            vconn_on: false,
            sense: [open; 2],
            vbus_mv: 0,
            looking: false,
            drp_phase_at: 0,
            drp_src: false,
            rx_buf: vec![],
            rx_type: 0,
            rx_one_more: false,
            tx_buf: vec![],
            tx: TxPhase::Idle,
            job: None,
            cur: None,
            last_busy: 0,
            edges_rx: vec![],
            rx_level: false,
            rx_last: 0,
            pending_gc: None,
            viol: vec![],
            now: 0,
            ui,
            next_wake: None,
            log: vec![],
        }
    }

    fn flag(&mut self, rule: Rule, msg: impl Into<String>) {
        if off(rule.id()) {
            return;
        }
        self.viol.push(Violation { rule, t: self.now, msg: msg.into() });
    }

    pub fn alert_reg(&self) -> u16 {
        u16::from_le_bytes([self.regs[reg::ALERT as usize], self.regs[reg::ALERT as usize + 1]])
    }

    fn set_alert(&mut self, bits: u16) {
        let v = self.alert_reg() | bits;
        self.regs[reg::ALERT as usize] = v as u8;
        self.regs[reg::ALERT as usize + 1] = (v >> 8) as u8;
    }

    /// The ALERT# pin level: low (true) while an unmasked alert is set.
    pub fn alert_asserted(&self) -> bool {
        let m = u16::from_le_bytes([self.regs[reg::ALERT_MASK as usize], self.regs[reg::ALERT_MASK as usize + 1]]);
        self.alert_reg() & m != 0
    }

    pub fn wake(&self) -> Option<Ps> {
        self.next_wake
    }

    fn arm(&mut self, at: Ps) {
        self.next_wake = Some(self.next_wake.map_or(at, |n| n.min(at)));
    }

    // ---- register access --------------------------------------------------------------------------------------------------------------------

    fn role(&self) -> u8 {
        self.regs[reg::ROLE_CONTROL as usize]
    }

    fn rp_level(&self) -> RpLevel {
        match (self.role() >> 4) & 3 {
            1 => RpLevel::A15,
            2 => RpLevel::A30,
            _ => RpLevel::Default,
        }
    }

    fn cc_term(&self, field: u8) -> Term {
        match field & 3 {
            0 => Term::Ra,
            1 => Term::Rp(self.rp_level()),
            2 => Term::Rd,
            _ => Term::Open,
        }
    }

    /// The terminations the TCPC presents on CC1 and CC2 (DRP toggling while it looks for a connection).
    pub fn terms(&self) -> [Term; 2] {
        let r = self.role();
        if self.looking && r & 0x40 != 0 {
            let t = if self.drp_src { Term::Rp(self.rp_level()) } else { Term::Rd };
            return [t, t];
        }
        [self.cc_term(r), self.cc_term(r >> 2)]
    }

    fn cc_status(&self) -> u8 {
        let terms = self.terms();
        let mut v = 0u8;
        let mut connect = 0u8;
        for (i, t) in terms.iter().enumerate() {
            let st = match t {
                Term::Rp(_) => {
                    connect = 0;
                    match self.sense[i].src {
                        Src::Open => 0,
                        Src::Ra => 1,
                        Src::Rd => 2,
                    }
                }
                Term::Rd => {
                    connect = 1;
                    match self.sense[i].snk {
                        Snk::Open => 0,
                        Snk::Rp(RpLevel::Default) => 1,
                        Snk::Rp(RpLevel::A15) => 2,
                        Snk::Rp(RpLevel::A30) => 3,
                    }
                }
                _ => 0,
            };
            v |= st << (2 * i);
        }
        v | (connect << 5) | (u8::from(self.looking) << 4)
    }

    fn power_status(&self) -> u8 {
        let mut v = 0u8;
        if self.sinking {
            v |= 1;
        }
        if self.vconn_on {
            v |= 2;
        }
        if self.vbus_mv >= 4000 {
            v |= 4;
        }
        if self.vbus_out > 0 {
            v |= 0x10;
        }
        if self.vbus_out > 5000 {
            v |= 0x20;
        }
        v
    }

    pub fn reg_read(&mut self, r: u8) -> u8 {
        match r {
            reg::CC_STATUS => self.cc_status(),
            reg::POWER_STATUS => self.power_status(),
            _ => self.regs[r as usize],
        }
    }

    fn known_reg(addr: u8) -> Option<(u8, u8, bool)> {
        REGISTERS.iter().copied().find(|&(a, l, _)| addr >= a && addr < a + l)
    }

    /// A register write by the TCPM at the current time (the byte stream of one I2C write transaction starting with the register address).
    fn write_stream(&mut self, bytes: &[u8]) {
        let Some((&addr, data)) = bytes.split_first() else { return };
        self.ptr = addr;
        if data.is_empty() {
            return;
        }
        if addr == reg::TX_BUFFER {
            self.tx_buffer_write(data);
            return;
        }
        for (i, &b) in data.iter().enumerate() {
            let a = addr.wrapping_add(i as u8);
            self.reg_write(a, b);
        }
    }

    fn reg_write(&mut self, a: u8, b: u8) {
        let Some((start, _len, writable)) = Self::known_reg(a) else {
            self.flag(Rule::TcpciRegister, format!("write to the undefined register {a:#04x}"));
            return;
        };
        let _ = start;
        if !writable {
            self.flag(Rule::TcpciReadOnly, format!("write to the read-only register {a:#04x}"));
            return;
        }
        match a {
            reg::ALERT | 0x11 => {
                // write 1 to clear
                let old = self.regs[a as usize];
                self.regs[a as usize] = old & !b;
                if a == reg::ALERT && b & (alert::RX_SOP as u8) != 0 {
                    self.rx_buf.clear();
                    self.rx_pos = 0;
                }
            }
            reg::COMMAND => self.command(b),
            reg::ROLE_CONTROL => {
                let drp = b & 0x40 != 0;
                let (c1, c2) = (b & 3, (b >> 2) & 3);
                if drp && !((c1 == 1 && c2 == 1) || (c1 == 2 && c2 == 2)) {
                    self.flag(Rule::TcpciRoleControl, format!("ROLE_CONTROL {b:#04x}: DRP with CC1 / CC2 other than Rp / Rp or Rd / Rd"));
                }
                self.regs[a as usize] = b;
                self.set_alert(alert::CC_STATUS);
            }
            reg::TRANSMIT => self.transmit(b),
            reg::POWER_CONTROL => {
                self.regs[a as usize] = b;
                self.vconn_on = b & 1 != 0;
                self.set_alert(alert::POWER_STATUS);
            }
            reg::RECEIVE_DETECT => self.regs[a as usize] = b,
            _ => self.regs[a as usize] = b,
        }
    }

    fn tx_buffer_write(&mut self, data: &[u8]) {
        let n = data[0] as usize;
        let body = &data[1..];
        if n > limu("TX_BUF_MAX", TX_BUF_MAX as u64) as usize {
            self.flag(Rule::TcpciTxBuffer, format!("I2C_WRITE_BYTE_COUNT {n} above {TX_BUF_MAX} (LongMessage = 0)"));
        }
        if n != body.len() {
            self.flag(Rule::TcpciTxBuffer, format!("I2C_WRITE_BYTE_COUNT {n} but {} bytes written", body.len()));
        }
        // the header says how long the message is: 2 bytes + 4 per data object (non extended)
        if body.len() >= 2 {
            let h = Hdr::from_u16(u16::from_le_bytes([body[0], body[1]]));
            if !h.ext && body.len() != 2 + 4 * h.ndo as usize {
                self.flag(Rule::TcpciTxBuffer, format!("{} bytes for a header with {} data objects", body.len(), h.ndo));
            }
        }
        self.tx_buf = body.to_vec();
    }

    fn command(&mut self, c: u8) {
        match c {
            cmd::WAKE_I2C | cmd::DISABLE_VBUS_DETECT | cmd::ENABLE_VBUS_DETECT | cmd::RX_ONE_MORE | cmd::SEND_FR_SWAP => {
                if c == cmd::RX_ONE_MORE {
                    self.rx_one_more = true;
                }
            }
            cmd::DISABLE_SINK_VBUS => self.sinking = false,
            cmd::SINK_VBUS => {
                if self.vbus_out > 0 {
                    self.flag(Rule::TcpciCommand, "SinkVbus while sourcing VBUS");
                } else {
                    self.sinking = true;
                }
            }
            cmd::DISABLE_SOURCE_VBUS => self.vbus_out = 0,
            cmd::SOURCE_VBUS_DEFAULT => {
                if self.sinking {
                    self.flag(Rule::TcpciCommand, "SourceVbusDefaultVoltage while sinking VBUS");
                } else {
                    self.vbus_out = 5000;
                }
            }
            cmd::SOURCE_VBUS_NONDEFAULT => {
                if self.sinking || self.vbus_out == 0 {
                    self.flag(Rule::TcpciCommand, "SourceVbusNondefaultVoltage while sinking or not sourcing");
                } else {
                    let t = u16::from_le_bytes([self.regs[reg::VBUS_NONDEFAULT_TARGET as usize], self.regs[reg::VBUS_NONDEFAULT_TARGET as usize + 1]]);
                    self.vbus_out = u32::from(t) * 25;
                }
            }
            cmd::LOOK4CONNECTION => {
                let r = self.role();
                let (c1, c2) = (r & 3, (r >> 2) & 3);
                if r & 0x40 != 0 && ((c1 == 1 && c2 == 1) || (c1 == 2 && c2 == 2)) {
                    self.looking = true;
                    self.drp_src = c1 == 1;
                    self.drp_phase_at = self.now;
                    let at = self.now + 37 * MS;
                    self.arm(at);
                }
            }
            cmd::RESET_TRANSMIT_BUFFER => self.tx_buf.clear(),
            cmd::RESET_RECEIVE_BUFFER => {
                self.rx_buf.clear();
                self.rx_pos = 0;
            }
            other => self.flag(Rule::TcpciCommand, format!("COMMAND {other:#04x} is not defined")),
        }
        self.set_alert(alert::POWER_STATUS);
    }

    fn transmit(&mut self, b: u8) {
        if b & 0xc8 != 0 {
            self.flag(Rule::TcpciTransmit, format!("TRANSMIT {b:#04x} has reserved bits set"));
        }
        let sop = match b & 7 {
            0 => Sop::Sop,
            1 => Sop::SopP,
            2 => Sop::SopPP,
            3 => Sop::SopPDebug,
            4 => Sop::SopPPDebug,
            5 => Sop::HardReset,
            6 => Sop::CableReset,
            _ => {
                return;
            }
        };
        if !sop.is_reset() && self.tx_buf.len() < 2 {
            self.flag(Rule::TcpciTxBuffer, "TRANSMIT without a message in the TRANSMIT_BUFFER");
            return;
        }
        let retries = (b >> 4) & 3;
        self.job = Some(TxJob { sop, payload: if sop.is_reset() { vec![] } else { self.tx_buf.clone() }, retries_left: retries });
        self.tx = TxPhase::Start;
        let n = self.now;
        self.arm(n);
    }

    // ---- the CC side --------------------------------------------------------------------------------------------------------------------------

    /// Evaluate at `t`: the sense of both CC pins and the VBUS voltage; returns what to drive on both pins (connected pin: the pin the TCPM selected through the CC status).
    pub fn eval(&mut self, t: Ps, sense: &[Sense; 2], vbus_mv: u32) -> [PinDrive; 2] {
        self.now = t;
        self.next_wake = None;
        let old_cc = self.cc_status();
        let old_pw = self.power_status();
        self.sense = *sense;
        self.vbus_mv = vbus_mv;
        // DRP toggling
        if self.looking && self.role() & 0x40 != 0 {
            let st = self.cc_status();
            let connected = (0..2).any(|i| match self.terms()[i] {
                Term::Rp(_) => self.sense[i].src != Src::Open,
                Term::Rd => self.sense[i].snk != Snk::Open,
                _ => false,
            });
            if connected {
                self.looking = false;
                let _ = st;
            } else if t >= self.drp_phase_at + 37 * MS {
                self.drp_src = !self.drp_src;
                self.drp_phase_at = t;
            }
            let at = self.drp_phase_at + 37 * MS;
            self.arm(at);
        }
        if self.cc_status() != old_cc {
            self.set_alert(alert::CC_STATUS);
        }
        if self.power_status() != old_pw {
            self.set_alert(alert::POWER_STATUS);
        }
        let terms = self.terms();
        let mut d = [PinDrive::of(terms[0]), PinDrive::of(terms[1])];
        // the pin the PD messages travel on: the connected one
        let o = self.connected_pin();
        self.phy_rx(t, o);
        let idle = self.cur.is_none();
        self.phy_tx(t, o, &mut d);
        if idle && self.cur.is_some() {
            // a frame that starts now puts its first edge on the wire now (an evaluation on a clock does not come back at the same time)
            self.phy_tx(t, o, &mut d);
        }
        d
    }

    /// The CC pin with the partner's termination.
    pub fn connected_pin(&self) -> usize {
        let terms = self.terms();
        for i in 0..2 {
            match terms[i] {
                Term::Rp(_) if self.sense[i].src == Src::Rd => return i,
                Term::Rd if self.sense[i].snk != Snk::Open => return i,
                _ => {}
            }
        }
        0
    }

    fn rx_enabled(&self, sop: Sop) -> bool {
        let m = self.regs[reg::RECEIVE_DETECT as usize];
        match sop {
            Sop::Sop => m & 1 != 0,
            Sop::SopP => m & 2 != 0,
            Sop::SopPP => m & 4 != 0,
            Sop::SopPDebug => m & 8 != 0,
            Sop::SopPPDebug => m & 0x10 != 0,
            Sop::HardReset => m & 0x20 != 0,
            Sop::CableReset => m & 0x40 != 0,
        }
    }

    fn phy_rx(&mut self, t: Ps, o: usize) {
        let lvl = self.sense[o].line.bit();
        let txing = self.cur.as_ref().is_some_and(|c| t >= c.0[0].0 && t < c.2);
        if txing {
            self.rx_edges_clear(lvl, t);
            return;
        }
        if lvl != self.rx_level {
            self.rx_level = lvl;
            self.edges_rx.push((t, lvl));
            self.rx_last = t;
            self.last_busy = t;
        }
        if !self.edges_rx.is_empty() {
            let end = self.rx_last + 20 * US;
            if t >= end {
                let edges = std::mem::take(&mut self.edges_rx);
                self.on_frame(t, edges);
            } else {
                self.arm(end);
            }
        }
    }

    fn rx_edges_clear(&mut self, lvl: bool, t: Ps) {
        self.edges_rx.clear();
        self.rx_level = lvl;
        self.rx_last = t;
        self.last_busy = t;
    }

    fn on_frame(&mut self, t: Ps, edges: Vec<(Ps, bool)>) {
        let mut rx = bmc::decode(&edges, edges.last().unwrap().0 + bmc::UI_NOM);
        if !rx.ok() && edges.len() > 1 && !edges.last().unwrap().1 {
            let n = edges.len() - 1;
            let r2 = bmc::decode(&edges[..n], edges[n].0);
            if r2.ok() {
                rx = r2;
            }
        }
        if !rx.ok() {
            return;
        }
        let sop = rx.sop.unwrap();
        if !self.rx_enabled(sop) {
            return;
        }
        if sop == Sop::HardReset || sop == Sop::CableReset {
            if sop == Sop::HardReset {
                self.set_alert(alert::RX_HARD_RESET);
            }
            return;
        }
        let Some(m) = Msg::parse(sop, &rx.payload) else { return };
        if m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC {
            // the acknowledgement of the message being transmitted
            if let (TxPhase::WaitCrc(_), Some(j)) = (self.tx, self.job.as_ref()) {
                let sent = Hdr::from_u16(u16::from_le_bytes([j.payload[0], j.payload[1]]));
                if sent.id == m.hdr.id {
                    self.tx = TxPhase::Idle;
                    self.job = None;
                    self.set_alert(alert::TX_SUCCESS);
                }
            }
            return;
        }
        // a message: store it and acknowledge it
        if !self.rx_buf.is_empty() {
            self.set_alert(alert::RX_OVERFLOW);
            return;
        }
        let mut b = vec![match sop {
            Sop::Sop => 0,
            Sop::SopP => 1,
            Sop::SopPP => 2,
            Sop::SopPDebug => 3,
            _ => 4,
        }];
        b.extend_from_slice(&rx.payload);
        self.rx_buf = b;
        self.rx_type = 0;
        self.rx_pos = 0;
        self.set_alert(alert::RX_SOP);
        // a pending transmission is discarded by a received message
        if self.tx == TxPhase::Start {
            self.job = None;
            self.tx = TxPhase::Idle;
            self.set_alert(alert::TX_DISCARDED);
        }
        let gc_at = rx.end + 40 * US;
        self.pending_gc = Some((gc_at, m.hdr.id, sop));
        self.arm(gc_at);
        if self.rx_one_more {
            self.rx_one_more = false;
            self.regs[reg::RECEIVE_DETECT as usize] = 0;
        }
        let _ = t;
    }

    fn phy_tx(&mut self, t: Ps, o: usize, d: &mut [PinDrive; 2]) {
        // the frame on the wire
        if let Some((edges, end, release)) = &self.cur {
            let (e0, rel) = (edges[0].0, *release);
            if t >= e0 && t < rel {
                let lvl = edges.iter().rev().find(|e| e.0 <= t).map(|e| e.1).unwrap_or(false);
                d[o].oe = true;
                d[o].tx = lvl;
                let nxt = edges.iter().map(|e| e.0).find(|&e| e > t).unwrap_or(rel).min(rel);
                self.arm(nxt);
            } else if t >= rel {
                let end = *end;
                self.cur = None;
                self.last_busy = rel.max(end);
                self.frame_sent(t, end);
            }
        }
        if self.cur.is_some() {
            return;
        }
        // the GoodCRC for a received message
        if let Some((at, id, sop)) = self.pending_gc {
            if t >= at && t >= self.last_busy + 5 * US {
                self.pending_gc = None;
                let mi = self.regs[reg::MESSAGE_HEADER_INFO as usize];
                let h = Hdr { mtype: ctl::GOOD_CRC, id, b8: if sop == Sop::Sop { mi & 1 != 0 } else { mi & 0x10 != 0 }, rev: (mi >> 1) & 3, drole: mi & 8 != 0, ..Default::default() };
                let m = Msg::control(sop, h);
                self.begin(t, sop, m.payload(), true);
            } else {
                self.arm(at.max(t + US));
            }
            return;
        }
        match self.tx {
            TxPhase::Start => {
                let idle = self.edges_rx.is_empty() && t >= self.last_busy + 30 * US;
                if idle {
                    let j = self.job.as_ref().unwrap();
                    let (sop, p) = (j.sop, j.payload.clone());
                    self.begin(t, sop, p, false);
                    self.tx = TxPhase::Sending;
                } else {
                    self.arm(t + 5 * US);
                }
            }
            TxPhase::WaitCrc(due) => {
                if t >= due {
                    let more = self.job.as_ref().is_some_and(|j| j.retries_left > 0);
                    if more {
                        self.job.as_mut().unwrap().retries_left -= 1;
                        self.tx = TxPhase::Start;
                    } else {
                        self.tx = TxPhase::Idle;
                        self.job = None;
                        self.set_alert(alert::TX_FAILED);
                    }
                    self.arm(t);
                } else {
                    self.arm(due);
                }
            }
            _ => {}
        }
    }

    fn begin(&mut self, t: Ps, sop: Sop, payload: Vec<u8>, _gc: bool) {
        let data = bmc::bits(sop, &payload);
        let (edges, end) = bmc::edges(&data, t, self.ui);
        let end = end.max(edges.last().map_or(end, |e| e.0 + self.ui / 2));
        self.cur = Some((edges, end, end + 5 * US));
        self.arm(t);
    }

    fn frame_sent(&mut self, t: Ps, end: Ps) {
        if self.tx == TxPhase::Sending {
            if self.job.as_ref().is_some_and(|j| j.sop.is_reset()) {
                self.job = None;
                self.tx = TxPhase::Idle;
                self.set_alert(alert::TX_SUCCESS);
            } else {
                self.tx = TxPhase::WaitCrc(end + 1000 * US);
                self.arm(end + 1000 * US);
            }
        }
        let _ = t;
    }
}

impl Behavior for Tcpc {
    fn select(&mut self, _t: Ps, _addr7: u8, read: bool) -> bool {
        if !read {
            self.write_buf.clear();
        } else if self.ptr == reg::RX_BUFFER {
            self.rx_pos = 0;
        }
        true
    }

    fn write(&mut self, _t: Ps, byte: u8) -> bool {
        self.write_buf.push(byte);
        true
    }

    fn read(&mut self, _t: Ps) -> u8 {
        let a = self.ptr;
        if a == reg::RX_BUFFER {
            // READABLE_BYTE_COUNT, then the frame type and the message bytes
            let n = self.rx_buf.len();
            let r = if self.rx_pos == 0 { n as u8 } else { self.rx_buf.get(self.rx_pos - 1).copied().unwrap_or(0) };
            if self.rx_pos > n {
                self.flag(Rule::TcpciRxRead, format!("read of byte {} of a RECEIVE_BUFFER of {n} bytes", self.rx_pos));
            }
            self.rx_pos += 1;
            return r;
        }
        let r = self.reg_read(a);
        self.ptr = a.wrapping_add(1);
        r
    }

    fn start(&mut self, t: Ps) {
        self.now = t;
        self.flush_write();
    }

    fn stop(&mut self, t: Ps) {
        self.now = t;
        self.flush_write();
    }
}

impl Tcpc {
    fn flush_write(&mut self) {
        if self.write_buf.is_empty() {
            return;
        }
        let w = std::mem::take(&mut self.write_buf);
        self.first_write = true;
        // accesses of undefined or write-only registers are judged on the address byte
        if !w.is_empty() {
            let a = w[0];
            if Self::known_reg(a).is_none() && w.len() == 1 {
                self.flag(Rule::TcpciRegister, format!("read pointer set to the undefined register {a:#04x}"));
            }
        }
        self.write_stream(&w);
    }
}
