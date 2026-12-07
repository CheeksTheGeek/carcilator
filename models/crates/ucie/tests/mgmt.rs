// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Management Transport (UCIe 4.0 8.1 / 8.2): the Management Port Message formats of the sideband and the mainband, the Credit Return DWORD, the Management Port Gateway
//! (initialization phase, credits, Encapsulated MTPs) over Management flits on the mainband (Formats 3 .. 6) and over the sideband, and the checker's rules UC-MG1 .. MG4.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{self, Adapter};
use ucie::link::Link;
use ucie::mgchk::MgPath;
use ucie::mpg::{self, Mpm, MpgCfg, Ret};
use ucie::pins::Geometry;

#[test]
fn sideband_and_mainband_mpm_formats_round_trip() {
    let msgs = [
        Mpm::Cap { num_vc: 3, port_id: 0xbeef },
        Mpm::Credit { rxq: 1, a: Some(Ret { vc: 2, resp: true, cr: 0x3ff }), b: Some(Ret { vc: 7, resp: false, cr: 5 }) },
        Mpm::InitDone { rxq: 1 },
        Mpm::Mtp { rxq: 0, vc: 4, resp: true, payload: vec![1, 2, 3, 0xdead_beef_0000_0001] },
    ];
    for m in &msgs {
        let (h, pl) = mpg::sb_encode(m);
        let h = ucie::sb::seal(h, if pl.is_empty() { None } else { Some(pl.iter().fold(0, |a, w| a ^ w)) });
        assert!(ucie::sb::faults(h, if pl.is_empty() { None } else { Some(pl.iter().fold(0, |a, w| a ^ w)) }).is_empty(), "{m:?}");
        let want = if let Mpm::Credit { rxq, a, b } = m { Mpm::Credit { rxq: *rxq, a: *a, b: *b } } else { m.clone() };
        assert_eq!(mpg::sb_decode(h, &pl), Ok(want), "sideband {m:?}");
        assert_eq!(mpg::sb_payload_len(h), Some(pl.len()));
        if !matches!(m, Mpm::Credit { .. }) {
            let q = mpg::mb_encode(m);
            assert_eq!(mpg::mb_decode(&q), Ok(Some((m.clone(), q.len()))), "mainband {m:?}");
        }
    }
    // the sideband header of the Capabilities message: srcid 011b, dstid 111b, opcode 10111b, msgcode 01h
    let (h, _) = mpg::sb_encode(&msgs[0]);
    assert_eq!((h & 0x1f, (h >> 14) & 0xff, (h >> 29) & 7, (h >> 56) & 7), (0b10111, 1, 0b011, 0b111));
    // the CRD: rxqid [0], cr_ret_b [11:2], vc_b [14:12], resp_b [15], cr_ret_a [27:18], vc_a [30:28], resp_a [31]
    let a = Ret { vc: 5, resp: true, cr: 0x155 };
    let b = Ret { vc: 2, resp: false, cr: 0x2aa };
    let d = mpg::crd_encode(1, Some(a), Some(b));
    assert_eq!(d, 1 | 0x2aa << 2 | 2 << 12 | 0x155 << 18 | 5 << 28 | 1 << 31);
    assert_eq!(mpg::crd_decode(d), (1, Some(a), Some(b), true));
    assert!(!mpg::crd_decode(d | 2).3 && !mpg::crd_decode(d | 1 << 16).3, "reserved CRD bits");
    // a QWORD of zeros is a NOP; reserved header bits are format errors
    assert_eq!(mpg::mb_decode(&[0, 0]), Ok(None));
    assert_eq!(mpg::mb_decode(&[mpg::mb_encode(&msgs[2])[0] | 1 << 5]), Err(mpg::Bad::Reserved));
}

fn cfg(vcs: u8) -> MpgCfg {
    MpgCfg::new(vcs)
}

fn run(mut l: Link, sb: bool, max: u64) -> (Link, Checker) {
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    chk.sb_mgmt = sb;
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            break;
        }
    }
    (l, chk)
}

fn link(a: Adapter, b: Adapter) -> Link {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(a);
    l.adb = Some(b);
    l
}

fn text(c: &Checker) -> String {
    c.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_mainband_management_path_initializes_and_carries_mtps_in_every_256b_format() {
    for fmt in [3u8, 4, 5, 6] {
        let (l, c) = run(link(Adapter::with_format(60, fmt).with_mgmt(cfg(2)), Adapter::with_format(60, fmt).with_mgmt(cfg(2))), false, 6_000_000);
        assert!(c.rule_ids().is_empty(), "format {fmt}: {:?}\n{}", c.rule_ids(), text(&c));
        for ad in [l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap()] {
            assert!(ad.done(), "format {fmt}: not done");
            let m = ad.mpg.as_ref().expect("gateway");
            assert!(m.running() && m.idle());
            assert_eq!(m.enabled, Some(2));
            assert_eq!(m.remote_port, Some(0x4a5));
            // 2 VCs x 2 response types x 6 MTPs, none lost, none overflowing the receive queue, every pattern intact
            assert_eq!((m.mtp_rx, m.pat_bad, m.overflow), (24, 0, 0), "format {fmt}");
            assert_eq!(ad.cnt.payload_rx_ok, 60, "the Protocol Layer's flits are unaffected");
        }
        assert!(c.mg_flits > 10, "the checker saw {} Management flits", c.mg_flits);
    }
}

#[test]
fn the_number_of_vcs_is_the_minimum_of_the_two_capabilities() {
    let (l, c) = run(link(Adapter::new(40).with_mgmt(cfg(3)), Adapter::new(40).with_mgmt(cfg(1))), false, 6_000_000);
    assert!(c.rule_ids().is_empty(), "{:?}\n{}", c.rule_ids(), text(&c));
    let (a, b) = (l.ada.as_ref().unwrap().mpg.as_ref().unwrap(), l.adb.as_ref().unwrap().mpg.as_ref().unwrap());
    assert_eq!((a.enabled, b.enabled), (Some(1), Some(1)));
    // VC0 only: 2 response types x 6 MTPs each way
    assert_eq!((a.mtp_rx, b.mtp_rx), (12, 12));
}

#[test]
fn management_transport_needs_both_ends_and_a_256b_flit_format() {
    // only one end advertises it: no gateway
    let (l, c) = run(link(Adapter::new(40).with_mgmt(cfg(2)), Adapter::new(40)), false, 4_000_000);
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    assert!(l.ada.as_ref().unwrap().mpg.is_none() && l.adb.as_ref().unwrap().mpg.is_none());
    // 68B Flit Format: the management protocol is disabled
    let (l, c) = run(link(Adapter::with_format(40, 2).with_mgmt(cfg(2)), Adapter::with_format(40, 2).with_mgmt(cfg(2))), false, 4_000_000);
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    assert!(l.ada.as_ref().unwrap().mpg.is_none());
}

#[test]
fn management_flits_survive_bit_errors_through_the_retry_buffer() {
    let mut l = link(Adapter::new(100).with_mgmt(cfg(2)), Adapter::new(100).with_mgmt(cfg(2)));
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    let mut armed = false;
    for _ in 0..8_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if !armed && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 30) {
            armed = true;
            let t0 = l.t;
            l.a_to_b.flips = (1..8).map(|k| (t0 + 900 * k, 3)).collect();
            l.b_to_a.flips = (1..8).map(|k| (t0 + 1100 * k, 5)).collect();
        }
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            break;
        }
    }
    assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert!(a.done() && b.done());
    assert!(a.cnt.replays + b.cnt.replays > 0 && a.cnt.crc_err + b.cnt.crc_err > 0);
    assert_eq!((a.mpg.as_ref().unwrap().mtp_rx, b.mpg.as_ref().unwrap().mtp_rx), (24, 24));
}

#[test]
fn the_sideband_management_path_carries_mpms_with_data_parity_over_all_payload_words() {
    let (l, c) = run(link(Adapter::new(40).with_sb_mgmt(cfg(2)), Adapter::new(40).with_sb_mgmt(cfg(2))), true, 8_000_000);
    assert!(c.rule_ids().is_empty(), "{:?}\n{}", c.rule_ids(), text(&c));
    for ad in [l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap()] {
        let m = ad.mpg_sb.as_ref().unwrap();
        assert!(ad.done(), "not done");
        assert_eq!((m.enabled, m.mtp_rx, m.pat_bad, m.overflow), (Some(2), 24, 0, 0));
    }
    assert!(c.mg_sb_msgs > 24);
}

#[test]
fn the_sideband_path_is_negotiated_in_mbinit_param_not_declared() {
    let (mut ca, mut cb) = cfgs(Geometry::STD16);
    for c in [&mut ca, &mut cb] {
        c.sfes = true;
        c.mtp = true;
        c.sbfe_neg = true;
    }
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(Adapter::new(40).with_sb_mgmt(cfg(2)));
    l.adb = Some(Adapter::new(40).with_sb_mgmt(cfg(2)));
    let (l, c) = run(l, false, 8_000_000);
    assert!(l.a.sb_mgmt_up() && l.b.sb_mgmt_up(), "SB_MGMT_UP");
    assert!(c.rule_ids().is_empty(), "{:?}\n{}", c.rule_ids(), text(&c));
    assert_eq!(l.ada.as_ref().unwrap().mpg_sb.as_ref().unwrap().mtp_rx, 24);
}

#[test]
fn one_side_without_sfes_runs_no_sbfe_exchange_and_no_mpm_flows() {
    let (mut ca, cb) = cfgs(Geometry::STD16);
    ca.sfes = true;
    ca.mtp = true;
    ca.sbfe_neg = true;
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(Adapter::new(40));
    l.adb = Some(Adapter::new(40));
    let (l, c) = run(l, false, 8_000_000);
    assert!(!l.a.sb_mgmt_up() && !l.b.sb_mgmt_up());
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
}

// ---- the checker on synthetic messages: boundaries of the credit and VC rules ----------------------------------------------------------------------

fn up(vcs: u8, credits: u16) -> MgPath {
    let mut p = MgPath::default();
    for i in 0..2 {
        assert!(p.mpm(i, &Mpm::Cap { num_vc: vcs - 1, port_id: 1 }).is_empty());
    }
    for i in 0..2 {
        for vc in 0..vcs {
            assert!(p.credit(i, 0, Some(Ret { vc, resp: false, cr: credits }), Some(Ret { vc, resp: true, cr: credits })).is_empty());
        }
        assert!(p.mpm(i, &Mpm::InitDone { rxq: 0 }).is_empty());
    }
    p
}

fn mtp(vc: u8, resp: bool, n: usize) -> Mpm {
    Mpm::Mtp { rxq: 0, vc, resp, payload: vec![0; n] }
}

#[test]
fn an_mtp_may_use_exactly_the_credits_it_has() {
    let mut p = up(2, 5);
    assert!(p.mpm(0, &mtp(1, false, 5)).is_empty(), "5 QWORDs with 5 credits");
    assert_eq!(p.mpm(0, &mtp(1, false, 1))[0].0.id(), "UC-MG3", "no credits left");
    // another type still has its credits
    assert!(p.mpm(0, &mtp(1, true, 3)).is_empty());
    assert_eq!(p.mpm(0, &mtp(1, true, 3))[0].0.id(), "UC-MG3", "2 credits left, 3 QWORDs");
    // a credit return gives them back (and saturates at the advertised maximum)
    assert!(p.credit(1, 0, Some(Ret { vc: 1, resp: false, cr: 4 }), None).is_empty());
    assert!(p.mpm(0, &mtp(1, false, 4)).is_empty());
    assert!(p.credit(1, 0, Some(Ret { vc: 0, resp: false, cr: 50 }), None).is_empty());
    assert!(p.mpm(0, &mtp(0, false, 5)).is_empty());
    assert_eq!(p.mpm(0, &mtp(0, false, 1))[0].0.id(), "UC-MG3", "saturated at 5 credits");
}

#[test]
fn a_vc_below_the_minimum_number_of_vcs_is_enabled_and_no_other() {
    let mut p = up(2, 9);
    assert_eq!(p.enabled(), Some(2));
    assert!(p.mpm(1, &mtp(1, true, 2)).is_empty(), "VC 1 of 2");
    assert_eq!(p.mpm(1, &mtp(2, true, 2))[0].0.id(), "UC-MG4", "VC 2 of 2");
    assert_eq!(p.credit(0, 0, Some(Ret { vc: 2, resp: false, cr: 1 }), None)[0].0.id(), "UC-MG4");
    let m = Mpm::Mtp { rxq: 1, vc: 0, resp: false, payload: vec![0] };
    assert_eq!(p.mpm(0, &m)[0].0.id(), "UC-MG4", "RxQ-ID 1 was not negotiated");
}

#[test]
fn infinite_credits_are_legal_only_during_initialization() {
    let mut p = MgPath::default();
    for i in 0..2 {
        p.mpm(i, &Mpm::Cap { num_vc: 0, port_id: 1 });
    }
    for i in 0..2 {
        assert!(p.credit(i, 0, Some(Ret { vc: 0, resp: false, cr: mpg::CREDIT_INFINITE }), Some(Ret { vc: 0, resp: true, cr: 3 })).is_empty());
        p.mpm(i, &Mpm::InitDone { rxq: 0 });
    }
    // infinite credits: any MTP size
    assert!(p.mpm(0, &mtp(0, false, 8)).is_empty());
    assert_eq!(p.credit(0, 0, Some(Ret { vc: 0, resp: true, cr: mpg::CREDIT_INFINITE }), None)[0].0.id(), "UC-MG3");
}

#[test]
fn initialization_order_is_checked() {
    let cap = |i: usize, p: &mut MgPath| p.mpm(i, &Mpm::Cap { num_vc: 0, port_id: 1 });
    // Init Done before the partner's Capabilities, a second Capabilities message, an MTP before the partner's Init Done, Init Done with missing credits
    let mut p = MgPath::default();
    cap(0, &mut p);
    assert_eq!(p.mpm(0, &Mpm::InitDone { rxq: 0 })[0].0.id(), "UC-MG2");
    let mut p = MgPath::default();
    cap(0, &mut p);
    assert_eq!(cap(0, &mut p)[0].0.id(), "UC-MG2");
    let mut p = MgPath::default();
    assert_eq!(p.mpm(0, &Mpm::InitDone { rxq: 0 })[0].0.id(), "UC-MG2", "Capabilities must come first");
    let mut p = MgPath::default();
    cap(0, &mut p);
    cap(1, &mut p);
    assert_eq!(p.mpm(0, &Mpm::InitDone { rxq: 0 })[0].0.id(), "UC-MG2", "no credits were returned");
    let mut q = MgPath::default();
    cap(0, &mut q);
    cap(1, &mut q);
    q.credit(1, 0, Some(Ret { vc: 0, resp: false, cr: 5 }), Some(Ret { vc: 0, resp: true, cr: 5 }));
    // module 1 has not sent Init Done yet: an MTP of module 0 is early
    assert!(q.mpm(0, &mtp(0, false, 2)).iter().any(|f| f.0.id() == "UC-MG2"));
}

#[test]
fn the_flit_of_the_capabilities_message_has_a_zero_credit_return_dword() {
    // synthetic Management flit: build a Format 3 Management flit with Capabilities and a nonzero CRD
    use ucie::flit256::{self, Class};
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_STREAM | d2d::ADV_RETRY | d2d::ADV_STACK0 | d2d::FIN_STD_END | d2d::FIN_MGMT;
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, ucie::seq_table::S_ACTIVE);
    }
    let l = flit256::layout(3, Class::Mgmt).unwrap();
    let mut f = l.put_payload(&mpg::mb_encode(&Mpm::Cap { num_vc: 0, port_id: 1 }).iter().flat_map(|q| q.to_le_bytes()).collect::<Vec<u8>>());
    l.put_crd(&mut f, mpg::crd_encode(0, Some(Ret { vc: 0, resp: false, cr: 3 }), None));
    l.set_header(&mut f, 1 << 6, d2d::FT_MGMT << 6 | 1);
    l.seal(&mut f);
    // the handshake phase: not under test, give both modules their 9 Explicit and 3 Ack flits first
    let e = d2d::build(&[], d2d::Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: d2d::AN_EXPLICIT, seq: 255 });
    let ack = d2d::build(&[], d2d::Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: d2d::AN_ACK, seq: 255 });
    for _ in 0..9 {
        for m in [1, 0] {
            c.feed_flit(m, &e);
            c.feed_flit(m, &ack);
        }
    }
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    c.feed_flit(0, &f);
    assert_eq!(c.rule_ids(), vec!["UC-MG2"]);
}
