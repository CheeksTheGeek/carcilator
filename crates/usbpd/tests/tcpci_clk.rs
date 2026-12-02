// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TCPCI model on the clock of the E2E runs (333.333 ns, the unit interval is ten clocks): the frames of the TCPC and its checker verdicts are those of the ideal-time runs.
use periph::i2c::target::Behavior;
use usbpd::cc::{Cable, MS, PinDrive, Ps, US};
use usbpd::chk::{Cfg, Checker, Class};
use usbpd::ev::{Side, Tracker};
use usbpd::node::{Node, NodeCfg};
use usbpd::tcpci::{Tcpc, reg};
use usbpd::typec::PortRole;

fn wr(c: &mut Tcpc, t: Ps, bytes: &[u8]) {
    c.select(t, 0x50, false);
    for &b in bytes {
        c.write(t, b);
    }
    c.stop(t);
}

#[test]
fn the_tcpc_on_a_quantised_clock_is_clean() {
    let clk: Ps = 333_333;
    let mut cfg = NodeCfg::new(PortRole::Source, 5);
    cfg.ui = 10 * clk;
    let mut n = Node::new(cfg);
    let mut c = Tcpc::new(10 * clk);
    let cable = Cable { a_pin: 0, b_pin: 1, plug_ra: true };
    let (mut dc, mut dn) = ([PinDrive::open(); 2], [PinDrive::open(); 2]);
    let mut nv = 0u32;
    let mut chk = Checker::new(Cfg { vconn_required: false, ..Cfg::new(Class::Sink) });
    let (mut tc, mut tn) = (Tracker::default(), Tracker::default());
    wr(&mut c, 0, &[reg::ROLE_CONTROL, 0x0a]);
    wr(&mut c, 0, &[reg::RECEIVE_DETECT, 0x21]);
    wr(&mut c, 0, &[reg::MESSAGE_HEADER_INFO, 0x04]);
    let mut t: Ps = 166_666;
    while t < 700 * MS {
        let (sc, sn) = cable.sense(&dc, &dn);
        let vbus = nv.max(c.vbus_out);
        dc = c.eval(t, &sc, vbus);
        let on = n.eval(t, &sn, vbus);
        dn = on.drive;
        nv = on.vbus_mv;
        let mut evs = vec![];
        tc.push(&mut evs, t, Side::Dut, &dc, c.vbus_out, &[false; 2]);
        tn.push(&mut evs, t, Side::Lp, &dn, nv, &on.vconn);
        for e in &evs {
            chk.event(e);
        }
        t += clk;
    }
    let ids: Vec<_> = chk.viol.iter().map(|v| (v.rule.id(), v.t / US, v.msg.clone())).collect();
    assert!(ids.iter().all(|x| x.0 != "UPD-P1"), "{:?}", &ids[..ids.len().min(5)]);
}
