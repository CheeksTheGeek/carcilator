// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM3 (loopback): the rules of the loopback test modes (JESD238B.01 §6.8, §13.5.7 - §13.5.14, Table 134 notes 11 and 16). The timed rules are run at the
//! picosecond (one picosecond inside the limit: exactly that rule; at the limit: nothing), the sequencing rules with one step on the violating side.
#[macro_use]
mod common;
use common::lbh::*;
use common::*;
use hbm3::loopback::{T_CMISR_PS, T_SMISR_PS};
use hbm3::port1500::op;
use hbm3::{Bits, Rule};

/// A DWORD loopback session with a port loaded with DWORD_MISR; the MISR capture happens `d` ps after the limit tSMISR (defined here) after the last data
/// sample of a write.
fn smisr(d: i64) -> Bench {
    let mut s = S::new(mr7(3, false), true);
    s.h += 14_000;
    let t0 = s.b.now + 2_500_000;
    s.b.at(t0 - 900_000, |p| p.wrst_n = Bits::known(0));
    s.b.at(t0 - 500_000, |p| p.wrst_n = Bits::known(1));
    let mut port = Port { t: t0, quiet: true };
    port.wir(&mut s.b, ALL | op::DWORD_MISR as u16);
    let h = s.h;
    s.wr(0, &wdata(1));
    // UI 7 is sampled at WDQS slot 11 of the burst
    let t_c = s.b.edge(h) + (s.b.ch.mode_registers().wl() as u64 - 1) * s.b.tck + 11 * s.b.ui;
    port.t = (t_c as i64 + T_SMISR_PS as i64 + d) as u64;
    port.cyc(&mut s.b, false, true, false, false, false);
    s.h += 700;
    s.finish();
    s.b
}
chk!(t_smisr, Rule::tSMISR, [], |bad: bool| smisr(if bad { -1 } else { 0 }));

/// The AWORD modes are enabled at the port update `U`; the first CK edge comes `d` ps after tCMISR (defined here).
fn cmisr(d: i64) -> Bench {
    let mut a = Aw::new(0b100);
    let u = a.port.t - 20_000;
    let want = (u as i64 + T_CMISR_PS as i64 + d) as u64;
    let nat = a.b.edge(a.hs) + a.b.half;
    a.b.skip(want - nat);
    let beats = pattern_beats(4, 3);
    a.cycles(&beats);
    a.stop();
    a.finish();
    a.b
}
chk!(t_cmisr, Rule::tCMISR, [], |bad: bool| cmisr(if bad { -1 } else { 0 }));

// A column command in a DWORD loopback mode: RDA is not one of the allowed commands, RD is.
chk!(lb_command, Rule::lb_cmd, [], |bad: bool| {
    let mut s = S::new(mr7(1, false), true);
    s.b.col(s.h, hbm3::command::ColCmd::Rd { bank: bank(0, 0, 0), col: 0, ap: bad });
    s.b.read_strobe(0, s.h, 0, false);
    s.h += GAP;
    let _ = s.finish();
    s.b
});

chk_neg!(lb_command_mrs, Rule::lb_cmd, |_bad: bool| {
    let mut s = S::new(mr7(1, false), true);
    s.b.mrs(s.h, 3, 24);
    s.h += GAP;
    let _ = s.finish();
    s.b
});

// The AWORD modes enabled while MR7 enables the DWORD loopback.
chk!(lb_both, Rule::lb_both, [], |bad: bool| {
    let mut a = Aw::new_with(0b100, if bad { Some(mr7(0, false)) } else { None });
    a.config(0);
    a.finish();
    a.b
});

// The DWORD loopback enabled through MODE_REGISTER_DUMP_SET while the AWORD modes are on.
chk_neg!(lb_both_dump, Rule::lb_both, |_bad: bool| {
    let mut a = Aw::new(0b100);
    a.port.wir(&mut a.b, ALL | op::MODE_REGISTER_DUMP_SET as u16);
    let mut w = vec![false; 128];
    w[8 * 7] = true;
    a.port.wdr(&mut a.b, 128, &w, false, true);
    a.config(0);
    a.finish();
    a.b
});

// AWORD enabled with CK stopped in power-down (the legal entry) against enabled outside power-down.
chk!(aword_entry, Rule::aword_entry, [], |bad: bool| {
    if bad {
        let mut b = rdy();
        let t = b.now + 3_000_000;
        b.at(t - 900_000, |p| p.wrst_n = Bits::known(0));
        b.at(t - 500_000, |p| p.wrst_n = Bits::known(1));
        let mut port = Port { t, quiet: true };
        port.wir(&mut b, ALL | op::AWORD_MISR_CONFIG as u16);
        let w: Vec<bool> = (0..8).map(|i| 0b100u32 >> i & 1 == 1).collect();
        port.wdr(&mut b, 8, &w, false, true);
        let h = b.cur + 400;
        fin(&mut b, h);
        b
    } else {
        let mut a = Aw::new(0b100);
        a.finish();
        a.b
    }
});

// ... and enabled while CK still toggles in power-down.
chk_neg!(aword_entry_ck, Rule::aword_entry, |_bad: bool| {
    let mut b = rdy();
    let p = b.cur;
    b.pde(p);
    let hs = p + 60;
    rnop_rows(&mut b, p, p + 2, hs + 20);
    let t = b.edge(hs);
    let mut port = Port { t: t - 100_000, quiet: true };
    b.at(0, |q| q.wrst_n = Bits::known(0));
    b.at(1_000_000, |q| q.wrst_n = Bits::known(1));
    port.t = (t / 40_000 + 2) * 40_000 + 3_000_000;
    port.wir(&mut b, ALL | op::AWORD_MISR_CONFIG as u16);
    let w: Vec<bool> = (0..8).map(|i| 0b100u32 >> i & 1 == 1).collect();
    port.wdr(&mut b, 8, &w, false, true);
    // keep the clock running past the update
    let hend = p + 60 + (port.t - t) / b.half + 40;
    rnop_rows(&mut b, p, hs + 20, hend);
    b.row_beat(hend, 0b1111);
    fin(&mut b, hend + 40);
    b
});
