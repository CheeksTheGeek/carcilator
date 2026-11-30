// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level scenarios: bring-up, write/read loopback, refresh.

mod common;
use common::*;
use sphbm4::cmd::*;
use sphbm4::host::Host;

#[test]
fn bring_up_is_clean() {
    let e = Env::new();
    assert!(e.viol().is_empty(), "{:#?}", e.viol().iter().map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(e.q.channel(0).in_run());
    assert_eq!(e.q.channel(0).mr.wl(), e.lat.wl);
    assert_eq!(e.q.channel(3).mr.rl(), e.lat.rl);
    let (ce, ue) = e.q.fec_counts();
    assert_eq!((ce, ue), (0, 0));
}

#[test]
fn write_read_loopback() {
    let mut e = Env::new();
    let lim = e.lim();
    let t0 = e.next;
    let ch = 1usize;
    e.h.act(ch, t0, 0, 0, 3, 0x123, false);
    let tw = t0 + 2 + lim.trcdwr;
    let tw = tw + (tw & 1);
    e.h.col(ch, tw, ColCmd::Wr { pc: 0, sid: 0, ba: 3, col: 5, ap: false });
    let dq: [u32; 8] = std::array::from_fn(|i| 0xA5A5_0000 | (i as u32 * 0x111));
    let words = Host::pc_words(0, dq, [1, 2, 3, 0, 1, 2, 3, 0], [0; 8]);
    let ui = e.h.wr_ui(tw, e.lat.wl);
    e.h.write_words(ui, ch, words);
    // read after tWTR
    let tr = tw + 2 * (e.lat.wl as u64 + 2) + lim.twtrl + 4;
    let tr = tr + (tr & 1);
    e.h.col(ch, tr, ColCmd::Rd { pc: 0, sid: 0, ba: 3, col: 5, ap: false });
    e.next = tr + 2 * e.lat.rl as u64 + 20;
    e.settle();
    assert!(e.viol().is_empty(), "{:#?}", e.viol().iter().map(|v| v.to_string()).collect::<Vec<_>>());
    let rui = e.h.rd_ui(tr, e.lat.rl);
    let (val, unk, oe) = e.h.read_words(ch, rui);
    for j in 0..8 {
        let got = ((val[j] >> 8) & 0xFFFF_FFFF) as u32;
        assert_eq!(got, dq[j], "beat {j}");
        assert_eq!((unk[j] >> 8) & 0xFFFF_FFFF, 0);
        assert_eq!((oe[j] >> 8) & 0xFFFF_FFFF, 0xFFFF_FFFF);
    }
}
