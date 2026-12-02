// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TCPCI rules (`UPD-T*`): the TCPM's misuse of the register interface.
use periph::i2c::target::Behavior;
use std::collections::BTreeSet;
use usbpd::bmc::UI_NOM;
use usbpd::cc::{Ps, US};
use usbpd::msg::{Hdr, dat};
use usbpd::rules::Rule;
use usbpd::tcpci::{Tcpc, cmd, reg};

fn wr(c: &mut Tcpc, t: Ps, bytes: &[u8]) {
    c.select(t, 0x50, false);
    for &b in bytes {
        c.write(t, b);
    }
    c.stop(t);
}

fn rules(c: &Tcpc) -> BTreeSet<Rule> {
    c.viol.iter().map(|v| v.rule).collect()
}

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
fn sink_vbus_while_sourcing_is_an_invalid_command() {
    assert_eq!(neg_command_state(), [Rule::TcpciCommand].into_iter().collect());
}

pub fn neg_command_state() -> BTreeSet<Rule> {
    let mut c = fresh();
    wr(&mut c, US, &[reg::COMMAND, cmd::SOURCE_VBUS_DEFAULT]);
    wr(&mut c, US, &[reg::COMMAND, cmd::SINK_VBUS]);
    rules(&c)
}

pub fn neg_tx_buffer() -> BTreeSet<Rule> {
    let mut c = fresh();
    let h = Hdr { mtype: dat::SOURCE_CAP, ndo: 2, rev: 2, ..Default::default() };
    let mut b = h.to_u16().to_le_bytes().to_vec();
    b.extend(std::iter::repeat_n(0u8, 8));
    let mut w = vec![reg::TX_BUFFER, b.len() as u8 + 1];
    w.extend_from_slice(&b);
    wr(&mut c, US, &w);
    rules(&c)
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
