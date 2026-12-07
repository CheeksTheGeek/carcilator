// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Precision Time Measurement (USB 3.2 8.4.8): the LDM LMP layout (Table 8-11), the link delay formula, the device's bus interval boundary calculation, the hub's ITP
//! regeneration and the Requester / Responder state machines (Figures 8-14, 8-15).

use usb3::hdr::{Lmp, Pkt};
use usb3::ptm::*;

#[test]
fn the_ldm_lmp_has_the_fields_of_table_8_11() {
    let l = Lmp::ldm(LDM_TS_RESPONSE, 3, 0x1234);
    let (k, s, d, ok) = l.ldm_fields();
    assert_eq!((k, s, d, ok), (1, 3, 0x1234, true));
    // DW0: SubType 7 at bits 8:5, LDM type at 11:9, LDMS at 13:12; DW1 bits 13:0 the Response Delay
    let dw = Pkt::Lmp(l).to_dw();
    assert_eq!((dw[0] >> 5) & 15, 7);
    assert_eq!((dw[0] >> 9) & 7, 1);
    assert_eq!((dw[0] >> 12) & 3, 3);
    assert_eq!(dw[1], 0x1234);
}

#[test]
fn the_link_delay_follows_the_formula() {
    // nominal: LMP Transmission Time - tLMPTransmissionDelay (Gen 1x1: 40 ns - 40 ns)
    assert_eq!(link_delay_ps(false, 0, 0, 0, lmp_tx_time_ps(false, false)), 0);
    assert_eq!(link_delay_ps(false, 0, 0, 0, lmp_tx_time_ps(true, false)), 16_500 - 40_000);
    // measured: ((t4 - t1) - response delay) / 2 + tx - 40 ns; 1000 ns round trip, 200 ns response delay: 400 ns one way
    assert_eq!(link_delay_ps(true, 10_000, 1_010_000, 200_000, 40_000), 400_000);
}

#[test]
fn the_device_counters_follow_8_4_8_5() {
    // Delta >= 7500: ignored
    assert_eq!(device_counters(0, 0, 7500, 5, 0), None);
    // MODULUS(ISOCH_DELAY + link delay + delta - correction, 7500) and BIC + ROUNDDOWN((link delay + delta) / 7500)
    assert_eq!(device_counters(100, 50, 7000, 16383, 0), Some((7150, 16383)));
    assert_eq!(device_counters(0, 600, 7000, 16383, 0), Some((7600 % 7500, 0)), "the bus interval counter wraps modulo 16k");
    assert_eq!(device_counters(10, 0, 5, 7, 20), Some((7495, 7)), "a correction larger than the sum wraps below zero");
}

#[test]
fn the_hub_regenerates_the_itp_as_8_4_8_7() {
    assert_eq!(hub_regenerate(10, 100, 30, 20, 0), (120, 0));
    assert_eq!(hub_regenerate(10, 7490, 30, 20, 0), (7500, 0), "7500 or more is 7500");
    assert_eq!(hub_regenerate(0, 5, 0, 20, 0), (0, 15), "negative: delta 0, correction its magnitude");
    assert_eq!(hub_regenerate(10, 100, 30, 20, 10), (110, 0));
}

#[test]
fn a_requester_and_a_responder_complete_exchanges_and_the_delay_is_measured() {
    let mut rq = Requester::new(lmp_tx_time_ps(false, false));
    let mut rs = Responder::new();
    rs.enable(true);
    assert_eq!(rq.trigger(0), None, "disabled: no request");
    rq.enable();
    assert_eq!(rq.state, ReqState::InitRequest);
    for i in 0..3u64 {
        let t0 = i * 1_000_000_000;
        let req = rq.trigger(t0).expect("request");
        assert_eq!(req.ldm_fields().1, i as u8, "the sequence number counts the exchanges");
        rs.request(&req, t0 + 300_000);
        let resp = rs.trigger(t0 + 500_000).expect("response");
        assert_eq!(resp.ldm_fields().1, req.ldm_fields().1, "the response carries the request's number");
        assert_eq!(u64::from(resp.ldm_fields().2) * GRAN_PS, 200_000, "Response Delay = t3 - t2");
        assert!(rq.response(&resp, false, t0 + 800_000));
    }
    assert!(rq.ldm_valid && rq.exchanges == 3);
    assert_eq!(rq.link_delay_ps, 300_000, "((800 ns - 200 ns) / 2) one way, tx time and tLMPTransmissionDelay cancel at Gen 1x1");
}

#[test]
fn a_delayed_response_is_not_used_and_three_init_timeouts_disable_ldm() {
    let mut rq = Requester::new(40_000);
    rq.enable();
    let req = rq.trigger(0).unwrap();
    let mut rs = Responder::new();
    rs.enable(true);
    rs.request(&req, 1000);
    let resp = rs.trigger(2000).unwrap();
    assert!(!rq.response(&resp, true, 5000), "DL = 1: the response delay is invalid");
    assert!(!rq.ldm_valid);
    assert_eq!(rq.state, ReqState::TsRequest);
    // a responder that cannot answer in tLDMResponseDelay drops the response
    rs.request(&Lmp::ldm(LDM_TS_REQUEST, 1, 0), 0);
    assert!(rs.trigger(T_LDM_RESPONSE_DELAY_PS).is_none() && rs.dropped == 1);
    // three timeouts in Init Response: LDM Disabled
    let mut rq = Requester::new(40_000);
    rq.enable();
    for i in 0..3u64 {
        let t = i * 1_000_000_000;
        assert!(rq.trigger(t).is_some());
        rq.tick(t + T_LDM_REQUEST_TIMEOUT_PS);
    }
    assert_eq!(rq.state, ReqState::Disabled);
}
