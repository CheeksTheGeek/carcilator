// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PCIe Precision Time Measurement over USB4 (11.2.4): the PTM ResponseD example of Figure 11-8 byte for byte, the TMU_to_PTM Parameter calculation with its quantization error
//! compensation, the PTM Master Time reconstruction and the conditions under which a Parameter Generator / Consumer stays silent.

use usb4::pcie;
use usb4::ptm::{self, Bad, Msg, Params};

/// Figure 11-8: TMU_to_PTM_B = F244E909FD977E03h, TMU_to_PTM_A bytes 5Dh F5h 1Ah 80h (A[7:0] first), Requester ID 5620h, tag 0, Sequence Number 01Bh.
fn fig_11_8() -> Params {
    Params { a: 0x801a_f55d, b: 0xf244_e909_fd97_7e03u64 as i64 }
}

#[test]
fn response_d_is_the_28_bytes_of_figure_11_8() {
    let p = ptm::response_d(9, 0x01b, 0x5620, 0, &fig_11_8());
    let want = [0xf0u8, 0x05, 0x70, 0x1b, 0x74, 0, 0, 1, 0x56, 0x20, 0, 0x53, 0xf2, 0x44, 0xe9, 0x09, 0xfd, 0x97, 0x7e, 0x03, 0x5d, 0xf5, 0x1a, 0x80, 0xeb, 0x5d, 0xe2, 0x5a];
    assert_eq!(p.payload, want);
    assert_eq!((p.pdf, p.payload.len()), (3, 0x1c));
    assert_eq!(ptm::classify(&p.payload), Some(Ok(Msg::ResponseD { req_id: 0x5620, params: fig_11_8() })));
    // the TLP parser of the PCIe tunnel sees one complete TLP
    let items = pcie::parse(&p.payload, false).unwrap();
    assert!(matches!(&items[0], pcie::Item::Tlp { seq: 0x1b, complete: true, chk_ok: true, .. }));
}

#[test]
fn defective_response_d_are_told_apart() {
    let p = ptm::response_d(9, 1, 0x5620, 0, &fig_11_8());
    let mut q = p.clone();
    q.payload[24] ^= 1;
    assert_eq!(ptm::classify(&q.payload), Some(Err(Bad::Lcrc)));
    let mut q = p.clone();
    q.payload.truncate(24);
    assert_eq!(ptm::classify(&q.payload), Some(Err(Bad::Length)));
    let q = ptm::response_d(9, 1, 0x5620, 0, &Params { a: 0, b: 7 });
    assert_eq!(ptm::classify(&q.payload), Some(Err(Bad::ParamA)));
    // a TLP that is not a PTM message is not judged
    let t = pcie::tlp_bytes(&[0x4000_0001, 0x0000_00ff, 0x1000, 0xdead_beef], 7);
    assert_eq!(ptm::classify(&t), None);
    // the Request
    let r = ptm::request(9, 2, 0x5620, 3);
    assert_eq!(ptm::classify(&r.payload), Some(Ok(Msg::Request { req_id: 0x5620 })));
}

#[test]
fn parameters_reconstruct_the_second_sample_exactly_and_the_first_within_a_nanosecond() {
    // the PTM master clock runs within 200 ppm of the TMU Host Router Time, offset by 1 234 567 ns
    let mut x = 0x1234_5678_9abc_def0u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for _ in 0..200 {
        let tmu0 = 1_000_000 + next() % 1_000_000_000_000;
        let span = 1_000 + next() % 100_000_000;
        let tmu1 = tmu0 + span;
        let ppm = (next() % 400) as i64 - 200;
        let f = |t: u64| (t as i128 + 1_234_567 + (t as i128 * ppm as i128) / 1_000_000) as u64;
        let (ptm0, ptm1) = (f(tmu0), f(tmu1));
        let p = ptm::params(tmu0, ptm0, tmu1, ptm1).unwrap();
        assert!(p.valid() && (0.99..1.01).contains(&p.slope()), "{p:?}");
        assert_eq!(ptm::reconstruct(&p, tmu1), ptm1 as i128, "the quantization error at the second point is compensated");
        let e0 = ptm::reconstruct(&p, tmu0) - ptm0 as i128;
        assert!(e0.abs() <= span as i128 / (1 << 31) + 2, "error {e0} ns at the first sample, span {span}");
    }
    assert_eq!(ptm::params(5, 10, 5, 20), None);
    assert_eq!(ptm::params(5, 10, 9, 10), None);
}

#[test]
fn a_slope_is_a_32_bit_fixed_point_number_below_2() {
    assert_eq!(Params { a: 0x4000_0000, b: 0 }.slope(), 0.5);
    assert_eq!(Params { a: 0xc000_0000, b: 0 }.slope(), 1.5);
    assert!(!Params { a: 0, b: 0 }.valid());
    // slope 1.0 is 8000_0000h: bit 31 is the integer part
    let p = ptm::params(0, 0, 86_400_000_000_000, 86_400_000_000_000).unwrap();
    assert_eq!(p.a, 0x8000_0000);
    assert_eq!(p.b, 0);
}

#[test]
fn generators_and_consumers_stay_silent_during_a_time_disruption() {
    assert!(ptm::generator_may_answer(false));
    assert!(!ptm::generator_may_answer(true));
    assert!(ptm::consumer_may_answer(false, true));
    assert!(!ptm::consumer_may_answer(false, false), "no Parameters received after the bit was cleared");
    assert!(!ptm::consumer_may_answer(true, true));
}
