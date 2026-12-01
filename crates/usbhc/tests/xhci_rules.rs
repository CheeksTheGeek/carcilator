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
use usbhc::xhci::trb::cc;

type Drv = XhciDriver<Traced<Sim>>;

/// Everything a driver does in a session; stops at the first error. `stall`: include the STALL / recovery sequence (USB 2.0 device).
async fn session(d: &mut Drv, port: u8, stall: bool) -> Result<(), String> {
    d.init().await?;
    let ports = d.connected_ports().await?;
    if !ports.contains(&port) {
        return Err("no device".into());
    }
    let (slot, _dev, _cfg) = d.enumerate(port).await?;
    d.crcr_poke().await?;
    let has_bulk = d.slot(slot).eps.get(2).is_some_and(|e| e.is_some());
    if has_bulk {
        d.misuse(slot, 2).await?;
    }
    d.misuse(slot, 1).await?;
    // a control IN with a data stage, a vendor control OUT
    let _ = d.control_in(slot, [0x80, 6, 0, 1, 0, 0, 18, 0], 18).await?;
    if has_bulk {
        // a buffer that would span a 64 KB boundary is split into two TRBs
        let data: Vec<u8> = (0..200u32).map(|i| (i * 3) as u8).collect();
        let r = d.bulk_out_at(slot, 1, 0x20_0000 - 0x40, &data).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("bulk OUT {}", r.code));
        }
        let r = d.bulk_in(slot, 1, 1000).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("bulk IN {}", r.code));
        }
        // a multi-TRB TD (TD Size)
        let big: Vec<u8> = (0..900u32).map(|i| (i * 5) as u8).collect();
        let r = d.bulk_out_at(slot, 1, 0x30_0000 - 0x1c0, &big).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("bulk OUT {}", r.code));
        }
        let r = d.bulk_in(slot, 1, 1000).await?;
        if r.data != big && d.h.chk.borrow().rules().is_empty() {
            return Err("loopback data differs".into());
        }
    }
    if stall {
        d.h.h.hub.borrow_mut().stall_ep = Some(1);
        let r = d.bulk_out(slot, 1, &[1, 2, 3]).await?;
        d.h.h.hub.borrow_mut().stall_ep = None;
        if r.code != cc::STALL {
            return Err(format!("expected a STALL, got {}", r.code));
        }
        d.control_nodata(slot, [0x02, 1, 0, 0, 1, 0, 0, 0]).await?;
        d.recover_endpoint(slot, 2).await?;
        let r = d.bulk_out(slot, 1, &[4, 5, 6]).await?;
        if r.code != cc::SUCCESS {
            return Err("after recovery".into());
        }
        let _ = d.bulk_in(slot, 1, 16).await?;
        d.drop_endpoints(slot, &[5]).await?;
    }
    d.disable_slot(slot).await?;
    Ok(())
}

fn run(plugs: &[(u8, Plug)], port: u8, df: DrvFault, mf: ModelFault, stall: bool) -> (Vec<Rule>, Result<(), String>) {
    let sim = Sim::new(XhciCfg::default(), plugs);
    sim.fault(mf);
    let chk = Rc::new(RefCell::new(Checker::new()));
    let mut d = XhciDriver::new(Traced::new(sim, chk.clone()), 0x10_0000);
    d.fault = df;
    let r = block_on(session(&mut d, port, stall));
    let rules = chk.borrow().rules();
    for v in &chk.borrow().viol {
        eprintln!("  {v}");
    }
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
    }
}

#[test]
fn every_rule_has_a_negative_that_raises_exactly_it() {
    let mut bad = Vec::new();
    for &r in Rule::ALL {
        let (df, mf) = fault_for(r);
        let (rules, res) = run(&[(1, Plug::Fs)], 1, df, mf, true);
        eprintln!("{}: {df:?} {mf:?} -> {rules:?} ({res:?})", r.id());
        if rules != vec![r] {
            bad.push(format!("{} ({df:?} / {mf:?}): raised {:?}, session {res:?}", r.id(), rules.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "negatives that did not raise exactly their rule:\n{}", bad.join("\n"));
}
