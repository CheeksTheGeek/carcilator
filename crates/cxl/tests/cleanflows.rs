// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Clean flows that reach the checks of rules which the negative scenarios only exercise with the failing condition: every check must also be evaluated and found true by a
//! legal run (a mutant that makes the check always fail is then caught by a clean test; without these the negative's expected ID would hide it).

mod common;

use common::ioneg::*;
use common::linkneg::*;
use common::tlneg::*;
use common::*;
use cxl::armux::*;
use cxl::cfg::*;
use cxl::chk256::*;
use cxl::flex::*;
use cxl::iochk::*;
use cxl::msg::Kind;
use cxl::tl::opc::*;
use pcie_flit::tlp::FmTlp;

fn base() -> Ctx {
    Ctx { pcie_flit: false, ..Ctx::default() }
}

#[test]
fn multi_logical_device_from_an_endpoint() {
    // CXL-FB11: an endpoint Upstream Port (not a switch) may advertise MLD
    let dev = DEV_CAPS & !(bits::LOPT | bits::PBR);
    let (c, ..) = train(dev | bits::MLD, dev | bits::MLD, base(), FlexFaults::default());
    assert!(c.r.is_clean(), "{:?}", c.r.v);
}

#[test]
fn streamlined_port_against_a_plain_port() {
    // CXL-FB18: the resolution Table 6-14 gives (no CXL mode) is what both sides do
    let dev = DEV_CAPS & !(bits::LOPT | bits::PBR);
    let (c, ..) = train(dev | bits::STREAMLINED, dev, base(), FlexFaults::default());
    assert!(c.r.is_clean(), "{:?}", c.r.v);
}

#[test]
fn flex_bus_control_is_sampled_at_detect() {
    // CXL-FB / IO15: software changes the Control register after Detect; the physical layer keeps advertising the sampled value
    let mut h = Host::new(DevType::Type3, CfgFaults::default());
    h.advance(MS);
    h.enumerate();
    h.wr(OFF_FLEX_DVSEC + flex::CTRL, flex::CTL_MEM as u32, 0x3);
    h.cfg.leave_detect();
    h.chk.feed(IoEv::DetectExit);
    h.wr(OFF_FLEX_DVSEC + flex::CTRL, (flex::CTL_MEM | flex::CTL_68B_VH) as u32, 0x3);
    h.chk.feed(IoEv::Detect { adv: adv_of(h.cfg.flex_ctrl_effective()) });
    assert!(h.chk.r.is_clean(), "{:?}", h.chk.r.v);
}

#[test]
fn pm_vdm_of_the_right_format() {
    // CXL-IO25: Vendor Defined Type 0 with data, vendor ID 1E98h, VDM code 68h, 16 bytes of payload
    let mut h = Host::new(DevType::Type3, CfgFaults::default());
    let t = FmTlp::message(0x0200, 0x7E, 4, &[7u8; 16], 0x1E98_0000, 0x0000_0068);
    h.chk.feed(IoEv::Tlp(Dir::Up, t.encode().expect("tlp")));
    assert!(h.chk.r.is_clean(), "{:?}", h.chk.r.v);
}

#[test]
fn lopt_halves_consumed_in_order() {
    // CXL-XF11: even half then odd half of a flit whose CRC passed, once each
    let mut c = Chk256::new(true);
    c.feed(X2Ev::Consume { dir: Dir::Dn, seq: 5, half: 0, crc_ok: true, replayed: false });
    c.feed(X2Ev::Consume { dir: Dir::Dn, seq: 5, half: 1, crc_ok: true, replayed: false });
    assert!(c.r.is_clean(), "{:?}", c.r.v);
}

#[test]
fn vlsm_resolution_clean_cases() {
    let dn = Dir::Dn;
    let up = Dir::Up;
    // CXL-AM16: the request to the physical layer is the one Table 5-2 gives for the states of the vLSMs
    let mut l = up_link(false);
    l.chk.feed(AmEv::PhyRequest(dn, resolve_multi(Vlsm::Active, Vlsm::Active)));
    l.chk.feed(AmEv::PhyRequest(up, resolve_multi(Vlsm::Active, Vlsm::Active)));
    assert!(l.chk.r.is_clean(), "{:?}", l.chk.r.v);
    // CXL-AM15: after Recovery both vLSMs report Active in the Status exchange: the vLSM goes Active
    let mut l = up_link(false);
    for d in [dn, up] {
        l.chk.feed(AmEv::RecoveryEnter(d));
        l.chk.feed(AmEv::RecoveryExit(d));
    }
    l.chk.feed(AmEv::State(dn, 1, Vlsm::Retrain));
    l.chk.feed(AmEv::Tx(dn, st(enc::ACTIVE, 1), true));
    l.chk.feed(AmEv::Tx(up, st(enc::ACTIVE, 1), true));
    l.chk.feed(AmEv::Rx(dn, st(enc::ACTIVE, 1), true));
    l.chk.feed(AmEv::Rx(up, st(enc::ACTIVE, 1), true));
    l.chk.feed(AmEv::State(dn, 1, Vlsm::Active));
    assert!(l.chk.r.is_clean(), "{:?}", l.chk.r.v);
}

#[test]
fn bogus_data_for_a_dirty_evict() {
    // CXL-CA12: bogus data is legal for the WritePull of a request that is not a write (a DirtyEvict of a line a snoop took away)
    let mut t = Tl::new();
    t.send(d2h_req(RD_OWN, 1, 0x1000));
    t.send(go(1, ST_M));
    t.send(d2h_req(DIRTY_EVICT, 2, 0x1000));
    t.send(h2d_rsp(GO_WRITE_PULL, 2, 5));
    t.send(d2h_dh(5, true));
    t.0.finish();
    assert!(t.0.r.is_clean(), "{:?}", t.0.r.v);
    let _ = Kind::D2hDh;
}
