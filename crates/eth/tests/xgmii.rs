// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! XGMII 64-bit columns: frame encode / assemble round trip and the octet times.
use eth::frame::Frame;
use eth::xgmii::{self, Col, OCT_PS, XgmiiAsm};

fn frame(n: usize) -> Frame {
    Frame::new([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2], 0x0800, (0..n).map(|i| i as u8).collect())
}

fn run(cols: &[Col], t0: u64) -> XgmiiAsm {
    let mut a = XgmiiAsm::new();
    for (i, c) in cols.iter().enumerate() {
        a.step(t0 + i as u64 * 6400, *c);
    }
    a
}

#[test]
fn encode_assemble_round_trip_on_both_start_lanes() {
    for lane in [0usize, 4] {
        for n in [0usize, 1, 46, 47, 100, 1500] {
            let f = frame(n);
            let mut cols = xgmii::encode(&f.wire(), lane);
            cols.push(Col::IDLE);
            let a = run(&cols, 1000);
            assert_eq!(a.frames.len(), 1, "lane {lane} n {n}");
            let w = &a.frames[0];
            assert_eq!(w.body, f.octets());
            assert_eq!(w.pre.len(), 7);
            assert!(!w.err);
            // octet times: the Start octet is at lane `lane` of the first column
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
    let a = run(&xgmii::encode(&wire, 0), 0);
    assert_eq!(a.frames[0].sfd, 0xD4);
    assert_eq!(a.frames[0].body, f.octets());
    // an Error character inside the frame flags it; a stray idle ends it as an error
    let mut cols = xgmii::encode(&f.wire(), 0);
    cols[3].set(2, xgmii::ERR, true);
    assert!(run(&cols, 0).frames[0].err);
    let mut cols = xgmii::encode(&f.wire(), 0);
    cols[3].set(2, xgmii::IDLE, true);
    let a = run(&cols, 0);
    assert!(a.frames[0].err);
}
