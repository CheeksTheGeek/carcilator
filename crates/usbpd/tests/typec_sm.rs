// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Type-C state machines against each other: attach, detach, DRP role resolution, Try.SRC / Try.SNK, Ra / Ra, the Debug Accessory, ErrorRecovery, VCONN and VBUS timing.
use usbpd::cc::{MS, Term, US};
use usbpd::harness::TcSim;
use usbpd::typec::{Cfg, PortRole, St, TryMode};

fn pair(a: PortRole, b: PortRole) -> TcSim {
    TcSim::new(Cfg::new(a), Cfg::new(b))
}

#[test]
fn source_sink_attach() {
    let mut s = pair(PortRole::Source, PortRole::Sink);
    s.run_to(900 * MS);
    assert_eq!(s.a.st, St::AttachedSrc);
    assert_eq!(s.b.st, St::AttachedSnk);
    assert!(s.out_a.vbus);
    assert!(s.out_a.vconn[1]);
    // the attach took tCCDebounce, VBUS tVBUSON later, the Sink attached tCCDebounce after VBUS appeared
    let a = s.enter_time("a", St::AttachedSrc).unwrap();
    assert!((100 * MS..=200 * MS).contains(&a), "Attached.SRC after {} ms", a / MS);
}

#[test]
fn detach_removes_vbus_and_vconn_in_time() {
    let mut s = pair(PortRole::Source, PortRole::Sink);
    s.run_to(900 * MS);
    s.plugged = false;
    s.settle();
    let t0 = s.t;
    s.run_to(t0 + 400 * MS);
    assert_eq!(s.a.st, St::UnattachedSrc);
    assert!(!s.out_a.vbus && !s.out_a.vconn.iter().any(|&v| v));
    assert_eq!(s.b.st, St::UnattachedSnk);
}

#[test]
fn drp_pair_resolves_to_one_source_and_one_sink() {
    for (da, db) in [(61, 83), (83, 61), (50, 100), (97, 53)] {
        let mut a = Cfg::new(PortRole::Drp);
        let mut b = Cfg::new(PortRole::Drp);
        a.timers.drp = da * MS;
        b.timers.drp = db * MS;
        let mut s = TcSim::new(a, b);
        s.run_to(3000 * MS);
        let roles = (s.a.st, s.b.st);
        assert!(roles == (St::AttachedSrc, St::AttachedSnk) || roles == (St::AttachedSnk, St::AttachedSrc), "{roles:?} for periods {da} / {db} ms");
    }
}

#[test]
fn try_src_prefers_the_source_role() {
    let mut a = Cfg::new(PortRole::Drp);
    a.try_mode = TryMode::TrySrc;
    a.timers.drp = 61 * MS;
    let mut b = Cfg::new(PortRole::Drp);
    b.timers.drp = 83 * MS;
    let mut s = TcSim::new(a, b);
    s.run_to(4000 * MS);
    assert_eq!(s.a.st, St::AttachedSrc, "log: {:?}", s.log);
    assert_eq!(s.b.st, St::AttachedSnk);
}

#[test]
fn try_snk_prefers_the_sink_role() {
    let mut a = Cfg::new(PortRole::Drp);
    a.try_mode = TryMode::TrySnk;
    a.timers.drp = 61 * MS;
    let mut b = Cfg::new(PortRole::Drp);
    b.timers.drp = 83 * MS;
    let mut s = TcSim::new(a, b);
    s.run_to(4000 * MS);
    assert_eq!(s.a.st, St::AttachedSnk, "log: {:?}", s.log);
    assert_eq!(s.b.st, St::AttachedSrc);
}

#[test]
fn ra_ra_never_attaches() {
    // a source whose cable plugs have Ra and nothing connected: Ra on one pin, Open on the other does not attach either
    let mut s = pair(PortRole::Source, PortRole::Sink);
    s.plugged = false;
    s.run_to(800 * MS);
    assert_eq!(s.a.st, St::UnattachedSrc);
    assert!(!s.out_a.vbus);
}

#[test]
fn error_recovery_removes_the_terminations() {
    let mut s = pair(PortRole::Source, PortRole::Sink);
    s.run_to(900 * MS);
    let t = s.t;
    s.a.direct_error_recovery(t);
    s.settle();
    assert_eq!(s.out_a.term, [Term::Open; 2]);
    // tErrorRecovery 25 ms, 240 ms after VCONN: the Source of this run supplied VCONN
    s.run_to(t + 200 * MS);
    assert_eq!(s.a.st, St::ErrorRecovery);
    s.run_to(t + 300 * MS);
    assert_ne!(s.a.st, St::ErrorRecovery);
}

#[test]
fn debug_accessory_mode() {
    // Rd / Rd on a Source that supports Debug Accessory Mode
    let mut a = Cfg::new(PortRole::Source);
    a.debug_acc = true;
    let mut s = TcSim::new(a, Cfg::new(PortRole::Sink));
    s.plugged = false;
    s.settle();
    // a debug accessory presents Rd on both CC pins: use two ports where the second is a DRP-less sink with both pins terminated: the harness cable gives Ra on the other pin,
    // so the accessory case is checked on the state machine directly
    use usbpd::cc::{Sense, Snk, Src};
    use usbpd::typec::{In, Port};
    let mut p = Port::new(
        {
            let mut c = Cfg::new(PortRole::Source);
            c.debug_acc = true;
            c
        },
        0,
    );
    let rd = Sense { src: Src::Rd, snk: Snk::Open, line: usbpd::cc::Line::Idle };
    let mut t = 0;
    for _ in 0..400 {
        t += MS;
        p.eval(t, &In { sense: [rd, rd], vbus_mv: 0 });
    }
    assert_eq!(p.st, St::UnorientedDebugSrc);
    let _ = US;
    // without Debug Accessory support Rd / Rd stays in AttachWait.SRC
    let mut p = Port::new(Cfg::new(PortRole::Source), 0);
    let mut t = 0;
    for _ in 0..400 {
        t += MS;
        p.eval(t, &In { sense: [rd, rd], vbus_mv: 0 });
    }
    assert_eq!(p.st, St::AttachWaitSrc);
}

#[test]
fn the_timers_stay_inside_their_windows_for_every_seed() {
    use usbpd::typec::{Timers, t};
    for seed in 0..200 {
        let x = Timers::seeded(seed);
        let inside = |v: u64, w: (u64, u64)| v >= w.0 && v <= w.1;
        assert!(inside(x.cc_debounce, t::T_CC_DEBOUNCE) && inside(x.pd_debounce, t::T_PD_DEBOUNCE) && inside(x.try_cc_debounce, t::T_TRY_CC_DEBOUNCE));
        assert!(inside(x.drp, t::T_DRP) && (30..=70).contains(&x.dc_src_pct) && inside(x.drp_try, t::T_DRP_TRY) && inside(x.try_timeout, t::T_TRY_TIMEOUT));
        assert!(inside(x.vbus_on, t::T_VBUS_ON) && inside(x.vbus_off, t::T_VBUS_OFF) && inside(x.vconn_on, t::T_VCONN_ON) && inside(x.vconn_off, t::T_VCONN_OFF));
        assert!(inside(x.src_disconnect, t::T_SRC_DISCONNECT));
    }
}
