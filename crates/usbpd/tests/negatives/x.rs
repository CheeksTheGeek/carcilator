// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Charge-Through VCONN-Powered USB Device rules (`UPD-X1 .. X6`) and USB Type-C Bridge rules (`UPD-X7 .. X13`): one negative per rule and both sides of every numeric limit at
//! picosecond resolution. The CTVPD base trace is a run of the golden model against a scripted environment; the Bridge base trace is an exchange with the golden Bridge.
use super::pd::set;
use std::collections::BTreeSet;
use usbpd::bridge::{self, BEv, Bridge, BridgeChecker, Setup};
use usbpd::cc::{MS, Ps, RpLevel, Snk, US};
use usbpd::ctvpd::{Cc, CtChecker, CtEv, CtIn, CtOut, Ctvpd};
use usbpd::rules::Rule;
use usbpd::ucsi::{Cci, cmd};

// ---- CTVPD -------------------------------------------------------------------------------------------------------------------------------------------------

/// A Charge-Through Source (Rp 3.0 A on CC1) attaches at 250 ms with VBUS at 270 ms, goes at 700 ms (VBUS and Rp together), the host (VCONN) goes at 1000 ms.
fn ct_env(t: Ps) -> CtIn {
    let src = (250 * MS..700 * MS).contains(&t);
    CtIn { ct_snk: [if src { Snk::Rp(RpLevel::A30) } else { Snk::Open }, Snk::Open], ct_vbus_mv: if (270 * MS..700 * MS).contains(&t) { 5000 } else { 0 }, vconn: t < 1000 * MS }
}

pub fn ct_trace() -> Vec<CtEv> {
    let mut m = Ctvpd::new(7);
    let mut evs = vec![];
    let (mut ls, mut lv, mut lc, mut lh, mut lp): ([Snk; 2], u32, bool, Option<CtOut>, bool) = ([Snk::Open; 2], 0, true, None, false);
    let mut t: Ps = 0;
    let marks = [0, 250 * MS, 270 * MS, 700 * MS, 1000 * MS, 1100 * MS];
    while t <= 1100 * MS {
        let i = ct_env(t);
        let o = m.eval(t, &i);
        for p in 0..2 {
            if ls[p] != i.ct_snk[p] || t == 0 {
                evs.push(CtEv::Snk { t, pin: p, snk: i.ct_snk[p] });
            }
        }
        ls = i.ct_snk;
        if lv != i.ct_vbus_mv {
            evs.push(CtEv::Vbus { t, mv: i.ct_vbus_mv });
            lv = i.ct_vbus_mv;
        }
        if lc != i.vconn {
            evs.push(CtEv::Vconn { t, on: i.vconn });
            lc = i.vconn;
        }
        match lh {
            None => {
                evs.push(CtEv::Host { t, cc: o.host_cc });
                for p in 0..2 {
                    evs.push(CtEv::Ct { t, pin: p, cc: o.ct_cc[p] });
                }
            }
            Some(l) => {
                if l.host_cc != o.host_cc {
                    evs.push(CtEv::Host { t, cc: o.host_cc });
                }
                for p in 0..2 {
                    if l.ct_cc[p] != o.ct_cc[p] {
                        evs.push(CtEv::Ct { t, pin: p, cc: o.ct_cc[p] });
                    }
                }
            }
        }
        if lp != o.vbus_pass {
            evs.push(CtEv::Pass { t, on: o.vbus_pass });
            lp = o.vbus_pass;
        }
        lh = Some(o);
        let next_mark = marks.iter().copied().find(|&x| x > t);
        let w = [m.wake(), next_mark, Some(t + 100 * US)].into_iter().flatten().min().unwrap();
        t = w.max(t + 1);
    }
    evs
}

fn ct_rules(evs: &[CtEv]) -> BTreeSet<Rule> {
    let mut e = evs.to_vec();
    e.sort_by_key(|x| x.t());
    let mut c = CtChecker::new();
    for x in &e {
        c.event(x);
    }
    c.finish(1100 * MS);
    if !c.rules().is_empty() {
        for v in &c.viol {
            eprintln!("  {} t={} us: {}", v.rule.id(), v.t / US, v.msg);
        }
    }
    c.rules()
}

pub fn ct_idx(evs: &[CtEv], p: impl Fn(&CtEv) -> bool, nth: usize) -> usize {
    evs.iter().enumerate().filter(|(_, e)| p(e)).nth(nth).map(|x| x.0).expect("no such event")
}

fn set_t(e: &mut CtEv, t: Ps) {
    match e {
        CtEv::Snk { t: x, .. } | CtEv::Vbus { t: x, .. } | CtEv::Vconn { t: x, .. } | CtEv::Host { t: x, .. } | CtEv::Ct { t: x, .. } | CtEv::Pass { t: x, .. } => *x = t,
    }
}

#[test]
fn ct_base_is_clean() {
    assert!(ct_rules(&ct_trace()).is_empty());
}

pub fn neg_ctvpd_host_rp() -> BTreeSet<Rule> {
    let mut e = ct_trace();
    e.push(CtEv::Host { t: 20 * MS, cc: Cc::Rd });
    e.push(CtEv::Host { t: 21 * MS, cc: Cc::Rp3A });
    ct_rules(&e)
}

fn ct_not_rd(back: Ps) -> BTreeSet<Rule> {
    let mut e = ct_trace();
    e.push(CtEv::Ct { t: 20 * MS, pin: 1, cc: Cc::Open });
    e.push(CtEv::Ct { t: 20 * MS + back, pin: 1, cc: Cc::Rd });
    ct_rules(&e)
}

pub fn neg_ctvpd_ct_rd() -> BTreeSet<Rule> {
    ct_not_rd(5 * MS + 1)
}

#[test]
fn ctvpd_ct_rd_limit() {
    assert!(ct_not_rd(5 * MS).is_empty(), "5 ms to terminate a pin again");
    assert_eq!(ct_not_rd(5 * MS + 1), set(&[Rule::CtvpdCtRd]));
}

/// The CC pass-through is `gap` after the Source's Rp (moved: the Rp and VBUS are as the golden run, the Source is seen `gap` before the pass-through).
fn ct_attach(gap: Ps) -> BTreeSet<Rule> {
    let mut e = ct_trace();
    let pass = ct_idx(&e, |x| matches!(x, CtEv::Host { cc: Cc::Pass, .. }), 0);
    let tp = e[pass].t();
    let rp = ct_idx(&e, |x| matches!(x, CtEv::Snk { pin: 0, snk: Snk::Rp(_), .. }), 0);
    let vb = ct_idx(&e, |x| matches!(x, CtEv::Vbus { mv: 5000, .. }), 0);
    set_t(&mut e[rp], tp - gap);
    set_t(&mut e[vb], tp - gap);
    ct_rules(&e)
}

pub fn neg_ctvpd_attach() -> BTreeSet<Rule> {
    ct_attach(100 * MS - 1)
}

#[test]
fn ctvpd_attach_limits() {
    assert!(ct_attach(100 * MS).is_empty(), "tCCDebounce 100 ms");
    assert_eq!(ct_attach(100 * MS - 1), set(&[Rule::CtvpdAttach]));
    assert!(ct_attach(210 * MS).is_empty(), "tCCDebounce 200 ms + tVPDDetach 10 ms");
    assert_eq!(ct_attach(210 * MS + 1), set(&[Rule::CtvpdAttach]));
}

/// The VBUS connection `gap` after the Rp of the host port went off.
fn ct_switch(gap: Ps) -> BTreeSet<Rule> {
    let mut e = ct_trace();
    let host = ct_idx(&e, |x| matches!(x, CtEv::Host { cc: Cc::Pass, .. }), 0);
    let th = e[host].t();
    let pass = ct_idx(&e, |x| matches!(x, CtEv::Pass { on: true, .. }), 0);
    set_t(&mut e[pass], th + gap);
    ct_rules(&e)
}

pub fn neg_ctvpd_switch() -> BTreeSet<Rule> {
    ct_switch(10 * MS + 1)
}

#[test]
fn ctvpd_switch_limit() {
    assert!(ct_switch(10 * MS).is_empty(), "tVPDDetach 10 ms");
    assert_eq!(ct_switch(10 * MS + 1), set(&[Rule::CtvpdSwitch]));
}

/// CTUnattached.VPD is back `gap` after VBUS and the passed CC are gone.
fn ct_detach(gap: Ps) -> BTreeSet<Rule> {
    let mut e = ct_trace();
    let gone = e.iter().find(|x| matches!(x, CtEv::Vbus { mv: 0, t } if *t > 650 * MS)).map(|x| x.t()).unwrap();
    for (i, x) in e.clone().iter().enumerate() {
        let back = match x {
            CtEv::Host { cc: Cc::Rp3A, t } | CtEv::Pass { on: false, t } => *t > 650 * MS && *t < 900 * MS,
            CtEv::Ct { cc: Cc::Rd, t, .. } => *t > 650 * MS && *t < 900 * MS,
            _ => false,
        };
        if back {
            set_t(&mut e[i], gone + gap);
        }
    }
    ct_rules(&e)
}

pub fn neg_ctvpd_detach() -> BTreeSet<Rule> {
    ct_detach(5 * MS + 1)
}

#[test]
fn ctvpd_detach_limits() {
    assert!(ct_detach(5 * MS).is_empty(), "tVPDCTDD 5 ms");
    assert_eq!(ct_detach(5 * MS + 1), set(&[Rule::CtvpdDetach]));
    assert!(ct_detach(30 * US).is_empty(), "tVPDCTDD 30 us");
    assert_eq!(ct_detach(30 * US - 1), set(&[Rule::CtvpdDetach]));
}

/// The ports are released `rel` after the loss of VCONN, and the host CC is driven again `again` after that (None: not).
fn ct_disable(rel: Ps, again: Option<Ps>) -> BTreeSet<Rule> {
    let mut e = ct_trace();
    let lost = e.iter().find(|x| matches!(x, CtEv::Vconn { on: false, .. })).map(|x| x.t()).unwrap();
    for i in 0..e.len() {
        let t = e[i].t();
        if t >= lost && !matches!(e[i], CtEv::Vconn { .. }) {
            set_t(&mut e[i], lost + rel);
        }
    }
    if let Some(a) = again {
        e.push(CtEv::Host { t: lost + rel + a, cc: Cc::Rp3A });
    }
    ct_rules(&e)
}

pub fn neg_ctvpd_disable() -> BTreeSet<Rule> {
    ct_disable(10 * MS + 1, None)
}

#[test]
fn ctvpd_disable_limits() {
    assert!(ct_disable(10 * MS, None).is_empty(), "tVPDDetach 10 ms");
    assert_eq!(ct_disable(10 * MS + 1, None), set(&[Rule::CtvpdDisable]));
    assert!(ct_disable(MS, Some(25 * MS)).is_empty(), "tVPDDisable 25 ms");
    assert_eq!(ct_disable(MS, Some(25 * MS - 1)), set(&[Rule::CtvpdDisable]));
}

// ---- Bridge ------------------------------------------------------------------------------------------------------------------------------------------------

fn cc_notify(t: Ps, cci: Cci) -> BEv {
    BEv::Notification { t, bytes: bridge::ppm_notification(cci.pack(), &[]) }
}

/// An exchange: enable the notifications, GET_CAPABILITY, a command while it is processed (stalled), CANCEL of a command, ACK_CC_CI, PPM_RESET, a command.
pub fn bridge_trace() -> Vec<BEv> {
    let mut b = Bridge::new();
    let en = [cmd::SET_NOTIFICATION_ENABLE, 6, 1, 0, 0, 0, 0, 0];
    b.send(10 * MS, &en);
    b.poll(30 * MS);
    b.send(40 * MS, &[cmd::GET_CAPABILITY, 0]);
    b.send(41 * MS, &[cmd::GET_CONNECTOR_STATUS, 1, 1]);
    b.poll(60 * MS);
    b.send(70 * MS, &[cmd::GET_CONNECTOR_STATUS, 1, 1]);
    b.send(72 * MS, &[cmd::CANCEL, 0]);
    b.poll(90 * MS);
    b.send(100 * MS, &[cmd::ACK_CC_CI, 1]);
    b.poll(120 * MS);
    b.send(130 * MS, &[cmd::CANCEL, 0]);
    b.send(140 * MS, &[cmd::PPM_RESET, 0]);
    b.poll(160 * MS);
    b.send(170 * MS, &[cmd::GET_CAPABILITY, 0]);
    b.poll(190 * MS);
    b.events
}

fn b_rules(evs: &[BEv]) -> BTreeSet<Rule> {
    let mut e = evs.to_vec();
    e.sort_by_key(|x| x.t());
    let mut c = BridgeChecker::new();
    c.run(&e, 200 * MS);
    if c.rules().len() > 1 {
        for v in &c.viol {
            eprintln!("  {} t={} us: {}", v.rule.id(), v.t / US, v.msg);
        }
    }
    c.rules()
}

#[test]
fn bridge_base_is_clean() {
    assert!(b_rules(&bridge_trace()).is_empty());
}

fn b_edit(f: impl FnOnce(&mut Vec<BEv>)) -> BTreeSet<Rule> {
    let mut e = bridge_trace();
    f(&mut e);
    b_rules(&e)
}

pub fn neg_bridge_capability() -> BTreeSet<Rule> {
    b_edit(|e| {
        if let BEv::Capability { bytes, .. } = &mut e[0] {
            bytes[2] = 1;
        }
    })
}

#[test]
fn bridge_capability_cases() {
    for (i, v) in [(0, 0x01u8), (1, 0x22), (3, 0x02), (4, 0x03), (6, 0x10), (0, 6)] {
        let r = b_edit(|e| {
            if let BEv::Capability { bytes, .. } = &mut e[0] {
                bytes[i] = v;
            }
        });
        assert_eq!(r, set(&[Rule::BridgeCapability]), "byte {i} = {v:#x}");
    }
}

pub fn neg_bridge_endpoint() -> BTreeSet<Rule> {
    b_edit(|e| {
        if let BEv::Endpoint { bytes, .. } = &mut e[1] {
            bytes[6] = 5;
        }
    })
}

#[test]
fn bridge_endpoint_cases() {
    for (i, v) in [(0, 7u8), (3, 0x02), (4, 0x80), (6, 8)] {
        let r = b_edit(|e| {
            if let BEv::Endpoint { bytes, .. } = &mut e[1] {
                bytes[i] = v;
            }
        });
        assert_eq!(r, set(&[Rule::BridgeEndpoint]), "byte {i} = {v:#x}");
    }
}

fn req_edit(f: impl FnOnce(&mut Setup, &mut Vec<u8>)) -> BTreeSet<Rule> {
    b_edit(|e| {
        for x in e.iter_mut() {
            if let BEv::Request { setup, data, .. } = x {
                f(setup, data);
                break;
            }
        }
    })
}

pub fn neg_bridge_request() -> BTreeSet<Rule> {
    req_edit(|s, _| s.b_request = 2)
}

#[test]
fn bridge_request_cases() {
    assert_eq!(req_edit(|s, _| s.bm_request_type = 0xA1), set(&[Rule::BridgeRequest]));
    assert_eq!(req_edit(|s, _| s.w_value = 1), set(&[Rule::BridgeRequest]));
    assert_eq!(req_edit(|s, _| s.w_index = 0x0100), set(&[Rule::BridgeRequest]));
    assert_eq!(req_edit(|s, _| s.w_index = 0x00ff), BTreeSet::new(), "the lower byte of wIndex names the interface");
    assert_eq!(req_edit(|s, _| s.w_length += 1), set(&[Rule::BridgeRequest]));
}

pub fn neg_bridge_notification() -> BTreeSet<Rule> {
    b_edit(|e| {
        for x in e.iter_mut() {
            if let BEv::Notification { bytes, .. } = x {
                bytes[0] = 2;
                break;
            }
        }
    })
}

#[test]
fn bridge_notification_cases() {
    let first = |f: &dyn Fn(&mut Vec<u8>)| {
        b_edit(|e| {
            for x in e.iter_mut() {
                if let BEv::Notification { bytes, .. } = x {
                    f(bytes);
                    break;
                }
            }
        })
    };
    assert_eq!(first(&|b| b[2] = 1), set(&[Rule::BridgeNotification]));
    assert_eq!(first(&|b| b.truncate(7)), set(&[Rule::BridgeNotification]));
    assert_eq!(first(&|b| b.resize(64, 0)), BTreeSet::new(), "64 bytes of the endpoint");
    assert_eq!(first(&|b| b.resize(65, 0)), set(&[Rule::BridgeNotification]));
}

pub fn neg_bridge_busy() -> BTreeSet<Rule> {
    // the command sent while GET_CAPABILITY is processed is accepted instead of stalled
    b_edit(|e| {
        let i = e.iter().position(|x| matches!(x, BEv::Stall { .. })).unwrap();
        let t = e[i].t();
        e[i] = BEv::Done { t };
    })
}

#[test]
fn bridge_busy_cases() {
    // a command stalled without a different command being processed
    let data = vec![cmd::GET_CAPABILITY, 0];
    let r = b_rules(&[BEv::Request { t: 10 * MS, setup: bridge::send_ppm_command_setup(0, &data), data }, BEv::Stall { t: 10 * MS }]);
    assert_eq!(r, set(&[Rule::BridgeBusy]));
}

pub fn neg_bridge_cancel() -> BTreeSet<Rule> {
    // the CANCEL after ACK_CC_CI is accepted instead of stalled
    b_edit(|e| {
        let i = e.iter().position(|x| matches!(x, BEv::Stall { t } if *t == 130 * MS)).unwrap();
        e[i] = BEv::Done { t: 130 * MS };
    })
}

#[test]
fn bridge_cancel_cases() {
    // a response for the cancelled command
    let r = b_edit(|e| e.push(cc_notify(72 * MS + 500 * US, Cci { command_completed: true, ..Default::default() })));
    assert_eq!(r, set(&[Rule::BridgeCancel]));
}

fn reset_response(gap: Option<Ps>) -> BTreeSet<Rule> {
    b_edit(|e| {
        let i = e.iter().position(|x| matches!(x, BEv::Notification { bytes, .. } if Cci::unpack(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]])).reset_completed)).unwrap();
        match gap {
            Some(g) => e[i] = cc_notify(140 * MS + g, Cci { reset_completed: true, ..Default::default() }),
            None => {
                e.remove(i);
            }
        }
    })
}

pub fn neg_bridge_reset() -> BTreeSet<Rule> {
    reset_response(None)
}

#[test]
fn bridge_reset_limits() {
    assert!(reset_response(Some(10 * MS)).is_empty(), "10 ms");
    assert_eq!(reset_response(Some(10 * MS + 1)), set(&[Rule::BridgeReset]));
    // a command completed notification after the reset without the notification being enabled again
    let r = b_edit(|e| e.push(cc_notify(185 * MS, Cci { command_completed: true, ..Default::default() })));
    assert_eq!(r, set(&[Rule::BridgeReset]));
}
