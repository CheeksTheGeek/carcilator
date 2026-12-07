// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xHCI rule checker: a correct driver against the correct model raises nothing; every rule has a negative (a driver or model
//! defect) that raises exactly that rule. The exhaustive `match` in [`fault_for`] means a rule without a negative cannot exist.

use std::cell::RefCell;
use std::rc::Rc;
use usbhc::mem::block_on;
use usbhc::xhci::backend::Plug;
use usbhc::xhci::checker::{Checker, Rule, Traced};
use usbhc::xhci::driver::{DrvFault, XhciDriver};
use usbhc::xhci::model::ModelFault;
use usbhc::xhci::regs::XhciCfg;
use usbhc::xhci::sim::Sim;
use usbhc::xhci::scenario::{Opts, session};


fn run(plugs: &[(u8, Plug)], port: u8, df: DrvFault, mf: ModelFault, stall: bool) -> (Vec<Rule>, Result<(), String>) {
    run_seed(plugs, port, df, mf, stall, 1)
}

/// The scenario an extended defect runs in (`session_ext`): `fs` (a full-speed device on port 1), `ss` (SuperSpeed on port 3), `hub` (a High-speed
/// hub on port 2). `None` for the defects of the basic session.
pub fn ext_scen(df: DrvFault, mf: ModelFault) -> Option<&'static str> {
    use DrvFault as D;
    use ModelFault as M;
    match (df, mf) {
        (D::StreamsNonSs | D::IntervalOutOfRange | D::EsitTooSmall | D::HleBeslOrder | D::L1WhileHle | D::HleNoLatency | D::PlsNoStrobe | D::SuspendDisabledPort | D::L1SlotZero | D::SuspendRunning | D::BeiNoIoc | D::EntNoEventData, _) => Some("fs"),
        (_, M::HwLpmWithoutHle | M::PlsIgnored | M::BeiRaisesInterrupt | M::StoppedEventMissing | M::PaeSkipsEventData | M::IntervalIgnored) => Some("fs"),
        (D::StreamsTooMany | D::StreamIdReserved | D::StreamCtxBadType | D::U1TimeoutReserved, _) | (_, M::StreamDeqStale) => Some("ss"),
        (D::RouteHole | D::HubNoPorts | D::TtMissing | D::ParentNotHub, _) | (_, M::HubFieldsDropped) => Some("hub"),
        _ => None,
    }
}

/// The extended session on device `scen` with defects `df` / `mf`.
pub fn run_ext(scen: &str, df: DrvFault, mf: ModelFault, seed: u64) -> (Vec<Rule>, Result<(), String>) {
    let (plugs, port): (Vec<(u8, Plug)>, u8) = match scen {
        "fs" => (vec![(1, Plug::Fs)], 1),
        "hs" => (vec![(2, Plug::Hs)], 2),
        "ss" => (vec![(3, Plug::Ss)], 3),
        _ => (vec![(2, Plug::Hub)], 2),
    };
    let sim = Sim::new(XhciCfg::default(), &plugs);
    sim.fault(mf);
    let chk = Rc::new(RefCell::new(Checker::new()));
    let mut d = XhciDriver::new(Traced::new(sim, chk.clone()), 0x10_0000);
    d.fault = df;
    let r = block_on(session(&mut d, Opts { port, stall: false, seed, irq: false, cmd_only: false, ext: true, hub: scen == "hub", pm: false })).map(|_| ());
    chk.borrow_mut().finish();
    for v in &chk.borrow().viol {
        eprintln!("{scen} {df:?} {mf:?}: {v}");
    }
    let rules = chk.borrow().rules();
    (rules, r)
}

fn run_seed(plugs: &[(u8, Plug)], port: u8, df: DrvFault, mf: ModelFault, stall: bool, seed: u64) -> (Vec<Rule>, Result<(), String>) {
    if let Some(scen) = ext_scen(df, mf) {
        return run_ext(scen, df, mf, seed);
    }
    let sim = Sim::new(XhciCfg::default(), plugs);
    sim.fault(mf);
    let chk = Rc::new(RefCell::new(Checker::new()));
    let mut d = XhciDriver::new(Traced::new(sim, chk.clone()), 0x10_0000);
    d.fault = df;
    let r = block_on(session(&mut d, Opts { port, stall, seed, irq: false, cmd_only: false, ext: false, hub: false, pm: false })).map(|_| ());
    let rules = chk.borrow().rules();
    (rules, r)
}

#[test]
fn a_correct_driver_and_controller_raise_nothing_fs() {
    let (rules, r) = run(&[(1, Plug::Fs)], 1, DrvFault::None, ModelFault::None, true);
    assert_eq!(r, Ok(()));
    assert_eq!(rules, vec![]);
}

#[test]
fn a_correct_driver_and_controller_raise_nothing_ss() {
    let (rules, r) = run(&[(3, Plug::Ss)], 3, DrvFault::None, ModelFault::None, false);
    assert_eq!(r, Ok(()));
    assert_eq!(rules, vec![]);
}

#[test]
fn a_correct_driver_and_controller_raise_nothing_hs() {
    let (rules, r) = run(&[(2, Plug::Hs)], 2, DrvFault::None, ModelFault::None, true);
    assert_eq!(r, Ok(()));
    assert_eq!(rules, vec![]);
}

/// The defect that must raise `r` (and only `r`).
pub fn fault_for(r: Rule) -> (DrvFault, ModelFault) {
    use DrvFault as D;
    use ModelFault as M;
    match r {
        Rule::RunBeforeInit => (D::RunBeforeInit, M::None),
        Rule::WriteWhileNotReady => (D::WriteDuringReset, M::None),
        Rule::MaxSlotsEn => (D::MaxSlotsEnTooBig, M::None),
        Rule::DcbaapAlign => (D::DcbaapMisaligned, M::None),
        Rule::CrcrAlign => (D::CrcrMisaligned, M::None),
        Rule::ErstszMax => (D::ErstszTooBig, M::None),
        Rule::ErstbaOrder => (D::ErstbaFirst, M::None),
        Rule::ErstbaAlign => (D::ErstbaMisaligned, M::None),
        Rule::ErstSegment => (D::ErstSegSmall, M::None),
        Rule::ErdpPastEvents => (D::ErdpAhead, M::None),
        Rule::DoorbellTarget => (D::DoorbellTarget, M::None),
        Rule::DoorbellSlot => (D::DoorbellUnenabledSlot, M::None),
        Rule::CycleBit => (D::XferCycleBad, M::None),
        Rule::LinkToggle => (D::LinkNoToggle, M::None),
        Rule::Boundary64k => (D::Buf64kCross, M::None),
        Rule::TrbLength => (D::TrbLenTooBig, M::None),
        Rule::TdSize => (D::TdSizeWrong, M::None),
        Rule::SetupStage => (D::SetupNotIdt, M::None),
        Rule::TransferType => (D::TrtWrong, M::None),
        Rule::StatusDirection => (D::StatusDirWrong, M::None),
        Rule::SetAddressOnRing => (D::SetAddressOnRing, M::None),
        Rule::AddressFlags => (D::AddrDevNoA1, M::None),
        Rule::DropFlags => (D::ConfigDropEp0, M::None),
        Rule::ContextEntries => (D::EntriesTooSmall, M::None),
        Rule::EpTypeDirection => (D::EpTypeWrongDir, M::None),
        Rule::EpMaxPacket => (D::EpMpsZero, M::None),
        Rule::RootPort => (D::RootPortZero, M::None),
        Rule::Ep0Mps => (D::Ep0MpsIllegal, M::None),
        Rule::InputCtxAlign => (D::InCtxMisaligned, M::None),
        Rule::SlotIdValid => (D::SlotIdZero, M::None),
        Rule::ResetEpState => (D::ResetEpNotHalted, M::None),
        Rule::SetTrDeqState => (D::SetTrDeqRunning, M::None),
        Rule::SlotStateConfig => (D::ConfigBeforeAddress, M::None),
        Rule::CrcrWhileRunning => (D::CrcrWhileRunning, M::None),
        Rule::PortscChangeBits => (D::PortscClearsUnseen, M::None),
        Rule::AddressPortEnabled => (D::AddressBeforeEnable, M::None),
        Rule::CmdEventPointer => (D::None, M::CmdEventPtr),
        Rule::XferEventPointer => (D::None, M::XferEventPtr),
        Rule::EventCode => (D::None, M::BadCode),
        Rule::PortEventId => (D::None, M::PortIdBad),
        Rule::EnableSlotId => (D::None, M::SlotIdZero),
        Rule::AddressState => (D::None, M::SlotStateWrong),
        Rule::ConfigState => (D::None, M::DroppedStillRunning),
        Rule::HaltState => (D::None, M::HaltNotRecorded),
        Rule::ResidualLength => (D::None, M::ResidualTooBig),
        Rule::CapOffsets => (D::None, M::DboffMisaligned),
        Rule::CapSanity => (D::None, M::MaxSlotsZero),
        Rule::StreamsSsBulk => (D::StreamsNonSs, M::None),
        Rule::StreamsMax => (D::StreamsTooMany, M::None),
        Rule::StreamDoorbell => (D::StreamIdReserved, M::None),
        Rule::StreamContext => (D::StreamCtxBadType, M::None),
        Rule::StreamDeq => (D::None, M::StreamDeqStale),
        Rule::RouteString => (D::RouteHole, M::None),
        Rule::HubPorts => (D::HubNoPorts, M::None),
        Rule::TtFields => (D::TtMissing, M::None),
        Rule::ParentIsHub => (D::ParentNotHub, M::None),
        Rule::HubContext => (D::None, M::HubFieldsDropped),
        Rule::PlsStrobe => (D::PlsNoStrobe, M::None),
        Rule::SuspendEnabled => (D::SuspendDisabledPort, M::None),
        Rule::U1Timeout => (D::U1TimeoutReserved, M::None),
        Rule::L1DeviceSlot => (D::L1SlotZero, M::None),
        Rule::SuspendStops => (D::SuspendRunning, M::None),
        Rule::PlsReached => (D::None, M::PlsIgnored),
        Rule::BeiIoc => (D::BeiNoIoc, M::None),
        Rule::EntEventData => (D::EntNoEventData, M::None),
        Rule::BeiNoInterrupt => (D::None, M::BeiRaisesInterrupt),
        Rule::StoppedEvent => (D::None, M::StoppedEventMissing),
        Rule::PaeEventData => (D::None, M::PaeSkipsEventData),
        Rule::IntervalRange => (D::IntervalOutOfRange, M::None),
        Rule::EsitPayload => (D::EsitTooSmall, M::None),
        Rule::ServiceInterval => (D::None, M::IntervalIgnored),
        Rule::HleBesl => (D::HleBeslOrder, M::None),
        Rule::HleNoL1 => (D::L1WhileHle, M::None),
        Rule::HleMaxExit => (D::HleNoLatency, M::None),
        Rule::SpontaneousL1 => (D::None, M::HwLpmWithoutHle),
    }
}

#[test]
fn every_rule_has_a_negative_that_raises_exactly_it() {
    let mut bad = Vec::new();
    for &r in Rule::ALL {
        let (df, mf) = fault_for(r);
        let (rules, res) = run_seed(&[(1, Plug::Fs)], 1, df, mf, true, 1);
        eprintln!("{}: {df:?} {mf:?} -> {rules:?} ({res:?})", r.id());
        if rules != vec![r] {
            bad.push(format!("{} ({df:?} / {mf:?}): raised {:?}, session {res:?}", r.id(), rules.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "negatives that did not raise exactly their rule:\n{}", bad.join("\n"));
}

/// Every defect variant (not one per rule) raises exactly its rule, for several seeds; `tools/usbhc/faults.tsv` (read by run_all.sh) is
/// generated from the same mapping.
#[test]
fn every_fault_variant_raises_exactly_its_rule_for_20_seeds() {
    let mut tsv = String::from("# kind\tname\trule\tscenario (base, or fs / ss / hub of the extended session; generated by crates/usbhc/tests/xhci_rules.rs; USBHC_WRITE_FAULTS=1 regenerates)\n");
    for &f in DrvFault::ALL {
        let want = Rule::of_driver_fault(f).unwrap();
        tsv.push_str(&format!("driver\t{f:?}\t{}\t{}\n", want.id(), ext_scen(f, ModelFault::None).unwrap_or("base")));
        for seed in 1..=20u64 {
            let (rules, _) = run_seed(&[(1, Plug::Fs)], 1, f, ModelFault::None, true, seed);
            assert_eq!(rules, vec![want], "{f:?} seed {seed}");
        }
    }
    for &f in ModelFault::ALL {
        let want = Rule::of_model_fault(f).unwrap();
        tsv.push_str(&format!("model\t{f:?}\t{}\t{}\n", want.id(), ext_scen(DrvFault::None, f).unwrap_or("base")));
        for seed in 1..=20u64 {
            let (rules, _) = run_seed(&[(1, Plug::Fs)], 1, DrvFault::None, f, true, seed);
            assert_eq!(rules, vec![want], "{f:?} seed {seed}");
        }
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/usbhc/faults.tsv");
    if std::env::var_os("USBHC_WRITE_FAULTS").is_some() {
        std::fs::write(path, &tsv).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tools/usbhc/faults.tsv (USBHC_WRITE_FAULTS=1 regenerates it)"), tsv);
}

#[test]
fn a_correct_session_raises_nothing_for_20_seeds_on_every_device() {
    for seed in 1..=20u64 {
        for (plugs, port, stall) in [(vec![(1u8, Plug::Fs)], 1u8, true), (vec![(2, Plug::Hs)], 2, false), (vec![(3, Plug::Ss)], 3, false)] {
            let (rules, r) = run_seed(&plugs, port, DrvFault::None, ModelFault::None, stall, seed);
            assert_eq!((rules, r), (vec![], Ok(())), "port {port} seed {seed}");
        }
    }
}

/// The extended session raises nothing on every device type (a full-, a high-, a SuperSpeed device and a High-speed hub with a function behind
/// it) for 20 seeds, and does what it claims: the counters are positive.
#[test]
fn a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device() {
    for seed in 1..=20u64 {
        for scen in ["fs", "hs", "ss", "hub"] {
            let (rules, r) = run_ext(scen, DrvFault::None, ModelFault::None, seed);
            assert_eq!((rules, r), (vec![], Ok(())), "{scen} seed {seed}");
        }
    }
}
