// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The QDR operating mode (MR8 A9 = 1, JESD232A.01 3.3): BL16 round trips, the DDR / QDR transparency of the array (3.4), CRC step 1 (3.8), the QDR data
//! masks (7.8 Tables 24 - 26), read / write training with 16 burst positions (6.4, 6.5), the QDR read preamble (7.9.1) and the address compatibility
//! mode (MR8 A8, 3.4.1). Every expectation is derived from the standard's tables written out in this file, not from the model's tables.

#![allow(clippy::needless_range_loop)]

mod common;
use common::*;
use gddr5x::{Density, Mask, Rule, Width};

fn upq(width: Width, density: Density, grade: usize, mf: bool) -> Ctl {
    let mut cf = cfg(width, density, grade);
    cf.mf = mf;
    let mut c = Ctl::new(cf);
    c.bring_up_qdr();
    c
}

fn words16(seed: u32) -> [u32; 16] {
    let mut w = [0u32; 16];
    for (k, x) in w.iter_mut().enumerate() {
        *x = seed.wrapping_mul(0x9E3779B1).rotate_left(k as u32 * 5 + 1) ^ (k as u32).wrapping_mul(0x01010101) ^ 0x5A5A_C3C3u32.rotate_left(k as u32);
    }
    w
}

fn active_mask(c: &Ctl) -> u32 {
    (0..4).filter(|l| c.cfg.byte_mask() >> l & 1 == 1).fold(0, |a, l| a | 0xFF << (8 * l))
}

/// Switch the operating mode: MR8 A9, WCK2CK training (clause 6.3: required after a change between QDR and DDR operating modes).
fn set_mode(c: &mut Ctl, qdr: bool) {
    let (mr8, _) = c.mr0_ops();
    c.mrs(8, mr8 | if qdr { 0x200 } else { 0 });
    c.qdr = qdr;
    c.train_wck();
}

fn open(c: &mut Ctl, bank: u32, row: u32) {
    c.cmd(C::Act { bank, row });
    c.nop(c.nck("tRCDWR").max(c.nck("tRCDRD")).max(c.nck("tRCDLTR")).max(c.nck("tRCDRTR")));
}

fn close(c: &mut Ctl, bank: u32) {
    c.nop(c.nck("tRTPL") + 4);
    c.cmd(C::Pre { bank });
    c.nop(c.nck("tRP"));
}

#[test]
fn qdr_bring_up_is_clean() {
    for grade in 0..5 {
        let c = upq(Width::X32, Density::Gb4, grade, false);
        assert!(c.violations().is_empty(), "grade {grade}: {:?}", c.violations());
        assert!(c.dev.trained());
        assert!(c.dev.mode_registers().qdr());
    }
}

#[test]
fn qdr_round_trip_all_widths_and_grades() {
    for (w, mf) in [(Width::X32, false), (Width::X16, false), (Width::X16, true)] {
        for grade in 0..5 {
            let mut c = upq(w, Density::Gb4, grade, mf);
            let wd = words16(grade as u32 + 1);
            open(&mut c, 3, 0x123);
            c.wr(3, 5, false, &wd);
            c.nop(c.nck("tWTRL") + 8);
            let (_, got) = c.rd(3, 5, false);
            assert_eq!(got.len(), 16);
            let m = active_mask(&c);
            for k in 0..16 {
                assert_eq!((got[k].0, got[k].1 & m), (wd[k] & m, 0), "{w:?} mf={mf} grade {grade} UI {k}");
            }
            close(&mut c, 3);
            assert!(c.violations().is_empty(), "{w:?} mf={mf} grade {grade}: {:?}", c.violations());
        }
    }
}

/// Data written with one BL16 burst in QDR mode are read with two BL8 bursts in DDR mode and vice versa (3.4); CAL and CAU differ; A6 (column bit 6) is
/// not evaluated in QDR mode.
#[test]
fn qdr_ddr_transparency_with_different_cal_and_cau() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    let (cal, cau) = (5u32, 9u32);
    let col = |a6: u32| cal | a6 << 6 | cau << 7;
    let wq = words16(3);
    open(&mut c, 3, 0x40);
    // QDR write with A6 = 1: still the whole BL16 granule of CAL = 5 / CAU = 9 (lower half DQ[15:0] at CAL, upper half DQ[31:16] at CAU)
    c.wr(3, col(1), false, &wq);
    c.nop(c.nck("tWTRL") + 8);
    // a second burst to the same CAL and a different CAU: the lower half is overwritten, the upper half lands at CAU = 21
    let w2 = words16(4);
    c.wr(3, cal | 21 << 7, false, &w2);
    c.nop(c.nck("tWTRL") + 8);
    close(&mut c, 3);
    set_mode(&mut c, false);
    open(&mut c, 3, 0x40);
    for a6 in 0..2usize {
        let (_, got) = c.rd(3, col(a6 as u32), false);
        assert_eq!(got.len(), 8);
        c.nop(c.nck("tCCDL"));
        for k in 0..8 {
            let u = 8 * a6 + k;
            // lower half (CAL = 5) from the second burst, upper half (CAU = 9, untouched by the second write) from the first
            assert_eq!(got[k].0, (w2[u] & 0x0000_FFFF) | (wq[u] & 0xFFFF_0000), "DDR read A6 = {a6} UI {k}");
            assert_eq!(got[k].1, 0);
        }
    }
    // CAU = 21 holds the upper half of the second burst
    for a6 in 0..2usize {
        let (_, got) = c.rd(3, cal | (a6 as u32) << 6 | 21 << 7, false);
        c.nop(c.nck("tCCDL"));
        for k in 0..8 {
            let u = 8 * a6 + k;
            assert_eq!(got[k].0, w2[u], "DDR read CAU = 21 A6 = {a6} UI {k}");
        }
    }
    close(&mut c, 3);
    // DDR writes (two BL8 bursts, A6 = 0 and 1) are read with one BL16 burst in QDR mode
    open(&mut c, 4, 0x41);
    let (wa, wb) = (words16(5), words16(6));
    let mut first = [0u32; 8];
    let mut second = [0u32; 8];
    first.copy_from_slice(&wa[..8]);
    second.copy_from_slice(&wb[..8]);
    c.wr(4, 11 | 12 << 7, false, &first);
    c.nop(c.nck("tCCDL"));
    c.wr(4, 11 | 1 << 6 | 12 << 7, false, &second);
    c.nop(c.nck("tWTRL") + 8);
    close(&mut c, 4);
    set_mode(&mut c, true);
    open(&mut c, 4, 0x41);
    let (_, got) = c.rd(4, 11 | 12 << 7, false);
    assert_eq!(got.len(), 16);
    for k in 0..8 {
        assert_eq!(got[k].0, first[k], "QDR read UI {k}");
        assert_eq!(got[8 + k].0, second[k], "QDR read UI {}", 8 + k);
    }
    close(&mut c, 4);
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

// ------------------------------------------------------------------------------------------------------------------------------ CRC step 1
/// The 72 intermediate bits of Figure 12 as the printed input-bit pairs (`a ^ b`), pin 0..7 = DQ0..DQ7, pin 8 = DBI0_n; k = 0..7.
pub const FIG12: [[(usize, usize); 8]; 9] = [
    [(0, 142), (1, 143), (2, 136), (3, 137), (4, 138), (5, 139), (6, 140), (7, 141)],
    [(8, 110), (9, 111), (10, 104), (11, 105), (12, 106), (13, 107), (14, 108), (15, 109)],
    [(16, 118), (17, 119), (18, 112), (19, 113), (20, 114), (21, 115), (22, 116), (23, 117)],
    [(24, 126), (25, 127), (26, 120), (27, 121), (28, 122), (29, 123), (30, 124), (31, 125)],
    [(32, 78), (33, 79), (34, 72), (35, 73), (36, 74), (37, 75), (38, 76), (39, 77)],
    [(40, 86), (41, 87), (42, 80), (43, 81), (44, 82), (45, 83), (46, 84), (47, 85)],
    [(48, 94), (49, 95), (50, 88), (51, 89), (52, 90), (53, 91), (54, 92), (55, 93)],
    [(56, 102), (57, 103), (58, 96), (59, 97), (60, 98), (61, 99), (62, 100), (63, 101)],
    [(64, 134), (65, 135), (66, 128), (67, 129), (68, 130), (69, 131), (70, 132), (71, 133)],
];

/// CRC of one lane of a 16 UI burst, written straight from Figure 12 (input bit numbers) and the CRC-8 of Figure 13.
fn crc_qdr(words: &[u32], dbi_n: &[u8], lane: usize, dbi_on: bool) -> u8 {
    // input bit n of Figure 12: n < 72: pin n / 8, UI n % 8; n >= 72: pin (n - 72) / 8, UI 8 + (n - 72) % 8
    let bit = |n: usize| -> u8 {
        let (pin, ui) = if n < 72 { (n / 8, n % 8) } else { ((n - 72) / 8, 8 + (n - 72) % 8) };
        if pin == 8 {
            if dbi_on { (dbi_n[ui] >> lane) & 1 } else { 1 }
        } else {
            ((words[ui] >> (8 * lane + pin)) & 1) as u8
        }
    };
    let mut d: u128 = 0;
    for (pin, row) in FIG12.iter().enumerate() {
        for (k, &(a, b)) in row.iter().enumerate() {
            d |= ((bit(a) ^ bit(b)) as u128) << (8 * pin + k);
        }
    }
    gddr5x::crc::crc8_72(d)
}

#[test]
fn crc_step_1_matches_figure_12_for_random_bursts() {
    let mut s = 0x1234_5678u32;
    for _ in 0..200 {
        let mut w = [0u32; 16];
        let mut dbi = [0u8; 16];
        for k in 0..16 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            w[k] = s;
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            dbi[k] = s as u8 & 0xF;
        }
        for lane in 0..4 {
            let mut x = [0u16; 9];
            for u in 0..16 {
                for (p, v) in x.iter_mut().take(8).enumerate() {
                    *v |= (((w[u] >> (8 * lane + p)) & 1) as u16) << u;
                }
                x[8] |= (((dbi[u] >> lane) & 1) as u16) << u;
            }
            assert_eq!(gddr5x::crc::lane_crc_burst(&x, true), crc_qdr(&w, &dbi, lane, true), "lane {lane}");
        }
    }
}

#[test]
fn qdr_edc_crc_on_write_and_read() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    open(&mut c, 2, 9);
    let w = words16(7);
    let t0 = c.wr(2, 4, false, &w);
    c.nop(c.nck("tWTRL") + 16);
    let wl = c.dev.mode_registers().wlmrs() as u64;
    let crcwl = c.dev.mode_registers().crcwl() as u64;
    // the EDC runs at the DDR rate in QDR mode too: 8 bits per burst, UI = tCK / 4
    let start = t0 + (wl + crcwl) * c.tck;
    for lane in 0..4 {
        let exp = crc_qdr(&w, &[0xF; 16], lane, false);
        let mut got = 0u8;
        for k in 0..8u64 {
            let o = c.out_at(start + k * c.ui + c.ui / 2);
            assert_eq!(o.edc_oe >> lane & 1, 1);
            got |= ((o.edc.val >> lane & 1) as u8) << k;
        }
        assert_eq!(got, exp, "write CRC lane {lane}");
    }
    let (t1, got) = c.rd(2, 4, false);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let crcrl = c.dev.mode_registers().crcrl(&c.cfg.opts) as u64;
    let start = t1 + (cl + crcrl) * c.tck;
    let mut wd = [0u32; 16];
    for k in 0..16 {
        wd[k] = got[k].0;
    }
    for lane in 0..4 {
        let exp = crc_qdr(&wd, &[0xF; 16], lane, false);
        let mut g = 0u8;
        for k in 0..8u64 {
            let o = c.out_at(start + k * c.ui + c.ui / 2);
            g |= ((o.edc.val >> lane & 1) as u8) << k;
        }
        assert_eq!(g, exp, "read CRC lane {lane}");
    }
    close(&mut c, 2);
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

#[test]
fn qdr_dbi_write_and_read_with_crc_over_the_wire_bits() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    c.mrs(1, 0x080); // RDBI and WDBI on, PLL on
    open(&mut c, 0, 1);
    let tw = [0x0000_0000u32, 0xFFFF_FFFF, 0x0000_FF00, 0x1234_5678, 0, 0xFFFF_FFFF, 0x80, 0x01, 0x00, 0xFF00_FF00, 0x0F0F_0F0F, 0xF0F0_F0F0, 0x00FF_00FF, 0x8000_0001, 0x7FFF_FFFE, 0x0001_0100];
    let mut wire = [0u32; 16];
    let mut dbi = [0xFu8; 16];
    for k in 0..16 {
        let mut v = tw[k];
        for lane in 0..4 {
            if ((v >> (8 * lane)) as u8).count_zeros() > 4 {
                v ^= 0xFF << (8 * lane);
                dbi[k] &= !(1 << lane);
            }
        }
        wire[k] = v;
    }
    let t0 = c.slot;
    let wl = c.dev.mode_registers().wlmrs() as u64;
    c.write_data(t0 + wl * c.tck, &wire, &dbi);
    c.cmd(C::Wr { bank: 0, col: 1, ap: false, mask: Mask::None });
    c.nop(c.nck("tWTRL") + 16);
    // the write CRC is over the wire bits (before DBI decoding), the DBI_n pin being part of the 144 bits
    let crcwl = c.dev.mode_registers().crcwl() as u64;
    for lane in 0..4 {
        let exp = crc_qdr(&wire, &dbi, lane, true);
        let mut got = 0u8;
        for k in 0..8u64 {
            let o = c.out_at(t0 + (wl + crcwl) * c.tck + k * c.ui + c.ui / 2);
            got |= ((o.edc.val >> lane & 1) as u8) << k;
        }
        assert_eq!(got, exp, "write CRC lane {lane}");
    }
    let (t1, _) = c.rd(0, 1, false);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let crcrl = c.dev.mode_registers().crcrl(&c.cfg.opts) as u64;
    let mut rwire = [0u32; 16];
    let mut rdbi = [0u8; 16];
    for k in 0..16u64 {
        let o = c.out_at(t1 + cl * c.tck + k * c.dui() + c.dui() / 2);
        rwire[k as usize] = o.dq.val;
        rdbi[k as usize] = o.dbi_n.val as u8 & 0xF;
        let mut v = o.dq.val;
        for lane in 0..4 {
            assert_eq!(o.dbi_oe >> lane & 1, 1);
            if o.dbi_n.val >> lane & 1 == 0 {
                v ^= 0xFF << (8 * lane);
            }
            assert!(((o.dq.val >> (8 * lane)) as u8).count_zeros() <= 4);
        }
        assert_eq!(v, tw[k as usize], "UI {k}");
    }
    for lane in 0..4 {
        let exp = crc_qdr(&rwire, &rdbi, lane, true);
        let mut got = 0u8;
        for k in 0..8u64 {
            let o = c.out_at(t1 + (cl + crcrl) * c.tck + k * c.ui + c.ui / 2);
            got |= ((o.edc.val >> lane & 1) as u8) << k;
        }
        assert_eq!(got, exp, "read CRC lane {lane}");
    }
    close(&mut c, 0);
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

// ------------------------------------------------------------------------------------------------------------------------------ data masks
/// (address pin index of the ten pins, burst position) of the CK_t half (Table 25: A10, A9, BA0, BA3, BA2, BA1, A11, A8) ...
const FIRST_POS: [(u32, usize); 8] = [(0, 0), (1, 1), (2, 2), (3, 3), (4, 8), (5, 9), (6, 10), (9, 11)];
/// ... and of the CK_c half (A0 - A7).
const SECOND_POS: [(u32, usize); 8] = [(0, 4), (1, 5), (2, 6), (3, 7), (4, 12), (5, 13), (6, 14), (9, 15)];

fn mask_pins(mask: u16, ldm: bool, udm: bool) -> (u16, u16) {
    let (mut f, mut s) = (0u16, 0u16);
    for (pin, pos) in FIRST_POS {
        if mask >> pos & 1 == 1 {
            f |= 1 << pin;
        }
    }
    for (pin, pos) in SECOND_POS {
        if mask >> pos & 1 == 1 {
            s |= 1 << pin;
        }
    }
    // A12 (first half pin 7) = LDM, A13 (second half pin 7) = UDM
    if ldm {
        f |= 1 << 7;
    }
    if udm {
        s |= 1 << 7;
    }
    (f, s)
}

/// The bytes the DM bits of mask cycle `cycle` apply to for (A12 = LDM, A13 = UDM): Table 25 (WDM, `single` false) and Table 26 (WSM).
fn mask_bytes(single: bool, cycle: usize, ldm: bool, udm: bool) -> u8 {
    match (single, cycle, ldm, udm) {
        (false, _, false, false) => 0b1111,
        (false, _, false, true) => 0b0011,
        (false, _, true, false) => 0b1100,
        (true, 0, false, false) => 0b1001,
        (true, 0, false, true) => 0b0001,
        (true, 0, true, false) => 0b1000,
        (true, _, false, false) => 0b0110,
        (true, _, false, true) => 0b0010,
        (true, _, true, false) => 0b0100,
        _ => 0,
    }
}

#[test]
fn qdr_wdm_wsm_follow_tables_25_and_26() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    open(&mut c, 1, 3);
    let patterns: [(u16, u16); 3] = [(0xA5C3, 0x3C5A), (0xFFFF, 0x0000), (0x8001, 0x4002)];
    let mut seed = 20;
    for single in [false, true] {
        for (ldm, udm) in [(false, false), (false, true), (true, false)] {
            for &(m1, m2) in &patterns {
                seed += 1;
                let w0 = words16(seed);
                c.wr(1, 0, false, &w0);
                c.nop(c.nck("tWTRL") + 12);
                let w1 = words16(seed + 100);
                let t0 = c.slot;
                let wl = c.dev.mode_registers().wlmrs() as u64;
                c.write_data(t0 + wl * c.tck, &w1, &[0xF; 16]);
                c.cmd(C::Wr { bank: 1, col: 0, ap: false, mask: if single { Mask::Single } else { Mask::Double } });
                let (f, s) = mask_pins(m1, ldm, udm);
                c.dm_cycle(f, s);
                if single {
                    // A12 / A13 of the second mask cycle are don't care
                    let (f, s) = mask_pins(m2, true, true);
                    c.dm_cycle(f, s);
                }
                c.nop(c.nck("tWTRL") + 12);
                let (_, got) = c.rd(1, 0, false);
                c.nop(c.nck("tCCDL"));
                let sets = [mask_bytes(single, 0, ldm, udm), mask_bytes(single, 1, ldm, udm)];
                let union = if single { sets[0] | sets[1] } else { sets[0] };
                for u in 0..16 {
                    let mut keep_old = 0u32;
                    for b in 0..4 {
                        let masked = (sets[0] >> b & 1 == 1 && m1 >> u & 1 == 1) || (single && sets[1] >> b & 1 == 1 && m2 >> u & 1 == 1);
                        let inhibited = (union >> b & 1 == 0) || masked;
                        if inhibited {
                            keep_old |= 0xFF << (8 * b);
                        }
                    }
                    assert_eq!(got[u].0, (w1[u] & !keep_old) | (w0[u] & keep_old), "single={single} LDM={ldm} UDM={udm} masks {m1:#x}/{m2:#x} UI {u}");
                }
            }
        }
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
    close(&mut c, 1);
}

#[test]
fn qdr_ldm_and_udm_both_set_is_reported() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    open(&mut c, 1, 3);
    c.write_data(c.slot + c.dev.mode_registers().wlmrs() as u64 * c.tck, &words16(1), &[0xF; 16]);
    c.cmd(C::Wr { bank: 1, col: 0, ap: false, mask: Mask::Double });
    let (f, s) = mask_pins(0, true, true);
    c.dm_cycle(f, s);
    assert_eq!(c.rules(), vec![Rule::dm_reserved]);
}

#[test]
fn qdr_woml_womu_write_only_their_half() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    open(&mut c, 2, 5);
    let (wa, wb) = (words16(31), words16(32));
    c.wr(2, 7 | 7 << 7, false, &wa);
    c.nop(c.nck("tWTRL") + 12);
    let t0 = c.slot;
    c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &wb, &[0xF; 16]);
    c.cmd(C::Woml { bank: 2, col: 7 | 7 << 7, ap: false });
    c.nop(c.nck("tWTRL") + 12);
    let (_, got) = c.rd(2, 7 | 7 << 7, false);
    for k in 0..16 {
        assert_eq!(got[k].0, (wb[k] & 0xFFFF) | (wa[k] & 0xFFFF_0000), "WOML UI {k}");
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

// ------------------------------------------------------------------------------------------------------------------------------ training
#[test]
fn qdr_ldff_rdtr_16_positions_and_wrtr_rdtr() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    c.mrs(1, 0x080);
    open(&mut c, 0, 0);
    let pat: Vec<u8> = (0..16u32).map(|p| (0x35u32.wrapping_mul(p + 3) ^ (p << 4) ^ 0xA5) as u8).collect();
    // two stages: the second one is loaded with the positions in a different order (position 15 last)
    for stage in 0..2u32 {
        let order: Vec<u32> = if stage == 0 { (0..16).collect() } else { (0..15).rev().chain(std::iter::once(15)).collect() };
        for p in order {
            let v = pat[p as usize] ^ (stage as u8 * 0x0F);
            c.cmd(C::Ldff { pos: p, dq: v as u32, dbi: p % 2 == 0, edc: p % 3 == 0 || p >= 8 });
            c.nop(c.nck("tLTLTR") - 1);
        }
        c.nop(c.nck("tLTLFTR"));
    }
    c.nop(c.nck("tLTRTR"));
    for stage in 0..2u32 {
        let t0 = c.cmd(C::Rdtr);
        c.nop(c.nck("tCCDS") + 20);
        let cl = c.dev.mode_registers().clmrs() as u64;
        let crcrl = c.dev.mode_registers().crcrl(&c.cfg.opts) as u64;
        for u in 0..16u64 {
            let o = c.out_at(t0 + cl * c.tck + u * c.dui() + c.dui() / 2);
            for lane in 0..4 {
                let v = pat[u as usize] ^ (stage as u8 * 0x0F);
                assert_eq!((o.dq.val >> (8 * lane)) & 0xFF, v as u32, "stage {stage} UI {u} lane {lane}");
                assert_eq!(o.dbi_n.val >> lane & 1, (u % 2 == 0) as u32, "DBI stage {stage} UI {u}");
            }
        }
        // the EDC FIFO is 8 UI per stage: positions 8..15 of the LDFF EDC data are ignored
        for u in 0..8u64 {
            let e = c.out_at(t0 + (cl + crcrl) * c.tck + u * c.ui + c.ui / 2);
            assert_eq!(e.edc.val & 1, (u % 3 == 0) as u32, "EDC stage {stage} UI {u}");
        }
        c.nop(c.nck("tCCDS"));
    }
    // write training: WRTR writes a 16 UI burst, RDTR returns it with the CRC of the burst
    let w = words16(77);
    let t0 = c.slot;
    c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &w, &[0xF; 16]);
    let tw = c.cmd(C::Wrtr);
    c.nop(c.nck("tWTRTR"));
    let t1 = c.cmd(C::Rdtr);
    c.nop(30);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let crcrl = c.dev.mode_registers().crcrl(&c.cfg.opts) as u64;
    let _ = tw;
    let mut rw = [0u32; 16];
    for u in 0..16u64 {
        let o = c.out_at(t1 + cl * c.tck + u * c.dui() + c.dui() / 2);
        rw[u as usize] = o.dq.val;
        assert_eq!(o.dq.val, w[u as usize], "WRTR / RDTR UI {u}");
    }
    for lane in 0..4 {
        let exp = crc_qdr(&w, &[0xF; 16], lane, false);
        let mut got = 0u8;
        for k in 0..8u64 {
            let e = c.out_at(t1 + (cl + crcrl) * c.tck + k * c.ui + c.ui / 2);
            got |= ((e.edc.val >> lane & 1) as u8) << k;
        }
        assert_eq!(got, exp, "EDC of the FIFO burst, lane {lane}");
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

#[test]
fn ldff_in_ddr_mode_ignores_a12() {
    // DDR mode: eight positions, BA2-BA0, A12 don't care: LDFF with A12 high at position 7 loads the stage
    let mut c = Ctl::new(cfg(Width::X32, Density::Gb4, 1));
    c.bring_up();
    c.mrs(1, 0x000);
    open(&mut c, 0, 0);
    for p in 0..8u32 {
        // pos | 8 sets A12
        c.cmd(C::Ldff { pos: p | 8, dq: 0x10 + p, dbi: false, edc: false });
        c.nop(c.nck("tLTLTR") - 1);
    }
    c.nop(c.nck("tLTRTR"));
    let t0 = c.cmd(C::Rdtr);
    c.nop(30);
    let cl = c.dev.mode_registers().clmrs() as u64;
    for u in 0..8u64 {
        let o = c.out_at(t0 + cl * c.tck + u * c.ui + c.ui / 2);
        assert_eq!(o.dq.val & 0xFF, 0x10 + u as u32, "UI {u}");
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

// ------------------------------------------------------------------------------------------------------------------------------ read preamble
#[test]
fn qdr_read_preamble_is_eight_ui_and_only_for_non_gapless_bursts() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    c.mrs(1, 0x080); // RDBI on: the DBI_n pin carries the preamble
    c.mrs(7, 0x20);
    open(&mut c, 0, 1);
    let w = words16(9);
    c.wr(0, 0, false, &w);
    c.nop(c.nck("tWTRL") + 12);
    let t0 = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
    // a second READ exactly tCCDS later: the bursts abut, no preamble for it; a third one 1 tCK after the end of the second: preamble
    c.nop(c.nck("tCCDS") - 1);
    let t1 = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
    c.nop(c.nck("tCCDS") + 1 - 1);
    let t2 = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
    c.nop(30);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let ui = c.dui();
    // before the first burst: 8 UI, DQ7 / DQ5 / DQ3 / DQ1 / DBI_n 0 1 0 1 0 1 0 1, DQ6 / DQ4 / DQ2 / DQ0 1 0 1 0 1 0 1 0 (Figure 91)
    for (t, name) in [(t0, "first"), (t2, "third")] {
        let start = t + cl * c.tck;
        for k in 0..8u64 {
            let o = c.out_at(start - (8 - k) * ui + ui / 2);
            assert_eq!(o.dq_oe & 0xFF, 0xFF, "{name} preamble UI {k}");
            for pin in 0..8u32 {
                let odd = pin % 2 == 1;
                let exp = if odd { k % 2 == 1 } else { k % 2 == 0 } as u32;
                assert_eq!(o.dq.val >> pin & 1, exp, "{name} preamble UI {k} DQ{pin}");
            }
            assert_eq!(o.dbi_n.val & 1, (k % 2) as u32, "{name} preamble UI {k} DBI_n");
            assert_eq!(o.dbi_oe & 1, 1);
        }
    }
    // the second burst follows the first without a preamble: its first UI is data
    let s1 = t1 + cl * c.tck;
    let unwire = |o: &gddr5x::PinsOut| (0..4).fold(o.dq.val, |v, lane| if o.dbi_n.val >> lane & 1 == 0 { v ^ 0xFF << (8 * lane) } else { v });
    let o = c.out_at(s1 + ui / 2);
    assert_eq!(unwire(&o), w[0]);
    let o = c.out_at(s1 - ui + ui / 2);
    assert_eq!(unwire(&o), w[15], "the previous burst's last UI directly before");
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

#[test]
fn qdr_preamble_dbi_does_not_toggle_when_rdbi_is_off() {
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    c.mrs(7, 0x20); // RDBI off (MR1 0x380)
    open(&mut c, 0, 1);
    c.wr(0, 0, false, &words16(9));
    c.nop(c.nck("tWTRL") + 12);
    let t0 = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
    c.nop(30);
    let start = t0 + c.dev.mode_registers().clmrs() as u64 * c.tck;
    for k in 0..8u64 {
        let o = c.out_at(start - (8 - k) * c.dui() + c.dui() / 2);
        assert_eq!(o.dq_oe & 0xFF, 0xFF);
        assert_eq!(o.dbi_oe & 0xF, 0, "DBI_n is not driven when RDBI is off");
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ address compatibility mode
#[test]
fn address_compatibility_mode_uses_cal_as_cau() {
    for qdr in [true, false] {
        let mut c = if qdr { upq(Width::X32, Density::Gb4, 1, false) } else { Ctl::new(cfg(Width::X32, Density::Gb4, 1)) };
        if !qdr {
            c.bring_up();
        }
        let (mr8, _) = c.mr0_ops();
        c.mrs(8, mr8 | if qdr { 0x200 } else { 0 } | 0x100);
        open(&mut c, 3, 0x20);
        // CAL = 9 on A[5:0]; the pins A[15:12, 9, 7] (CAU) carry a different address that must be ignored
        let cal = 9u32;
        let n = c.nui();
        let w: Vec<u32> = words16(41)[..n].to_vec();
        c.wr(3, cal | 33 << 7, false, &w);
        c.nop(c.nck("tWTRL") + 12);
        close(&mut c, 3);
        // back to the normal addressing: CAL = CAU = 9 holds the whole burst, CAU = 33 nothing
        c.mrs(8, mr8 | if qdr { 0x200 } else { 0 });
        open(&mut c, 3, 0x20);
        let (_, got) = c.rd(3, cal | cal << 7, false);
        for k in 0..n {
            assert_eq!(got[k].0, w[k], "qdr={qdr} UI {k}");
        }
        c.nop(c.nck("tCCDL"));
        let (_, got) = c.rd(3, cal | 33 << 7, false);
        for k in 0..n {
            assert_eq!(got[k].0 >> 16, 0, "qdr={qdr}: upper half at CAU = 33 was never written, X");
            assert_eq!(got[k].1 >> 16, 0xFFFF);
        }
        close(&mut c, 3);
        assert!(c.violations().is_empty(), "qdr={qdr}: {:?}", c.violations());
    }
}

#[test]
fn address_compatibility_mode_ignores_floating_cau_pins() {
    // in compatibility mode A[15:12, 9, 7] are ignored: they may float (X) without an x_pin report
    let mut c = upq(Width::X32, Density::Gb4, 1, false);
    let (mr8, _) = c.mr0_ops();
    c.mrs(8, mr8 | 0x200 | 0x100);
    open(&mut c, 3, 0x20);
    c.wr(3, 4, false, &words16(2));
    c.nop(c.nck("tWTRL") + 12);
    // READ with X on the first-half pins A9 (1), A12 (7), A14 (8) and the second-half pins A13 (7), A15 (8), A7 (9) via the raw pin events
    let t0 = c.slot;
    let (cs, ras, cas, we, f, s) = Ctl::encode(C::Rd { bank: 3, col: 4, ap: false });
    c.cycle_at(t0, cs, ras, cas, we, f, s);
    c.push(t0 - c.tck / 4 + 1, Ev::AdX(1 << 1 | 1 << 7 | 1 << 8));
    c.push(t0 + c.tck / 4 + 1, Ev::AdX(1 << 7 | 1 << 8 | 1 << 9));
    c.slot += c.tck;
    c.run_until(c.slot - c.tck / 4 - 1);
    c.nop(40);
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}
