// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `frl::ced::Counters` (the FRL slice's model of SCDC 0x50 .. 0x5A) against the SCDC register file of the lead (`hdmi::scdc::Scdc`): the same events give the same bytes, checksum, Valid flags
//! and clear-on-read behaviour (10.4.1.8, 6.6.2, 6.5.4.3).

use hdmi::frl::ced::Counters;
use hdmi::scdc::{Scdc, off};
use hdmi::{MS, Ps};

fn scdc_bytes(s: &mut Scdc, t: Ps, four: bool) -> [u8; 11] {
    let mut b = [0u8; 11];
    for (i, v) in b.iter_mut().enumerate() {
        *v = s.read(t, 0x50 + i as u8);
    }
    s.stop(t);
    let _ = four;
    b
}

#[test]
fn counters_and_scdc_agree_on_layout_checksum_valid_and_clear_on_read() {
    for four in [false, true] {
        let mut s = Scdc::new();
        s.write(0, off::CONFIG_1, if four { 6 } else { 2 });
        let mut c = Counters::new();
        let lanes = if four { 4 } else { 3 };
        for l in 0..lanes {
            s.set_ced_valid(l, true);
            c.start_lane(l);
        }
        s.set_rs_valid(true);
        c.start_rs();
        let mut t: Ps = MS;
        for (lane, n) in [(0usize, 300u32), (1, 1), (2, 5)].into_iter().chain(four.then_some((3, 7))) {
            for _ in 0..n {
                s.ced_error(t, lane);
                c.error(lane);
                t += 1;
            }
        }
        for _ in 0..0x2A1 {
            s.rs_correction(t);
            c.correction(1);
            t += 1;
        }
        let want = c.read(four);
        let got = scdc_bytes(&mut s, t + 10 * MS, four);
        assert_eq!(&got[..7], &want[..7], "4 lanes: {four}: CED registers 0x50 .. 0x56");
        if four {
            assert_eq!(&got[7..9], &want[7..9]);
        }
        assert_eq!(&got[9..], &want[9..], "RSCC");
        // cleared by the read, Valid kept
        let want2 = c.registers(four);
        let got2 = scdc_bytes(&mut s, t + 20 * MS, four);
        assert_eq!(&got2[..7], &want2[..7]);
        assert_eq!(&got2[9..], &want2[9..]);
        assert!(got2[1] & 0x80 != 0 && got2[10] & 0x80 != 0);
        assert_eq!(got2[0], 0);
    }
}

#[test]
fn counters_saturate_at_0x7fff_in_both_models() {
    let mut s = Scdc::new();
    let mut c = Counters::new();
    s.set_ced_valid(0, true);
    c.start_lane(0);
    s.write(0, off::CONFIG_1, 2);
    for i in 0..0x8010u32 {
        s.ced_error(u64::from(i), 0);
        c.error(0);
    }
    let got = scdc_bytes(&mut s, 10 * MS, false);
    let want = c.registers(false);
    assert_eq!((got[0], got[1]), (0xFF, 0xFF));
    assert_eq!(&got[..7], &want[..7]);
}
