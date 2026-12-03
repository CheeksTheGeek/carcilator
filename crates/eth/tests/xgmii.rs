// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! XGMII (Clause 46) rules: every rule of `XgmiiRule` has a negative that reports exactly that rule, the numeric limits (deficit idle count 3, receive gap 5, link fault
//! counts and windows) are tested one unit inside and one outside, frames round-trip on both start lanes with the octet times of the 64-bit view.
use eth::frame::Frame;
use eth::rules::XgmiiRule;
use eth::xgmii::{self, Col, ERR, IDLE, LinkFault, LinkFaultFsm, LinkFaultTx, OCT_PS, SEQ, START, TERM, XgmiiCfg, XgmiiChecker};

fn frame(n: usize) -> Frame {
    Frame::new([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2], 0x0800, (0..n).map(|i| i as u8).collect())
}

fn run(cols: &[Col], cfg: XgmiiCfg) -> XgmiiChecker {
    let mut a = XgmiiChecker::new(cfg);
    for (i, c) in cols.iter().enumerate() {
        a.step(1000 + i as u64 * 6400, *c);
    }
    a
}

fn ids(a: &XgmiiChecker) -> Vec<&'static str> {
    a.log.ids()
}

/// A stream of frames: `gaps[i]` is the interframe gap in octets (the Terminate counts) BEFORE frame i (the first one: idle octets before the Start); the client data
/// length of each frame is chosen so that the NEXT Start lands on lane 0 or 4.
fn stream(gaps: &[usize]) -> Vec<Col> {
    let mut octs: Vec<(u8, bool)> = Vec::new();
    for (i, &g) in gaps.iter().enumerate() {
        let start_gap = if i == 0 { g } else { g - 1 };
        octs.extend(std::iter::repeat_n((IDLE, true), start_gap));
        let next = gaps.get(i + 1).copied().unwrap_or(12);
        // Start at octet position p; the frame has 8 + 14 + n + 4 octets (n >= 46); T follows; the next Start is `next` octets after T inclusive
        let mut n = 46;
        loop {
            let p = octs.len();
            let t = p + 8 + 18 + n;
            if (t + next).is_multiple_of(4) {
                break;
            }
            n += 1;
        }
        let w = frame(n).wire();
        octs.push((START, true));
        octs.extend(w[1..].iter().map(|&b| (b, false)));
        octs.push((TERM, true));
    }
    octs.extend(std::iter::repeat_n((IDLE, true), 16));
    while !octs.len().is_multiple_of(8) {
        octs.push((IDLE, true));
    }
    octs.chunks(8)
        .map(|c| {
            let mut col = Col::IDLE;
            for (k, &(b, ctl)) in c.iter().enumerate() {
                col.set(k, b, ctl);
            }
            col
        })
        .collect()
}

#[test]
fn encode_assemble_round_trip_on_both_start_lanes() {
    for lane in [0usize, 4] {
        for n in [0usize, 1, 46, 47, 100, 1500] {
            let f = frame(n);
            let mut cols = xgmii::encode(&f.wire(), lane);
            cols.push(Col::IDLE);
            let mut a = run(&cols, XgmiiCfg::default());
            assert!(a.log.is_empty(), "lane {lane} n {n}: {:?}", a.log.v);
            assert_eq!(a.frames.len(), 1);
            let w = a.frames.remove(0);
            assert_eq!(w.body, f.octets());
            assert_eq!(w.pre.len(), 7);
            assert!(!w.err);
            // octet times: the Start octet is at lane `lane` of the first column (steps start at 1000 ps)
            assert_eq!(w.t_first, 1000 + lane as u64 * OCT_PS);
            assert_eq!(w.t_sfd, w.t_first + 7 * OCT_PS);
            assert_eq!(w.t_ts, w.t_first + 8 * OCT_PS);
            assert_eq!(w.t_end, w.t_first + (8 + f.octets().len() as u64) * OCT_PS);
        }
    }
}

#[test]
fn sfd_is_positional_and_errors_are_flagged() {
    let f = frame(60);
    let mut wire = f.wire();
    wire[7] = 0xD4;
    let a = run(&xgmii::encode(&wire, 0), XgmiiCfg::default());
    assert_eq!(a.frames[0].sfd, 0xD4);
    assert_eq!(a.frames[0].body, f.octets());
    // an Error character inside the frame flags it without a rule: transmit error propagation is allowed (46.3.3.2)
    let mut cols = xgmii::encode(&f.wire(), 0);
    cols[3].set(2, ERR, true);
    let a = run(&cols, XgmiiCfg::default());
    assert!(a.frames[0].err && a.log.is_empty());
}

#[test]
fn every_rule_has_a_negative_that_reports_exactly_it() {
    for &rule in XgmiiRule::ALL {
        let mut cfg = XgmiiCfg::default();
        let cols: Vec<Col> = match rule {
            XgmiiRule::ControlCode => {
                let mut c = stream(&[12]);
                c[0].set(2, 0x1C, true);
                c
            }
            XgmiiRule::StartLane => xgmii::encode(&frame(60).wire(), 2),
            XgmiiRule::SequenceLane => {
                let mut c = stream(&[12]);
                c[0].set(2, SEQ, true);
                c
            }
            XgmiiRule::InFrame => {
                // an Idle inside the frame, then a data octet outside any frame
                let mut c = stream(&[12]);
                c[4].set(4, IDLE, true);
                c
            }
            XgmiiRule::AfterTerminate => {
                let mut c = xgmii::encode(&frame(60).wire(), 0);
                let last = c.len() - 1;
                let t = (0..8).find(|&k| c[last].lane(k) == (TERM, true)).unwrap();
                c[last].set(t + 1, 0x55, false);
                c
            }
            XgmiiRule::SequenceSet => {
                let mut c = stream(&[12]);
                c[0].set(0, SEQ, true);
                c[0].set(1, 0, false);
                c[0].set(2, 0, false);
                c[0].set(3, 4, false);
                c
            }
            XgmiiRule::DeficitIdle => stream(&[12, 8]),
            XgmiiRule::RxMinIpg => {
                cfg.rx_side = true;
                stream(&[12, 4])
            }
            XgmiiRule::LinkFaultTx | XgmiiRule::LinkFaultIdle => continue,
        };
        let a = run(&cols, cfg);
        assert_eq!(ids(&a), [rule.id()], "{rule:?}: {:?}", a.log.v);
    }
}

#[test]
fn control_codes_of_table_46_3() {
    // Idle, Terminate, Error, Start, Sequence are fine; every other control value is reserved (0x06 LPI only with EEE)
    for v in 0u16..=255 {
        let v = v as u8;
        let mut c = vec![Col::IDLE, Col::IDLE];
        c[0].set(1, v, true);
        let a = run(&c, XgmiiCfg::default());
        let known = matches!(v, IDLE | TERM | ERR);
        let seq_start = v == START || v == SEQ; // reported as other rules on lane 1
        let got = ids(&a);
        if known {
            assert!(got.is_empty(), "{v:02x}: {got:?}");
        } else if seq_start {
            assert!(!got.is_empty() && !got.contains(&"ETH-X1"), "{v:02x}: {got:?}");
        } else {
            assert_eq!(got, ["ETH-X1"], "{v:02x}");
        }
    }
    let mut c = vec![Col::IDLE];
    c[0].set(1, 0x06, true);
    assert!(run(&c, XgmiiCfg { rx_side: false, lpi: true }).log.is_empty());
}

#[test]
fn sequence_ordered_sets() {
    for ty in 0u8..=6 {
        let c = vec![Col::fault(ty)];
        let a = run(&c, XgmiiCfg::default());
        assert_eq!(a.log.is_empty(), (1..=3).contains(&ty), "type {ty}: {:?}", a.log.v);
    }
}

#[test]
fn deficit_idle_count_is_bounded_by_three() {
    // IFG 12 never builds a deficit, one gap of 9 octets uses the whole allowance of 3, two in a row do not, a long gap pays it back
    assert!(ids(&run(&stream(&[12, 12, 12]), XgmiiCfg::default())).is_empty());
    let a = run(&stream(&[12, 9]), XgmiiCfg::default());
    assert!(a.log.is_empty(), "{:?}", a.log.v);
    assert_eq!(a.dic(), 3);
    assert_eq!(ids(&run(&stream(&[12, 8]), XgmiiCfg::default())), ["ETH-X7"]);
    assert_eq!(ids(&run(&stream(&[12, 9, 9]), XgmiiCfg::default())), ["ETH-X7"]);
    assert!(ids(&run(&stream(&[12, 9, 15, 9]), XgmiiCfg::default())).is_empty());
    assert_eq!(ids(&run(&stream(&[12, 9, 14, 9]), XgmiiCfg::default())), ["ETH-X7"]);
}

#[test]
fn receive_side_minimum_gap_is_five_octets() {
    let rx = XgmiiCfg { rx_side: true, lpi: false };
    assert!(ids(&run(&stream(&[12, 5]), rx.clone())).is_empty());
    assert_eq!(ids(&run(&stream(&[12, 4]), rx)), ["ETH-X8"]);
}

fn fault_columns(f: &mut LinkFaultFsm, n: usize, ty: u8) {
    for _ in 0..n {
        f.column(Some(ty));
    }
}

#[test]
fn link_fault_state_diagram() {
    // three Local Fault ordered sets do not set link_fault, the fourth does
    let mut f = LinkFaultFsm::default();
    fault_columns(&mut f, 3, 1);
    assert_eq!(f.link_fault, LinkFault::Ok);
    fault_columns(&mut f, 1, 1);
    assert_eq!(f.link_fault, LinkFault::Local);
    // 127 columns without a fault sequence keep it, the 128th clears it (col_cnt > 127)
    for _ in 0..127 {
        f.column(None);
    }
    assert_eq!(f.link_fault, LinkFault::Local);
    f.column(None);
    assert_eq!(f.link_fault, LinkFault::Ok);
    // a different type restarts the count: 3 Local, 1 Remote, then 3 Remote more
    let mut f = LinkFaultFsm::default();
    fault_columns(&mut f, 3, 1);
    fault_columns(&mut f, 3, 2);
    assert_eq!(f.link_fault, LinkFault::Ok);
    fault_columns(&mut f, 1, 2);
    assert_eq!(f.link_fault, LinkFault::Remote);
    // fault sequences 127 columns apart still count
    let mut f = LinkFaultFsm::default();
    for _ in 0..4 {
        f.column(Some(3));
        for _ in 0..127 {
            f.column(None);
        }
    }
    assert_eq!(f.link_fault, LinkFault::LinkInterruption);
    assert_eq!(LinkFaultFsm::seq_of(&Col::fault(2), 4), Some(2));
    assert_eq!(LinkFaultFsm::seq_of(&Col::IDLE, 0), None);
}

#[test]
fn link_fault_response_of_the_transmitter() {
    // Local Fault received: the transmitter must send Remote Fault ordered sets after the reaction window of 8 transfers
    let mut tx = LinkFaultTx::new();
    let mut first = None;
    for i in 0..40u64 {
        tx.step(i * 6400, Col::fault(1), Col::IDLE);
        if first.is_none() && !tx.log.is_empty() {
            first = Some(i);
        }
    }
    assert_eq!(tx.log.ids(), ["ETH-X9"]);
    // link_fault is set after the 4th transfer (2 columns of 2 transfers: index 3), the window counts 8 more
    assert_eq!(first, Some(5));
    assert_eq!(tx.log.v[0].t, 5 * 6400 + 4 * 800, "the first reported transfer is the 8th after link_fault was set (lane 4 of column 5)");
    let mut ok = LinkFaultTx::new();
    for i in 0..40u64 {
        ok.step(i * 6400, Col::fault(1), Col::fault(2));
    }
    assert!(ok.log.is_empty());
    // Remote Fault received: only idles may be sent
    let mut tx = LinkFaultTx::new();
    for i in 0..40u64 {
        tx.step(i * 6400, Col::fault(2), if i == 30 { Col::fault(2) } else { Col::IDLE });
    }
    assert_eq!(tx.log.ids(), ["ETH-X10"]);
    let mut tx = LinkFaultTx::new();
    for i in 0..40u64 {
        tx.step(i * 6400, Col::fault(3), Col::IDLE);
    }
    assert!(tx.log.is_empty());
}
