// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OHCI: the driver against the behavioural controller, and the rule checker's negatives (exhaustive over the rule enum).

use usbhc::ohci::{OhciFault, OhciModelFault, OhciRule, run_session};

#[test]
fn a_correct_session_raises_nothing() {
    let (rules, r) = run_session(OhciFault::None, OhciModelFault::None);
    assert_eq!(r, Ok(()));
    assert_eq!(rules, vec![]);
}

fn fault_for(r: OhciRule) -> (OhciFault, OhciModelFault) {
    use OhciFault as D;
    use OhciModelFault as M;
    match r {
        OhciRule::HccaAlign => (D::HccaMisaligned, M::None),
        OhciRule::Fsmps => (D::FsmpsWrong, M::None),
        OhciRule::PeriodicStart => (D::PeriodicStartHigh, M::None),
        OhciRule::OperationalBeforeHcca => (D::OperationalBeforeHcca, M::None),
        OhciRule::ClfEmptyHead => (D::ClfWithoutHead, M::None),
        OhciRule::StatusChange => (D::StatusClearsUnseen, M::None),
        OhciRule::DescriptorAlign => (D::TdMisaligned, M::None),
        OhciRule::EdMps => (D::MpsZero, M::None),
        OhciRule::SetupToggle => (D::SetupToggle, M::None),
        OhciRule::BufferSpan => (D::BufferSpan, M::None),
        OhciRule::ChainTail => (D::ChainMissesTail, M::None),
        OhciRule::FrameNumber => (D::None, M::FrameNumberStale),
        OhciRule::CompletionCode => (D::None, M::CcNotWritten),
    }
}

#[test]
fn every_rule_has_a_negative_that_raises_exactly_it() {
    let mut bad = Vec::new();
    for &r in OhciRule::ALL {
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
    for &f in OhciFault::ALL {
        let (rules, _) = run_session(f, OhciModelFault::None);
        assert_eq!(rules, vec![OhciRule::of_driver_fault(f).unwrap()], "{f:?}");
    }
    for &f in OhciModelFault::ALL {
        let (rules, _) = run_session(OhciFault::None, f);
        assert_eq!(rules, vec![OhciRule::of_model_fault(f).unwrap()], "{f:?}");
    }
}
