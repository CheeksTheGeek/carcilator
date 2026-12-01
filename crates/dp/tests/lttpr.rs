// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LTTPR: the capability field, the mode register, per-hop link training through one to eight repeaters, the register map of Table 2-198 and the exact limit of the status read
//! interval (kills the +1 / -1 mutants of the LTTPR limits).

mod lttpr_neg;

use dp::aux::{Rep, Req};
use dp::Rule;
use dp::lt::LtFault;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::lttpr::*;
use dp::ml::SstCfg;
use dp::sink::SinkCfg;

const MS: u64 = 1_000_000_000;

fn link(n: usize) -> Link {
    let mut l = Link::new(SinkCfg::default(), SstCfg { lanes: 4, ..Default::default() });
    l.lttpr = Some(Lttpr::new(n, SinkCfg::default()));
    l.plug(100 * MS);
    l
}

#[test]
fn the_capability_field_reads_in_both_modes() {
    let mut l = link(2);
    let r = l.aux(&Req::native_read(CAP, 8)).unwrap();
    assert_eq!(r.data, [0x14, 0x1e, 0x40, 0x55, 0x04, 0, 0, 0]);
    l.aux(&Req::native_write(CAP + 3, &[0xAA]));
    assert_eq!(l.aux(&Req::native_read(CAP + 3, 1)).unwrap().data, [0xAA]);
    // a value other than 55h / AAh is not accepted
    let r = l.aux(&Req::native_write(CAP + 3, &[0x11])).unwrap();
    assert_eq!(r.native, 1);
    assert_eq!(l.aux(&Req::native_read(CAP + 3, 1)).unwrap().data, [0xAA]);
}

#[test]
fn per_hop_training_through_one_and_two_repeaters() {
    for n in [1usize, 2] {
        let mut l = link(n);
        let r = train_chain(&mut l, SrcCfg::default());
        assert!(r.ok, "{n} repeaters: {:?}", r.hops.iter().map(|h| &h.log).collect::<Vec<_>>());
        assert_eq!(r.hops.len(), n + 1);
        l.run_to(l.now + 3 * MS);
        l.finish();
        assert!(l.chk.rules().is_empty(), "{n}: {:?}", l.chk.rules());
    }
}

#[test]
fn the_link_training_rules_judge_every_hop() {
    // DP2 3.6.6: the link into a repeater is trained like the one into the DPRX; the PHY_REPEATERx registers stand in for the DPRX's
    for (f, r) in [
        (LtFault::StartNonZero, Rule::StartLevel),
        (LtFault::SkipCrWait, Rule::CrWait),
        (LtFault::IgnoreAdjust, Rule::HonourAdjust),
        (LtFault::BadCombo, Rule::DriveCombination),
        (LtFault::BadScramBit, Rule::ScramblingBit),
        (LtFault::NoLaneSet, Rule::LaneSetWithPattern),
    ] {
        let got = lttpr_neg::hop_fault(f);
        assert_eq!(got, [r].into_iter().collect(), "{f:?}");
    }
}

#[test]
fn transparent_mode_passes_the_repeater_registers_through_to_the_dprx() {
    let mut l = link(1);
    // F0010h.. in Transparent mode is DPRX space: ACK with zero data, a write is NACKed
    let r = l.aux(&Req::native_read(rep_reg(1, 0), 1)).unwrap();
    assert_eq!((r.native, r.data), (0, vec![0]));
    let r = l.aux(&Req::native_write(rep_reg(1, 0), &[0x21])).unwrap();
    assert_eq!(r.native, 1);
}

fn feed(c: &mut dp::lttprchk::LttprChk, req: &Req, rep: &Rep, t_req: u64, t_end: u64) {
    c.txn(req, rep, t_req, t_end, 4, 1);
}

#[test]
fn the_status_read_interval_of_a_repeater_is_exact() {
    use dp::lttprchk::LttprChk;
    for (rd, need) in [(0u8, 400_000_000u64), (1, 4 * MS), (3, 12 * MS)] {
        for (dt, bad) in [(need, false), (need - 1, true)] {
            let mut c = LttprChk::new();
            feed(&mut c, &Req::native_read(CAP, 5), &Rep::ack(&[0x14, 0x1e, 0x80, 0x55, 0x04]), 0, 1);
            feed(&mut c, &Req::native_write(CAP + 3, &[0xAA]), &Rep::ack(&[]), 2, 3);
            feed(&mut c, &Req::native_read(rep_reg(1, 0x10), 1), &Rep::ack(&[rd]), 4, 5);
            feed(&mut c, &Req::native_read(rep_reg(1, 0x11), 1), &Rep::ack(&[3]), 6, 7);
            feed(&mut c, &Req::native_write(rep_reg(1, 0), &[0x21, 0, 0, 0, 0]), &Rep::ack(&[]), 8, 9);
            let t = 10 * MS;
            feed(&mut c, &Req::native_write(rep_reg(1, 0), &[0x07, 0, 0, 0, 0]), &Rep::ack(&[]), t - 1000, t);
            feed(&mut c, &Req::native_read(rep_reg(1, 0x20), 5), &Rep::ack(&[0x77, 0x77, 1, 0, 0]), t + dt, t + dt + 1000);
            let got: Vec<_> = c.viol.iter().map(|v| v.0).collect();
            assert_eq!(got, if bad { vec![dp::Rule::LttprRdInterval] } else { vec![] }, "TRAINING_AUX_RD_INTERVAL {rd}, read {dt} ps after the write");
        }
    }
}

#[test]
fn a_128b_132b_link_reads_and_honours_the_128b_132b_interval_register() {
    // DP2 3.6.6.3: the DPTX reads 128b/132b_TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx (F0022h for LTTPR1) and uses it; the 8b/10b interval and the transmitter capability are not read
    use dp::lttprchk::LttprChk;
    for (rd, need) in [(0u8, 400_000_000u64), (1, 4 * MS)] {
        for (dt, bad) in [(need, false), (need - 1, true)] {
            let mut c = LttprChk::new();
            let f = |c: &mut LttprChk, req: &Req, rep: &Rep, a: u64, b: u64| c.txn(req, rep, a, b, 4, 2);
            f(&mut c, &Req::native_read(CAP, 5), &Rep::ack(&[0x20, 0x1e, 0x80, 0x55, 0x04]), 0, 1);
            f(&mut c, &Req::native_write(CAP + 3, &[0xAA]), &Rep::ack(&[]), 2, 3);
            f(&mut c, &Req::native_read(rep_reg(1, 0x12), 1), &Rep::ack(&[rd]), 4, 5);
            f(&mut c, &Req::native_write(rep_reg(1, 0), &[0x01, 0, 0, 0, 0]), &Rep::ack(&[]), 8, 9);
            let t = 10 * MS;
            f(&mut c, &Req::native_write(rep_reg(1, 0), &[0x02, 0, 0, 0, 0]), &Rep::ack(&[]), t - 1000, t);
            f(&mut c, &Req::native_read(rep_reg(1, 0x20), 5), &Rep::ack(&[0x77, 0x77, 1, 0, 0]), t + dt, t + dt + 1000);
            let got: Vec<_> = c.viol.iter().map(|v| v.0).collect();
            assert_eq!(got, if bad { vec![dp::Rule::LttprRdInterval] } else { vec![] }, "128b/132b interval {rd}, read {dt} ps after the pattern");
        }
    }
    // without the read of the 128b/132b interval register the link is trained without its capabilities
    let mut c = LttprChk::new();
    c.txn(&Req::native_read(CAP, 5), &Rep::ack(&[0x20, 0x1e, 0x80, 0x55, 0x04]), 0, 1, 4, 2);
    c.txn(&Req::native_write(CAP + 3, &[0xAA]), &Rep::ack(&[]), 2, 3, 4, 2);
    c.txn(&Req::native_write(rep_reg(1, 0), &[0x01, 0, 0, 0, 0]), &Rep::ack(&[]), 8, 9, 4, 2);
    assert_eq!(c.viol.iter().map(|v| v.0).collect::<Vec<_>>(), vec![dp::Rule::LttprCapsFirst]);
}

#[test]
fn three_and_eight_repeaters_train_in_order_without_a_violation() {
    for n in [3usize, 8] {
        let mut l = link(n);
        let r = train_chain(&mut l, SrcCfg::default());
        assert!(r.ok, "{n} repeaters");
        assert_eq!(r.hops.len(), n + 1);
        l.run_to(l.now + 3 * MS);
        l.finish();
        assert!(l.chk.rules().is_empty(), "{n}: {:?}", l.chk.rules());
        assert_eq!(l.chk.lttpr.hops_trained, n as u64);
    }
}

#[test]
fn short_replies_and_odd_lane_counts_do_not_panic_the_checker() {
    use dp::lttprchk::LttprChk;
    let mut c = LttprChk::new();
    c.txn(&Req::native_read(CAP, 5), &Rep::ack(&[0x14, 0x1e, 0x80, 0x55, 0x04]), 0, 1, 4, 1);
    c.txn(&Req::native_write(CAP + 3, &[0xAA]), &Rep::ack(&[]), 2, 3, 4, 1);
    // a one-byte status reply for a 5-byte read (short), with absurd lane counts
    for lanes in [0usize, 4, 9] {
        c.txn(&Req::native_read(rep_reg(1, 0x20), 5), &Rep::ack(&[0x77]), 4, 5, lanes, 1);
        c.txn(&Req::native_read(rep_reg(1, 0x20), 1), &Rep::ack(&[]), 4, 5, lanes, 1);
    }
    // a write request whose data is shorter than its length byte
    let mut w = Req::native_write(0x100, &[1, 2, 3]);
    w.data.truncate(1);
    c.txn(&w, &Rep::ack(&[]), 6, 7, 4, 1);
    assert!(c.viol.is_empty(), "{:?}", c.viol);
}

#[test]
fn a_128b_capable_chain_reports_the_128b_capability_registers() {
    let mut l = link(1);
    l.lttpr.as_mut().unwrap().rev = 0x20;
    let r = l.aux(&Req::native_read(CAP, 8)).unwrap();
    assert_eq!(r.data[0], 0x20);
    assert_eq!(r.data[6], 1);
    assert_eq!(r.data[7], 7);
}

#[test]
fn the_hpd_pass_through_is_200_us_per_repeater() {
    assert!(lttpr_neg::hpd_pulse(400_000_000).is_empty());
    assert_eq!(lttpr_neg::hpd_pulse(400_000_001).len(), 1);
}
