// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The NVMe rule checker: a correct driver against the correct controller raises nothing; every rule has a negative (a driver or
//! controller defect) that raises exactly that rule. The exhaustive `match` in [`fault_for`] means a rule without a negative cannot exist.
mod common;
use common::*;
use nvme::checker::Rule;
use nvme::driver::DrvFault;
use nvme::model::{IntrMode, ModelFault, NvmeCfg};
use nvme::regs::CMB_ALL;
use nvme::scenario::Opts;

/// The configuration a defect is exercised in (the aggregation test needs MSI-X vectors; the mask test needs MSI).
pub fn setup(df: DrvFault, mf: ModelFault) -> (NvmeCfg, Opts) {
    if matches!(mf, ModelFault::MsixMaskIgnored | ModelFault::MsixPbaNotSet | ModelFault::MsixUnmaskLost) || df == DrvFault::MsixLateProgram {
        return (NvmeCfg { msix_table: true, ..NvmeCfg::default() }, Opts { msix_table: true, ..Opts::default() });
    }
    if matches!(df, DrvFault::PmrAccessEarly | DrvFault::CmbCqUnsupported | DrvFault::CmbListInHostQueue)
        || matches!(
            mf,
            ModelFault::CmbSzBeforeCre
                | ModelFault::CmbBarShift
                | ModelFault::CbaiNotSet
                | ModelFault::CmbListAccepted
                | ModelFault::CmbIgnoresCmse
                | ModelFault::PmrLostOnReset
                | ModelFault::PmrPowerLoss
                | ModelFault::PmrReadyLate
                | ModelFault::PmrcapReserved
                | ModelFault::PmrcapBirWrong
                | ModelFault::PmrcapNoBarrier
                | ModelFault::PmrcapTuReserved
                | ModelFault::PmrebsReserved
                | ModelFault::PmrebsUnitReserved
        )
    {
        let flags = if df == DrvFault::CmbCqUnsupported { CMB_ALL & !2 } else { CMB_ALL };
        return (NvmeCfg { cmb_kib: 64, cmb_flags: flags, pmr_kib: 64, ..NvmeCfg::default() }, Opts { cmb: true, pmr: true, ..Opts::default() });
    }
    if matches!(df, DrvFault::QueueListEntryOffset | DrvFault::QueueListShort) || mf == ModelFault::QueueListIgnored {
        return (NvmeCfg { cqr: false, mqes: 511, ..NvmeCfg::default() }, Opts { noncontig: true, ..Opts::default() });
    }
    match mf {
        ModelFault::IgnoreMask => (NvmeCfg { intr: IntrMode::Msi, nvec: 1, ..NvmeCfg::default() }, Opts { vectors: 1, intms: true, ..Opts::default() }),
        _ => (NvmeCfg::default(), Opts { coalescing: true, ..Opts::default() }),
    }
}

fn go(df: DrvFault, mf: ModelFault, seed: u64) -> Run {
    let (cfg, o) = setup(df, mf);
    run_cfg(cfg, df, mf, Opts { seed, ..o })
}

#[test]
fn a_correct_session_raises_nothing_msix() {
    let r = run(DrvFault::None, ModelFault::None, 1);
    assert!(r.res.is_ok(), "{}", dump(&r));
    assert_eq!(r.rules, vec![]);
}

#[test]
fn a_correct_session_raises_nothing_msi_single_vector() {
    let o = Opts { vectors: 1, intms: true, ..Opts::default() };
    let r = run_cfg(NvmeCfg { intr: IntrMode::Msi, nvec: 1, ..NvmeCfg::default() }, DrvFault::None, ModelFault::None, o);
    assert!(r.res.is_ok(), "{}", dump(&r));
    assert_eq!(r.rules, vec![]);
}

#[test]
fn a_correct_session_raises_nothing_msix_table() {
    for irq in [false, true] {
        let o = Opts { irq, msix_table: true, ..opts(4) };
        let r = run_cfg(NvmeCfg { msix_table: true, ..NvmeCfg::default() }, DrvFault::None, ModelFault::None, o);
        assert!(r.res.is_ok(), "{}", dump(&r));
        assert_eq!(r.rules, vec![]);
        assert_eq!(r.res.unwrap().msix_masks, 1);
    }
}

#[test]
fn a_correct_session_raises_nothing_with_non_contiguous_queues() {
    for irq in [false, true] {
        let o = Opts { irq, noncontig: true, ..opts(5) };
        let r = run_cfg(NvmeCfg { cqr: false, mqes: 511, ..NvmeCfg::default() }, DrvFault::None, ModelFault::None, o);
        assert!(r.res.is_ok(), "{}", dump(&r));
        assert_eq!(r.rules, vec![]);
        assert_eq!(r.res.unwrap().nc_queues, 1);
    }
}

#[test]
fn a_correct_session_raises_nothing_with_cmb_and_pmr() {
    for irq in [false, true] {
        let o = Opts { irq, cmb: true, pmr: true, ..opts(6) };
        let r = run_cfg(NvmeCfg { cmb_kib: 64, pmr_kib: 64, ..NvmeCfg::default() }, DrvFault::None, ModelFault::None, o);
        assert!(r.res.is_ok(), "{}", dump(&r));
        assert_eq!(r.rules, vec![]);
        let st = r.res.unwrap();
        assert!(st.cmb_cmds >= 6 && st.pmr_checks >= 5, "{st:?}");
    }
}

/// A full session with a PMR of every size from 4 KiB to 8 MiB and every PMRTO / PMRTU corner: nothing is raised, every PMR check runs
/// (first and last dword, readback after disable / enable and a power cycle, data buffer where the region has room), the register-bus base
/// of BAR 2 follows the size, and NRDY takes exactly as long as the model was told to (up to the whole PMRCAP window).
#[test]
fn a_correct_session_raises_nothing_at_every_pmr_size_and_timeout() {
    let mut cases = Vec::new();
    for kib in [4u32, 8, 16, 64, 256, 1024, 2048, 4096, 8192] {
        cases.push(NvmeCfg { pmr_kib: kib, ..NvmeCfg::default() });
    }
    // PMRTO 1 and 255 in both units; the ready time at the first clock, in the middle and at the limit of the window (20 clocks, then
    // the whole 500 ms window; a minute window is 245760 clocks, 255 of them are too long to simulate, so those take the short time)
    for (to, tu, ready) in [(1u8, 0u8, 1u64), (1, 0, 2048), (255, 0, 255 * 2048), (255, 0, 8), (1, 1, 120 * 2048), (1, 1, 8), (255, 1, 8), (2, 1, 20_000)] {
        cases.push(NvmeCfg { pmr_kib: 4, pmr_to: to, pmr_tu: tu, pmr_ready_clks: ready, ..NvmeCfg::default() });
    }
    cases.push(NvmeCfg { pmr_kib: 8192, pmr_to: 255, pmr_tu: 1, ..NvmeCfg::default() });
    cases.push(NvmeCfg { pmr_kib: 64, pmr_ebs_base: 0, pmr_ebs_unit: 0, ..NvmeCfg::default() });
    cases.push(NvmeCfg { pmr_kib: 64, pmr_ebs_base: 0xff_ffff, pmr_ebs_unit: 3, ..NvmeCfg::default() });
    for (i, cfg) in cases.into_iter().enumerate() {
        let desc = format!("case {i}: PMR {} KiB, PMRTO {} PMRTU {} ready {} EBS {} x unit {}", cfg.pmr_kib, cfg.pmr_to, cfg.pmr_tu, cfg.pmr_ready_clks, cfg.pmr_ebs_base, cfg.pmr_ebs_unit);
        let (bytes, base) = (u64::from(cfg.pmr_kib) * 1024, nvme::regs::bar2_base(u64::from(cfg.pmr_kib) * 1024));
        assert_eq!(base, bytes.max(0x10_0000), "{desc}");
        assert!(base + bytes <= 0x100_0000, "{desc}: BAR 2 inside the 24-bit register bus");
        let o = Opts { cmb: false, pmr: true, ..opts(7 + i as u64) };
        let r = run_cfg(cfg, DrvFault::None, ModelFault::None, o);
        assert!(r.res.is_ok(), "{desc}: {}", dump(&r));
        assert_eq!(r.rules, vec![], "{desc}");
        let st = r.res.unwrap();
        // pattern at 0 and 0x100, first and last dword, readback after disable / enable and after the power cycle: at least 9 checks
        assert!(st.pmr_checks >= 9, "{desc}: {st:?}");
    }
}

/// The PMR parameters the model cannot honour are refused when the controller is built.
#[test]
fn a_pmr_the_model_cannot_honour_is_refused() {
    let bad = |c: NvmeCfg| c.check_pmr().is_err();
    assert!(!bad(NvmeCfg::default()), "no PMR is fine");
    for kib in [4u32, 8, 8192] {
        assert!(!bad(NvmeCfg { pmr_kib: kib, ..NvmeCfg::default() }), "{kib} KiB");
    }
    for kib in [1u32, 2, 3, 6, 12, 16384, 8191, 8193] {
        assert!(bad(NvmeCfg { pmr_kib: kib, ..NvmeCfg::default() }), "{kib} KiB");
    }
    let ok = NvmeCfg { pmr_kib: 4, ..NvmeCfg::default() };
    assert!(!bad(NvmeCfg { pmr_to: 255, pmr_tu: 1, ..ok.clone() }));
    assert!(bad(NvmeCfg { pmr_to: 0, ..ok.clone() }));
    assert!(bad(NvmeCfg { pmr_tu: 2, ..ok.clone() }));
    assert!(!bad(NvmeCfg { pmr_ebs_unit: 3, pmr_ebs_base: 0xff_ffff, ..ok.clone() }));
    assert!(bad(NvmeCfg { pmr_ebs_unit: 4, ..ok.clone() }));
    assert!(bad(NvmeCfg { pmr_ebs_base: 0x100_0000, ..ok.clone() }));
    // the ready time is at most the window: 1 unit of 500 ms is 2048 clocks
    assert!(!bad(NvmeCfg { pmr_ready_clks: 2048, ..ok.clone() }));
    assert!(bad(NvmeCfg { pmr_ready_clks: 2049, ..ok.clone() }));
    assert!(!bad(NvmeCfg { pmr_tu: 1, pmr_ready_clks: 120 * 2048, ..ok.clone() }));
    assert!(bad(NvmeCfg { pmr_tu: 1, pmr_ready_clks: 120 * 2048 + 1, ..ok }));
}

/// The session the SV reference controller runs (+NVME_SCEN=min): four I/O queue pairs, PRP, Read / Write / Flush / Compare / Write Zeroes.
#[test]
fn a_correct_reference_subset_session_raises_nothing() {
    for seed in [1u64, 2, 3] {
        let o = Opts { seed, vectors: 1, intms: true, hook: false, minimal: true, ..Opts::default() };
        let r = run_cfg(NvmeCfg { intr: IntrMode::Msi, nvec: 1, ..NvmeCfg::default() }, DrvFault::None, ModelFault::None, o);
        assert!(r.res.is_ok(), "{}", dump(&r));
        assert_eq!(r.rules, vec![]);
        let st = r.res.unwrap();
        assert!(st.compares > 0 && st.zeroes > 0 && st.queues >= 4 && st.dsm == 0 && st.sgls == 0, "{st:?}");
    }
}

#[test]
fn a_correct_session_raises_nothing_interrupt_driven() {
    let o = Opts { irq: true, ..opts(2) };
    let r = run_cfg(NvmeCfg::default(), DrvFault::None, ModelFault::None, o);
    assert!(r.res.is_ok(), "{}", dump(&r));
    assert_eq!(r.rules, vec![]);
    assert!(r.res.unwrap().irqs > 0);
}

/// The defect that must raise `r` (and only `r`).
pub fn fault_for(r: Rule) -> (DrvFault, ModelFault) {
    use DrvFault as D;
    use ModelFault as M;
    match r {
        Rule::EnBeforeAdminQueue => (D::EnableBeforeAq, M::None),
        Rule::AdminQueueWhileEnabled => (D::AqaWhileEnabled, M::None),
        Rule::AdminQueueSize => (D::AqaTooSmall, M::None),
        Rule::AdminQueueAlign => (D::AsqMisaligned, M::None),
        Rule::MpsRange => (D::MpsAboveMax, M::None),
        Rule::CcWhileEnabled => (D::MpsWhileEnabled, M::None),
        Rule::QueueEntrySize => (D::NoQesBeforeQueues, M::None),
        Rule::EnableToggle => (D::EnableWhileReady, M::None),
        Rule::SubmitBeforeReady => (D::DoorbellBeforeReady, M::None),
        Rule::DoorbellStride => (D::StrayDoorbell, M::None),
        Rule::ShutdownQueues => (D::ShnWithoutDeletes, M::None),
        Rule::SubmitAfterShutdown => (D::SubmitAfterShn, M::None),
        Rule::DoorbellRead => (D::ReadDoorbell, M::None),
        Rule::RdyWithinTo => (D::None, M::RdyLate),
        Rule::RdyClearWithinTo => (D::None, M::RdyClearLate),
        Rule::ShutdownWithinTo => (D::None, M::ShutdownLate),
        Rule::AdminQueuePersist => (D::None, M::ResetClearsAq),
        Rule::CapSanity => (D::None, M::CapReserved),
        Rule::VersionDefined => (D::None, M::BadVersion),
        Rule::SqTailRange => (D::SqTailTooBig, M::None),
        Rule::SqFull => (D::SqOverflow, M::None),
        Rule::CqHeadRange => (D::CqHeadTooBig, M::None),
        Rule::CqHeadPast => (D::CqHeadAhead, M::None),
        Rule::DoorbellNoQueue => (D::DoorbellNoQueue, M::None),
        Rule::CidUnique => (D::CidReused, M::None),
        Rule::PsdtReserved => (D::PsdtBad, M::None),
        Rule::SqBeforeCq => (D::SqBeforeCq, M::None),
        Rule::CqDeleteOrder => (D::CqDeleteBeforeSq, M::None),
        Rule::QueueSize => (D::QsizeOverMqes, M::None),
        Rule::QueueId => (D::QidZero, M::None),
        Rule::QueueAlign => (D::QueueBaseMisaligned, M::None),
        Rule::NumQueuesOnce => (D::SetNumQueuesLate, M::None),
        Rule::QueueContiguous => (D::PcClearedCqr, M::None),
        Rule::InterruptVector => (D::IvTooBig, M::None),
        Rule::Prp1Dword => (D::Prp1Unaligned, M::None),
        Rule::Prp2Offset => (D::Prp2Offset, M::None),
        Rule::PrpListAlign => (D::PrpListUnaligned, M::None),
        Rule::PrpListEntry => (D::PrpListEntryOffset, M::None),
        Rule::TransferSize => (D::XferTooBig, M::None),
        Rule::SglSegmentLast => (D::SglSegmentNotLast, M::None),
        Rule::SglLastSegment => (D::SglLastHasSegment, M::None),
        Rule::SglSegmentLength => (D::SglSegLenOdd, M::None),
        Rule::SglType => (D::SglKeyed, M::None),
        Rule::SglCoversTransfer => (D::SglTooShort, M::None),
        Rule::SglDwordAligned => (D::SglByteAligned, M::None),
        Rule::PrpPresent => (D::Prp2Missing, M::None),
        Rule::CqePhase => (D::None, M::PhaseNotInverted),
        Rule::CqeSqId => (D::None, M::WrongSqid),
        Rule::CqeCid => (D::None, M::UnknownCid),
        Rule::CqeSqHead => (D::None, M::SqhdBeyond),
        Rule::StatusDefined => (D::None, M::StatusBogus),
        Rule::CqeReserved => (D::None, M::Dw1Nonzero),
        Rule::NumQueuesMax => (D::NumQueues65535, M::None),
        Rule::LogPageOffset => (D::LogOffsetUnaligned, M::None),
        Rule::AerLimit => (D::AerOverLimit, M::None),
        Rule::FormatLbaf => (D::FormatBadLbaf, M::None),
        Rule::IdentifyNsid => (D::IdentifyNsZero, M::None),
        Rule::FeatureSave => (D::SetFeaturesSv, M::None),
        Rule::FeatureId => (D::UnknownFid, M::None),
        Rule::LogPageId => (D::UnknownLid, M::None),
        Rule::LbaRange => (D::LbaBeyond, M::None),
        Rule::NamespaceId => (D::NsidInactive, M::None),
        Rule::DsmRange => (D::DsmBeyond, M::None),
        Rule::UnsupportedOpcode => (D::UnsupportedIoOpcode, M::None),
        Rule::IrqUnusedVector => (D::None, M::SpuriousIrq),
        Rule::IrqMasked => (D::None, M::IgnoreMask),
        Rule::IrqDisabledQueue => (D::None, M::IrqWhenDisabled),
        Rule::IrqAggTime => (D::None, M::NoCoalesceTimer),
        Rule::IntmsInMsix => (D::IntmsInMsix, M::None),
        Rule::MsixMasked => (D::None, M::MsixMaskIgnored),
        Rule::MsixPending => (D::None, M::MsixPbaNotSet),
        Rule::MsixUnmask => (D::None, M::MsixUnmaskLost),
        Rule::MsixProgrammed => (D::MsixLateProgram, M::None),
        Rule::QueueListEntry => (D::QueueListEntryOffset, M::None),
        Rule::QueueListLength => (D::QueueListShort, M::None),
        Rule::PmrAccessReady => (D::PmrAccessEarly, M::None),
        Rule::CmbQueueSupport => (D::CmbCqUnsupported, M::None),
        Rule::CmbListLocation => (D::CmbListInHostQueue, M::None),
        Rule::PmrReadback => (D::None, M::PmrLostOnReset),
        Rule::PmrReady => (D::None, M::PmrReadyLate),
        Rule::CmbRegisters => (D::None, M::CmbSzBeforeCre),
        Rule::CmbReadback => (D::None, M::CmbBarShift),
        Rule::CmbBaseInvalid => (D::None, M::CbaiNotSet),
        Rule::CntrlType => (D::None, M::CntrlTypeNotReported),
        Rule::IdentifyIndependent => (D::None, M::IndependentReserved),
        Rule::SupportedLists => (D::None, M::LogSupportMissing),
        Rule::CrtoDefined => (D::None, M::CrtoZero),
        Rule::ReadData => (D::None, M::ReadWrongData),
        Rule::CompareResult => (D::None, M::CompareWrong),
        Rule::RangeAccept => (D::None, M::RangeOffByOne),
        Rule::StatusForInvalid => (D::None, M::WrongStatusInvalid),
        Rule::IdentifyEntrySize => (D::None, M::IdentifyBadEntrySize),
        Rule::QueueAlloc => (D::None, M::NumQueuesMore),
        Rule::AerEventType => (D::None, M::AerBadType),
        Rule::SmartCounters => (D::None, M::SmartCounters),
        Rule::IdentifyStrings => (D::None, M::SerialNotAscii),
        Rule::FirmwareRevisionMatch => (D::None, M::FirmwareRevisionMismatch),
        Rule::IdentifyVersion => (D::None, M::IdentifyVersionDiffers),
        Rule::IeeeOui => (D::None, M::OuiZero),
        Rule::ControllerIdRange => (D::None, M::CntlidReserved),
        Rule::ControllerLists => (D::None, M::CntlidNotListed),
        Rule::Rtd3Entry => (D::None, M::Rtd3eExceeded),
        Rule::Rtd3Resume => (D::None, M::Rtd3rExceeded),
        Rule::OaesDefined => (D::None, M::OaesReserved),
        Rule::OptionalEventEnabled => (D::None, M::EventBeforeEnable),
        Rule::CtrattDefined => (D::None, M::CtrattReserved),
        Rule::RpmbBpWriteProtection => (D::None, M::RpmbBpwpsUnspecified),
        Rule::LogPageAttributes => (D::None, M::LpaMlpsClear),
        Rule::FirmwareSlots => (D::None, M::FrmwNoSlots),
        Rule::CompositeTemperature => (D::None, M::CctempBelowWctemp),
        Rule::RecommendedLimits => (D::None, M::AerlLow),
        Rule::PowerStateDescriptor => (D::None, M::PsdRelativeOutOfRange),
        Rule::SubsystemNqn => (D::None, M::NqnNotTerminated),
        Rule::VolatileWriteCache => (D::None, M::VwcFlushBehaviorWrong),
        Rule::FormatAttributes => (D::None, M::FnaBroadcastWrong),
        Rule::IdentifyReserved => (D::None, M::AvsccReserved),
        Rule::OacsFormat => (D::None, M::OacsFormatClear),
        Rule::PmrCapabilitiesDefined => (D::None, M::PmrcapReserved),
        Rule::PmrElasticityDefined => (D::None, M::PmrebsReserved),
    }
}

#[test]
fn every_rule_has_a_negative_that_raises_exactly_it() {
    let mut bad = Vec::new();
    for &r in Rule::ALL {
        let (df, mf) = fault_for(r);
        let run = go(df, mf, 1);
        eprintln!("{}: {df:?} {mf:?} -> {:?} ({:?})", r.id(), run.rules.iter().map(|x| x.id()).collect::<Vec<_>>(), run.res.as_ref().err());
        if run.rules != vec![r] {
            bad.push(format!("{} ({df:?} / {mf:?}): raised {:?}, session {:?}\n{}", r.id(), run.rules.iter().map(|x| x.id()).collect::<Vec<_>>(), run.res.as_ref().err(), dump(&run)));
        }
    }
    assert!(bad.is_empty(), "negatives that did not raise exactly their rule:\n{}", bad.join("\n"));
}

/// Every defect variant (not one per rule) raises exactly its rule, for several seeds; `tools/nvme/faults.tsv` (read by run_all.sh) is
/// generated from the same mapping.
#[test]
fn every_fault_variant_raises_exactly_its_rule_for_20_seeds() {
    let mut tsv = String::from("# kind\tname\trule (generated by crates/nvme/tests/rules.rs; NVME_WRITE_FAULTS=1 regenerates)\n");
    let mut bad = Vec::new();
    for &f in DrvFault::ALL {
        let want = Rule::of_driver_fault(f).unwrap();
        tsv.push_str(&format!("driver\t{f:?}\t{}\n", want.id()));
        for seed in 1..=20u64 {
            let run = go(f, ModelFault::None, seed);
            if run.rules != vec![want] {
                bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
                break;
            }
        }
    }
    for &f in ModelFault::ALL {
        let want = Rule::of_model_fault(f).unwrap();
        tsv.push_str(&format!("model\t{f:?}\t{}\n", want.id()));
        for seed in 1..=20u64 {
            let run = go(DrvFault::None, f, seed);
            if run.rules != vec![want] {
                bad.push(format!("{f:?} seed {seed}: {}", dump(&run)));
                break;
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/nvme/faults.tsv");
    if std::env::var_os("NVME_WRITE_FAULTS").is_some() {
        std::fs::write(path, &tsv).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tools/nvme/faults.tsv (NVME_WRITE_FAULTS=1 regenerates it)"), tsv);
}

#[test]
fn a_correct_session_raises_nothing_for_20_seeds() {
    for seed in 1..=20u64 {
        let r = run(DrvFault::None, ModelFault::None, seed);
        assert!(r.res.is_ok() && r.rules.is_empty(), "seed {seed}: {}", dump(&r));
    }
}

/// The driver defects whose rule the reference-subset session (`+NVME_SCEN=min`, the SV reference controller) reports: computed here,
/// written to `tools/nvme/ref_faults.tsv` (`NVME_WRITE_FAULTS=1`), read by `tools/nvme/run_all.sh` for the `ref` configuration.
#[test]
fn the_driver_defects_the_reference_subset_session_catches() {
    let mut tsv = String::from("# kind\tname\trule (the driver defects that raise exactly their rule in the +NVME_SCEN=min session; generated by crates/nvme/tests/rules.rs, NVME_WRITE_FAULTS=1 regenerates)\n");
    for &f in DrvFault::ALL {
        let want = Rule::of_driver_fault(f).unwrap();
        let mut all = true;
        for seed in 1..=3u64 {
            let o = Opts { seed, vectors: 1, intms: true, hook: false, minimal: true, ..Opts::default() };
            let r = run_cfg(NvmeCfg { intr: IntrMode::Msi, nvec: 1, ..NvmeCfg::default() }, f, ModelFault::None, o);
            all &= r.rules == vec![want];
        }
        if all {
            tsv.push_str(&format!("driver\t{f:?}\t{}\n", want.id()));
        }
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/nvme/ref_faults.tsv");
    if std::env::var_os("NVME_WRITE_FAULTS").is_some() {
        std::fs::write(path, &tsv).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tools/nvme/ref_faults.tsv (NVME_WRITE_FAULTS=1 regenerates it)"), tsv);
    assert!(tsv.lines().count() > 20, "{tsv}");
}
