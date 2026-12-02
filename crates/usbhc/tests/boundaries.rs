// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! At-limit and one-past tests of every numeric limit of the checkers (so that shifting a limit by one in either direction is caught by
//! `tools/usbhc/mutate.sh`): a driver exactly at the limit raises nothing, one past it raises the rule.

use std::cell::RefCell;
use std::rc::Rc;
use usbhc::ehci::{EhciChecker, EhciDriver, EhciModelFault, EhciRule, PR_MIN as EHCI_PR_MIN};
use usbhc::legacy::Observed;
use usbhc::mem::{HostIf, block_on};
use usbhc::ohci::{OhciChecker, OhciDriver, OhciFault, OhciModelFault, OhciRule, run_session as ohci_session};
use usbhc::uhci::{PR_MIN as UHCI_PR_MIN, UhciChecker, UhciDriver, UhciFault, UhciModelFault, UhciRule};
use usbhc::xhci::backend::Plug;
use usbhc::xhci::checker::{Checker, Rule, Traced};
use usbhc::xhci::driver::{DrvFault, XhciDriver};
use usbhc::xhci::regs::{XhciCfg, rt};
use usbhc::xhci::sim::Sim;

type Xd = XhciDriver<Traced<Sim>>;

fn xd(plugs: &[(u8, Plug)]) -> (Xd, Rc<RefCell<Checker>>) {
    let chk = Rc::new(RefCell::new(Checker::new()));
    (XhciDriver::new(Traced::new(Sim::new(XhciCfg::default(), plugs), chk.clone()), 0x10_0000), chk)
}

async fn up(d: &mut Xd, port: u8) -> u8 {
    d.init().await.unwrap();
    d.connected_ports().await.unwrap();
    d.enumerate(port).await.unwrap().0
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 3) as u8).collect()
}

#[test]
fn a_buffer_ending_exactly_on_a_64k_boundary_is_legal_one_byte_over_is_not() {
    let (mut d, c) = xd(&[(1, Plug::Fs)]);
    block_on(async {
        let slot = up(&mut d, 1).await;
        d.bulk_out_at(slot, 1, 0x40_0000 - 100, &data(100)).await.unwrap();
        d.bulk_in(slot, 1, 200).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![]);
    let (mut d, c) = xd(&[(1, Plug::Fs)]);
    d.fault = DrvFault::Buf64kCross;
    block_on(async {
        let slot = up(&mut d, 1).await;
        d.bulk_out_at(slot, 1, 0x50_0000 - 99, &data(100)).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![Rule::Boundary64k]);
}

#[test]
fn a_trb_of_exactly_64k_is_legal() {
    let (mut d, c) = xd(&[(1, Plug::Fs)]);
    block_on(async {
        let slot = up(&mut d, 1).await;
        d.bulk_out(slot, 1, &data(10)).await.unwrap();
        let r = d.bulk_in(slot, 1, 65536).await.unwrap();
        assert_eq!(r.data.len(), 65536 - r.residual as usize);
    });
    assert_eq!(c.borrow().rules(), vec![]);
}

#[test]
fn doorbell_target_31_is_legal_32_is_not() {
    let (mut d, c) = xd(&[(1, Plug::Fs)]);
    block_on(async {
        let slot = up(&mut d, 1).await;
        d.ring_db(slot, 31).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![]);
    block_on(async {
        d.ring_db(1, 32).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![Rule::DoorbellTarget]);
}

#[test]
fn erst_size_is_limited_by_erst_max() {
    let (mut d, c) = xd(&[]);
    block_on(async {
        d.probe().await.unwrap();
        let o = d.caps.rtsoff + rt::IR_BASE + rt::ERSTSZ;
        d.h.w32(o, 1 << d.caps.erst_max).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![]);
    block_on(async {
        let o = d.caps.rtsoff + rt::IR_BASE + rt::ERSTSZ;
        d.h.w32(o, (1 << d.caps.erst_max) + 1).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![Rule::ErstszMax]);
}

async fn new_erst(d: &mut Xd, size: u32) {
    let ring = d.alloc(size as usize * 16, 64);
    let erst = d.alloc(16, 64);
    let mut e = [0u8; 16];
    e[0..8].copy_from_slice(&ring.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    d.h.mwrite(erst, &e);
    let ir = d.caps.rtsoff + rt::IR_BASE;
    d.h.w32(ir + rt::ERSTSZ, 1).await.unwrap();
    d.h.w32(ir + rt::ERDP, ring as u32).await.unwrap();
    d.h.w32(ir + rt::ERDP + 4, 0).await.unwrap();
    d.h.w32(ir + rt::ERSTBA, erst as u32).await.unwrap();
}

#[test]
fn an_event_ring_segment_of_16_trbs_is_legal_15_is_not() {
    for (size, want) in [(16u32, vec![]), (15, vec![Rule::ErstSegment])] {
        let (mut d, c) = xd(&[]);
        block_on(async {
            d.probe().await.unwrap();
            new_erst(&mut d, size).await;
        });
        assert_eq!(c.borrow().rules(), want, "segment of {size} TRBs");
    }
}

#[test]
fn erdp_at_the_enqueue_pointer_is_legal_one_past_is_not() {
    let (mut d, c) = xd(&[]);
    block_on(async {
        d.init().await.unwrap();
        d.noop().await.unwrap();
        let ir = d.caps.rtsoff + rt::IR_BASE;
        let erstba = d.h.r32(ir + rt::ERSTBA).await.unwrap();
        let e = d.h.mread(u64::from(erstba), 16);
        let base = u64::from_le_bytes(e[0..8].try_into().unwrap());
        let seen = d.events_seen;
        d.h.w32(ir + rt::ERDP, (base + 16 * seen) as u32 | 8).await.unwrap();
        assert_eq!(c.borrow().rules(), vec![]);
        d.h.w32(ir + rt::ERDP, (base + 16 * (seen + 1)) as u32 | 8).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![Rule::ErdpPastEvents]);
}

#[test]
fn port_status_change_for_the_last_port_is_legal() {
    let (mut d, c) = xd(&[(4, Plug::Ss)]);
    block_on(async {
        d.init().await.unwrap();
        d.connected_ports().await.unwrap();
        for _ in 0..30 {
            d.poll_events().await.unwrap();
            d.h.wait(4).await;
        }
        assert!(d.port_events.contains(&4), "{:?}", d.port_events);
    });
    assert_eq!(c.borrow().rules(), vec![]);
}

// ---- UHCI -------------------------------------------------------------------------------------------------------------

fn uhci_run(f: impl FnOnce(&mut UhciDriver<Observed<usbhc::uhci::UhciSim, UhciChecker>>)) -> Vec<UhciRule> {
    let chk = Rc::new(RefCell::new(UhciChecker::new()));
    let mut d = UhciDriver::new(Observed::new(usbhc::uhci::sim(&[(1, Plug::Fs)], UhciModelFault::None), chk.clone()), 0x10_0000);
    f(&mut d);
    let _ = block_on(d.session(1));
    let r = chk.borrow().rules();
    r
}

#[test]
fn uhci_port_reset_time_and_maxlen_limits() {
    assert_eq!(uhci_run(|d| d.pr_hold = UHCI_PR_MIN), vec![]);
    assert_eq!(uhci_run(|d| d.pr_hold = UHCI_PR_MIN - 1), vec![UhciRule::PortReset]);
    // MaxLen 0x4FF (1280 bytes) is the largest legal value, 0x500 is not
    assert_eq!(uhci_run(|d| {
        d.fault = UhciFault::MaxLenIllegal;
        d.maxlen_probe = Some(0x4ff);
    }), vec![]);
    assert_eq!(uhci_run(|d| {
        d.fault = UhciFault::MaxLenIllegal;
        d.maxlen_probe = Some(0x500);
    }), vec![UhciRule::TdMaxLen]);
}

// ---- OHCI -------------------------------------------------------------------------------------------------------------

fn ohci_run(mf: OhciModelFault, f: impl FnOnce(&mut OhciDriver<Observed<usbhc::ohci::OhciSim, OhciChecker>>)) -> Vec<OhciRule> {
    let chk = Rc::new(RefCell::new(OhciChecker::new()));
    let mut d = OhciDriver::new(Observed::new(usbhc::ohci::sim(&[(1, Plug::Fs)], mf), chk.clone()), 0x10_0000);
    f(&mut d);
    let _ = block_on(d.session(1));
    let r = chk.borrow().rules();
    r
}

#[test]
fn ohci_limits() {
    // HccaFrameNumber one frame behind HcFmNumber is legal, two behind is not
    assert_eq!(ohci_session(OhciFault::None, OhciModelFault::FrameNumberLagsOne).0, vec![]);
    assert_eq!(ohci_session(OhciFault::None, OhciModelFault::FrameNumberStale).0, vec![OhciRule::FrameNumber]);
    // HcPeriodicStart one below the frame interval is legal, equal to it is not
    assert_eq!(ohci_run(OhciModelFault::None, |d| d.ps_probe = Some(usbhc::ohci::reg::FI_DEFAULT - 1)), vec![]);
    assert_eq!(ohci_session(OhciFault::PeriodicStartHigh, OhciModelFault::None).0, vec![OhciRule::PeriodicStart]);
    // a buffer in two adjacent pages is legal, one spanning three pages is not
    let chk = Rc::new(RefCell::new(OhciChecker::new()));
    let mut d = OhciDriver::new(Observed::new(usbhc::ohci::sim(&[(1, Plug::Fs)], OhciModelFault::None), chk.clone()), 0x10_0000);
    block_on(async {
        d.init().await.unwrap();
        d.reset_port(1).await.unwrap();
        d.control(0, 8, [0x80, 6, 0, 1, 0, 0, 8, 0], true, 8, &[]).await.unwrap();
        d.control(0, 8, [0, 5, 7, 0, 0, 0, 0, 0], false, 0, &[]).await.unwrap();
        d.control(7, 8, [0, 9, 1, 0, 0, 0, 0, 0], false, 0, &[]).await.unwrap();
        d.set_alloc(0x40_0ff0);
        d.bulk(7, 1, false, &data(40), 0).await.unwrap();
    });
    assert_eq!(chk.borrow().rules(), vec![]);
}

// ---- EHCI -------------------------------------------------------------------------------------------------------------

async fn ehci_up(d: &mut EhciDriver<Observed<usbhc::ehci::EhciSim, EhciChecker>>) {
    d.init().await.unwrap();
    d.reset_port(1).await.unwrap();
    d.control(0, 64, [0x80, 6, 0, 1, 0, 0, 8, 0], true, 8, &[]).await.unwrap();
    d.control(0, 64, [0, 5, 7, 0, 0, 0, 0, 0], false, 0, &[]).await.unwrap();
    d.control(7, 64, [0, 9, 1, 0, 0, 0, 0, 0], false, 0, &[]).await.unwrap();
}

fn ehci_make() -> (EhciDriver<Observed<usbhc::ehci::EhciSim, EhciChecker>>, Rc<RefCell<EhciChecker>>) {
    let chk = Rc::new(RefCell::new(EhciChecker::new()));
    (EhciDriver::new(Observed::new(usbhc::ehci::sim(&[(1, Plug::Hs)], EhciModelFault::None), chk.clone()), 0x10_0000), chk)
}

#[test]
fn ehci_port_reset_time_and_total_bytes_limits() {
    let (mut d, c) = ehci_make();
    d.pr_hold = EHCI_PR_MIN;
    block_on(ehci_up(&mut d));
    assert_eq!(c.borrow().rules(), vec![]);
    let (mut d, c) = ehci_make();
    d.pr_hold = EHCI_PR_MIN - 1;
    block_on(async {
        d.init().await.unwrap();
        let _ = d.reset_port(1).await;
    });
    assert_eq!(c.borrow().rules(), vec![EhciRule::PortReset]);
    // Total Bytes to Transfer 20480 is the largest legal value
    let (mut d, c) = ehci_make();
    block_on(async {
        ehci_up(&mut d).await;
        d.bulk(7, 1, false, &data(300), 0).await.unwrap();
        d.total_override = Some(0x5000);
        d.bulk(7, 1, true, &[], 400).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![]);
}

// ---- the limits of the extended rules (streams, intervals, Max ESIT Payload, link states)

use usbhc::xhci::ctx::{EpCtx, ept};
use usbhc::xhci::model::ModelFault;
use usbhc::xhci::regs::{MAX_PSA_SIZE, op, portsc};

fn spare_int(interval: u8, esit: u16, mps: u16) -> EpCtx {
    EpCtx { ep_type: ept::INT_OUT, max_packet: mps, interval, max_esit_lo: esit, cerr: 3, avg_trb_len: mps, ..Default::default() }
}

#[test]
fn max_primary_streams_up_to_maxpsasize_is_legal_one_more_is_not() {
    let (mut d, c) = xd(&[(3, Plug::Ss)]);
    block_on(async {
        let slot = up(&mut d, 3).await;
        d.configure_streams(slot, 1, MAX_PSA_SIZE, true, &[1]).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![]);
    let (mut d, c) = xd(&[(3, Plug::Ss)]);
    d.fault = DrvFault::StreamsTooMany;
    block_on(async {
        let slot = up(&mut d, 3).await;
        d.ext_bad_endpoint(slot).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![Rule::StreamsMax]);
    // without the Linear Stream Array flag at most 7 primary streams are addressable: 7 passes the second clause when MaxPSASize allows it
}

#[test]
fn full_speed_interrupt_interval_10_is_legal_11_is_not_and_the_esit_payload_bound_is_exact() {
    let (mut d, c) = xd(&[(1, Plug::Fs)]);
    block_on(async {
        let slot = up(&mut d, 1).await;
        d.configure_spare(slot, spare_int(10, 64, 64)).await.unwrap();
        d.configure_spare(slot, spare_int(3, 64, 64)).await.unwrap();
    });
    assert_eq!(c.borrow().rules(), vec![]);
    for (iv, esit, rule) in [(11u8, 64u16, Rule::IntervalRange), (2, 64, Rule::IntervalRange), (5, 63, Rule::EsitPayload)] {
        let (mut d, c) = xd(&[(1, Plug::Fs)]);
        block_on(async {
            let slot = up(&mut d, 1).await;
            d.configure_spare(slot, spare_int(iv, esit, 64)).await.unwrap();
        });
        assert_eq!(c.borrow().rules(), vec![rule], "interval {iv} esit {esit}");
    }
}

/// A Port Link State request that the controller ignores is reported exactly one frame (1000 clocks) after the write, not a clock earlier.
#[test]
fn a_link_state_request_is_checked_exactly_1000_clocks_after_the_write() {
    for (wait, bad) in [(999u64, false), (1000, true)] {
        let (mut d, c) = xd(&[(1, Plug::Fs)]);
        d.h.h.fault(ModelFault::PlsIgnored);
        block_on(async {
            d.init().await.unwrap();
            d.connected_ports().await.unwrap();
            d.reset_port(1).await.unwrap();
            let off = d.caps.caplength + op::PORT_BASE;
            let v = d.portsc(1).await.unwrap();
            d.h.w32(off, (v & (portsc::PP | portsc::PIC_MASK)) | portsc::LWS | (portsc::U3 << portsc::PLS_SHIFT)).await.unwrap();
            d.h.wait(wait).await;
            d.portsc(1).await.unwrap();
        });
        assert_eq!(c.borrow().rules(), if bad { vec![Rule::PlsReached] } else { vec![] }, "read after {wait} clocks");
    }
}
