// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TCPCI model: a TCPM written as a test drives the register interface against the golden Source node, and every misuse of the interface is reported by its rule.
use periph::i2c::target::Behavior;
use std::collections::BTreeSet;
use usbpd::bmc::{Sop, UI_NOM};
use usbpd::cc::{Cable, MS, PinDrive, Ps, US};
use usbpd::msg::{Hdr, Msg, Rdo, dat};
use usbpd::node::{Node, NodeCfg};
use usbpd::rules::Rule;
use usbpd::tcpci::{Tcpc, alert, cmd, reg};
use usbpd::typec::PortRole;

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

fn wr(c: &mut Tcpc, t: Ps, bytes: &[u8]) {
    c.select(t, 0x50, false);
    for &b in bytes {
        c.write(t, b);
    }
    c.stop(t);
}

fn rd(c: &mut Tcpc, t: Ps, r: u8, n: usize) -> Vec<u8> {
    wr(c, t, &[r]);
    c.select(t, 0x50, true);
    let v = (0..n).map(|_| c.read(t)).collect();
    c.stop(t);
    v
}

fn rules(c: &Tcpc) -> BTreeSet<Rule> {
    c.viol.iter().map(|v| v.rule).collect()
}

/// A TCPC and a Source node on a cable.
struct Sim {
    t: Ps,
    c: Tcpc,
    n: Node,
    cable: Cable,
    dc: [PinDrive; 2],
    dn: [PinDrive; 2],
    vbus: u32,
    nv: u32,
}

impl Sim {
    fn new() -> Sim {
        let mut cfg = NodeCfg::new(PortRole::Source, 5);
        cfg.tc.timers = usbpd::typec::Timers::nominal();
        let mut s = Sim { t: 0, c: Tcpc::new(UI_NOM), n: Node::new(cfg), cable: Cable { a_pin: 0, b_pin: 1, plug_ra: true }, dc: [PinDrive::open(); 2], dn: [PinDrive::open(); 2], vbus: 0, nv: 0 };
        s.step();
        s
    }
    fn step(&mut self) {
        for _ in 0..16 {
            let (sc, sn) = self.cable.sense(&self.dc, &self.dn);
            self.vbus = self.n_vbus();
            let nc = self.c.eval(self.t, &sc, self.vbus);
            let on = self.n.eval(self.t, &sn, self.vbus);
            let same = nc == self.dc && on.drive == self.dn;
            self.dc = nc;
            self.dn = on.drive;
            self.nv = on.vbus_mv;
            if same {
                break;
            }
        }
    }
    fn n_vbus(&self) -> u32 {
        self.nv.max(self.c.vbus_out)
    }
    fn run_to(&mut self, until: Ps) {
        while self.t < until {
            let w = [self.c.wake(), self.n.wake()].into_iter().flatten().min().unwrap_or(until);
            self.t = w.max(self.t + 1).min(until);
            self.step();
        }
    }
    fn run_until(&mut self, until: Ps, f: impl Fn(&mut Sim) -> bool) -> bool {
        while self.t < until {
            if f(self) {
                return true;
            }
            let w = [self.c.wake(), self.n.wake()].into_iter().flatten().min().unwrap_or(until);
            self.t = w.max(self.t + 1).min(until);
            self.step();
        }
        f(self)
    }
}

#[test]
fn a_tcpm_negotiates_through_the_tcpc() {
    let mut s = Sim::new();
    // the TCPM: Rd on both pins, receive SOP and Hard Reset, header info as a Sink / UFP of Revision 3.x
    let t = s.t;
    wr(&mut s.c, t, &[reg::ROLE_CONTROL, 0x0a]);
    wr(&mut s.c, t, &[reg::RECEIVE_DETECT, 0x21]);
    wr(&mut s.c, t, &[reg::MESSAGE_HEADER_INFO, 0x04]);
    wr(&mut s.c, t, &[reg::ALERT, 0xff, 0xff]);
    // the Source attaches and sends Source_Capabilities
    let got = s.run_until(2000 * MS, |s| s.c.alert_reg() & alert::RX_SOP != 0);
    assert!(got, "no Source_Capabilities in the RECEIVE_BUFFER");
    let t = s.t;
    let n = rd(&mut s.c, t, reg::RX_BUFFER, 1)[0] as usize;
    assert_eq!(n, 1 + 2 + 16);
    s.c.select(t, 0x50, true);
    wr(&mut s.c, t, &[reg::RX_BUFFER]);
    s.c.select(t, 0x50, true);
    let buf: Vec<u8> = (0..=n).map(|_| s.c.read(t)).collect();
    s.c.stop(t);
    assert_eq!(buf[0] as usize, n);
    assert_eq!(buf[1], 0, "SOP");
    let hdr = Hdr::from_u16(u16::from_le_bytes([buf[2], buf[3]]));
    assert!(hdr.is_data() && hdr.mtype == dat::SOURCE_CAP && hdr.ndo == 4);
    wr(&mut s.c, t, &[reg::ALERT, alert::RX_SOP as u8, 0]);
    // the Request: the 5 V PDO, written to the TRANSMIT_BUFFER, then TRANSMIT with two retries
    let mut h = Hdr { mtype: dat::REQUEST, rev: 2, ..Default::default() };
    h.id = 0;
    let m = Msg::data(Sop::Sop, h, vec![Rdo::fixed(1, 90).to_u32_fixed()]);
    let mut w = vec![reg::TX_BUFFER, m.payload().len() as u8];
    w.extend_from_slice(&m.payload());
    wr(&mut s.c, t, &w);
    wr(&mut s.c, t, &[reg::TRANSMIT, 0x20]);
    let ok = s.run_until(s.t + 100 * MS, |s| s.c.alert_reg() & alert::TX_SUCCESS != 0);
    assert!(ok, "the Request was not acknowledged: alert {:#06x}", s.c.alert_reg());
    wr(&mut s.c, s.t, &[reg::ALERT, alert::TX_SUCCESS as u8, 0]);
    // Accept and PS_RDY arrive
    let ok = s.run_until(s.t + 500 * MS, |s| s.c.alert_reg() & alert::RX_SOP != 0);
    assert!(ok);
    assert_eq!(rules(&s.c), set(&[]), "{:?}", s.c.viol);
}

#[test]
fn cc_status_follows_the_partner() {
    let mut s = Sim::new();
    let t = s.t;
    wr(&mut s.c, t, &[reg::ROLE_CONTROL, 0x0a]);
    s.run_to(300 * MS);
    let st = rd(&mut s.c, s.t, reg::CC_STATUS, 1)[0];
    assert_eq!(st & 0x20, 0x20, "ConnectResult = Rd");
    // the connected pin sees the Rp 3.0 A of the Source
    assert!((0..2).any(|i| (st >> (2 * i)) & 3 == 3), "{st:#04x}");
    assert!(s.c.alert_reg() & alert::CC_STATUS != 0);
}

// ---- the TCPM's use of the interface ----------------------------------------------------------------------------------------------------------------

fn fresh() -> Tcpc {
    Tcpc::new(UI_NOM)
}

pub fn neg_register() -> BTreeSet<Rule> {
    let mut c = fresh();
    wr(&mut c, US, &[0x40, 1]);
    rules(&c)
}

pub fn neg_read_only() -> BTreeSet<Rule> {
    let mut c = fresh();
    wr(&mut c, US, &[reg::CC_STATUS, 0]);
    rules(&c)
}

pub fn neg_command() -> BTreeSet<Rule> {
    let mut c = fresh();
    wr(&mut c, US, &[reg::COMMAND, 0x5b]);
    rules(&c)
}

#[test]
fn command_state_rules() {
    let mut c = fresh();
    wr(&mut c, US, &[reg::COMMAND, cmd::SOURCE_VBUS_DEFAULT]);
    wr(&mut c, US, &[reg::COMMAND, cmd::SINK_VBUS]);
    assert_eq!(rules(&c), set(&[Rule::TcpciCommand]), "SinkVbus while sourcing");
    let mut c = fresh();
    wr(&mut c, US, &[reg::COMMAND, cmd::SINK_VBUS]);
    wr(&mut c, US, &[reg::COMMAND, cmd::SOURCE_VBUS_DEFAULT]);
    assert_eq!(rules(&c), set(&[Rule::TcpciCommand]), "SourceVbusDefaultVoltage while sinking");
    let mut c = fresh();
    wr(&mut c, US, &[reg::COMMAND, cmd::SOURCE_VBUS_NONDEFAULT]);
    assert_eq!(rules(&c), set(&[Rule::TcpciCommand]), "nondefault voltage without sourcing");
    let mut c = fresh();
    wr(&mut c, US, &[reg::COMMAND, cmd::SOURCE_VBUS_DEFAULT]);
    wr(&mut c, US, &[reg::VBUS_NONDEFAULT_TARGET, 0x80, 0x02]);
    wr(&mut c, US, &[reg::COMMAND, cmd::SOURCE_VBUS_NONDEFAULT]);
    assert!(rules(&c).is_empty());
    assert_eq!(c.vbus_out, 0x280 * 25);
}

fn tx_write(len_field: u8, body: &[u8]) -> BTreeSet<Rule> {
    let mut c = fresh();
    let mut w = vec![reg::TX_BUFFER, len_field];
    w.extend_from_slice(body);
    wr(&mut c, US, &w);
    rules(&c)
}

fn msg_bytes(ndo: usize) -> Vec<u8> {
    let h = Hdr { mtype: dat::SOURCE_CAP, ndo: ndo as u8, rev: 2, ..Default::default() };
    let mut v = h.to_u16().to_le_bytes().to_vec();
    v.extend(std::iter::repeat_n(0u8, 4 * ndo));
    v
}

pub fn neg_tx_buffer() -> BTreeSet<Rule> {
    let b = msg_bytes(7);
    tx_write(b.len() as u8, &b)
}

#[test]
fn tx_buffer_limits() {
    // 30 bytes: a header and seven data objects is 30
    let b = msg_bytes(7);
    assert_eq!(b.len(), 30);
    assert!(tx_write(30, &b).is_empty(), "30 bytes are the buffer");
    let b6 = msg_bytes(6);
    assert!(tx_write(26, &b6).is_empty(), "26 bytes");
    assert_eq!(tx_write(25, &b6), set(&[Rule::TcpciTxBuffer]), "count and bytes differ");
    assert_eq!(tx_write(b6.len() as u8, &b6[..b6.len() - 1]), set(&[Rule::TcpciTxBuffer]), "count and bytes differ");
    // a header that claims more data objects than were written
    let mut b = msg_bytes(6);
    b[1] = (b[1] & 0x8f) | (7 << 4);
    assert_eq!(tx_write(26, &b), set(&[Rule::TcpciTxBuffer]));
    // 31 bytes
    let mut long = msg_bytes(7);
    long.push(0);
    assert!(tx_write(31, &long).contains(&Rule::TcpciTxBuffer));
}

pub fn neg_transmit() -> BTreeSet<Rule> {
    let mut c = fresh();
    wr(&mut c, US, &[reg::TRANSMIT, 0x45]);
    rules(&c)
}

pub fn neg_role_control() -> BTreeSet<Rule> {
    let mut c = fresh();
    wr(&mut c, US, &[reg::ROLE_CONTROL, 0x40 | 0x04 | 0x02]);
    rules(&c)
}

pub fn neg_rx_read() -> BTreeSet<Rule> {
    let mut c = fresh();
    wr(&mut c, US, &[reg::RECEIVE_DETECT, 0x01]);
    wr(&mut c, US, &[reg::RX_BUFFER]);
    c.select(US, 0x50, true);
    for _ in 0..3 {
        c.read(US);
    }
    rules(&c)
}

#[test]
fn gate_tcpci() {
    let cases: Vec<(Rule, BTreeSet<Rule>)> = vec![
        (Rule::TcpciRegister, neg_register()),
        (Rule::TcpciReadOnly, neg_read_only()),
        (Rule::TcpciCommand, neg_command()),
        (Rule::TcpciTxBuffer, neg_tx_buffer_bad()),
        (Rule::TcpciTransmit, neg_transmit()),
        (Rule::TcpciRoleControl, neg_role_control()),
        (Rule::TcpciRxRead, neg_rx_read()),
    ];
    for (r, got) in cases {
        assert_eq!(got, set(&[r]), "negative of {}", r.id());
    }
    let _ = (neg_tx_buffer(), Cable { a_pin: 0, b_pin: 1, plug_ra: true });
}

fn neg_tx_buffer_bad() -> BTreeSet<Rule> {
    let b = msg_bytes(2);
    tx_write(b.len() as u8 + 1, &b)
}

#[test]
fn tx_buffer_size_limit_of_an_extended_message() {
    // an extended message has no length in its header: the 30 bytes of the buffer are the limit (LongMessage = 0)
    let ext = |n: usize| {
        let mut b = vec![0u8; n];
        b[1] = 0x80;
        tx_write(n as u8, &b)
    };
    assert!(ext(30).is_empty());
    assert_eq!(ext(31), set(&[Rule::TcpciTxBuffer]));
}
