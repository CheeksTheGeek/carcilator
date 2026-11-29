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
        let tl = conv::tlp_from_cq(&it).expect("tlp");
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
    let tl = conv::tlp_from_rc(&RcItem { desc: d, payload: payload.clone(), payload_dw_offset: 0, discontinue: false });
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
    let cc = conv::cc_from_tlp(&cpl).expect("cc");
    let d = pcie4_axis::CcDesc::unpack(&cc.desc);
    assert_eq!((d.dword_count, d.byte_count, d.lower_addr, d.tag, d.requester_id, d.target_function), (2, 8, 0x10, 9, 0x0100, 3));
    let w = Tlp { hdr: vec![t::make_dw0(2, 0, 0, 0, 0, false, false, 2), 0x0000_00ff, 0x9000_0000], data: vec![5, 6], ..Default::default() };
    let rq: RqItem = conv::rq_from_tlp(&w, 3).expect("rq");
    assert_eq!((rq.first_be, rq.last_be, rq.payload.len()), (0xf, 0xf, 2));
    assert!(conv::is_completion(cpl.hdr[0]) && !conv::is_completion(w.hdr[0]));
}
