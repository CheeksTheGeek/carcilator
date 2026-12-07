// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop)]
mod common;
use common::*;
use lpddr6::packet::{self, Side};
use lpddr6::{Bits, Cmd};

fn payload(seed: u8) -> [u8; 32] {
    let mut p = [0u8; 32];
    for (i, b) in p.iter_mut().enumerate() {
        *b = seed.wrapping_mul(31).wrapping_add(i as u8 * 7);
    }
    p
}

#[test]
fn write_then_read_back() {
    for (tck, band) in RATES {
        let mut t = Tb::boot_mode(tck, band, 16, Tb::opt(), false);
        let tm = t.dev.tm(0).unwrap();
        let a = t.cur;
        t.act(a, 3, 0x123);
        let w = a + 2 + tm.trcdw as u64 + 4;
        let w = (w + 1) & !1;
        t.cmd(w, Cmd::Wr { long: false, ws: true, ap: false, col: 5, bank: 3, sc: 0, target: true });
        let p = payload(9);
        let beats = packet::pack(&p, Side::default());
        let t_first = (w + 1 + tm.lat.wl as u64) * t.tck;
        for (k, b) in beats.iter().enumerate() {
            t.dq_beat(t_first + k as u64 * t.ui, Bits::known(*b as u32));
        }
        t.wck_window(w + 1 + tm.lat.wl as u64 - 2, w + 1 + tm.lat.wl as u64 + 8);
        let r = (w + 1 + (tm.lat.wl + 6 + tm.twtr_l) as u64 + 4 + 1) & !1;
        t.cmd(r, Cmd::Rd { long: false, ws: true, ap: false, col: 5, bank: 3, sc: 0 });
        let rt = (r + 1 + tm.lat.rl as u64) * t.tck;
        t.wck_window(r + 1 + tm.lat.rl as u64 - 2, r + 1 + tm.lat.rl as u64 + 8);
        t.run_to(r + tm.lat.rl as u64 + 20);
        assert!(t.viol.is_empty(), "rate {tck}: {:?}", t.viol);
        let mut got = [0u16; 24];
        for k in 0..24 {
            let (v, oe) = t.reads.get(&((rt + k as u64 * t.ui) / t.ui)).copied().unwrap_or((Bits::x(12), 0));
            assert_eq!(oe, 0xfff);
            assert_eq!(v.unk, 0);
            got[k] = v.val as u16;
        }
        assert_eq!(packet::unpack(&got).0, p, "rate {tck}");
    }
}
