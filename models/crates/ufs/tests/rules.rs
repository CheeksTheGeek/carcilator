// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UFS rule checkers: a correct driver, controller and device raise nothing; every defect raises exactly the rule it breaks (and no other,
//! a failed session never counts as a catch). The exhaustive `match` functions mean a defect without a rule cannot exist, and
//! `every_rule_has_a_negative` means a rule without a defect cannot exist.
mod common;
use common::*;
use ufs::dev::DevFault as M;
use ufs::drv::DrvFault as D;
use ufs::hci::HciFault as H;
use ufs::rules::Rule;

pub fn rule_of_drv(f: D) -> Rule {
    use Rule as R;
    match f {
        D::None => unreachable!(),
        D::BadTxnCode => R::TxnCodeDefined,
        D::HdSet => R::HdDdZero,
        D::EhsOnQuery => R::EhsRules,
        D::ReservedSet => R::ReservedZero,
        D::TagReuse => R::TaskTagUnique,
        D::BadCmdSetType => R::CmdSetType,
        D::RwBoth => R::RwFlags,
        D::CmdDsl => R::CmdDslZero,
        D::EdtlWrong => R::EdtlBlocks,
        D::NoReadFlag => R::DirectionFlag,
        D::AttrAca => R::TaskAttr,
        D::BadQueryFunc => R::QueryFunction,
        D::QueryOpMismatch => R::QueryOpcode,
        D::ConcurrentQuery => R::QueryOne,
        D::CmdInSleep => R::NoCmdInSleep,
        D::TmBadFunction => R::TmFunction,
        D::TmParamMismatch => R::TmParams,
        D::RstShort => R::RstWidth,
        D::RstClose => R::RstHigh,
        D::VccSlow => R::VccRamp,
        D::Vccq2Slow => R::Vccq2Ramp,
        D::VccqSlow => R::VccqRamp,
        D::WriteBeforeHce => R::HceFirst,
        D::UicWhileBusy => R::UicReady,
        D::RunStopEarly => R::RunStopReady,
        D::DoorbellStopped => R::DoorbellRunning,
        D::ListBaseMisaligned => R::ListBaseAlign,
        D::UcdbaMisaligned => R::UcdbaAlign,
        D::CtZero => R::UtrdCt,
        D::OcsNotInit => R::UtrdOcsInit,
        D::DirectionMismatch => R::PrdtDirection,
        D::PrdtOdd => R::PrdtEntry,
        D::RuoOdd => R::RespOffset,
        D::Ah8Reserved => R::Ah8Write,
        D::McqEnableOrder => R::McqEnable,
        D::McqTailMisaligned => R::McqTail,
        D::McqQtBusy => R::McqMode,
        D::IaWhileBusy => R::IaWrite,
        D::DoorbellBusySlot => R::DoorbellSlot,
    }
}

pub fn rule_of_dev(f: M) -> Rule {
    use Rule as R;
    match f {
        M::None => unreachable!(),
        M::RejectNone | M::RejectSpurious => R::RejectInvalid,
        M::RejectFlags => R::RejectFormat,
        M::NopInLong => R::UpiuSize,
        M::NopInReserved => R::ReservedZero,
        M::ResponseDd => R::HdDdZero,
        M::ResponseTag => R::RespMatchesReq,
        M::NopInResponse => R::UtpResponseValue,
        M::CmdSetData => R::CmdSetType,
        M::ResidualBoth => R::ResidualFlags,
        M::SenseMissing => R::SenseFormat,
        M::StatusBogus => R::StatusValue,
        M::DataInOffset => R::DataInShape,
        M::DataInHalf => R::DataInBlocks,
        M::DataInBig => R::DataInMax,
        M::ReadFlip => R::ReadData,
        M::DevInfoBit => R::DevInfoReserved,
        M::ResidualOff => R::ResidualMatch,
        M::RttMany => R::RttOutstanding,
        M::RttHalf => R::RttShape,
        M::RttBig => R::RttMax,
        M::ResponseEarly => R::RespAfterData,
        M::NoDFlag => R::DataOutMismatch,
        M::QueryEcho => R::QueryEcho,
        M::QueryCode => R::QueryRespCode,
        M::WriteRoFlag => R::QueryReadOnly,
        M::WriteOnceTwice => R::QueryWriteOnce,
        M::NoIdnCheck => R::QueryIdn,
        M::NoIndexCheck => R::QueryIndex,
        M::NoSelCheck => R::QuerySelector,
        M::ReadWoFlag => R::QueryNotReadable,
        M::SetFlagNoop => R::FlagSemantics,
        M::AttrNoStore => R::AttrReadback,
        M::DescLen => R::DescHeader,
        M::NoValueCheck => R::ValueRange,
        M::SpecVersion => R::SpecVersion,
        M::InitNeverClears => R::InitFlagClears,
        M::QueryFails => R::QuerySuccess,
        M::OpcodeMismatchOk => R::QueryOpcode,
        M::InquiryVersion => R::InquiryData,
        M::CapacityOff => R::CapacityData,
        M::NoRangeCheck => R::LbaRange,
        M::NoUaLu1 | M::UaSticky => R::UnitAttention,
        M::UaOnInquiry => R::UacExempt,
        M::WlunAccepts => R::WlunCommands,
        M::ReportLunsShort => R::ReportLuns,
        M::NoGroupCheck => R::GroupNumber,
        M::UnsupportedOk => R::SenseKey,
        M::SsuNoEffect => R::SsuPowerMode,
        M::SsuAcceptsAll => R::SsuInvalid,
        M::BadPowerMode => R::PowerModeValue,
        M::TmQueryWrong => R::TmService,
        M::TmAbortNoStop => R::TmAbortWrite,
        M::TmNoAnswer => R::TmFunction,
        M::RstNoDetect => R::RstDetect,
        M::RstGlitch => R::RstFilter,
        M::ResetKeepsFlags => R::ResetDefaults,
        M::NopSlow => R::NopResponse,
        M::RpmbMacBad => R::RpmbMac,
        M::RpmbCounterStuck => R::RpmbCounter,
        M::RpmbNonceLost => R::RpmbEcho,
        M::RpmbAcceptsBadMac => R::RpmbAuth,
        M::RpmbAcceptsStale => R::RpmbReplay,
        M::RpmbNoAddressCheck => R::RpmbAddress,
        M::RpmbKeyTwice => R::RpmbKeyOnce,
        M::RpmbReadStale => R::RpmbReadData,
        M::RpmbSwpAcceptsInvalid => R::RpmbSwpParam,
        M::RpmbSwpReadWrong => R::RpmbSwpRead,
        M::RpmbSwpNotEnforced => R::RpmbSwpEnforce,
        M::RpmbSwpPtypeKept => R::RpmbSwpReset,
        M::RpmbPurgeInstant => R::RpmbPurgeStatus,
        M::RpmbPurgeAuthAllowed => R::RpmbPurgeBusy,
        M::RpmbModeAccepted => R::RpmbMode,
        M::RpmbAdvEhsBad => R::RpmbAdvEhs,
    }
}

pub fn rule_of_hci(f: H) -> Rule {
    use Rule as R;
    match f {
        H::None => unreachable!(),
        H::HceSlow => R::HceReady,
        H::OcsWrong => R::OcsReport,
        H::NoCnr => R::CompletionBits,
        H::IaTimerLate => R::IaTimer,
        H::IaCountEarly => R::IaCount,
        H::InterruptCmdNoIs => R::InterruptCmd,
        H::DispatchReverse => R::DispatchOrder,
        H::ResponseNotStored => R::ResponseStored,
        H::DataInMisplaced => R::DataInPlaced,
        H::DataOutCorrupt => R::DataOutBuilt,
        H::UicNoUccs => R::UicComplete,
        H::CountQuery => R::NoCountQuery,
        H::TmNoStore => R::TmComplete,
        H::DataOutExtra => R::RttBeforeData,
        H::DataOutCount => R::DataOutShape,
        H::Ah8Early => R::Ah8Enter,
        H::Ah8Never => R::Ah8Late,
        H::Ah8NoExit => R::Ah8Exit,
        H::McqCqField => R::McqCqEntry,
        H::McqNoTeps => R::McqIrq,
        H::McqCqNoWrap => R::McqPointers,
        H::McqHeadSkip => R::McqPointers,
        H::McqStrictIgnored => R::McqArb,
        H::McqRrStuck => R::McqArb,
        H::McqMacIgnored => R::McqMac,
    }
}

fn go(df: D, mf: M, hf: H, seed: u64) -> Run {
    run(df, mf, hf, seed)
}

/// The same session on a device in Advanced RPMB mode.
fn go_adv(mf: M, seed: u64) -> Run {
    let cfg = ufs::dev::DevCfg { rpmb_adv: true, ..ufs::dev::DevCfg::default() };
    run_cfg(cfg, D::None, mf, H::None, &ufs::scen::Opts { seed, rpmb_adv: true, ..ufs::scen::Opts::default() })
}

/// The RPMB defects that apply to the Advanced mode device (every one but those of the Normal mode path of the old checks).
fn is_rpmb(f: M) -> bool {
    rule_of_dev(f).id().starts_with("UFS-R")
}

#[test]
fn a_correct_session_raises_nothing_for_20_seeds() {
    for seed in 1..=20u64 {
        let r = go(D::None, M::None, H::None, seed);
        assert!(r.res.is_ok() && r.rules.is_empty(), "seed {seed}: {}", dump(&r));
        let r = go_adv(M::None, seed);
        assert!(r.res.is_ok() && r.rules.is_empty(), "Advanced RPMB seed {seed}: {}", dump(&r));
    }
}

/// The same for one seed (the mutation run skips the `20_seeds` tests): every defect raises exactly its rule.
#[test]
fn every_defect_raises_exactly_its_rule() {
    defects_raise_their_rule(1);
}

/// The same for three more seeds (the mutation run skips the `20_seeds` tests, a different seed changes the data, the tags and the interleaving).
#[test]
fn every_defect_raises_exactly_its_rule_on_other_seeds() {
    for seed in [2, 5, 11] {
        defects_raise_their_rule(seed);
    }
}

fn defects_raise_their_rule(seed: u64) {
    let mut bad = Vec::new();
    for &f in D::ALL {
        let run = go(f, M::None, H::None, seed);
        if run.rules != vec![rule_of_drv(f)] {
            bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
        }
    }
    for &f in M::ALL.iter().filter(|&&f| f != M::RpmbAdvEhsBad) {
        let run = go(D::None, f, H::None, seed);
        if run.rules != vec![rule_of_dev(f)] {
            bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
        }
    }
    for &f in H::ALL {
        let run = go(D::None, M::None, f, seed);
        if run.rules != vec![rule_of_hci(f)] {
            bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
        }
    }
    // Advanced RPMB mode: the same session in the other mode, the RPMB defects
    let run = go_adv(M::None, seed);
    if !(run.res.is_ok() && run.rules.is_empty()) {
        bad.push(format!("Advanced RPMB, no defect: {}", dump(&run)));
    }
    for &f in M::ALL.iter().filter(|&&f| is_rpmb(f)) {
        let run = go_adv(f, seed);
        if run.rules != vec![rule_of_dev(f)] {
            bad.push(format!("Advanced RPMB {f:?}: {}", dump(&run)));
        }
    }
    // Normal mode: the Advanced EHS defect has nothing to break
    for &f in M::ALL.iter().filter(|&&f| is_rpmb(f) && f != M::RpmbAdvEhsBad) {
        let run = go(D::None, f, H::None, seed);
        if run.rules != vec![rule_of_dev(f)] {
            bad.push(format!("Normal RPMB {f:?}: {}", dump(&run)));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn every_rule_has_a_negative() {
    let mut have: Vec<Rule> = D::ALL.iter().map(|&f| rule_of_drv(f)).collect();
    have.extend(M::ALL.iter().map(|&f| rule_of_dev(f)));
    have.extend(H::ALL.iter().map(|&f| rule_of_hci(f)));
    let missing: Vec<&str> = Rule::ALL.iter().filter(|r| !have.contains(r)).map(|r| r.id()).collect();
    assert!(missing.is_empty(), "rules without a defect that raises them: {missing:?}");
}

/// Every defect raises exactly its rule for 20 seeds; `tools/ufs/faults.tsv` (read by run_all.sh) is generated from the same mapping.
#[test]
fn every_fault_variant_raises_exactly_its_rule_for_20_seeds() {
    let mut tsv = String::from("# kind\tname\trule (generated by crates/ufs/tests/rules.rs; UFS_WRITE_FAULTS=1 regenerates)\n");
    let mut bad = Vec::new();
    for &f in D::ALL {
        let want = rule_of_drv(f);
        tsv.push_str(&format!("drv\t{f:?}\t{}\n", want.id()));
        for seed in 1..=20u64 {
            let run = go(f, M::None, H::None, seed);
            if run.rules != vec![want] {
                bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
                break;
            }
        }
    }
    for &f in M::ALL {
        let want = rule_of_dev(f);
        tsv.push_str(&format!("dev\t{f:?}\t{}\n", want.id()));
        for seed in 1..=20u64 {
            let run = if f == M::RpmbAdvEhsBad { go_adv(f, seed) } else { go(D::None, f, H::None, seed) };
            if run.rules != vec![want] {
                bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
                break;
            }
        }
    }
    for &f in M::ALL.iter().filter(|&&f| is_rpmb(f)) {
        let want = rule_of_dev(f);
        for seed in 1..=20u64 {
            let run = go_adv(f, seed);
            if run.rules != vec![want] {
                bad.push(format!("Advanced RPMB {f:?} seed {seed}: {}", dump(&run)));
                break;
            }
        }
    }
    for &f in H::ALL {
        let want = rule_of_hci(f);
        tsv.push_str(&format!("hci\t{f:?}\t{}\n", want.id()));
        for seed in 1..=20u64 {
            let run = go(D::None, M::None, f, seed);
            if run.rules != vec![want] {
                bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
                break;
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/ufs/faults.tsv");
    if std::env::var_os("UFS_WRITE_FAULTS").is_some() {
        std::fs::write(path, &tsv).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tools/ufs/faults.tsv (UFS_WRITE_FAULTS=1 regenerates it)"), tsv);
}
