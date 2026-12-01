// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known answers and behaviour of the protocol modules: PCIe encapsulation, USB3 encapsulation, DisplayPort tunneling (AUX CRC, FLC, clock sync), host interface rings with E2E flow
//! control, inter-domain packets and properties block, DROM, time synchronization (accuracy of all three handshake modes, low power pause).

use usb4::ctrl::{Body, Route};
use usb4::tlp::Tlp;
use usb4::tmu::{self, Clock, FollowUp, Handshake, Mode};
use usb4::{dp, drom, ids, nhi, pcie, usb3};

#[test]
fn flc_table_10_23() {
    let mut f = dp::Flc::default();
    for (lc, want) in [(0xbcu64, 0x5e0u128), (0x50e, 0x2e21), (0x95f, 0x77a8), (0xdb1, 0xe173), (0x1203, 0x16a80)] {
        f.update(lc);
        assert_eq!(f.v, want, "LC {lc:x}");
    }
}

#[test]
fn aux_packet_figure_10_7() {
    let aux = [0x00, 0x14, 0x0a, 0xc1, 0x80];
    let p = dp::aux_packet(9, &aux);
    assert_eq!(p.payload.len(), 10);
    // the figure prints the CRC32 as CAh 5Ch 3Bh C4h
    let crc = u32::from_le_bytes([p.payload[0], p.payload[1], p.payload[2], p.payload[3]]);
    assert!(crc == 0xc43b_5cca || crc == 0xca5c_3bc4, "{crc:08x}");
    assert_eq!(dp::aux_payload(&p).unwrap(), aux);
}

#[test]
fn clock_sync_roundtrip_and_figure_10_68() {
    let flc = 0x12_cafd_4002_3456_789au128 & ((1u128 << 72) - 1);
    let p = dp::clock_sync(7, 0x0973_2fc6, flc);
    assert_eq!(p.payload.len(), 0x20);
    assert_eq!(dp::parse_clock_sync(&p), Some((0x0973_2fc6, flc)));
    assert_eq!(dp::window_count(150, 100), 50);
    assert!(dp::window_count_within_10ppm(&[145_000_000, 145_000_800, 144_999_700]));
    assert!(!dp::window_count_within_10ppm(&[145_000_000, 145_002_000]));
}

#[test]
fn hpd_ecc_corrects_one_bit() {
    let mut p = dp::hpd_packet(8, true);
    assert_eq!(dp::hpd_plug(&p), Some(true));
    p.payload[3] ^= 0x04;
    assert_eq!(dp::hpd_plug(&p), Some(true));
}

#[test]
fn bw_allocation() {
    assert_eq!(dp::bw_units(1000, 0), 4);
    assert_eq!(dp::bw_units(1001, 2), 2);
    let mut b = dp::BwAlloc { enabled: true, estimated: 6, ..Default::default() };
    assert!(b.request(9));
    assert_eq!(b.grant(), 6);
}

#[test]
fn pcie_encapsulation_single_and_segmented() {
    let tlp: Vec<u32> = (0..140).map(|i| i * 3).collect();
    let one = pcie::encapsulate(9, &[[1, 2, 3, 4]], Some((&tlp[..3], 7)));
    assert_eq!(one.len(), 1);
    let items = pcie::parse(&one[0].payload, false).unwrap();
    assert!(matches!(items[0], pcie::Item::Dllp([1, 2, 3, 4])));
    assert!(matches!(&items[1], pcie::Item::Tlp { seq: 7, complete: true, chk_ok: true, .. }));
    let many = pcie::encapsulate(9, &[[0, 0, 0, 1]], Some((&tlp, 8)));
    assert!(many.len() >= 3 && many[0].pdf == 3 && many[1..].iter().all(|p| p.pdf == 4));
    assert!(many[..many.len() - 1].iter().all(|p| p.payload.len() == 252));
    match &pcie::reassemble(&many, true).unwrap()[1] {
        pcie::Item::Tlp { dws, complete: true, .. } => assert_eq!(dws, &tlp),
        x => panic!("{x:?}"),
    }
}

#[test]
fn usb3_segments_roundtrip() {
    let dp: Vec<u8> = (0..700u32).map(|i| i as u8).collect();
    let segs = usb3::segment_dp(9, &dp);
    assert_eq!(segs.iter().map(|s| s.pdf).collect::<Vec<_>>(), vec![4, 5, 6]);
    assert_eq!(usb3::reassemble_dp(&segs).unwrap(), dp);
    assert!(usb3::reassemble_dp(&segs[1..]).is_err());
    assert!(usb3::lc_genx_ok(&usb3::lc_genx(9, ::usb3::hdr::Lc::Lcrd(1).word())));
}

#[test]
fn nhi_raw_and_frame_rings_with_e2e() {
    let mut n = nhi::Nhi::new(2);
    n.tx[1] = nhi::TxRing { enabled: true, raw: false, hop: 12, base: 0x1000, size: 8, max_payload: 64, ..Default::default() };
    n.rx[1] = nhi::RxRing { enabled: true, raw: false, hop: 12, base: 0x2000, size: 8, sof_mask: 1 << 1, eof_mask: 1 << 2, buf_size: 4096, ..Default::default() };
    let frame: Vec<u8> = (0..150u32).map(|i| (i * 7) as u8).collect();
    n.mem.write(0x8000, &frame);
    n.post_tx(1, nhi::TxDesc { addr: 0x8000, len: 150, sof_pdf: 1, eof_pdf: 2, rs: true, ie: true, ..Default::default() });
    n.post_rx(1, nhi::RxDesc::posted(0x9000, 0));
    let pk = n.tx_run(1);
    assert_eq!(pk.len(), 3);
    assert_eq!((pk[0].pdf, pk[1].pdf, pk[2].pdf), (1, 0, 2));
    for p in &pk {
        n.rx_packet(p);
    }
    assert_eq!(n.mem.read(0x9000, 150), frame);
    assert_eq!(n.rx[1].received, 1);
    // raw ring with E2E credits: nothing is sent without a grant
    n.tx[0] = nhi::TxRing { enabled: true, raw: true, hop: 5, base: 0x3000, size: 4, e2e: true, ..Default::default() };
    n.mem.write(0x8100, &[1, 2, 3, 4]);
    n.post_tx(0, nhi::TxDesc { addr: 0x8100, len: 4, eof_pdf: 3, rs: true, ..Default::default() });
    assert!(n.tx_run(0).is_empty());
    n.e2e_in(0, &nhi::e2e_packet(5, 1, false));
    assert_eq!(n.tx_run(0).len(), 1);
    assert_eq!(nhi::parse_e2e(&n.e2e_sync(0, 5)), Some((1, true)));
}

#[test]
fn ids_packets_and_properties() {
    let r = Route::to_router(&[3]);
    let req = ids::IdPacket::new(false, r, 2, ids::ty::UUID_REQ, vec![]);
    let c = req.to_ctrl();
    assert!(matches!(c.body, Body::IdReq { .. }));
    let back = ids::IdPacket::from_ctrl(&c).unwrap();
    assert_eq!((back.ptype, back.sn), (ids::ty::UUID_REQ, 2));
    assert!(ids::check_packet(&back, 0).is_empty() || ids::check_packet(&back, 0) == vec![ids::Defect::Reserved]);
    let b = ids::sample_block();
    assert_eq!(ids::check_block(&b), vec![]);
    let mut bad = b.clone();
    bad[0] ^= 1;
    assert_eq!(ids::check_block(&bad), vec![ids::BlockDefect::Header]);
}

#[test]
fn drom_roundtrip_and_defects() {
    let d = drom::Drom { unused: vec![5], dp: vec![(9, Some(3))], serial: Some(vec![1, 2, 3]), ..drom::Drom::sample() };
    let img = d.encode();
    assert_eq!(drom::check(&img), vec![]);
    assert_eq!(drom::parse(&img).unwrap().dp, vec![(9, Some(3))]);
    let mut bad = img.clone();
    let n = bad.len() - 1;
    bad[n] ^= 1;
    assert_eq!(drom::check(&bad), vec![drom::Defect::Crc]);
    assert_eq!(drom::check(&img[..10]), vec![drom::Defect::Truncated]);
}

fn clk(ppm: f64, phase: f64) -> Clock {
    Clock { ppm, phase_ns: phase, res_ns: 8.0 }
}

#[test]
fn time_sync_bidirectional_measures_the_offset_and_the_delay() {
    let mut h = Handshake::new(clk(0.0, 0.0), clk(20.0, 5000.0), 90.0, Mode::BiDir);
    let mut tpd = 0.0;
    for i in 0..50u64 {
        h.run(1_000_000 + i * 10_000_000);
        tpd = h.tpd_est;
    }
    assert!((tpd - 90.0).abs() <= 8.0, "Tpd {tpd}");
}

#[test]
fn time_sync_enhanced_switches_from_inversed_to_adaptive() {
    let mut h = Handshake::new(clk(0.0, 0.0), clk(-15.0, 123456.0), 100.0, Mode::Enhanced { dir_switch_n: 4 });
    let mut kinds = vec![];
    let mut s2u = vec![];
    for i in 0..8u64 {
        let (f, k) = h.run(1_000_000 + i * 10_000_000);
        kinds.push(k);
        s2u.push(f.unwrap().s2u);
    }
    assert_eq!(kinds, ["inv", "inv", "inv", "inv", "adaptive", "adaptive", "adaptive", "adaptive"]);
    assert_eq!(s2u, [false, false, false, true, true, true, true, true]);
    assert!((h.tpd_est - 100.0).abs() <= 8.0, "Const {}", h.tpd_est);
}

#[test]
fn time_sync_low_power_pauses_and_counts_missed_handshakes() {
    let mut h = Handshake::new(clk(0.0, 0.0), clk(5.0, 0.0), 100.0, Mode::Enhanced { dir_switch_n: 2 });
    for i in 0..3u64 {
        h.run(1_000_000 + i * 10_000_000);
    }
    h.low_power = true;
    for i in 3..8u64 {
        assert!(h.run(1_000_000 + i * 10_000_000).0.is_none());
    }
    h.low_power = false;
    let (f, _) = h.run(1_000_000 + 8 * 10_000_000);
    assert_eq!(f.unwrap().sleep_cycles, 5);
}

#[test]
fn follow_up_packet_roundtrip() {
    let f = FollowUp { request_ts: 0x1234_0000_0000_5678_9abc, response_ts: 77, offset_hr: -5, freq_hr: -3, s2u: true, sleep_cycles: 99, id_ts: 5, id_offset: 6, id_freq: 7 };
    let p = f.to_tlp();
    assert_eq!((p.pdf, p.hop, p.payload.len()), (1, 3, 60));
    assert_eq!(FollowUp::parse(&p), Ok(f));
    assert!(tmu::id_stamp_ok(&tmu::id_stamp(5, 6, 7)));
    assert!(tmu::tmu_enable_allowed(false, true, true));
    assert!(!tmu::tmu_enable_allowed(true, true, false));
    let _ = Tlp::idle();
}

#[test]
fn time_sync_accumulates_over_three_hops() {
    // host - r1 - r2 - r3: every Link runs Enhanced Uni-Directional; the Host Router time at r3 is its local time plus the offsets of the three Links (Equation 7-12), within the
    // 8 ns resolution of each time stamp
    let clocks = [clk(0.0, 0.0), clk(10.0, 1_000_000.0), clk(-12.0, -500_000.0), clk(3.0, 700_000.0)];
    let mut offs = [0.0f64; 3];
    for i in 0..3 {
        let mut h = Handshake::new(clocks[i], clocks[i + 1], 80.0 + 10.0 * i as f64, Mode::Enhanced { dir_switch_n: 4 });
        for k in 0..12u64 {
            h.run(1_000_000 + k * 10_000_000);
        }
        // the offset was estimated at the last handshake time: express it at that instant
        offs[i] = h.offset_est;
    }
    let t = 1_000_000 + 11 * 10_000_000;
    let host = clocks[0].local_ns(t);
    let est = clocks[3].local_ns(t) + offs.iter().sum::<f64>();
    assert!((est - host).abs() <= 3.0 * 16.0, "estimate {est} host {host}");
}

#[test]
fn nhi_frame_mode_padding_and_single_buffer() {
    let mut n = nhi::Nhi::new(1);
    n.tx[0] = nhi::TxRing { enabled: true, raw: false, hop: 12, base: 0x1000, size: 4, max_payload: 256, ..Default::default() };
    n.rx[0] = nhi::RxRing { enabled: true, raw: false, hop: 12, base: 0x2000, size: 4, sof_mask: 1 << 1, eof_mask: 1 << 2, buf_size: 64, ..Default::default() };
    n.mem.write(0x8000, &[1, 2, 3, 4, 5]);
    n.post_tx(0, nhi::TxDesc { addr: 0x8000, len: 5, eof_pdf: 2, sof_pdf: 1, rs: true, ..Default::default() });
    n.post_rx(0, nhi::RxDesc::posted(0x9000, 0));
    let pk = n.tx_run(0);
    assert_eq!(pk.len(), 1, "a Frame in one packet is an End of Frame packet");
    assert_eq!(pk[0].pdf, 2);
    assert_eq!(pk[0].payload.len(), 12, "5 bytes padded to 8 plus the CRC");
    assert!(n.rx_packet(&pk[0]));
    assert_eq!(n.mem.read(0x9000, 5), [1, 2, 3, 4, 5]);
    // a Frame larger than the Data Buffer sets Buffer Overflow (12.4.2.1)
    n.mem.write(0xa000, &vec![7u8; 100]);
    n.post_tx(0, nhi::TxDesc { addr: 0xa000, len: 100, eof_pdf: 2, sof_pdf: 1, rs: true, ..Default::default() });
    n.post_rx(0, nhi::RxDesc::posted(0xb000, 0));
    for p in n.tx_run(0) {
        n.rx_packet(&p);
    }
    let w2 = n.mem.read_dw(0x2000 + 16 + 8);
    assert_eq!((w2 >> 22) & 1, 1, "Buffer Overflow");
}

#[test]
fn nhi_interrupts_and_disabled_rings() {
    let mut n = nhi::Nhi::new(1);
    n.tx[0] = nhi::TxRing { enabled: true, raw: true, hop: 5, base: 0x1000, size: 4, ..Default::default() };
    n.rx[0] = nhi::RxRing { enabled: true, raw: true, hop: 5, base: 0x2000, size: 4, buf_size: 256, ..Default::default() };
    n.mem.write(0x8000, &[1, 2, 3, 4]);
    n.post_tx(0, nhi::TxDesc { addr: 0x8000, len: 4, eof_pdf: 3, rs: true, ie: false, ..Default::default() });
    let pk = n.tx_run(0);
    assert_eq!(n.tx[0].irqs, 0, "no interrupt without the Interrupt Enable bit");
    n.post_tx(0, nhi::TxDesc { addr: 0x8000, len: 4, eof_pdf: 3, rs: true, ie: true, ..Default::default() });
    n.tx_run(0);
    assert_eq!(n.tx[0].irqs, 1);
    n.rx[0].enabled = false;
    n.post_rx(0, nhi::RxDesc::posted(0x9000, 0));
    assert!(!n.rx_packet(&pk[0]), "a disabled Receive Ring discards the packet");
    n.rx[0].enabled = true;
    assert!(n.rx_packet(&pk[0]));
    assert_eq!(n.rx[0].irqs, 1);
}

#[test]
fn nhi_several_rings_in_parallel() {
    let mut n = nhi::Nhi::new(3);
    for r in 0..3usize {
        n.tx[r] = nhi::TxRing { enabled: true, raw: true, hop: 10 + r as u8, base: 0x1000 + 0x100 * r as u64, size: 4, ..Default::default() };
        n.rx[r] = nhi::RxRing { enabled: true, raw: true, hop: 10 + r as u8, base: 0x2000 + 0x100 * r as u64, size: 4, buf_size: 256, ..Default::default() };
        n.post_rx(r, nhi::RxDesc::posted(0x9000 + 0x100 * r as u64, 0));
        n.mem.write(0x8000 + 0x100 * r as u64, &[r as u8 + 1; 8]);
        n.post_tx(r, nhi::TxDesc { addr: 0x8000 + 0x100 * r as u64, len: 8, eof_pdf: 3, rs: true, ..Default::default() });
    }
    for r in 0..3usize {
        for p in n.tx_run(r) {
            assert_eq!(p.hop, 10 + r as u8);
            assert!(n.rx_packet(&p));
        }
    }
    for r in 0..3usize {
        assert_eq!(n.mem.read(0x9000 + 0x100 * r as u64, 8), vec![r as u8 + 1; 8]);
    }
}
