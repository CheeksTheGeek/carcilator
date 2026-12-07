// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Connect timing and suspend current (Connect Timing ECN + Update, Suspend Current ECN): a negative per rule, ps-exact limits and the
//! revision twins. `ConnRule` is matched exhaustively in `scenario`.

use usb::Ps;
use usb::connect::*;
use usb::rev::{Ecn, Rev};

const LATEST: Rev = Rev::LATEST;

/// A device timeline; every number is a parameter (ps).
#[derive(Clone)]
struct Tl {
    cfg: ConnCfg,
    connect_after_vbus: Ps,
    /// when (before the connect) the draw rises above ISUSP; 0 = at the connect
    unit_before_connect: Ps,
    pre_draw: u32,
    reset_after_connect: Ps,
    post_draw: u32,
    /// the device is configured this long after the connect (None: never)
    configured_after: Option<Ps>,
    configured_draw: u32,
    /// the bus goes idle this long after the connect; the device draws `idle_draw` from `idle_draw_after` after the idle began
    idle_after: Ps,
    idle_draw: u32,
    idle_draw_after: Ps,
    end_after: Ps,
}

impl Tl {
    fn good(rev: Rev) -> Tl {
        Tl {
            cfg: ConnCfg::new(rev, Battery::Good),
            connect_after_vbus: 90 * MS,
            unit_before_connect: 50 * MS,
            pre_draw: I_UNIT_UA,
            reset_after_connect: T_CON_RST,
            post_draw: I_UNIT_UA,
            configured_after: Some(300 * MS),
            configured_draw: 400_000,
            idle_after: 2 * SEC,
            idle_draw: 400,
            idle_draw_after: 0,
            end_after: 5 * SEC,
        }
    }
    fn events(&self) -> (Vec<ConnEv>, Ps) {
        let t0: Ps = 10 * MS;
        let c = t0 + self.connect_after_vbus;
        let mut e = vec![ConnEv::Vbus { t: t0, valid: true }, ConnEv::Draw { t: t0, ua: 500 }];
        e.push(ConnEv::Draw { t: c - self.unit_before_connect, ua: self.pre_draw });
        e.push(ConnEv::Connect { t: c });
        e.push(ConnEv::Draw { t: c, ua: self.post_draw });
        e.push(ConnEv::ResetStart { t: c + self.reset_after_connect });
        if let Some(a) = self.configured_after {
            e.push(ConnEv::Configured { t: c + a });
            e.push(ConnEv::Draw { t: c + a, ua: self.configured_draw });
        }
        let idle = c + self.idle_after;
        e.push(ConnEv::BusIdle { t: idle });
        e.push(ConnEv::Draw { t: idle + self.idle_draw_after, ua: self.idle_draw });
        e.sort_by_key(ev_t);
        (e, c + self.end_after)
    }
    fn run(&self) -> ConnChecker {
        let (e, end) = self.events();
        let mut c = ConnChecker::new(self.cfg);
        for x in &e {
            c.ev(x);
        }
        c.finish(end);
        c
    }
}

fn ev_t(e: &ConnEv) -> Ps {
    match *e {
        ConnEv::Vbus { t, .. } | ConnEv::Draw { t, .. } | ConnEv::Connect { t } | ConnEv::Disconnect { t } | ConnEv::ResetStart { t } | ConnEv::Configured { t } | ConnEv::BusIdle { t } | ConnEv::BusActive { t } => t,
    }
}

fn ids(c: &ConnChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &ConnChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

fn clean(t: &Tl) {
    let c = t.run();
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

fn only(t: &Tl, id: &str) {
    let c = t.run();
    assert_eq!(ids(&c), vec![id], "{}", fmt(&c));
}

fn scenario(rule: ConnRule) -> (ConnChecker, ConnChecker) {
    use ConnRule::*;
    let g = Tl::good(LATEST);
    let weak = Tl { cfg: ConnCfg::new(LATEST, Battery::DeadOrWeak), connect_after_vbus: 30 * SEC, unit_before_connect: 30 * SEC - 1000, pre_draw: I_UNIT_UA, post_draw: I_FIVE_UA, ..Tl::good(LATEST) };
    match rule {
        SvldToConnect => (g.run(), Tl { connect_after_vbus: SEC + 1, unit_before_connect: 0, ..g }.run()),
        WeakBatteryConnect => (weak.run(), Tl { connect_after_vbus: T_SVLD_CON_WKB_UPDATE + 1, unit_before_connect: 30 * SEC, ..weak }.run()),
        UnitBeforeConnect => (g.run(), Tl { connect_after_vbus: 400 * MS, unit_before_connect: 150 * MS, ..g }.run()),
        ConnectDebounce => (g.run(), Tl { reset_after_connect: T_CON_RST - 1, ..g }.run()),
        PostConnectCurrent => (g.run(), Tl { post_draw: 200_000, ..g }.run()),
        SuspendCurrent => (g.run(), Tl { idle_draw: 3_000, ..g }.run()),
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &r in ConnRule::ALL {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: the clean twin raised {}", r.id(), fmt(&clean));
        assert_eq!(bad.rules(), vec![r], "{}: the defective twin raised {}", r.id(), fmt(&bad));
    }
}

#[test]
fn connect_within_1_s_of_vbus_valid_and_100_ms_before_the_ecn() {
    clean(&Tl { connect_after_vbus: SEC, unit_before_connect: 0, ..Tl::good(LATEST) });
    only(&Tl { connect_after_vbus: SEC + 1, unit_before_connect: 0, ..Tl::good(LATEST) }, "USB-C1");
    // the text before the ECN: TSIGATT 100 ms
    let base = Rev::BASE;
    clean(&Tl { connect_after_vbus: 100 * MS, unit_before_connect: 0, ..Tl::good(base) });
    only(&Tl { connect_after_vbus: 100 * MS + 1, unit_before_connect: 0, ..Tl::good(base) }, "USB-C1");
    // a device that never connects is reported at the end of the run
    let mut c = ConnChecker::new(ConnCfg::new(LATEST, Battery::Good));
    c.ev(&ConnEv::Vbus { t: 0, valid: true });
    c.finish(SEC);
    assert!(c.violations().is_empty());
    c.finish(SEC + 1);
    assert_eq!(ids(&c), vec!["USB-C1"]);
}

#[test]
fn weak_battery_connect_limits_by_revision() {
    let w = |rev: Rev, after: Ps| Tl { cfg: ConnCfg::new(rev, Battery::DeadOrWeak), connect_after_vbus: after, unit_before_connect: after, pre_draw: I_UNIT_UA, post_draw: I_UNIT_UA, ..Tl::good(rev) };
    // original ECN / BC 1.2: 45 minutes; the Update: 2 minutes; before the ECN there is no provision (TSIGATT)
    let orig = Rev::BASE.with(Ecn::ConnectTiming);
    clean(&w(orig, 45 * MIN));
    only(&w(orig, 45 * MIN + 1), "USB-C2");
    clean(&w(LATEST, 2 * MIN));
    only(&w(LATEST, 2 * MIN + 1), "USB-C2");
    clean(&w(Rev::BASE, 100 * MS));
    only(&w(Rev::BASE, 100 * MS + 1), "USB-C2");
    assert_eq!(ConnCfg::new(LATEST, Battery::DeadOrWeak).weak_limit(), 2 * MIN);
    assert_eq!(ConnCfg::new(orig, Battery::DeadOrWeak).weak_limit(), 45 * MIN);
}

#[test]
fn a_good_battery_device_draws_a_unit_load_for_at_most_100_ms_before_connecting() {
    clean(&Tl { connect_after_vbus: 400 * MS, unit_before_connect: T_UNIT_CON, ..Tl::good(LATEST) });
    only(&Tl { connect_after_vbus: 400 * MS, unit_before_connect: T_UNIT_CON + 1, ..Tl::good(LATEST) }, "USB-C3");
    // more than a unit load before the connect is never allowed
    only(&Tl { pre_draw: I_UNIT_UA + 1, ..Tl::good(LATEST) }, "USB-C3");
    // before the ECN the rule does not exist
    clean(&Tl { pre_draw: I_UNIT_UA + 1, ..Tl::good(Rev::BASE) });
}

#[test]
fn the_host_debounces_100_ms() {
    clean(&Tl { reset_after_connect: T_CON_RST, ..Tl::good(LATEST) });
    only(&Tl { reset_after_connect: T_CON_RST - 1, ..Tl::good(LATEST) }, "USB-C4");
}

#[test]
fn post_connect_current_and_the_one_second_window() {
    // a dead / weak battery device may draw five unit loads for TCON_ISUSP only with the Update
    let weak = |rev: Rev, draw: u32| Tl {
        cfg: ConnCfg::new(rev, Battery::DeadOrWeak),
        connect_after_vbus: SEC,
        unit_before_connect: SEC,
        post_draw: draw,
        configured_after: None,
        idle_after: 10 * SEC,
        idle_draw: 1_000,
        ..Tl::good(rev)
    };
    // unconfigured: at most ISUSP after TCON_ISUSP, so the draw must fall at the 1 s mark; the run draws `draw` for ever -> C5 at 1 s
    let c = weak(LATEST, I_FIVE_UA).run();
    assert_eq!(ids(&c), vec!["USB-C5"], "{}", fmt(&c));
    let fall = |rev: Rev, draw: u32, limit_ok: bool| {
        let mut ck = ConnChecker::new(ConnCfg::new(rev, Battery::DeadOrWeak));
        ck.ev(&ConnEv::Vbus { t: 0, valid: true });
        ck.ev(&ConnEv::Connect { t: 10 * MS });
        ck.ev(&ConnEv::Draw { t: 10 * MS, ua: draw });
        ck.ev(&ConnEv::Draw { t: 10 * MS + T_CON_ISUSP, ua: 1_000 });
        ck.finish(3 * SEC);
        assert_eq!(ck.violations().is_empty(), limit_ok, "{rev:?} draw {draw}: {}", fmt(&ck));
    };
    fall(LATEST, I_FIVE_UA, true);
    fall(LATEST, I_FIVE_UA + 1, false);
    fall(Rev::BASE.with(Ecn::ConnectTiming), I_UNIT_UA, true);
    fall(Rev::BASE.with(Ecn::ConnectTiming), I_UNIT_UA + 1, false);
    // staying above ISUSP one ps past TCON_ISUSP unconfigured is the rule
    let late = |at: Ps, ok: bool| {
        let mut ck = ConnChecker::new(ConnCfg::new(LATEST, Battery::Good));
        ck.ev(&ConnEv::Vbus { t: 0, valid: true });
        ck.ev(&ConnEv::Connect { t: 10 * MS });
        ck.ev(&ConnEv::Draw { t: 10 * MS, ua: I_UNIT_UA });
        ck.ev(&ConnEv::Draw { t: at, ua: 1_000 });
        ck.finish(3 * SEC);
        assert_eq!(ck.violations().is_empty(), ok, "release at {at}: {}", fmt(&ck));
    };
    late(10 * MS + T_CON_ISUSP, true);
    late(10 * MS + T_CON_ISUSP + 1, false);
}

#[test]
fn suspend_current_limits_and_the_t2susp_window() {
    let base = |rev: Rev| Tl { idle_after: 2 * SEC, ..Tl::good(rev) };
    // 2.5 mA is the limit from the ECN on; 500 uA before it for a low-power device
    clean(&Tl { idle_draw: I_SUSP_UA, ..base(LATEST) });
    only(&Tl { idle_draw: I_SUSP_UA + 1, ..base(LATEST) }, "USB-C6");
    clean(&Tl { idle_draw: I_SUSP_LEGACY_UA, ..base(Rev::BASE) });
    only(&Tl { idle_draw: I_SUSP_LEGACY_UA + 1, ..base(Rev::BASE) }, "USB-C6");
    // a high-power device with remote wake enabled had 2.5 mA already
    let mut t = Tl { idle_draw: I_SUSP_UA, ..base(Rev::BASE) };
    t.cfg.high_power_rwake = true;
    clean(&t);
    // a configured bus-powered hub: 12.5 mA
    let mut t = Tl { idle_draw: I_HUB_SUSP_UA, ..base(LATEST) };
    t.cfg.bus_powered_hub = true;
    clean(&t);
    t.idle_draw = I_HUB_SUSP_UA + 1;
    only(&t, "USB-C6");
    // T2SUSP: the device has 10 ms after the bus went idle to drop
    clean(&Tl { idle_draw: 1_000, idle_draw_after: T_2SUSP, ..base(LATEST) });
    only(&Tl { idle_draw: 1_000, idle_draw_after: T_2SUSP + 1, ..base(LATEST) }, "USB-C6");
}

#[test]
fn the_suspend_rules_wait_for_tcon_isusp_after_the_connect() {
    // the bus is idle from 100 ms after the connect; a 10 mA draw is no violation before connect + 1 s, one after it
    let run = |rev: Rev, end: Ps| {
        let mut c = ConnChecker::new(ConnCfg::new(rev, Battery::Good));
        c.ev(&ConnEv::Vbus { t: 0, valid: true });
        c.ev(&ConnEv::Connect { t: 10 * MS });
        c.ev(&ConnEv::Draw { t: 10 * MS, ua: 10_000 });
        c.ev(&ConnEv::BusIdle { t: 110 * MS });
        c.finish(end);
        c
    };
    // 10 mA > ISUSP: PostConnect rule at the 1 s mark applies to an unconfigured device; use a configured one
    let run_cfg = |rev: Rev, end: Ps| {
        let mut c = ConnChecker::new(ConnCfg::new(rev, Battery::Good));
        c.ev(&ConnEv::Vbus { t: 0, valid: true });
        c.ev(&ConnEv::Connect { t: 10 * MS });
        c.ev(&ConnEv::Configured { t: 20 * MS });
        c.ev(&ConnEv::Draw { t: 20 * MS, ua: 10_000 });
        c.ev(&ConnEv::BusIdle { t: 110 * MS });
        c.finish(end);
        c
    };
    let _ = run;
    // ECN: the rule binds at connect + 1 s; the base text binds 10 ms after the bus went idle
    assert!(run_cfg(LATEST, 10 * MS + T_CON_ISUSP).violations().is_empty());
    assert_eq!(ids(&run_cfg(LATEST, 10 * MS + T_CON_ISUSP + 1)), vec!["USB-C6"]);
    assert_eq!(ids(&run_cfg(Rev::BASE.with(Ecn::SuspendCurrent), 110 * MS + T_2SUSP + 1)), vec!["USB-C6"]);
}

#[test]
fn a_draw_that_rises_this_instant_is_not_yet_a_violation() {
    // the device draws 50 mA (above ISUSP, inside the unit load) from `a`, after connect + TCON_ISUSP; two events at `a` judge nothing,
    // the first later instant does
    let run = |end_after: Ps| {
        let mut c = ConnChecker::new(ConnCfg::new(LATEST, Battery::Good));
        let con = 100 * MS;
        let a = con + 2 * SEC;
        c.ev(&ConnEv::Vbus { t: 0, valid: true });
        c.ev(&ConnEv::Draw { t: 0, ua: 500 });
        c.ev(&ConnEv::Connect { t: con });
        c.ev(&ConnEv::Draw { t: con, ua: 500 });
        c.ev(&ConnEv::Draw { t: a, ua: 50_000 });
        c.ev(&ConnEv::Draw { t: a, ua: 50_000 });
        c.finish(a + end_after);
        c
    };
    assert!(run(0).violations().is_empty(), "{}", run(0).violations().iter().map(|v| v.to_string()).collect::<String>());
    assert!(!run(1).violations().is_empty());
}
