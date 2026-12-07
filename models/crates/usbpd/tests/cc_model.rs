// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CC pin model: what a pin senses for every pair of terminations (USB Type-C R2.5 Tables 4-16, 4-17), the Rp current advertisement, the four-state controls and the cable.
use usbpd::cc::{Cable, Line, PinDrive, RpLevel, Snk, Src, Term, sense};

const RPS: [RpLevel; 3] = [RpLevel::Default, RpLevel::A15, RpLevel::A30];

#[test]
fn a_source_senses_the_partner_termination() {
    for l in RPS {
        let me = PinDrive::of(Term::Rp(l));
        assert_eq!(sense(&me, Some(&PinDrive::of(Term::Rd))).src, Src::Rd);
        assert_eq!(sense(&me, Some(&PinDrive::of(Term::Ra))).src, Src::Ra);
        assert_eq!(sense(&me, Some(&PinDrive::of(Term::Open))).src, Src::Open);
        assert_eq!(sense(&me, None).src, Src::Open);
        // Rp against Rp: both pulled up, SRC.Open
        assert_eq!(sense(&me, Some(&PinDrive::of(Term::Rp(RpLevel::A30)))).src, Src::Open);
    }
}

#[test]
fn a_sink_senses_the_advertised_current() {
    let me = PinDrive::of(Term::Rd);
    for l in RPS {
        assert_eq!(sense(&me, Some(&PinDrive::of(Term::Rp(l)))).snk, Snk::Rp(l));
    }
    for t in [Term::Open, Term::Rd, Term::Ra] {
        assert_eq!(sense(&me, Some(&PinDrive::of(t))).snk, Snk::Open, "{t:?}");
    }
}

#[test]
fn the_rp_codes_and_currents() {
    for (l, c, ua) in [(RpLevel::Default, 1, 80), (RpLevel::A15, 2, 180), (RpLevel::A30, 3, 330)] {
        assert_eq!(l.code(), c);
        assert_eq!(RpLevel::from_code(c), Some(l));
        assert_eq!(l.microamps(), ua);
    }
    assert_eq!(RpLevel::from_code(0), None);
}

#[test]
fn controls_are_four_state() {
    let mut d = PinDrive::of(Term::Rd);
    assert!(d.defined());
    d.x = true;
    assert!(!d.defined());
    assert_eq!(d.term(), None);
    // two terminations at once are a conflict
    let c = PinDrive { rp: 2, rd: true, ..Default::default() };
    assert!(!c.defined());
    // an X on the other end makes the line unknown
    assert_eq!(sense(&PinDrive::of(Term::Rd), Some(&d)).line, Line::Unknown);
}

#[test]
fn the_line_is_idle_high_low_or_a_collision() {
    let mut a = PinDrive::of(Term::Rd);
    let mut b = PinDrive::of(Term::Rp(RpLevel::A30));
    assert_eq!(sense(&a, Some(&b)).line, Line::Idle);
    b.oe = true;
    b.tx = true;
    assert_eq!(sense(&a, Some(&b)).line, Line::Hi);
    b.tx = false;
    assert_eq!(sense(&a, Some(&b)).line, Line::Lo);
    a.oe = true;
    assert_eq!(sense(&a, Some(&b)).line, Line::Conflict);
    assert!(!Line::Idle.bit() && !Line::Lo.bit() && Line::Hi.bit());
}

#[test]
fn the_cable_wires_one_conductor_and_loads_the_vconn_pin_with_ra() {
    let src = [PinDrive::of(Term::Rp(RpLevel::A30)); 2];
    let snk = [PinDrive::of(Term::Rd); 2];
    for (ap, bp) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let cable = Cable { a_pin: ap, b_pin: bp, plug_ra: true };
        let (sa, sb) = cable.sense(&src, &snk);
        for p in 0..2 {
            // the source sees Rd on the wired pin and Ra on the VCONN pin, the sink Rp on the wired pin and nothing on the other
            assert_eq!(sa[p].src, if p == ap { Src::Rd } else { Src::Ra });
            assert_eq!(sb[p].snk, if p == bp { Snk::Rp(RpLevel::A30) } else { Snk::Open });
        }
    }
    // a cable without Ra on the plug leaves the VCONN pin open
    let (sa, _) = Cable { a_pin: 0, b_pin: 0, plug_ra: false }.sense(&src, &snk);
    assert_eq!(sa[1].src, Src::Open);
}
