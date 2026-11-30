// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! First end-to-end scenarios at the pins: boot, a write burst and its read back, for S4 / S2 / NVM.
mod common;
use common::*;
use lpddr2::{Cmd, Density, Kind, Width};

#[test]
fn boot_s4_x16_800() {
    let mut tb = Tb::new(cfg(Kind::S4, Width::X16, Density::Gb1, 800, 2500));
    let n = tb.boot();
    tb.run_to(n + 10);
    assert!(tb.viols.is_empty(), "{}", tb.fmt_viol());
    assert!(tb.dev.ready());
}

#[test]
fn write_read_back_s4_x16() {
    let mut tb = Tb::new(cfg(Kind::S4, Width::X16, Density::Gb1, 800, 2500));
    let mut n = tb.boot();
    let tm = tb.dev.timings().clone();
    let (rl, wl) = (tm.rl_min as u64, tm.wl_min as u64);
    n += 4;
    tb.cmd(n, Cmd::Act { ba: 1, row: 0x123 });
    let w = n + tm.trcd as u64;
    tb.cmd(w, Cmd::Wr { ba: 1, col: 8, ap: false });
    tb.wdata(w, wl, tb.tck, &[0x1111_aaaa, 0x2222_bbbb, 0x3333_cccc, 0x4444_dddd], &[0, 0, 0, 0]);
    let r = w + wl + 2 + tm.twtr as u64 + 4;
    tb.cmd(r, Cmd::Rd { ba: 1, col: 8, ap: false });
    tb.run_to(r + rl + 8);
    assert!(tb.viols.is_empty(), "{}", tb.fmt_viol());
    let b = tb.rbeats(r, rl, 4);
    let exp = [0xaaaau32, 0xbbbb, 0xcccc, 0xdddd];
    for i in 0..4 {
        assert_eq!(b[i], (exp[i], 0), "beat {i}");
    }
}

/// Back to back reads (tCCD = BL/2): the strobe keeps toggling through the second burst's preamble window.
#[test]
fn back_to_back_reads_keep_the_strobe_toggling() {
    let (mut tb, n) = ready(Kind::S4, Width::X16, Density::Gb1, 800);
    let tm = tb.tm();
    tb.act(n, 0, 3);
    let r = n + tm.trcd as u64;
    tb.rd(r, 0, 0, false);
    tb.rd(r + 2, 0, 4, false);
    tb.finish(r + 30, 30);
    assert!(tb.clean(), "{}", tb.fmt_viol());
    let rl = tb.rl();
    for k in 0..8u64 {
        let o = tb.out_at(r + rl, k).unwrap();
        assert_eq!(o.dqs_oe & 1, 1, "DQS driven at half clock {k}");
        assert_eq!(o.dqs_t.val & 1, u32::from(k % 2 == 0), "DQS_t at half clock {k}");
    }
}

/// The device's own read strobes come back on the DQS pins after the board's tDQSCK delay: a write command registered while they are
/// still on the bus (read to write at exactly the tRTW spacing) must not see them as its write strobe.
#[test]
fn own_read_strobes_are_not_write_strobes() {
    let (mut tb, n) = ready(Kind::S4, Width::X32, Density::Gb1, 1066);
    let tm = tb.tm();
    let (rl, wl, tck) = (tb.rl(), tb.wl(), tb.tck);
    tb.act(n, 0, 3);
    let r = n + tm.trcd as u64;
    tb.rd(r, 0, 0, false);
    let w = r + rl + u64::from(tm.ru(tm.tdqsck_max_ps)) + 2 + 1 - wl;
    tb.wr(w, 0, 8, false);
    // the echo of the read burst: preamble low, four beats, postamble low, then released, all tDQSCK = 3500 ps late
    let (t0, d) = (tb.t_of(r + rl), 3500u64);
    for l in 0..tb.width.lanes() {
        tb.at(t0 - tck + d, Ev::Dqs(l, Some(false)));
        for k in 0..4u64 {
            tb.at(t0 + k * (tck / 2) + d, Ev::Dqs(l, Some(k % 2 == 0)));
        }
        tb.at(t0 + 4 * (tck / 2) + d, Ev::Dqs(l, Some(false)));
        tb.at(t0 + 5 * (tck / 2) + d, Ev::Dqs(l, None));
    }
    tb.finish(w + 30, 30);
    assert!(tb.clean(), "{}", tb.fmt_viol());
}

/// A bank closed by auto precharge is idle once the precharge has begun (5.9.3): the Activate at the earliest legal clock is clean,
/// one clock earlier is a tRC / tRPpb error but never "active bank".
#[test]
fn auto_precharge_closes_the_bank() {
    for early in [false, true] {
        let (mut tb, n) = ready(Kind::S4, Width::X16, Density::Gb1, 800);
        let tm = tb.tm();
        tb.act(n, 2, 5);
        let r = n + tm.trcd as u64;
        tb.rd(r, 2, 0, true);
        let off = tb.bl / 2 + u64::from(tm.trtp.max(2)) - 2;
        let a = (r + off + tm.trppb as u64).max(n + tm.trc_pb as u64) - u64::from(early);
        tb.act(a, 2, 6);
        tb.finish(a + 10, 20);
        let rules = tb.rules();
        if early {
            assert!(rules.contains(&lpddr2::Rule::tRC) || rules.contains(&lpddr2::Rule::tRPpb), "{rules:?}");
            assert!(!rules.contains(&lpddr2::Rule::bank_state), "{rules:?}");
        } else {
            assert!(tb.clean(), "{}", tb.fmt_viol());
        }
    }
}
