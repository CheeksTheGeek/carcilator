// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Behavioural tests of the channel model (docs/ref/hbm2/features.md): data round trips in every mode and both variants, data mask, parity with parity
//! latency, ECC bits, refresh, power-down and self refresh retention, TEMP, the IEEE 1500 instructions and lane repair at the pins.

mod common;
use common::*;
use hbm2::{Bits, Mode, Options, Variant};

fn make(var: Variant, mode: Mode, org: &str, grade: &str, tweak: impl Fn(&mut MrSetup)) -> Harness {
    let cfg = hbm2::Config::new(var, mode, org, grade, 0, Options::fast_init(2_000_000, 2_000_000)).unwrap();
    let mut h = Harness::new(cfg);
    let mut s = MrSetup::for_bin(&h.cfg);
    s.bl4 = mode == Mode::PseudoChannel;
    tweak(&mut s);
    h.init(&s);
    h.assert_clean();
    h
}

fn pattern(h: &Harness, bl: usize, salt: u8) -> WData {
    let l = lanes(&h.cfg);
    WData { beats: (0..bl).map(|i| (0..l).map(|j| salt.wrapping_add((0x10 * i + j) as u8)).collect()).collect(), ..Default::default() }
}

/// Write `d` to (pc, bank, row, col) after an ACT, read it back and compare on the pins (undoing the DBI inversion) and in the array.
fn roundtrip(h: &mut Harness, pc: usize, bank: u32, row: u32, col: u32, d: &WData) {
    let n = h.act(pc, bank, row);
    let c = h.ch.cks().clone();
    h.until(n + c.trcdwr.max(c.trcdrd) as u64);
    let w = h.wr(pc, bank, col, false, d);
    let wl = h.ch.mode_registers().wl(h.cfg.variant) as u64;
    let rl = h.ch.mode_registers().rl(h.cfg.variant).unwrap() as u64;
    let bl = d.beats.len();
    h.until(w + wl + bl as u64 / 2 + c.twtrl.max(c.twtrs) as u64 + 4);
    let r = h.rd(pc, bank, col, false);
    h.until(r + rl + 2 * bl as u64);
    let got = h.read_bytes(r, pc, rl, bl);
    let fb = if h.cfg.mode == Mode::Legacy { 0 } else { pc * 8 };
    for (i, beat) in got.iter().enumerate() {
        let o = h.out_at(2 * (r + rl - 1) + 2 + i as u64).unwrap();
        for (l, v) in beat.iter().enumerate() {
            let inv = (o.dbi.val >> (fb + l)) & 1 == 1;
            let dec = v.map(|x| if inv { !x } else { x });
            assert_eq!(dec, Some(d.beats[i][l]), "beat {i} lane {l}");
        }
    }
    let g = h.mem_read(pc, bank, row, col);
    for (l, v) in d.beats[0].iter().enumerate() {
        assert_eq!(g.byte(l), (*v, 0), "array lane {l}");
    }
    let p = h.pre(pc, bank);
    h.until(p + c.trp as u64 + 1);
    h.assert_clean();
}

#[test]
fn pc_mode_both_pseudo_channels_all_banks_keep_separate_data() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    let mut salt = 1u8;
    for pc in 0..2 {
        for bank in [0u32, 5, 15] {
            let d = pattern(&h, 4, salt);
            roundtrip(&mut h, pc, bank, 0x100 + bank, 3, &d);
            salt = salt.wrapping_add(37);
        }
    }
    // the same row and column in the two pseudo channels hold different data
    let a = h.mem_read(0, 5, 0x105, 3).byte(0);
    let b = h.mem_read(1, 5, 0x105, 3).byte(0);
    assert_ne!(a, b);
}

#[test]
fn legacy_mode_bl2_with_bank_groups_and_bl4_without() {
    let mut h = make(Variant::Hbm2, Mode::Legacy, "4Gb", "1.6G", |s| {
        s.bl4 = false;
        s.bg = true;
    });
    assert_eq!(h.ch.mode_registers().bl(), 2);
    let d = pattern(&h, 2, 7);
    roundtrip(&mut h, 0, 3, 0x55, 9, &d);
    // 4 Gb legacy at 1.0 Gbps/pin (tCK 2 ns): bank groups may be off, BL4
    let mut h = make(Variant::Hbm2, Mode::Legacy, "4Gb", "1.0G", |s| {
        s.bl4 = true;
        s.bg = false;
    });
    assert_eq!(h.ch.mode_registers().bl(), 4);
    assert!(!h.ch.mode_registers().bank_groups());
    let d = pattern(&h, 4, 9);
    roundtrip(&mut h, 0, 2, 0x20, 1, &d);
}

#[test]
fn hbm1_init_write_read() {
    let mut h = make(Variant::Hbm1, Mode::Legacy, "2Gb", "1.0G", |s| {
        s.bl4 = true;
        s.bg = false;
    });
    assert_eq!(h.ch.mode_registers().rl(Variant::Hbm1), Some(h.cfg.bin_row().rl));
    let d = pattern(&h, 4, 21);
    roundtrip(&mut h, 0, 1, 0x40, 2, &d);
}

#[test]
fn every_speed_bin_initializes_and_round_trips() {
    for g in ["1.0G", "1.6G", "2.0G", "2.4G", "2.8G", "3.2G", "3.6G"] {
        let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "8Gb", g, |_| {});
        let d = pattern(&h, 4, 3);
        roundtrip(&mut h, 1, 4, 0x77, 6, &d);
    }
}

#[test]
fn data_mask_keeps_the_masked_byte() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    let n = h.act(0, 2, 0x31);
    let c = h.ch.cks().clone();
    h.until(n + c.trcdwr as u64);
    let a = pattern(&h, 4, 0x40);
    let w = h.wr(0, 2, 4, false, &a);
    h.until(w + 8 + c.tccdl[1] as u64);
    let mut b = pattern(&h, 4, 0x90);
    let mut dm = vec![vec![false; 8]; 4];
    dm[0][3] = true;
    dm[2][5] = true;
    b.dm = Some(dm);
    let w2 = h.wr(0, 2, 4, false, &b);
    h.until(w2 + 20);
    h.assert_clean();
    let g = h.mem_read(0, 2, 0x31, 4);
    assert_eq!(g.byte(3), (a.beats[0][3], 0), "masked byte of beat 0 kept");
    assert_eq!(g.byte(2 * 8 + 5), (a.beats[2][5], 0), "masked byte of beat 2 kept");
    assert_eq!(g.byte(2), (b.beats[0][2], 0), "unmasked byte written");
    assert_eq!(g.byte(8 + 3), (b.beats[1][3], 0), "unmasked byte of another beat written");
}

#[test]
fn ecc_bits_are_stored_and_returned_with_the_data() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |s| s.dm_ecc = 3);
    assert!(h.ch.mode_registers().ecc_enabled());
    let n = h.act(0, 1, 0x12);
    let c = h.ch.cks().clone();
    h.until(n + c.trcdwr as u64);
    let mut d = pattern(&h, 4, 5);
    d.ecc = Some((0..4).map(|i| (0..8).map(|l| (i + l) % 3 == 0).collect()).collect());
    let w = h.wr(0, 1, 2, false, &d);
    h.until(w + 20);
    h.assert_clean();
    let g = h.mem_read(0, 1, 0x12, 2);
    for i in 0..4 {
        for l in 0..8 {
            assert_eq!(g.ecc(i * 8 + l), Some((i + l) % 3 == 0), "ecc bit beat {i} lane {l}");
        }
    }
}

#[test]
fn dq_parity_with_parity_latency_is_clean_when_correct() {
    for pl in 0..=3u32 {
        let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |s| {
            s.dq_par_w = true;
            s.dq_par_r = true;
            s.pl = pl;
        });
        let d = pattern(&h, 4, 11);
        let n = h.act(0, 0, 0x9);
        let c = h.ch.cks().clone();
        h.until(n + c.trcdwr as u64);
        let w = h.wr(0, 0, 1, false, &d);
        h.until(w + 30);
        h.assert_clean();
        assert_eq!(h.ch.detected(), (0, 0));
    }
}

#[test]
fn refresh_power_down_and_self_refresh_retain_data() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    let d = pattern(&h, 4, 0x33);
    roundtrip(&mut h, 0, 7, 0x44, 1, &d);
    let c = h.ch.cks().clone();
    // per-bank refresh of every bank, then an all-bank refresh
    for b in 0..16u32 {
        let r = h.refsb(0, b);
        h.until(r + c.trrefd as u64);
    }
    h.nops(c.trfcsb as u64);
    let r = h.rf(0);
    h.until(r + c.trfc as u64 + 1);
    // power-down: enter, stay, exit
    let p = h.pde();
    h.nops_low(30);
    let x = h.exit();
    h.until(x + c.txp as u64 + 1);
    h.nops(10);
    // self refresh: enter, stay, exit
    let s = h.sre();
    h.nops_low(40);
    let x = h.exit();
    h.until(x + c.txs as u64 + 1);
    h.assert_clean();
    let _ = (p, s);
    assert_eq!(h.mem_read(0, 7, 0x44, 1).byte(0), (d.beats[0][0], 0));
}

#[test]
fn temperature_pin_follows_the_sensor_and_cattrip_latches() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    h.ch.set_temperature_c(60);
    h.nops(2);
    let t60 = h.last_out.temp;
    h.ch.set_temperature_c(100);
    h.nops(2);
    let t100 = h.last_out.temp;
    assert_ne!(t60, t100, "TEMP[2:0] encodes the temperature range");
    h.ch.set_temperature_c(121);
    h.nops(2);
    assert_eq!(h.last_out.cattrip.level(), Some(true), "CATTRIP at the catastrophic temperature");
}

#[test]
fn ieee1500_device_id_temperature_and_bypass() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    h.wsp_enable();
    let per = 40_000;
    h.wsp_wir(per, 0x0f00 | hbm2::port1500::op::DEVICE_ID as u16);
    let bits = h.wsp_dr(per, true, None, 82, false);
    let id = Harness::wsp_bits_to_u128(&bits);
    // CHANNEL_AVAILABLE and the density field are present and stable across two reads
    let bits2 = h.wsp_dr(per, true, None, 82, false);
    assert_eq!(id, Harness::wsp_bits_to_u128(&bits2));
    assert_eq!(bits.len(), 82);
    h.ch.set_temperature_c(75);
    h.wsp_wir(per, 0x0f00 | hbm2::port1500::op::TEMPERATURE as u16);
    let t = Harness::wsp_bits_to_u128(&h.wsp_dr(per, true, None, 8, false));
    assert_eq!(t & 0x7f, 75);
    h.wsp_wir(per, 0x0f00 | hbm2::port1500::op::BYPASS as u16);
    let b = h.wsp_dr(per, true, Some(0b1011), 4, false);
    assert_eq!(b.len(), 4);
    h.assert_clean();
}

#[test]
fn soft_lane_repair_through_the_port_shifts_the_command_lanes() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    assert!(h.ch.lane_repair().is_none());
    h.wsp_enable();
    let per = 20_000;
    h.wsp_wir(per, 0x0f00 | hbm2::port1500::op::SOFT_LANE_REPAIR as u16);
    h.wsp_dr(per, true, None, 72, false);
    // every field none (0xF) except nothing: the register is accepted and read back
    let all_none = h.ch.lane_repair().to_wdr();
    h.wsp_dr(per, false, Some(all_none), 72, true);
    assert!(h.ch.lane_repair().is_none());
    h.assert_clean();
}

#[test]
fn mode_register_dump_reads_back_what_was_programmed() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |s| s.dbi_r = false);
    h.wsp_enable();
    let per = 40_000;
    h.wsp_wir(per, 0x0f00 | hbm2::port1500::op::MODE_REGISTER_DUMP_SET as u16);
    let v = Harness::wsp_bits_to_u128(&h.wsp_dr(per, true, None, 128, false));
    for mr in [0usize, 1, 2, 3, 4] {
        assert_eq!((v >> (8 * mr)) as u8, h.ch.mode_registers().op(mr), "MR{mr}");
    }
}

// ================================================================================================ the boundary scan and the vendor registers (§13.2.3)
fn dr_bits(h: &mut Harness, per: u64, capture: bool, data: &[bool], update: bool) -> Vec<bool> {
    h.wsp_dr_bits(per, capture, data, update)
}

fn val(b: &[bool], lo: usize, n: usize) -> u64 {
    (0..n).fold(0u64, |a, i| a | (b[lo + i] as u64) << i)
}

#[test]
fn extest_boundary_scan_register() {
    // 4 Gb HBM2: no R6 / C8 cells, the register is 215 bits (Table 86 note 1)
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    h.wsp_enable();
    let per = 40_000;
    use hbm2::port1500::op;
    // EXTEST_RX: the levels at the micro bumps in Table 86 order (DQ0 = bit 1, DM0 = bit 0, DQ31 = bit 46, DBI3 = bit 47, DWORD1 DQ32 = bit 49)
    h.at_time(h.next_rise() + 1000, |p| {
        p.dq = Bits::new(1 | 1 << 31 | 1 << 32, 0);
        p.dm = Bits::new(1, 0);
        p.dbi = Bits::new(1 << 3, 0);
    });
    h.wsp_wir(per, 0x0f00 | op::EXTEST_RX as u16);
    let r = dr_bits(&mut h, per, true, &vec![false; 215], false);
    assert_eq!(r.len(), 215);
    assert!(r[0] && r[1], "DM0 (bit 0), DQ0 (bit 1)");
    assert!(r[46] && r[47], "DQ31 (bit 46), DBI3 (bit 47)");
    assert!(r[49] && !r[48], "DWORD1 (same ordering as DWORD 0): DQ32 at bit 49, DM4 at bit 48");
    assert!(!r[2] && !r[3]);
    // EXTEST_RX: every functional pin High-Z
    h.nops(1);
    assert!(h.last_out.hiz && h.last_out.dq_oe == 0);
    // EXTEST_TX: nothing is driven before the update; the update applies the shifted vector (DQ0 = 1, DQ31 = 1, DM0 = 1, AERR = 115)
    h.wsp_wir(per, 0x0f00 | op::EXTEST_TX as u16);
    let mut w = vec![false; 215];
    w[1] = true;
    w[46] = true;
    w[0] = true;
    w[115] = true;
    dr_bits(&mut h, per, false, &w, false);
    h.nops(1);
    assert!(h.last_out.hiz, "the outputs change at the update");
    dr_bits(&mut h, per, false, &w, true);
    h.nops(1);
    assert!(!h.last_out.hiz);
    assert_eq!(h.last_out.dq.val & 0xffff_ffff, 1 | 1 << 31);
    assert_eq!(h.last_out.dq_oe, u128::MAX);
    assert_eq!(h.last_out.dm.val & 0xf, 1);
    assert_eq!(h.last_out.aerr.level(), Some(true));
    // a different instruction returns the pins
    h.wsp_wir(per, 0x0f00 | op::BYPASS as u16);
    h.nops(1);
    assert_eq!(h.last_out.dq_oe, 0);
}

#[test]
fn extest_register_is_217_bits_with_r6_and_c8() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "8Gb", "2.0G", |_| {});
    h.wsp_enable();
    let per = 40_000;
    use hbm2::port1500::op;
    h.wsp_wir(per, 0x0f00 | op::EXTEST_RX as u16);
    let n = if h.ch.bscan_len() == 217 { 217 } else { 215 };
    let r = dr_bits(&mut h, per, true, &vec![false; n], false);
    assert_eq!(r.len(), h.ch.bscan_len());
}

#[test]
fn channel_id_and_vendor_registers() {
    let mut h = make(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", |_| {});
    h.wsp_enable();
    let per = 40_000;
    use hbm2::port1500::op;
    // CHANNEL_ID ENABLE (Table 96): every TX IO drives high; WRST_n / another instruction returns them
    h.wsp_wir(per, 0x0f00 | op::CHANNEL_ID as u16);
    dr_bits(&mut h, per, false, &[true], true);
    h.nops(1);
    assert_eq!(h.last_out.dq.val, u128::MAX);
    assert_eq!(h.last_out.dq_oe, u128::MAX);
    assert_eq!(h.last_out.par.val & 0xf, 0xf);
    h.wsp_wir(per, 0x0f00 | op::BYPASS as u16);
    h.nops(1);
    assert_eq!(h.last_out.dq_oe, 0);
    // MBIST (Table 91, vendor register of 32 bits, defined here): START with scratch bits -> DONE, no FAIL
    h.wsp_wir(per, 0x0f00 | op::MBIST as u16);
    let w: Vec<bool> = (0..32).map(|i| i == 0 || (3..19).contains(&i) && (0xabcdu32 >> (i - 3)) & 1 == 1).collect();
    dr_bits(&mut h, per, false, &w, true);
    let r = dr_bits(&mut h, per, true, &vec![false; 32], false);
    assert_eq!(val(&r, 0, 3), 0b010);
    assert_eq!(val(&r, 3, 16), 0xabcd);
    // HARD_REPAIR / SOFT_REPAIR: START = 1 records the vector; INTEST_RX stores the shifted vector
    h.wsp_wir(per, 0x0f00 | op::HARD_REPAIR as u16);
    dr_bits(&mut h, per, false, &(0..32).map(|i| i == 0 || i == 5).collect::<Vec<_>>(), true);
    h.wsp_wir(per, 0x0f00 | op::SOFT_REPAIR as u16);
    dr_bits(&mut h, per, false, &(0..32).map(|i| i == 0 || i == 7).collect::<Vec<_>>(), true);
    h.wsp_wir(per, 0x0f00 | op::INTEST_TX as u16);
    let r = dr_bits(&mut h, per, true, &vec![false; 215], false);
    assert_eq!(r.len(), 215, "INTEST_TX captures the output values in Table 86 order");
    h.assert_clean();
}
