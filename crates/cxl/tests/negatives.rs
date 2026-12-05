// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative scenario per rule: `negative(rule)` is an exhaustive `match` over `Rule`, so a rule without a negative test cannot exist, and each scenario must
//! report EXACTLY its own rule ID and nothing else. Clean back-to-back runs (positive scenarios) are in the module tests.

mod common;

use common::*;
use cxl::Rule;
use cxl::flex::*;

fn ids_of(c: &FlexChecker) -> Vec<&'static str> {
    c.r.ids()
}

fn base_ctx() -> Ctx {
    Ctx::default()
}

fn flex_neg(rule: Rule) -> Vec<&'static str> {
    use bits::*;
    let ctx = base_ctx();
    let ok_ctx = Ctx { pcie_flit: false, ..ctx };
    let dev = DEV_CAPS & !(LOPT | PBR);
    let f = FlexFaults::default();
    match rule {
        Rule::TsFixedFields => ids_of(&train(dev, dev, ok_ctx, FlexFaults { up_bad_vendor: true, ..f }).0),
        Rule::TsIdentifier => ids_of(&train(dev, dev, ok_ctx, FlexFaults { dp_bad_id: true, ..f }).0),
        Rule::UpRespondsAfterDp => {
            let mut c = FlexChecker::new(ok_ctx, dev);
            c.feed(FlexEv::Ts(Dir::Up, ModTs::new(false, APN_SUPPORTED, false, dev)));
            ids_of(&c)
        }
        Rule::DpTs2Stable => ids_of(&train(dev, dev, ok_ctx, FlexFaults { dp_ts2_flip: SHB, ..f }).0),
        Rule::UpTs2Echo => ids_of(&train(dev, dev, ok_ctx, FlexFaults { up_echo_flip: MEM, dp_ignore_mismatch: true, ..f }).0),
        Rule::IoWithVh => ids_of(&train(dev, dev, ok_ctx, FlexFaults { dp_clear_enable: IO, ..f }).0),
        Rule::PcieCxlExclusive => ids_of(&train(dev, dev, ok_ctx, FlexFaults { dp_extra_enable: PCIE, ..f }).0),
        Rule::No68WithFlit => {
            let c = Ctx { pcie_flit: true, ..ctx };
            ids_of(&train(DEV_CAPS, DEV_CAPS, c, FlexFaults { dp_extra_enable: CXL68, ..f }).0)
        }
        Rule::PbrNeedsFlit => ids_of(&train(dev, dev, ok_ctx, FlexFaults { dp_extra_enable: PBR, ..f }).0),
        Rule::LoptNeedsFlit => ids_of(&train(dev, dev, ok_ctx, FlexFaults { dp_extra_enable: LOPT, ..f }).0),
        Rule::MldFromSwitchUp => {
            let c = Ctx { up: UpKind::SwitchUp, ..ok_ctx };
            ids_of(&train(dev, dev | MLD, c, f).0)
        }
        Rule::SyncHeaderBypassRules => {
            let c = Ctx { retimers: 1, retimer_aware: 0, ..ok_ctx };
            ids_of(&train(dev, dev, c, FlexFaults { dp_extra_enable: SHB, ..f }).0)
        }
        Rule::CxlSpeedFloor => {
            let (mut c, _, _) = train(dev, dev, ok_ctx, f);
            c.feed(FlexEv::L0(50));
            c.feed(FlexEv::LinkUp);
            ids_of(&c)
        }
        Rule::EnableAfterL0 => {
            let (mut c, _, _) = train(dev, dev, ok_ctx, f);
            c.feed(FlexEv::L0(50));
            c.feed(FlexEv::CxlTraffic(Dir::Dn, 50));
            ids_of(&c)
        }
        Rule::VhRcdResolution => {
            let c = Ctx { dp: DpKind::HostErch, up: UpKind::SwitchUp, ..ok_ctx };
            ids_of(&train(dev & !CXL68, dev, c, FlexFaults { dp_clear_enable: PCIE, dp_extra_enable: IO | MEM, ..f }).0)
        }
        Rule::EsrchStatus => {
            let c = Ctx { dp: DpKind::HostErch, up: UpKind::SwitchUp, ..ok_ctx };
            ids_of(&train(dev & !CXL68, dev, c, FlexFaults { up_force_supported: true, ..f }).0)
        }
        Rule::FlitModeResolution => {
            let c = Ctx { pcie_flit: true, ..ctx };
            ids_of(&train(DEV_CAPS & !PBR, DEV_CAPS & !PBR, c, FlexFaults { dp_clear_enable: LOPT, ..f }).0)
        }
        Rule::StreamlinedResolution => {
            let c = ok_ctx;
            ids_of(&train(dev | STREAMLINED, dev, c, FlexFaults { dp_clear_enable: PCIE, dp_extra_enable: IO | MEM, ..f }).0)
        }
        Rule::RetimerPresenceConsistent => {
            let mut c = FlexChecker::new(ok_ctx, dev);
            c.feed(FlexEv::RetimerSampled(1, 0));
            let mut dp = FlexPort::new(Dir::Dn, dev, ok_ctx);
            let mut up = FlexPort::new(Dir::Up, dev, ok_ctx);
            run_b2b(&mut dp, &mut up, &mut c, 400);
            ids_of(&c)
        }
        Rule::FraRetimers => {
            let c = Ctx { retimers: 3, retimer_aware: 0b011, ..ok_ctx };
            ids_of(&train(dev, dev | RT1 | RT2, c, FlexFaults { dp_extra_enable: SHB, ..f }).0)
        }
        Rule::IoThrottle => {
            let (mut c, _, _) = train(dev, dev | IO_THROTTLE, Ctx { pcie_flit: false, ..ctx }, f);
            c.feed(FlexEv::Flit(Dir::Dn, true, 640));
            c.feed(FlexEv::Flit(Dir::Dn, true, 640));
            ids_of(&c)
        }
        Rule::NopHintEncoding => ids_of(&train(dev, dev | (2 << NOP_HINT_SHIFT), ok_ctx, f).0),
        Rule::DegradeKeepsMode => {
            let (mut c, _, _) = train(dev, dev, ok_ctx, f);
            c.feed(FlexEv::L0(320));
            c.feed(FlexEv::Degrade { compatible: false });
            c.feed(FlexEv::CxlTraffic(Dir::Dn, 320));
            ids_of(&c)
        }
        Rule::Phase1Capture => {
            let mut c = FlexChecker::new(ok_ctx, dev);
            c.feed(FlexEv::Ts(Dir::Dn, ModTs::new(false, APN_REQUEST, false, dev)));
            c.feed(FlexEv::Ts(Dir::Up, ModTs::new(false, APN_SUPPORTED, false, dev)));
            c.feed(FlexEv::Ts(Dir::Dn, ModTs::new(true, APN_SUPPORTED, false, dev & !(SHB | LOPT | PBR))));
            ids_of(&c)
        }
        _ => unreachable!("not a Flex Bus rule: {rule:?}"),
    }
}

/// The negative scenario of a rule: the sorted distinct rule IDs it reports.
fn negative(rule: Rule) -> Vec<&'static str> {
    match rule {
        Rule::TsFixedFields
        | Rule::TsIdentifier
        | Rule::UpRespondsAfterDp
        | Rule::DpTs2Stable
        | Rule::UpTs2Echo
        | Rule::IoWithVh
        | Rule::PcieCxlExclusive
        | Rule::No68WithFlit
        | Rule::PbrNeedsFlit
        | Rule::LoptNeedsFlit
        | Rule::MldFromSwitchUp
        | Rule::SyncHeaderBypassRules
        | Rule::CxlSpeedFloor
        | Rule::EnableAfterL0
        | Rule::VhRcdResolution
        | Rule::EsrchStatus
        | Rule::FlitModeResolution
        | Rule::StreamlinedResolution
        | Rule::RetimerPresenceConsistent
        | Rule::FraRetimers
        | Rule::IoThrottle
        | Rule::NopHintEncoding
        | Rule::DegradeKeepsMode
        | Rule::Phase1Capture => flex_neg(rule),
        Rule::FlitCrc
        | Rule::HdrReserved
        | Rule::SlotReserved
        | Rule::SlotFormat
        | Rule::CtlStatic
        | Rule::SzBe
        | Rule::MaxMessages
        | Rule::TightPacking
        | Rule::DataAfterHeader
        | Rule::Rollover
        | Rule::MdhRules
        | Rule::ControlInAllData
        | Rule::ProtocolId
        | Rule::NullFlit
        | Rule::InitFirst
        | Rule::InitAfterRx
        | Rule::InitOnce
        | Rule::InitQuiet
        | Rule::InitParamFields
        | Rule::CreditAccounting
        | Rule::CreditEncoding
        | Rule::AckGranularity
        | Rule::FullAck
        | Rule::RetryBufferRoom
        | Rule::LlcrdForcing
        | Rule::RetryFraming
        | Rule::RetryReqAfterError
        | Rule::RetryReqEseq
        | Rule::RetryNumRetry
        | Rule::RetryAckSent
        | Rule::ReplayContent
        | Rule::RetryTimeout
        | Rule::ViralCrcError
        | Rule::ViralInRetryAck
        | Rule::RetryEscalation => linkneg::ll_neg(rule),
        Rule::IdeMac | Rule::IdeEpoch | Rule::IdeMacWindow | Rule::IdeKeyRefresh => idneg::ide_neg(rule),
        Rule::FlitSeq | Rule::AckNakFlit | Rule::NakOwed | Rule::ReplayFlits | Rule::AckOwed => retryneg::retry_neg(rule),
        Rule::DllFraming
        | Rule::DllLcrc
        | Rule::DllSeqNew
        | Rule::DllDllp
        | Rule::DllAckRange
        | Rule::DllReplay
        | Rule::DllNak
        | Rule::DllAck
        | Rule::DllFlitEnd
        | Rule::DllInit => dllneg::dll_neg(rule),
        Rule::AlmpFormat
        | Rule::AlmpEncoding
        | Rule::ActiveHandshake
        | Rule::FirstAlmpFromDp
        | Rule::FlitsOnlyActive
        | Rule::PmFromUpstream
        | Rule::PmNoStatus68
        | Rule::PmNak256
        | Rule::PmNakWait
        | Rule::PmResponseTime
        | Rule::PmRetry68
        | Rule::PmAbort
        | Rule::UnexpectedAlmp
        | Rule::StatusSync
        | Rule::SyncResolution
        | Rule::MultiVlsm
        | Rule::IoRequired
        | Rule::NoAlmpInPcie
        | Rule::L0pOutstanding
        | Rule::L0pResponseTime
        | Rule::L0pWidth
        | Rule::L0pReach
        | Rule::FlitBoundary
        | Rule::VlsmArcs => linkneg::am_neg(rule),
        Rule::FlitType256
        | Rule::PriorFlitType
        | Rule::CrdEncoding
        | Rule::EmptyFlit
        | Rule::SlotFormat256
        | Rule::DhInHSlot
        | Rule::MaxMessages128
        | Rule::TightPacking256
        | Rule::DhFirstValid
        | Rule::AlmpPlacement256
        | Rule::LoptConsume
        | Rule::FlitCrc256
        | Rule::FlitFec256
        | Rule::CreditAccounting256 => linkneg::x2_neg(rule),
        Rule::DevDvsecHeader
        | Rule::IoCapable
        | Rule::HdmCount
        | Rule::ViralCapable
        | Rule::CacheWbInvCapable
        | Rule::IoEnableReadsOne
        | Rule::ConfigLock
        | Rule::LockReset
        | Rule::Control2Strobes
        | Rule::CacheInvalidRead
        | Rule::ResetStatusClear
        | Rule::InfoValid1s
        | Rule::PmInit100ms
        | Rule::FlexDvsecHeader
        | Rule::FlexControlSampled
        | Rule::FlexStatusMatches
        | Rule::LocatorHeader
        | Rule::LocatorBlockOnce
        | Rule::LocatorFields
        | Rule::LocatorEmpty
        | Rule::BlockInBar
        | Rule::Func0Dvsecs
        | Rule::ClassHwInit
        | Rule::NoIntx
        | Rule::PmVdmFormat
        | Rule::GpfFormat
        | Rule::GpfBarrier
        | Rule::GpfResponds
        | Rule::GpfNoCredit => ioneg::io_neg(rule),
        Rule::SwForwardRoute
        | Rule::SwResponseTag
        | Rule::SwNoForwardMiss
        | Rule::SwCfgRoute
        | Rule::SwMemRoute
        | Rule::SwMemMiss
        | Rule::SwPfRoute
        | Rule::SwIoRoute
        | Rule::SwIoMiss
        | Rule::SwWinRegs
        | Rule::SwBme
        | Rule::SwUpRoute
        | Rule::AcsSrcVal
        | Rule::AcsTransBlock
        | Rule::AcsReqRedirect
        | Rule::AcsCplRedirect
        | Rule::AcsUpFwd
        | Rule::AcsEgress
        | Rule::AcsDirectTrans
        | Rule::AcsRegs
        | Rule::AcsViolation => swneg::sw_neg(rule),
        Rule::SwAltMem
        | Rule::SwAltBus
        | Rule::SwAltBme
        | Rule::SwAltRegs
        | Rule::SwIsaRoute
        | Rule::SwVgaRoute
        | Rule::AcsIoBlock
        | Rule::AcsDspMta
        | Rule::AcsUspMta
        | Rule::AcsUnclaimed
        | Rule::AcsMsgSrcVal
        | Rule::AerStatus
        | Rule::AerHeader
        | Rule::AerRegs => swcases::sw_neg2(rule),
        Rule::AcsMfdReq | Rule::AcsMfdCpl | Rule::AcsMfdRegs | Rule::AcsSingleFn => mfdcases::mfd_neg(rule),
        Rule::D2hReqOpcode
        | Rule::D2hRspOpcode
        | Rule::H2dReqOpcode
        | Rule::H2dRspOpcode
        | Rule::CqidUnique
        | Rule::BuriedState
        | Rule::ReqRspMapping
        | Rule::SnoopRspMapping
        | Rule::SingleDataResponse
        | Rule::SnoopSerialize
        | Rule::SnoopBeforeGo
        | Rule::BogusWrite
        | Rule::CacheFlushedState
        | Rule::GpfQuiesce
        | Rule::WritePullData
        | Rule::M2sReqOpcode
        | Rule::M2sRwdOpcode
        | Rule::MetaEncoding
        | Rule::SnpTypeEncoding
        | Rule::ReqUsage
        | Rule::RwdUsage
        | Rule::NdrOpcode
        | Rule::DrsOpcode
        | Rule::TagMatch
        | Rule::LdIdSld
        | Rule::NxmResponse
        | Rule::BiOpcodes
        | Rule::BiTagMatch
        | Rule::BiBlkAddress
        | Rule::BiConflict
        | Rule::BiOnly256 => tlneg::tl_neg(rule),
        Rule::DecoderCountLimit
        | Rule::Type3HasHdm
        | Rule::CommitChecks
        | Rule::CommitTime
        | Rule::LockOnCommit
        | Rule::CommitOrder
        | Rule::ZeroSizeDecoder
        | Rule::HpaToDpa
        | Rule::LegalInterleave
        | Rule::HdmRsvdBits
        | Rule::DecodeErrorRead
        | Rule::DecodeErrorWrite
        | Rule::HdmEnableSelects
        | Rule::NxmCapable
        | Rule::CapArrayHeader
        | Rule::MailboxType
        | Rule::DevTypeProtocols
        | Rule::DevTypeHdm
        | Rule::TargetRangeType => hdmneg::hdm_neg(rule),
    }
}

#[test]
fn every_rule_has_a_negative_that_reports_exactly_that_rule() {
    let mut bad = vec![];
    for r in Rule::ALL {
        let got = negative(*r);
        if got != vec![r.id()] {
            bad.push(format!("{} {:?}: reported {:?}", r.id(), r, got));
        }
    }
    assert!(bad.is_empty(), "negative scenarios that miss their rule or report others:\n{}", bad.join("\n"));
}
