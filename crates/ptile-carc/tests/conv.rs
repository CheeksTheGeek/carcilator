// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TLP <-> PG213 item conversions the shell is built on: what the application sends comes out of the inner core as the same
//! TLP, what the core delivers comes out on the RX interface as the same TLP.

use pcie4_axis::{cq_descriptor_from_tlp, rc_descriptor_from_tlp, tlp as t, CqItem, RcDesc, RcErrorCode, RcItem, RqItem};
use ptile_axis::Tlp;
use ptile_carc::conv;

fn mrd(addr: u64, n: u16, tag: u8, rid: u16) -> Vec<u32> {
    let dw0 = t::make_dw0(u8::from(addr >> 32 != 0), 0, 0, 0, 0, false, false, t::length_field(n));
    let dw1 = u32::from(rid) << 16 | u32::from(tag) << 8 | 0xf0 | 0xf;
    if addr >> 32 != 0 { vec![dw0, dw1, (addr >> 32) as u32, addr as u32] } else { vec![dw0, dw1, addr as u32] }
}

#[test]
fn cq_item_becomes_the_request_tlp_with_its_bar_and_function() {
    for addr in [0x8000_1000u64, 0x1_8000_1000] {
        let h = mrd(addr, 16, 0x2a, 0x0100);
        let desc = cq_descriptor_from_tlp(&h, 2, 16, 0).expect("desc");
        let it = CqItem { desc, payload: vec![], first_be: 0xf, last_be: 0xf, ..Default::default() };
        let tl = conv::tlp_from_cq(&it, &conv::FnMap::default(), 0).expect("tlp");
        assert_eq!(tl.hdr, h, "header at {addr:#x}");
        assert_eq!((tl.bar, tl.func), (2, 0));
    }
}

#[test]
fn rc_item_becomes_the_completion_tlp() {
    // CplD for tag 7, 5 DWs, byte count 20, lower address 0x24, to requester 0x0100 from completer 0x0000
    let hdr = vec![t::make_dw0(2, 0b01010, 0, 0, 0, false, false, 5), 20, 0x0100 << 16 | 7 << 8 | 0x24];
    let d = rc_descriptor_from_tlp(&hdr, RcErrorCode::Normal, true).expect("rc");
    let payload: Vec<u32> = (0..5).map(|i| 0x100 + i).collect();
    let tl = conv::tlp_from_rc(&RcItem { desc: d, payload: payload.clone(), payload_dw_offset: 0, discontinue: false }, &conv::FnMap::default(), 0);
    assert_eq!(tl.hdr, hdr);
    assert_eq!(tl.data, payload);
    let rd = RcDesc::unpack(&d);
    assert_eq!((rd.tag, rd.requester_id), (7, 0x0100));
}

#[test]
fn completion_and_request_tlps_become_cc_and_rq_items() {
    let cpl = Tlp {
        hdr: vec![t::make_dw0(2, 0b01010, 0, 0, 0, false, false, 2), 8 | 3 << 16, 0x0100 << 16 | 9 << 8 | 0x10],
        data: vec![1, 2],
        ..Default::default()
    };
    let cc = conv::cc_from_tlp(&cpl, &conv::FnMap::default(), 0).expect("cc");
    let d = pcie4_axis::CcDesc::unpack(&cc.desc);
    assert_eq!((d.dword_count, d.byte_count, d.lower_addr, d.tag, d.requester_id, d.target_function), (2, 8, 0x10, 9, 0x0100, 3));
    let w = Tlp { hdr: vec![t::make_dw0(2, 0, 0, 0, 0, false, false, 2), 0x0000_00ff, 0x9000_0000], data: vec![5, 6], ..Default::default() };
    let rq: RqItem = conv::rq_from_tlp(&w, 3, &conv::FnMap::default(), 0).expect("rq");
    assert_eq!((rq.first_be, rq.last_be, rq.payload.len()), (0xf, 0xf, 2));
    assert!(conv::is_completion(cpl.hdr[0]) && !conv::is_completion(w.hdr[0]));
}

fn multi() -> pcie4_carc::cfg::MultiCfg {
    pcie4_carc::cfg::MultiCfg {
        pfs: 2,
        vfs: [4, 2, 0, 0],
        vfs_hi: [0; 4],
        vf_device_id: 0xe0f0,
        vf_bars: Default::default(),
        vf_msix_table_size: 16,
        vf_msix_table_off: 0xe000,
        vf_msix_pba_off: 0xf800,
    }
}

#[test]
fn function_numbers_map_to_pf_and_vf_and_back() {
    let fm = conv::FnMap(Some(multi()));
    // ARI numbers: PFs 0..3, then the VFs of PF0 (4..7), of PF1 (8, 9)
    assert_eq!(fm.split(1), (1, false, 0));
    assert_eq!(fm.split(6), (0, true, 2));
    assert_eq!(fm.split(9), (1, true, 1));
    for f in [0u16, 1, 4, 7, 8, 9] {
        let (pf, vfa, vf) = fm.split(f);
        assert_eq!(fm.join(pf, vfa, vf), Some(f));
    }
    assert_eq!(fm.join(0, true, 4), None, "PF0 has 4 VFs: numbers 0..3");
    assert_eq!(fm.join(2, false, 0), None, "two PFs");
    // tx_st_hdr_i[95:80] of VF 3 of PF 1 = {3, 1, 1}
    assert_eq!(fm.of_id((3 << 4 | 8 | 1) << 16), None, "PF1 has 2 VFs");
    assert_eq!(fm.of_id((1 << 4 | 8 | 1) << 16), Some(9));
}

#[test]
fn a_vf_request_carries_the_vf_requester_id_and_its_completion_names_the_vf() {
    let fm = conv::FnMap(Some(multi()));
    let id = (2u32 << 4 | 8) << 16; // VF 2 of PF 0 = function 6
    let rd = Tlp { hdr: vec![t::make_dw0(0, 0, 0, 0, 0, false, false, 4), id | 0x0500 | 0xf, 0x9000_0000], ..Default::default() };
    let rq = conv::rq_from_tlp(&rd, 1, &fm, 0x12).expect("rq");
    let hdr = pcie4_axis::tlp_from_rq_descriptor(&rq.desc, 0x1200, 5, 0xf, 0, ).expect("tlp");
    assert_eq!(hdr[1] >> 16, 0x1206, "bus 0x12, function 6");
    // the completion RC item comes back for requester 0x1206
    let c = vec![t::make_dw0(2, 0b01010, 0, 0, 0, false, false, 1), 4, 0x1206 << 16 | 5 << 8];
    let d = pcie4_axis::rc_descriptor_from_tlp(&c, pcie4_axis::RcErrorCode::Normal, true).expect("rc");
    let tl = conv::tlp_from_rc(&RcItem { desc: d, payload: vec![7], payload_dw_offset: 0, discontinue: false }, &fm, 0x12);
    assert_eq!((tl.func, tl.vf_active, tl.vf_num), (0, true, 2));
    // a completion from VF 1 of PF 1 names function 9
    let cpl = Tlp { hdr: vec![t::make_dw0(2, 0b01010, 0, 0, 0, false, false, 1), (1 << 4 | 8 | 1) << 16 | 4, 0x0100 << 16], data: vec![1], ..Default::default() };
    let cc = conv::cc_from_tlp(&cpl, &fm, 0x12).expect("cc");
    let d = pcie4_axis::CcDesc::unpack(&cc.desc);
    assert_eq!((d.target_function, d.completer_bus, d.completer_id_enable), (9, 0x12, true));
}

fn multi_max() -> pcie4_carc::cfg::MultiCfg {
    // 8 PFs and 2048 VFs: function offsets reach 2055 (a VF above function 255 is on bus + f / 256)
    pcie4_carc::cfg::MultiCfg {
        pfs: 8,
        vfs: [1000, 500, 300, 100],
        vfs_hi: [60, 40, 28, 20],
        vf_device_id: 0xe0f0,
        vf_bars: Default::default(),
        vf_msix_table_size: 16,
        vf_msix_table_off: 0xe000,
        vf_msix_pba_off: 0xf800,
    }
}

#[test]
fn function_offsets_above_255_map_through_bus_offsets() {
    let m = multi_max();
    assert_eq!(m.total_vfs(), 2048);
    assert_eq!(m.functions(), 8 + 2048);
    let fm = conv::FnMap(Some(m.clone()));
    for (pf, vf) in [(0u8, 0u16), (0, 247), (0, 248), (0, 999), (1, 0), (1, 499), (3, 99), (4, 59), (6, 27), (7, 19)] {
        if vf >= m.vf_count(usize::from(pf)) {
            continue;
        }
        let f = fm.join(pf, true, vf).expect("function");
        assert_eq!(fm.split(f), (pf, true, vf), "pf {pf} vf {vf}: function offset {f}");
    }
    assert_eq!(fm.join(7, true, 19), Some(2055));
    assert_eq!(fm.join(7, true, 20), None);
    // a completion from PF 0's VF 600 (function offset 8 + 600 = 608 = bus + 2, function byte 0x60): the Completer ID form carries it
    let f = fm.join(0, true, 600).expect("vf 600");
    assert_eq!(f, 608);
    let id = (600u32 << 4 | 1 << 3) << 16;
    let cpl = Tlp { hdr: vec![t::make_dw0(2, 0b01010, 0, 0, 0, false, false, 1), id | 4, 0x0100 << 16], data: vec![1], ..Default::default() };
    let cc = conv::cc_from_tlp(&cpl, &fm, 0x12).expect("cc");
    let d = pcie4_axis::CcDesc::unpack(&cc.desc);
    assert_eq!((d.target_function, d.completer_bus, d.completer_id_enable), (0x60, 0x14, true));
    // the request from the same VF carries the 16-bit Requester ID 0x1200 + 608
    let rd = Tlp { hdr: mrd(0x9000_0000, 4, 7, 0), ..Default::default() };
    let mut rd = rd;
    rd.hdr[1] = id | (rd.hdr[1] & 0xffff);
    let rq = conv::rq_from_tlp(&rd, 1, &fm, 0x12).expect("rq");
    let dw1 = pcie4_axis::tlp_from_rq_descriptor_ex(&rq.desc, &pcie4_axis::RqHdrCtx { requester_id: 0x1200, tag: 7, first_be: 0xf, last_be: 0, ari: true }).expect("hdr");
    assert_eq!(dw1[1] >> 16, 0x1200 + 608);
    // the CQ request for that VF: the descriptor's Target Function byte is 0x60, the sideband the bus offset 2
    let h = mrd(0x8000_1000, 16, 0x2a, 0x0100);
    let desc = cq_descriptor_from_tlp(&h, 0, 16, 0x60).expect("desc");
    let it = CqItem { desc, payload: vec![], first_be: 0xf, last_be: 0xf, ..Default::default() };
    let tl = conv::tlp_from_cq(&it, &fm, 2).expect("tlp");
    assert_eq!((tl.func, tl.vf_active, tl.vf_num), (0, true, 600));
    // the completion RC item for a request of that VF names requester 0x1200 + 608
    let c = vec![t::make_dw0(2, 0b01010, 0, 0, 0, false, false, 1), 4, (0x1200u32 + 608) << 16 | 5 << 8];
    let d = pcie4_axis::rc_descriptor_from_tlp(&c, pcie4_axis::RcErrorCode::Normal, true).expect("rc");
    let tl = conv::tlp_from_rc(&RcItem { desc: d, payload: vec![7], payload_dw_offset: 0, discontinue: false }, &fm, 0x12);
    assert_eq!((tl.func, tl.vf_active, tl.vf_num), (0, true, 600));
}
