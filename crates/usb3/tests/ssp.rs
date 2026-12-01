// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SuperSpeedPlus hub store and forward (USB 3.2 10.8): arbitration weights, the selection of the next packet for the upstream port, the weighted round robin of 10.8.6.4.2, the buffer counts of
//! 10.8.4 / 10.8.5 and the Arbitration Weight field (10.8.7), on the module `usb3::ssp` and on the hub model's upstream port.

use usb3::hdr::*;
use usb3::hub::*;
use usb3::mac::*;
use usb3::ssp::*;

#[test]
fn the_arbitration_weight_is_the_link_speed_over_1_25_gbps() {
    assert_eq!(arbitration_weight(5000), 4);
    assert_eq!(arbitration_weight(10_000), 8);
    assert_eq!(arbitration_weight(20_000), 16);
}

#[test]
fn downstream_buffers_follow_the_formula_of_10_8_5() {
    // a Gen 2x1 upstream port: SpeedRatio 2, two ports saturate it; MaxBurst 4: PCR 2, NBuf = (4 - 2) + 2 = 4
    assert_eq!(downstream_buffers(10_000, 4), (2, 4));
    // a Gen 1x1 upstream port: one port saturates it; MaxBurst 4: PCR 4, no buffer beyond N
    assert_eq!(downstream_buffers(5000, 4), (1, 1));
    // Gen 2x2: SpeedRatio 4, N 4; MaxBurst 8: PCR 2: 6 + 4 + 2 + (8 - 8 = 0 stops) = 12, plus 4
    assert_eq!(downstream_buffers(20_000, 8), (4, 16));
}

#[test]
fn control_and_bulk_data_packets_leave_in_proportion_to_the_port_weights() {
    let mut a = UpArbiter::new(vec![8, 4, 4]);
    let mut got = [0u32; 3];
    for _ in 0..400 {
        let (p, c) = a.select(&[false; 3], &[false; 3], &[true; 3]).unwrap();
        assert_eq!(c, Class::Async);
        got[p] += 1;
    }
    // weights 8 : 4 : 4 = 2 : 1 : 1
    assert_eq!(got, [200, 100, 100]);
    // one port alone is served at once and resets the sequence
    assert_eq!(a.select(&[false; 3], &[false; 3], &[false, true, false]), Some((1, Class::Async)));
    assert_eq!(a.select(&[false; 3], &[false; 3], &[false; 3]), None);
}

#[test]
fn a_tp_goes_before_every_dp_and_a_periodic_dp_before_a_bulk_dp() {
    let mut a = UpArbiter::new(vec![4, 4]);
    assert_eq!(a.select(&[false, true], &[true, false], &[true, true]), Some((1, Class::Tp)));
    assert_eq!(a.select(&[false, false], &[false, true], &[true, true]), Some((1, Class::Periodic)));
    // the simple round robin of periodic packets alternates
    let seq: Vec<usize> = (0..4).map(|_| a.select(&[false; 2], &[true; 2], &[false; 2]).unwrap().0).collect();
    assert_eq!(seq, [0, 1, 0, 1]);
}

#[test]
fn the_arbitration_weight_field_is_bits_5_to_20_of_dword_0() {
    let dw0 = TYPE_DP | (5 << 25);
    let w = set_aw(dw0, 8);
    assert_eq!(aw_field(w), 8);
    assert_eq!(w & 31, TYPE_DP);
    assert_eq!(w >> 25, 5);
    assert_eq!(sum_aw(&[8, 4, 4], &[true, false, true]), 12);
}

fn dp(tt: u8, seq: u8) -> (Pkt, Option<Vec<u8>>, Mark) {
    (Pkt::Dp(Dph { addr: 5, seq, ep: 1, dir_in: true, len: 4, tt, ..Default::default() }), Some(vec![1, 2, 3, 4]), Mark::default())
}

#[test]
fn the_hub_model_arbitrates_the_upstream_port_and_fills_the_weight_field() {
    let t = Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() };
    let mut h = Hub::new(3, t.clone(), t);
    h.enable_ssp_arbitration(&[5000, 10_000, 5000]);
    // port 1 and 2 hold a bulk packet each, port 3 an interrupt packet and a TP
    h.ssp_push(0, dp(TT_BULK, 0));
    h.ssp_push(1, dp(TT_BULK, 0));
    h.ssp_push(2, dp(TT_INT, 0));
    h.ssp_push(2, (Pkt::Tp(Tp { sub: SUB_ACK, addr: 5, ep: 1, dir_in: true, ..Default::default() }), None, Mark::default()));
    let (p, c, _) = h.ssp_pop().unwrap();
    assert_eq!((p, c), (2, usb3::ssp::Class::Tp));
    let (p, c, _) = h.ssp_pop().unwrap();
    assert_eq!((p, c), (2, usb3::ssp::Class::Periodic));
    // two asynchronous packets wait: the sum of the weights (4 + 8) goes into the header of the one that is sent (the weighted round robin starts at port 2, weight 8)
    let (p, c, out) = h.ssp_pop().unwrap();
    assert_eq!((p, c), (1, usb3::ssp::Class::Async));
    match out.0 {
        Pkt::Dp(d) => assert_eq!(d.route & 0xffff, 12),
        _ => panic!("a data packet"),
    }
    // the last one alone carries its own weight
    let (p, _, out) = h.ssp_pop().unwrap();
    assert_eq!(p, 0);
    match out.0 {
        Pkt::Dp(d) => assert_eq!(d.route & 0xffff, 4),
        _ => panic!("a data packet"),
    }
    assert!(h.ssp_pop().is_none());
}
