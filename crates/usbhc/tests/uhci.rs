// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UHCI: the driver against the behavioural controller, and the rule checker's negatives (exhaustive over the rule enum).

use usbhc::uhci::{UhciFault, UhciModelFault, UhciRule, run_session};

#[test]
fn a_correct_session_raises_nothing() {
    let (rules, r) = run_session(UhciFault::None, UhciModelFault::None);
    assert_eq!(r, Ok(()));
    assert_eq!(rules, vec![]);
}

fn fault_for(r: UhciRule) -> (UhciFault, UhciModelFault) {
    use UhciFault as D;
    use UhciModelFault as M;
    match r {
        UhciRule::FlbaseAlign => (D::FlbaseMisaligned, M::None),
        UhciRule::RunBeforeFlbase => (D::RunBeforeFlbase, M::None),
        UhciRule::FrnumWhileRunning => (D::FrnumWhileRunning, M::None),
        UhciRule::PortReset => (D::ShortPortReset, M::None),
        UhciRule::PortscChange => (D::PortscClearsUnseen, M::None),
        UhciRule::TdAlign => (D::TdMisaligned, M::None),
        UhciRule::TdMaxLen => (D::MaxLenIllegal, M::None),
        UhciRule::SetupToggle => (D::SetupToggle1, M::None),
        UhciRule::ToggleFlip => (D::ToggleNoFlip, M::None),
        UhciRule::StaleStatus => (D::StaleStatus, M::None),
        UhciRule::TdPid => (D::BadPid, M::None),
        UhciRule::QhAlign => (D::QhMisaligned, M::None),
        UhciRule::ActLen => (D::None, M::ActLenTooBig),
        UhciRule::StallActive => (D::None, M::StallKeepsActive),
    }
}

#[test]
fn every_rule_has_a_negative_that_raises_exactly_it() {
    let mut bad = Vec::new();
    for &r in UhciRule::ALL {
        let (df, mf) = fault_for(r);
        let (rules, res) = run_session(df, mf);
        if rules != vec![r] {
            bad.push(format!("{} ({df:?} / {mf:?}): raised {:?}, session {res:?}", r.id(), rules.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn every_fault_variant_is_covered() {
    for &f in UhciFault::ALL {
        assert!(UhciRule::of_driver_fault(f).is_some());
        let (rules, _) = run_session(f, UhciModelFault::None);
        assert_eq!(rules, vec![UhciRule::of_driver_fault(f).unwrap()], "{f:?}");
    }
    for &f in UhciModelFault::ALL {
        let (rules, _) = run_session(UhciFault::None, f);
        assert_eq!(rules, vec![UhciRule::of_model_fault(f).unwrap()], "{f:?}");
    }
}
