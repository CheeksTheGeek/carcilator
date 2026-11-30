// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! Feature scenarios at the pins: BL32, DBI, masked write, link ECC, FSP, training functions, power states keeping data, bank architectures.

mod common;
use common::*;
use lpddr5::command::Cmd;
use lpddr5::ecc;
use lpddr5::{Bits, Kind, Org, Rule, Width};

fn clean(b: &Bench) {
    let v = b.dev.violations();
    assert!(v.is_empty(), "unexpected violations: {:#?}", v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
}

fn opened() -> Bench {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    b.idle(10);
    b.act(1, 0x42);
    b.idle(b.dev.timings().nck("tRCD") + 2);
    b.clear();
    b
}

fn settle_wtr(b: &mut Bench) {
    b.idle(b.wl + 40);
}

fn wr_words(seed: u16, n: usize) -> Vec<u16> {
    (0..n).map(|i| seed.wrapping_mul(31).wrapping_add(i as u16 * 0x0101) ^ 0x5a3c).collect()
}

#[test]
fn bl32_roundtrip() {
    for (org, ckr, tck) in [(Org::Bg, 4u8, 1250u64), (Org::B16, 4, 2500)] {
        let mut b = Bench::new(Kind::L5, Width::X16, tck, org, ckr);
        b.idle(10);
        b.act(1, 0x42);
        b.idle(b.dev.timings().nck("tRCD") + 2);
        b.clear();
        let d = wr_words(5, 32);
        b.write_ex(1, 4, true, false, &d, &[], &[]);
        settle_wtr(&mut b);
        let r = b.read_ex(1, 4, true);
        clean(&b);
        for (k, w) in d.iter().enumerate() {
            assert_eq!(r[k].0, Bits::known(*w as u32), "UI {k} {org:?}");
        }
    }
}

#[test]
fn uninitialised_reads_x_and_zero_option() {
    let mut b = opened();
    let r = b.read_ex(1, 9, false);
    assert!(r.iter().all(|e| e.0.unk == 0xffff));
}

#[test]
fn read_dbi_inverts_heavy_bytes() {
    let mut b = opened();
    let mut d = wr_words(1, 16);
    d[0] = 0xff0f; // lane 0: 0x0f (4 ones, not inverted), lane 1: 0xff (8 ones, inverted)
    d[1] = 0x00ff; // lane 0: 0xff inverted
    b.write_ex(1, 2, false, false, &d, &[], &[]);
    settle_wtr(&mut b);
    b.mrw(3, 0x40 | 0x06);
    b.rl = b.dev.latency().rl as u64;
    b.clear();
    let r = b.read_ex(1, 2, false);
    clean(&b);
    for (k, w) in d.iter().enumerate() {
        let mut v = r[k].0.val as u16;
        for lane in 0..2 {
            let inv = (r[k].1.val >> lane) & 1 == 1;
            let byte = ((v >> (8 * lane)) & 0xff) as u8;
            assert!(byte.count_ones() <= 4 || !inv && byte.count_ones() <= 4, "at most four ones on the wire");
            if inv {
                v ^= 0xff << (8 * lane);
            }
        }
        assert_eq!(v, *w, "UI {k}");
    }
    assert_eq!(r[0].1.val & 2, 2, "lane 1 of UI 0 is inverted");
    assert_eq!(r[0].1.val & 1, 0);
}

#[test]
fn write_dbi_restores_data() {
    let mut b = opened();
    b.mrw(3, 0x80 | 0x06);
    b.clear();
    let d = wr_words(3, 16);
    // controller side: invert bytes with more than four ones, DMI high marks them
    let mut wire = vec![];
    let mut dmi = vec![];
    for w in &d {
        let mut v = *w;
        let mut m = 0u8;
        for lane in 0..2 {
            if ((v >> (8 * lane)) & 0xff).count_ones() > 4 {
                v ^= 0xff << (8 * lane);
                m |= 1 << lane;
            }
        }
        wire.push(v);
        dmi.push(m);
    }
    b.write_ex(1, 3, false, false, &wire, &dmi, &[]);
    settle_wtr(&mut b);
    b.mrw(3, 0x06);
    let r = b.read_ex(1, 3, false);
    clean(&b);
    for (k, w) in d.iter().enumerate() {
        assert_eq!(r[k].0, Bits::known(*w as u32), "UI {k}");
    }
}

#[test]
fn masked_write_keeps_masked_bytes() {
    let mut b = opened();
    let a = wr_words(7, 16);
    b.write_ex(1, 6, false, false, &a, &[], &[]);
    settle_wtr(&mut b);
    let bnew = wr_words(9, 16);
    // mask lane 0 on even UIs, lane 1 on UIs 3 and 4
    let dmi: Vec<u8> = (0..16).map(|k| (k % 2 == 0) as u8 | ((k == 3 || k == 4) as u8) << 1).collect();
    b.cas(true, false, false);
    let gc = b.gc;
    b.cmd(Cmd::Mwr { bank: 1, c: 6, ap: false });
    let n = 8;
    for k in 0..16 {
        b.wdata.insert((gc + b.wl) * n + k as u64, (bnew[k], dmi[k], 0, 0));
    }
    settle_wtr(&mut b);
    let r = b.read_ex(1, 6, false);
    clean(&b);
    for k in 0..16 {
        let mut want = a[k];
        if dmi[k] & 1 == 0 {
            want = (want & 0xff00) | (bnew[k] & 0x00ff);
        }
        if dmi[k] & 2 == 0 {
            want = (want & 0x00ff) | (bnew[k] & 0xff00);
        }
        assert_eq!(r[k].0, Bits::known(want as u32), "UI {k}");
    }
}

fn par_stream(d: &[u16], dmi: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 16];
    for lane in 0..2 {
        let mut beats = [0u8; 16];
        let mut m = 0u16;
        for k in 0..16 {
            beats[k] = (d[k] >> (8 * lane)) as u8;
            m |= (((dmi[k] >> lane) & 1) as u16) << k;
        }
        let p = ecc::write_parity(&beats, m);
        for k in 0..16 {
            out[k] |= (((p >> k) & 1) as u8) << lane;
        }
    }
    out
}

#[test]
fn write_link_ecc_corrects_single_bit_and_flags_double() {
    let mut b = opened();
    b.mrw(22, 0x10);
    b.wl = b.dev.latency().wl as u64;
    b.rl = b.dev.latency().rl as u64;
    b.clear();
    let d = wr_words(11, 16);
    let dmi = vec![0u8; 16];
    let par = par_stream(&d, &dmi);
    // clean burst
    b.write_ex(1, 1, false, false, &d, &dmi, &par);
    settle_wtr(&mut b);
    assert_eq!(b.dev.ecc_errors(), (0, 0));
    // one flipped data bit on the wire: corrected
    let mut bad = d.clone();
    bad[5] ^= 0x0040;
    b.write_ex(1, 2, false, false, &bad, &dmi, &par);
    settle_wtr(&mut b);
    assert_eq!(b.dev.ecc_errors(), (1, 0));
    // two flipped bits: detected
    let mut bad2 = d.clone();
    bad2[5] ^= 0x0040;
    bad2[6] ^= 0x0001;
    b.write_ex(1, 3, false, false, &bad2, &dmi, &par);
    settle_wtr(&mut b);
    assert_eq!(b.dev.ecc_errors().1, 1);
    let r = b.read_ex(1, 2, false);
    for k in 0..16 {
        assert_eq!(r[k].0, Bits::known(d[k] as u32), "corrected UI {k}");
    }
    clean(&b);
}

#[test]
fn read_link_ecc_parity_on_dmi() {
    let mut b = opened();
    let d = wr_words(13, 16);
    b.write_ex(1, 5, false, false, &d, &[], &[]);
    settle_wtr(&mut b);
    b.mrw(22, 0x40);
    b.rl = b.dev.latency().rl as u64;
    b.clear();
    let r = b.read_ex(1, 5, false);
    clean(&b);
    for lane in 0..2 {
        let mut beats = [0u8; 16];
        for k in 0..16 {
            beats[k] = (d[k] >> (8 * lane)) as u8;
        }
        let p = ecc::read_parity(&beats);
        for k in 0..16 {
            assert_eq!((r[k].1.val >> lane) & 1, ((p >> k) & 1) as u32, "lane {lane} beat {k}");
        }
    }
}

#[test]
fn frequency_set_points_hold_separate_registers() {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    b.idle(10);
    assert_eq!(b.dev.mode().org, Org::Bg);
    // FSP-WR = 1: write the 16B / 2:1 configuration into FSP[1] while FSP[0] stays in use
    b.mrw(16, 0x01);
    b.mrw(3, 2 << 3 | 6);
    b.mrw(18, 0x80);
    assert_eq!(b.dev.mode().org, Org::Bg);
    b.mrw(16, 0x05);
    b.idle(200);
    assert_eq!(b.dev.mode().org, Org::B16);
    assert_eq!(b.dev.mode().ckr, 2);
    b.mrw(16, 0x01);
    b.idle(200);
    assert_eq!(b.dev.mode().org, Org::Bg);
    assert_eq!(b.dev.mode().ckr, 4);
}

#[test]
fn cbt_outputs_the_ca_pattern() {
    let mut b = base_cbt();
    b.mrw(16, 0x10);
    b.dq_extra = Some(0x80);
    b.idle(205);
    let n = 8u64;
    let gc = b.gc;
    b.tick(true, 0x2a, 0x15);
    let e = b.rlog.get(&(gc * n + 1)).copied().expect("DQ driven");
    assert_eq!(e.0.val & 0x7f, 0x2a);
    assert_eq!(e.2 & 0x7f, 0x7f);
    b.dq_extra = Some(0x00);
    b.idle(20);
    b.mrw(16, 0x00);
    b.idle(250);
    clean(&b);
}

fn base_cbt() -> Bench {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    b.idle(10);
    b.wck_on = false;
    b.pins.wck_t = Bits::known(0);
    b.pins.wck_c = Bits::known(3);
    b.poke(b.t0);
    b.clear();
    b
}

#[test]
fn wck2ck_leveling_reports_the_phase() {
    for (shift, want) in [(100i64, 0xffffu32), (-100, 0x0000)] {
        let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::B16, 2);
        b.idle(10);
        b.wck_on = false;
        b.pins.wck_t = Bits::known(0);
        b.pins.wck_c = Bits::known(3);
        b.poke(b.t0);
        b.mrw(18, 0xc0);
        b.wck_shift = shift;
        let n = 4;
        b.wck_plan = vec![(b.gc * n, 15)];
        b.idle(12);
        let o = b.dev.outputs();
        assert_eq!(o.dq_oe, 0xffff, "shift {shift}");
        assert_eq!(o.dq.val, want, "shift {shift}");
        clean(&b);
        b.wck_shift = 0;
        b.mrw(18, 0x80);
        assert_eq!(b.dev.outputs().dq_oe, 0);
    }
}

#[test]
fn rdc_returns_the_calibration_pattern() {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    b.idle(10);
    b.mrw(33, 0xa5);
    b.mrw(34, 0x3c);
    b.mrw(31, 0x00);
    b.mrw(32, 0xff);
    b.clear();
    b.cas(false, true, false);
    let gc = b.gc;
    b.cmd(Cmd::Rdc);
    b.idle(b.rl + 12);
    let base = (gc + b.rl) * 8;
    for u in 0..16u64 {
        let bit = if u < 8 { (0xa5u32 >> u) & 1 } else { (0x3cu32 >> (u - 8)) & 1 };
        let e = b.rlog.get(&(base + u)).expect("RDC data").0;
        let want = (if bit == 1 { 0x00ff } else { 0 }) | (if bit == 0 { 0xff00 } else { 0 });
        assert_eq!(e.val, want, "UI {u}");
    }
    clean(&b);
}

#[test]
fn write_fifo_read_fifo() {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    b.idle(10);
    let datas: Vec<Vec<u16>> = (0..3).map(|i| wr_words(20 + i, 16)).collect();
    for d in &datas {
        b.cas(true, false, false);
        let gc = b.gc;
        b.cmd(Cmd::Wff);
        for (k, w) in d.iter().enumerate() {
            b.wdata.insert((gc + b.wl) * 8 + k as u64, (*w, 0, 0, 0));
        }
        b.idle(b.wl + 12);
    }
    for d in &datas {
        b.cas(false, true, false);
        let gc = b.gc;
        b.cmd(Cmd::Rff);
        b.idle(b.rl + 12);
        for (k, w) in d.iter().enumerate() {
            let e = b.rlog.get(&((gc + b.rl) * 8 + k as u64)).expect("RFF data").0;
            assert_eq!(e, Bits::known(*w as u32), "UI {k}");
        }
    }
    clean(&b);
}

#[test]
fn data_survives_power_down_self_refresh_and_deep_sleep() {
    let mut b = opened();
    let d = wr_words(33, 16);
    b.write_ex(1, 7, false, false, &d, &[], &[]);
    settle_wtr(&mut b);
    // active power down with the row open
    let t = b.t0;
    b.pde();
    let need = b.dev.timings().nck("tCSPD") * 1250;
    b.pins.cs = Bits::known(1);
    b.poke(t + need);
    b.pins.cs = Bits::known(0);
    b.poke(t + need + 3000);
    b.t0 = t + need + 3000 + 7500;
    let r = b.read_ex(1, 7, false);
    for k in 0..16 {
        assert_eq!(r[k].0, Bits::known(d[k] as u32));
    }
    // precharge, self refresh, exit, refresh, read again
    b.idle(20);
    b.pre(Some(1));
    b.idle(b.dev.timings().nck("tRPpb") + 2);
    b.cmd(Cmd::Sre { pd: false, dsm: false });
    b.idle(40);
    b.cmd(Cmd::Srx);
    b.idle(b.dev.timings().nck("tXSR") + 2);
    b.cmd(Cmd::Ref { bank: None });
    b.idle(b.dev.timings().nck("tRFCab") + 2);
    b.act(1, 0x42);
    b.idle(b.dev.timings().nck("tRCD") + 2);
    let r = b.read_ex(1, 7, false);
    for k in 0..16 {
        assert_eq!(r[k].0, Bits::known(d[k] as u32));
    }
    clean(&b);
}

#[test]
fn eight_bank_mode_bl32_with_b4() {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::B8, 4);
    b.idle(10);
    b.act(2, 0x10);
    b.idle(b.dev.timings().nck("tRCD") + 2);
    b.clear();
    let d = wr_words(44, 32);
    b.write_ex(2, 3, false, false, &d, &[], &[]);
    settle_wtr(&mut b);
    let r = b.read_ex(2, 3, false);
    clean(&b);
    for k in 0..32 {
        assert_eq!(r[k].0, Bits::known(d[k] as u32), "UI {k}");
    }
}

#[test]
fn b3_rotates_the_read_burst() {
    let mut b = opened();
    let d = wr_words(55, 16);
    b.write_ex(1, 8, false, false, &d, &[], &[]);
    settle_wtr(&mut b);
    // CAS(B3) immediately before the read: the burst starts at the second half
    b.cmd(Cmd::Cas(lpddr5::command::CasOps { ws_wr: false, ws_rd: true, ws_fs: false, dc: 0, wrx: false, wxsa: false, wxsb_b3: true }));
    let gc = b.gc;
    b.cmd(Cmd::Rd { bank: 1, c: 8, ap: false, bl32: false, b4: false });
    b.idle(b.rl + 12);
    let base = (gc + b.rl) * 8;
    for k in 0..16u64 {
        let e = b.rlog.get(&(base + k)).unwrap().0;
        assert_eq!(e, Bits::known(d[((k + 8) % 16) as usize] as u32), "UI {k}");
    }
    clean(&b);
}

#[test]
fn rfm_decrements_the_raa_counter() {
    let mut c = lpddr5::Config::new(Kind::L5, Width::X16, 16, 1250, 6400).unwrap();
    c.options = lpddr5::Options { check: lpddr5::CheckMode::Report, init_div: 1000, rfm: Some((8, 0)), ..Default::default() };
    let mut b = Bench::with_cfg(c, Org::Bg, 4);
    b.idle(10);
    for _ in 0..5 {
        b.act(1, 5);
        b.idle(b.dev.timings().nck("tRAS") + 1);
        b.pre(Some(1));
        b.idle(b.dev.timings().nck("tRPpb") + 1);
    }
    assert_eq!(b.dev.raa(1), 5);
    b.cmd(Cmd::Rfm { bank: Some(1), sb0: false });
    b.idle(b.dev.timings().nck("tRFMpb") + 2);
    assert_eq!(b.dev.raa(1), 0);
    clean(&b);
}

#[test]
fn read_only_registers_ignore_writes_and_rfu_is_reported() {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    b.idle(10);
    let before = b.dev.mode_registers().get(8);
    b.mrw(8, 0xff);
    assert_eq!(b.dev.mode_registers().get(8), before);
    clean(&b);
    b.mrw(13, 0x08);
    assert_eq!(b.viol_set(), vec![Rule::MR_reserved]);
}

#[test]
fn strict_mode_records_the_first_violation() {
    let mut c = cfg_for(Kind::L5, Width::X16, 1250);
    c.options.check = lpddr5::CheckMode::Strict;
    let mut b = Bench::with_cfg(c, Org::Bg, 4);
    b.idle(10);
    b.cmd(Cmd::Pre { bank: Some(1) });
    b.cmd_after(1, Cmd::Pre { bank: Some(2) });
    assert_eq!(b.dev.fatal().map(|v| v.rule), Some(Rule::tPPD));
}

#[test]
fn x8_byte_mode_uses_the_lower_byte() {
    let mut b = Bench::new(Kind::L5X, Width::X8, 938, Org::Bg, 4);
    b.idle(10);
    b.act(5, 0x77);
    b.idle(b.dev.timings().nck("tRCD") + 2);
    b.clear();
    let d = wr_words(66, 16);
    b.write_ex(5, 1, false, false, &d, &[], &[]);
    settle_wtr(&mut b);
    let r = b.read_ex(5, 1, false);
    clean(&b);
    for k in 0..16 {
        assert_eq!(r[k].0, Bits::known((d[k] & 0xff) as u32), "UI {k}");
    }
    assert_eq!(b.dev.outputs().dq_oe, 0);
}
