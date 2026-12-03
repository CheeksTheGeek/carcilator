// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Die-to-Die Adapter over the Physical Layer models: CRC known answers, parameter exchange, flit transfer with retry after channel errors.

mod common;
use common::*;
use ucie::d2d::*;
use ucie::link::Link;
use ucie::pins::Geometry;
use ucie::seq_table::S_ACTIVE;

#[test]
fn crc_known_answers_of_the_golden_reference() {
    // values of crc_gen.vs (attached to the UCIe 4.0 PDF) on these messages, produced by tools/ucie/crc_kat.py
    let m128: Vec<u8> = (0..128u8).collect();
    let ff = [0xffu8; 128];
    let a5 = [0xa5u8; 114];
    assert_eq!(crc16(&[]), 0x0000);
    assert_eq!(crc16(&[1]), 0x8039);
    assert_eq!(crc16(&m128), 0x249f);
    assert_eq!(crc16(&a5), 0xf8e9);
    assert_eq!(crc16(&ff), 0x002e);
}

#[test]
fn a_flit_round_trips_and_a_flipped_bit_is_a_crc_error() {
    let f = build(&stub_payload(5), Hdr { pid: PID_STREAM, stack: false, dlp_kind: false, ftype: FT_PAYLOAD, an: AN_EXPLICIT, seq: 5 });
    assert!(crc_ok(&f));
    let h = Hdr::parse(&f);
    assert_eq!((h.pid, h.seq, h.an), (PID_STREAM, 5, AN_EXPLICIT));
    for bit in [0usize, 1000, 1900, 2030] {
        let mut g = f;
        g[bit / 8] ^= 1 << (bit % 8);
        assert!(!crc_ok(&g), "bit {bit}");
    }
}

#[test]
fn sequence_numbers_skip_zero() {
    assert_eq!(next_seq(255), 1);
    assert_eq!(prev_seq(1), 255);
    assert_eq!(seq_dist(250, 3), 8);
}

fn link_with_adapters(total: u64) -> Link {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    l.ada = Some(Adapter::new(total));
    l.adb = Some(Adapter::new(total));
    l
}

#[test]
fn flits_flow_without_errors() {
    let mut l = link_with_adapters(300);
    let ok = l.run_until(2_000_000, |l| l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done());
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert!(ok, "a {:?} b {:?}", a.cnt, b.cnt);
    assert!(a.fin == b.fin && !a.mismatch && !b.mismatch);
    assert_eq!((a.cnt.payload_bad, b.cnt.payload_bad, a.cnt.crc_err, b.cnt.crc_err), (0, 0, 0, 0));
    assert!(a.cnt.acks_tx > 10 && l.a.st == S_ACTIVE);
}

#[test]
fn a_channel_error_is_retried_and_no_data_is_lost() {
    let mut l = link_with_adapters(300);
    l.run_until(2_000_000, |l| l.ada.as_ref().unwrap().is_active() && l.adb.as_ref().unwrap().is_active() && l.ada.as_ref().unwrap().cnt.flits_tx > 20);
    let t0 = l.t;
    l.a_to_b.flips = vec![(t0 + 300, 3), (t0 + 2300, 9)];
    l.b_to_a.flips = vec![(t0 + 1300, 5)];
    let ok = l.run_until(2_000_000, |l| l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done());
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert!(ok, "a {:?} b {:?}", a.cnt, b.cnt);
    assert!(a.cnt.crc_err + b.cnt.crc_err >= 2, "errors were injected: {:?} {:?}", a.cnt, b.cnt);
    assert!(a.cnt.replays + b.cnt.replays > 0 && a.cnt.naks_rx + b.cnt.naks_rx > 0);
    assert_eq!((a.cnt.payload_bad, b.cnt.payload_bad), (0, 0));
    assert_eq!((a.cnt.payload_rx_ok, b.cnt.payload_rx_ok), (300, 300));
}

#[test]
fn register_accesses_over_the_sideband_complete_and_are_clean() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    let mut aa = Adapter::new(20);
    aa.reg_access(RegOp { write: true, cfg: true, addr: 0x08, data: 0x1234_5678 });
    aa.reg_access(RegOp { write: false, cfg: true, addr: 0x08, data: 0 });
    aa.reg_access(RegOp { write: false, cfg: false, addr: 0x04, data: 0 });
    aa.reg_access(RegOp { write: false, cfg: true, addr: 0x1000, data: 0 });
    aa.reg_access(RegOp { write: true, cfg: false, addr: 0x2_0000, data: 7 });
    l.ada = Some(aa);
    l.adb = Some(Adapter::new(20));
    let r = run_checked_ad(&mut l, 2_000_000, 20);
    assert!(r.reached && r.ids.is_empty(), "{:?}\n{}", r.ids, r.text);
    // finish the register accesses (the run above stops when the flits are done)
    l.run_until(400_000, |l| l.ada.as_ref().unwrap().reg_done());
    let a = l.ada.as_ref().unwrap();
    assert!(a.reg_done(), "{:?}", a.reg_results);
    let res: Vec<_> = a.reg_results.iter().map(|(op, st, d)| (op.addr, *st, *d)).collect();
    assert_eq!(res[0], (0x08, 0, None));
    assert_eq!(res[1], (0x08, 0, Some(0x1234_5678)));
    assert_eq!(res[2], (0x04, 0, Some(0x1000_0001)));
    assert_eq!((res[3].0, res[3].1), (0x1000, 1));
    assert_eq!((res[4].0, res[4].1), (0x2_0000, 1));
    assert_eq!(l.adb.as_ref().unwrap().regs[2], 0x1234_5678);
}

#[test]
fn format_resolution_follows_tables_3_9_and_3_10() {
    use ucie::d2d::*;
    let base = ADV_STREAM | ADV_RETRY | ADV_STACK0;
    // Table 3-10: Raw Format first (and then no Retry), then Standard 256B End Header, then 68B
    assert_eq!(fmt_of(resolve(base | ADV_RAW | FIN_STD_END, base | ADV_RAW | FIN_68B)), 1);
    assert_eq!(resolve(base | ADV_RAW, base | ADV_RAW) & ADV_RETRY, 0);
    assert_eq!(fmt_of(resolve(base | FIN_STD_END | FIN_68B, base | FIN_STD_END | FIN_68B)), 3);
    assert_eq!(fmt_of(resolve(base | FIN_68B, base | FIN_68B)), 2);
    assert_eq!(resolve(base | FIN_68B, base | FIN_68B) & ADV_RETRY, ADV_RETRY);
    // a format only one side has is not a common format
    assert_eq!(fmt_of(resolve(base | FIN_68B, base | FIN_STD_END)), 0);
    // Table 3-9: PCIe Flit Mode is Format 3; 68B Flit Mode (CXL / PCIe Non-Flit, no PCIe Flit Mode) is Format 2
    let pcie = ADV_PCIE | ADV_RETRY | ADV_STACK0;
    assert_eq!(fmt_of(resolve(pcie, pcie)), 3);
    assert_eq!(resolve(pcie, pcie) & ADV_STREAM, 0);
    // Streaming wins over PCIe when both are advertised on both sides is not a legal advertisement, but the resolution is deterministic
    assert_eq!(resolve(base | ADV_PCIE | FIN_STD_END, base | ADV_PCIE | FIN_STD_END) & ADV_PCIE, 0);
}
