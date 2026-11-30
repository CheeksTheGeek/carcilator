// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Functional behaviour of the device at the pins: data path, DBI, mask, burst lengths, mode register read, calibration patterns,
//! training feedback, temperature, power-down and self refresh with data retention, byte mode, every speed class.

#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::identity_op, clippy::manual_div_ceil, clippy::precedence, clippy::too_many_arguments, clippy::type_complexity)]
mod common;
use common::*;
use lpddr4::{Bits, Config};

fn words(n: usize, base: u16) -> Vec<u16> {
    (0..n).map(|i| base.wrapping_add((i as u16).wrapping_mul(0x0111))).collect()
}

/// Write `w` at (bank 0, row, col) through the pins with the data driven at the nominal tDQSS; returns the stamp.
fn write(b: &mut Bench, col: u32, w: &[u16], bl32: bool, dmi: &[u8], at: u64) -> u64 {
    let s = b.cmd_at(0, &wr(0, col, bl32, false), at);
    let beats: Vec<(u16, u8)> = w.iter().enumerate().map(|(i, &x)| (x, dmi.get(i).copied().unwrap_or(0))).collect();
    b.drive_write(0, s, &beats, 0);
    s
}

/// READ and collect the beats.
fn read(b: &mut Bench, col: u32, bl32: bool, at: u64) -> Vec<(u16, u16, u8)> {
    let s = b.cmd_at(0, &rd(0, col, bl32, false), at);
    let t0 = b.edge(s);
    let rl = b.latencies(0).rl as u64;
    b.idle_to(s + rl + 24);
    b.read_beats(0, t0)
}

fn open_row(b: &mut Bench) -> u64 {
    let a = b.open(0, 3);
    a + b.lim_ck("tRCD")
}

#[test]
fn every_speed_class_and_density_writes_and_reads() {
    for &rate in &lpddr4::spec::RATES {
        for &gb in &[1u32, 2, 3, 4, 6, 8, 12, 16] {
            let mut b = Bench::new(rate, gb, 1);
            b.power_up();
            b.set_latency(0);
            b.assert_clean();
            let at = open_row(&mut b);
            let w = words(16, 0x0200);
            let s = write(&mut b, 64, &w, false, &[], at);
            let lat = b.latencies(0);
            let n = lat.wl as u64 + 1 + 8 + b.lim_ck("tWTR");
            let r = read(&mut b, 64, false, s + n);
            assert_eq!(r.len(), 16, "LPDDR4-{rate} {gb} Gb");
            for (i, x) in r.iter().enumerate() {
                assert_eq!((x.0, x.1), (w[i], 0), "LPDDR4-{rate} {gb} Gb beat {i}");
            }
            assert!(b.violations().is_empty(), "LPDDR4-{rate} {gb} Gb");
        }
    }
}

#[test]
fn burst_length_32() {
    let mut b = ready();
    b.mrw_wait(0, 1, (lpddr4::spec::band_of_tck(625).unwrap() as u32) << 4 | 1);
    let at = open_row(&mut b);
    let w = words(32, 0x4000);
    let s = write(&mut b, 0, &w, false, &[], at);
    let lat = b.latencies(0);
    let n = lat.wl as u64 + 1 + 16 + b.lim_ck("tWTR");
    let r = read(&mut b, 0, false, s + n);
    assert_eq!(r.len(), 32);
    for (i, x) in r.iter().enumerate() {
        assert_eq!(x.0, w[i], "beat {i}");
    }
    b.assert_clean();
}

#[test]
fn on_the_fly_burst_length() {
    let mut b = ready();
    b.mrw_wait(0, 1, (lpddr4::spec::band_of_tck(625).unwrap() as u32) << 4 | 2);
    let at = open_row(&mut b);
    let w = words(32, 0x5000);
    let s = write(&mut b, 0, &w, true, &[], at);
    let lat = b.latencies(0);
    let at_rd = s + lat.wl as u64 + 1 + 16 + b.lim_ck("tWTR");
    let r = read(&mut b, 0, true, at_rd);
    assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>(), w);
    b.assert_clean();
}

fn dbi_encode(w: u16) -> (u16, u8) {
    let (mut v, mut d) = (w, 0u8);
    for l in 0..2 {
        if ((w >> (8 * l)) & 0xFF).count_ones() > 4 {
            v ^= 0xFF << (8 * l);
            d |= 1 << l;
        }
    }
    (v, d)
}

#[test]
fn dbi_write_and_read() {
    let mut b = ready();
    b.mrw_wait(0, 3, 0xF1);
    let at = open_row(&mut b);
    let w: Vec<u16> = (0..16u16).map(|i| if i % 2 == 0 { 0xFEFF - i } else { 0x0102 + i }).collect();
    let enc: Vec<(u16, u8)> = w.iter().map(|&x| dbi_encode(x)).collect();
    let s = b.cmd_at(0, &wr(0, 0, false, false), at);
    b.drive_write(0, s, &enc, 0);
    b.idle(60);
    for (i, &x) in w.iter().enumerate() {
        assert_eq!(b.dev.peek(0, 0, 3, i as u32), Some(x), "stored word {i}");
    }
    let lat = b.latencies(0);
    let at_rd = s + lat.wl as u64 + 1 + 8 + b.lim_ck("tWTR") + 40;
    let r = read(&mut b, 0, false, at_rd);
    for (i, x) in r.iter().enumerate() {
        let (v, d) = dbi_encode(w[i]);
        assert_eq!((x.0, x.2 & 3), (v, d), "beat {i}");
    }
    b.assert_clean();
}

#[test]
fn masked_write() {
    let mut b = ready();
    let at = open_row(&mut b);
    let base = words(16, 0x1100);
    let s = write(&mut b, 0, &base, false, &[], at);
    let lat = b.latencies(0);
    let at2 = s + lat.wl as u64 + 1 + 8 + 40;
    let m = b.cmd_at(0, &mwr(0, 0, false), at2);
    let new: Vec<(u16, u8)> = (0..16).map(|i| (0xAA00 | 0x55 + i, if i % 3 == 0 { 1 } else { 0 })).collect();
    b.drive_write(0, m, &new, 0);
    b.idle(80);
    for i in 0..16usize {
        let (v, d) = new[i];
        let old = base[i];
        let lo = if d & 1 != 0 { old & 0xFF } else { v & 0xFF };
        assert_eq!(b.dev.peek(0, 0, 3, i as u32), Some((v & 0xFF00) | lo), "word {i}");
    }
    b.assert_clean();
}

#[test]
fn mode_register_read() {
    let mut b = ready();
    let get = |b: &mut Bench, ma: u32| -> u16 {
        let s = b.cmd(0, &mrr(ma));
        let t0 = b.edge(s);
        let rl = b.latencies(0).rl as u64;
        b.idle_to(s + rl + 20);
        let r = b.read_beats(0, t0);
        assert_eq!(r.len(), 16);
        assert!(r.iter().all(|x| x.0 == r[0].0 && x.2 == 0));
        r[0].0
    };
    // MR8: density code of an 8 Gb per channel die (Table 33) at OP[5:2]
    assert_eq!(get(&mut b, 8) as u8, 0b0100 << 2);
    assert_eq!(get(&mut b, 0), 0);
    let band = lpddr4::spec::band_of_tck(625).unwrap() as u16;
    assert_eq!(get(&mut b, 2), (band << 3) | band);
    assert_eq!(get(&mut b, 3), 0x31);
    assert_eq!(get(&mut b, 12), 0x4D);
    assert_eq!(get(&mut b, 32), 0x5A);
    assert_eq!(get(&mut b, 40), 0x3C);
    b.assert_clean();
}

#[test]
fn rd_dq_calibration_pattern() {
    let mut b = ready();
    let s = b.cmd(0, &mpc(MPC_RD_CAL));
    let t0 = b.edge(s);
    b.idle_to(s + b.latencies(0).rl as u64 + 20);
    let r = b.read_beats(0, t0);
    assert_eq!(r.len(), 16);
    for (k, x) in r.iter().enumerate() {
        let bit = if k < 8 { (0x5Au16 >> k) & 1 } else { (0x3Cu16 >> (k - 8)) & 1 };
        let mut v = 0u16;
        for pin in 0..16 {
            v |= (bit ^ ((0x55 >> (pin % 8)) & 1)) << pin;
        }
        assert_eq!(x.0, v, "beat {k}");
        assert_eq!(x.2, (bit * 3) as u8, "DMI beat {k}");
    }
    b.assert_clean();
}

#[test]
fn write_leveling_returns_the_clock_level() {
    let mut b = ready();
    let band = lpddr4::spec::band_of_tck(625).unwrap() as u32;
    let s = b.cmd(0, &mrw(2, 0x80 | (band << 3) | band));
    b.put(b.edge(s) + 2000, 0, Pin::DqsT, Bits::known(0), 3);
    b.put(b.edge(s) + 2000, 0, Pin::DqsC, Bits::known(3), 3);
    b.idle_to(s + 80);
    let e = b.t;
    // DQS_t rises 100 ps after a CK_t rising edge (CK high), then 450 ps after the next one (CK low)
    b.put(e + 100, 0, Pin::DqsT, Bits::known(3), 3);
    b.put(e + 100, 0, Pin::DqsC, Bits::known(0), 3);
    b.put(e + 200, 0, Pin::DqsT, Bits::known(0), 3);
    b.put(e + 200, 0, Pin::DqsC, Bits::known(3), 3);
    b.idle(1);
    let o = b.out(0);
    assert_eq!(o.dq_oe & 0xFF, 0xFF);
    assert_eq!(o.dq.val & 0xFF, 0xFF);
    b.put(e + 625 + 450, 0, Pin::DqsT, Bits::known(3), 3);
    b.put(e + 625 + 450, 0, Pin::DqsC, Bits::known(0), 3);
    b.put(e + 625 + 550, 0, Pin::DqsT, Bits::known(0), 3);
    b.put(e + 625 + 550, 0, Pin::DqsC, Bits::known(3), 3);
    b.idle(2);
    let o = b.out(0);
    assert_eq!(o.dq.val & 0xFF, 0);
    assert_eq!(o.dq_oe & 0xFF, 0xFF);
    b.assert_clean();
}

#[test]
fn dqs_oscillator_count() {
    let mut b = ready();
    let s = b.cmd(0, &mpc(MPC_DQS_START));
    b.idle_to(s + 3200);
    let e = b.cmd(0, &mpc(MPC_DQS_STOP));
    b.idle_to(e + b.lim_ck("tOSCO") + 2);
    let elapsed = (e - s) * 625;
    let want = (elapsed / b.dev.config().opts.dqsosc_ps) as u16;
    let get = |b: &mut Bench, ma: u32| {
        let q = b.cmd(0, &mrr(ma));
        let t0 = b.edge(q);
        b.idle_to(q + b.latencies(0).rl as u64 + 20);
        b.read_beats(0, t0)[0].0
    };
    let lo = get(&mut b, 18);
    let hi = get(&mut b, 19);
    assert_eq!(lo | (hi << 8), want);
    b.assert_clean();
}

#[test]
fn temperature_and_update_flag() {
    let mut b = ready();
    b.dev.set_temperature(90);
    let get = |b: &mut Bench| {
        let q = b.cmd(0, &mrr(4));
        let t0 = b.edge(q);
        b.idle_to(q + b.latencies(0).rl as u64 + 20);
        b.read_beats(0, t0)[0].0
    };
    assert_eq!(get(&mut b), 0x84);
    assert_eq!(get(&mut b), 0x04);
    b.dev.set_temperature(50);
    assert_eq!(get(&mut b), 0x83);
}

#[test]
fn command_bus_training_feedback() {
    let mut b = ready();
    b.mrw_wait(0, 13, 0x01);
    b.idle(30);
    b.put(b.t - 40_000, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(b.t - 40_000, 0, Pin::DqsC, Bits::known(1), 1);
    b.set_cke(0, false);
    b.idle(500);
    b.cycle([Some((true, 0b101101)), None]);
    b.idle(2);
    let o = b.out(0);
    assert_eq!(o.dq_oe & 0x3F00, 0x3F00);
    assert_eq!((o.dq.val >> 8) & 0x3F, 0b101101);
}

#[test]
fn power_down_and_self_refresh_keep_the_data() {
    let mut b = ready();
    let at = open_row(&mut b);
    let w = words(16, 0x7000);
    let s = write(&mut b, 0, &w, false, &[], at);
    let lat = b.latencies(0);
    let p = b.cmd_at(0, &pre(0), s + lat.wl as u64 + 1 + 8 + b.lim_ck("tWR"));
    b.idle_to(p + 40);
    b.pd(0, 40, None, 6);
    b.idle(20);
    b.sr_cycle(0);
    let r = b.cmd(0, &refab());
    b.idle_to(r + b.lim_ck("tRFCab"));
    let a = b.cmd(0, &act(0, 3));
    let at_rd = a + b.lim_ck("tRCD");
    let got = read(&mut b, 0, false, at_rd);
    assert_eq!(got.iter().map(|x| x.0).collect::<Vec<_>>(), w);
    b.assert_clean();
}

#[test]
fn refresh_keeps_up_over_many_intervals() {
    let mut b = ready();
    let per = (b.lim_max("tREFI") as u64) / b.tck;
    let mut s = b.cmd(0, &refab());
    for _ in 0..12 {
        s = b.cmd_at(0, &refab(), s + per);
    }
    // per bank refresh: eight banks per interval in order, with tpbR2pbR spacing
    for round in 0..4 {
        let _ = round;
        let mut last = s + b.lim_ck("tRFCab");
        for bank in 0..8 {
            last = b.cmd_at(0, &refpb(bank), last + b.lim_ck("tpbR2pbR") + 2);
        }
        s = b.cmd_at(0, &refab(), last + b.lim_ck("tRFCpb") + 2);
    }
    b.assert_clean();
}

#[test]
fn frequency_set_points_hold_separate_registers() {
    let mut b = ready();
    b.mrw_wait(0, 13, 0x40);
    b.mrw_wait(0, 3, 0x1B);
    b.mrw_wait(0, 13, 0x00);
    let get = |b: &mut Bench, ma: u32| {
        let q = b.cmd(0, &mrr(ma));
        let t0 = b.edge(q);
        b.idle_to(q + b.latencies(0).rl as u64 + 20);
        b.read_beats(0, t0)[0].0
    };
    assert_eq!(get(&mut b, 3), 0x31);
    b.mrw_wait(0, 13, 0x40);
    assert_eq!(get(&mut b, 3), 0x1B);
}

#[test]
fn byte_mode_writes_and_reads_one_byte_lane() {
    let mut cfg = Config::new(3200, 8, 1, 625).unwrap();
    cfg.opts = opts();
    cfg.byte_mode = true;
    let mut b = Bench::from_cfg(cfg);
    b.power_up();
    b.set_latency(0);
    b.assert_clean();
    let at = open_row(&mut b);
    let w: Vec<u16> = (0..16).map(|i| 0x10 + i).collect();
    let s = write(&mut b, 0, &w, false, &[], at);
    let lat = b.latencies(0);
    let at_rd = s + lat.wl as u64 + 1 + 8 + b.lim_ck("tWTR") + 10;
    let r = read(&mut b, 0, false, at_rd);
    assert_eq!(r.iter().map(|x| x.0 & 0xFF).collect::<Vec<_>>(), w);
    b.assert_clean();
}

#[test]
fn two_channels_are_independent() {
    let mut b = ready2();
    let a0 = b.cmd(0, &act(0, 1));
    let a1 = b.cmd(1, &act(0, 2));
    let _ = (a0, a1);
    b.idle(60);
    assert_eq!(b.dev.open_row(0, 0), Some(1));
    assert_eq!(b.dev.open_row(1, 0), Some(2));
    b.assert_clean();
}
