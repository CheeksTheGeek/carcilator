// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mini DisplayPort 1.0 connector assignments and assembly wiring (`dp::mdp`): the continuity of Figures 2-8 .. 2-11 against Tables 2-1, 2-2 and the full size pinouts, and the
//! mutations of each figure (a swapped pair, a wire on pin 20 of a cable, a missing wire) that the checker must report.

use dp::mdp::*;

#[test]
fn the_figures_are_continuous() {
    assert_eq!(check_wiring(End::MdpSrc, End::MdpSink, &FIG_2_8, false), Vec::<String>::new());
    assert_eq!(check_wiring(End::MdpSrc, End::DpSink, &FIG_2_9, false), Vec::<String>::new());
    assert_eq!(check_wiring(End::DpSrc, End::MdpSink, &FIG_2_10, false), Vec::<String>::new());
    // the adaptor (Figure 2-11) joins the mini plug to the full size connector of the SAME role, with all 20 signals including DP_PWR
    assert_eq!(check_wiring(End::MdpSrc, End::DpSrc, &FIG_2_11, true), Vec::<String>::new());
}

#[test]
fn a_defective_assembly_is_caught() {
    for (near, far, fig) in [(End::MdpSrc, End::MdpSink, &FIG_2_8), (End::MdpSrc, End::DpSink, &FIG_2_9), (End::DpSrc, End::MdpSink, &FIG_2_10)] {
        // polarity inversion of lane 0: the far pins of its (p) and (n) wires swapped
        let mut w = fig.to_vec();
        let t = w[1].1;
        w[1].1 = w[2].1;
        w[2].1 = t;
        assert!(!check_wiring(near, far, &w, false).is_empty());
        // a wire on pin 20 of a cable
        let mut w = fig.to_vec();
        w[19].1 = Some(20);
        assert!(check_wiring(near, far, &w, false).iter().any(|m| m.contains("DP_PWR")));
        // two wires to one far pin
        let mut w = fig.to_vec();
        w[3].1 = w[4].1;
        assert!(!check_wiring(near, far, &w, false).is_empty());
        // a missing wire
        assert!(!check_wiring(near, far, &fig[..19], false).is_empty());
    }
    // the adaptor must wire pin 20
    let mut w = FIG_2_11.to_vec();
    w[19].1 = None;
    assert!(!check_wiring(End::MdpSrc, End::DpSrc, &w, true).is_empty());
}

#[test]
fn the_tables_hold_each_signal_once() {
    for e in [End::MdpSrc, End::MdpSink, End::DpSrc, End::DpSink] {
        let t = table(e);
        for n in 0..4u8 {
            for p in [true, false] {
                assert_eq!(t.iter().filter(|s| **s == Sig::L(n, p)).count(), 1, "{e:?} lane {n}");
            }
        }
        for s in [Sig::Hpd, Sig::Cfg(1), Sig::Cfg(2), Sig::Pwr, Sig::Aux(true), Sig::Aux(false)] {
            assert_eq!(t.iter().filter(|x| **x == s).count(), 1, "{e:?} {s:?}");
        }
        assert_eq!(t.iter().filter(|s| **s == Sig::Gnd).count(), 6, "{e:?} grounds");
        assert_eq!(t[19], Sig::Pwr);
    }
}
