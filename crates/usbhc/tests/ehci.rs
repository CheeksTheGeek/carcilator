// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EHCI: the driver against the behavioural controller, and the rule checker's negatives (exhaustive over the rule enum).

use usbhc::ehci::{EhciFault, EhciModelFault, EhciRule, run_session};

#[test]
fn a_correct_session_raises_nothing() {
    let (rules, r) = run_session(EhciFault::None, EhciModelFault::None);
    assert_eq!(r, Ok(()));
    assert_eq!(rules, vec![]);
}

fn fault_for(r: EhciRule) -> (EhciFault, EhciModelFault) {
    use EhciFault as D;
    use EhciModelFault as M;
    match r {
        EhciRule::PeriodicBaseAlign => (D::PeriodicBaseMisaligned, M::None),
        EhciRule::AsyncAddrAlign => (D::AsyncAddrMisaligned, M::None),
        EhciRule::AseBeforeAsyncAddr => (D::AseBeforeAsyncAddr, M::None),
        EhciRule::ResetWhileRunning => (D::ResetWhileRunning, M::None),
        EhciRule::PortReset => (D::ShortPortReset, M::None),
        EhciRule::PortscChange => (D::PortscClearsUnseen, M::None),
        EhciRule::QtdAlign => (D::QtdMisaligned, M::None),
        EhciRule::TotalBytes => (D::TotalBytesTooBig, M::None),
        EhciRule::HeadH => (D::HeadWithoutH, M::None),
        EhciRule::SetupQtd => (D::SetupLen9, M::None),
        EhciRule::QtdStatus => (D::StaleStatus, M::None),
        EhciRule::StatusToggle => (D::StatusDt0, M::None),
        EhciRule::EpsValue => (D::EpsReserved, M::None),
        EhciRule::TotalBytesGrew => (D::None, M::TotalBytesGrew),
        EhciRule::HaltedActive => (D::None, M::HaltedKeepsActive),
    }
}

#[test]
fn every_rule_has_a_negative_that_raises_exactly_it() {
    let mut bad = Vec::new();
    for &r in EhciRule::ALL {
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
    for &f in EhciFault::ALL {
        let (rules, _) = run_session(f, EhciModelFault::None);
        assert_eq!(rules, vec![EhciRule::of_driver_fault(f).unwrap()], "{f:?}");
    }
    for &f in EhciModelFault::ALL {
        let (rules, _) = run_session(EhciFault::None, f);
        assert_eq!(rules, vec![EhciRule::of_model_fault(f).unwrap()], "{f:?}");
    }
}
