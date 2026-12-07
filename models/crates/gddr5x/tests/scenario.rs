// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Functional scenarios at the pins: bring-up with WCK2CK training, WRITE / READ round trips, DBI, CRC, masks, training FIFO,
//! address training, vendor ID, temperature, refresh, power-down and self refresh.

mod common;
use common::*;
use gddr5x::crc::lane_crc;
use gddr5x::{Density, Mask, Width};

fn up(width: Width, grade: usize) -> Ctl {
    up_d(width, Density::Gb4, grade, false)
}

fn up_d(width: Width, density: Density, grade: usize, mf: bool) -> Ctl {
    let mut cf = cfg(width, density, grade);
    cf.mf = mf;
    let mut c = Ctl::new(cf);
    c.bring_up();
    c
}

fn words(seed: u32) -> [u32; 8] {
    let mut w = [0u32; 8];
    for (k, x) in w.iter_mut().enumerate() {
        *x = seed.wrapping_mul(0x9E3779B1).rotate_left(k as u32 * 5) ^ (k as u32 * 0x01010101);
    }
    w
}

fn active_mask(c: &Ctl) -> u32 {
    (0..4).filter(|l| c.cfg.byte_mask() >> l & 1 == 1).fold(0, |a, l| a | 0xFF << (8 * l))
}

/// ACT, WRITE, READ back, PRE: returns the data read.
fn rt(c: &mut Ctl, bank: u32, row: u32, col: u32, w: &[u32; 8]) -> Vec<(u32, u32)> {
    c.cmd(C::Act { bank, row });
    c.nop(c.nck("tRCDWR"));
    c.wr(bank, col, false, w);
    c.nop(c.nck("tWTRL") + 8);
    let (_, got) = c.rd(bank, col, false);
    c.nop(c.nck("tRTPL") + 4);
    c.cmd(C::Pre { bank });
    c.nop(c.nck("tRP"));
    got
}

#[test]
fn bring_up_is_clean() {
    for grade in 0..5 {
        let c = up(Width::X32, grade);
        assert!(c.violations().is_empty(), "grade {grade}: {:?}", c.violations());
        assert!(c.dev.trained());
    }
}

#[test]
fn write_read_round_trip_all_widths_and_grades() {
    for (w, mf) in [(Width::X32, false), (Width::X16, false), (Width::X16, true)] {
        for grade in 0..5 {
            let mut c = up_d(w, Density::Gb4, grade, mf);
            let wd = words(grade as u32 + 1);
            let got = rt(&mut c, 3, 0x123, 5, &wd);
            let m = active_mask(&c);
            for k in 0..8 {
                assert_eq!((got[k].0, got[k].1 & m), (wd[k] & m, 0), "{w:?} mf={mf} grade {grade} UI {k}");
            }
            assert!(c.violations().is_empty(), "{w:?} grade {grade}: {:?}", c.violations());
        }
    }
}

#[test]
fn never_written_reads_x() {
    let mut c = up(Width::X32, 1);
    c.cmd(C::Act { bank: 1, row: 7 });
    c.nop(c.nck("tRCDRD"));
    let (_, got) = c.rd(1, 2, false);
    assert!(got.iter().all(|g| g.1 == u32::MAX), "{got:?}");
}

#[test]
fn dbi_encode_and_decode() {
    let mut c = up(Width::X32, 1);
    // read DBI and write DBI on
    c.mrs(1, 0x000);
    // write data: byte 0 mostly zeros -> the controller sends it inverted with DBI_n low
    let t = c.slot;
    c.cmd(C::Act { bank: 0, row: 1 });
    c.nop(c.nck("tRCDWR"));
    let true_words = [0x00000000u32, 0xFFFFFFFF, 0x0000FF00, 0x12345678, 0, 0xFFFFFFFF, 0x80, 0x01];
    let mut wire = [0u32; 8];
    let mut dbi = [0xFu8; 8];
    for k in 0..8 {
        let mut v = true_words[k];
        for lane in 0..4 {
            let b = (v >> (8 * lane)) & 0xFF;
            if b.count_zeros() - 24 > 4 {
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
    c.nop(c.nck("tWTRL") + 8);
    let (t1, _) = c.rd(0, 1, false);
    let cl = c.dev.mode_registers().clmrs() as u64;
    for k in 0..8u64 {
        let o = c.out_at(t1 + cl * c.tck + k * c.ui + c.ui / 2);
        // decode like the controller: DBI_n low -> invert the byte
        let mut v = o.dq.val;
        for lane in 0..4 {
            if o.dbi_n.val >> lane & 1 == 0 {
                v ^= 0xFF << (8 * lane);
            }
            assert!(o.dbi_oe >> lane & 1 == 1);
        }
        assert_eq!(v, true_words[k as usize], "UI {k}");
        // never more than 4 zeros per byte on the wire
        for lane in 0..4 {
            assert!(((o.dq.val >> (8 * lane)) as u8).count_zeros() <= 4);
        }
    }
    let _ = t;
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

fn crc_of(words: &[u32; 8], dbi: &[u8; 8], lane: usize, dbi_on: bool) -> u8 {
    let mut pins = [0u8; 8];
    let mut d = 0u8;
    for u in 0..8 {
        for (p, b) in pins.iter_mut().enumerate() {
            *b |= (((words[u] >> (8 * lane + p)) & 1) as u8) << u;
        }
        d |= (if dbi_on { (dbi[u] >> lane) & 1 } else { 1 }) << u;
    }
    lane_crc(&pins, d)
}

#[test]
fn edc_crc_on_write_and_read_and_hold_pattern() {
    let mut c = up(Width::X32, 1);
    c.cmd(C::Act { bank: 2, row: 9 });
    c.nop(c.nck("tRCDWR"));
    let w = words(7);
    let t0 = c.wr(2, 4, false, &w);
    c.nop(c.nck("tWTRL") + 16);
    let wl = c.dev.mode_registers().wlmrs() as u64;
    let crcwl = c.dev.mode_registers().crcwl() as u64;
    let start = t0 + (wl + crcwl) * c.tck;
    for lane in 0..4 {
        let exp = crc_of(&w, &[0xF; 8], lane, false);
        let mut got = 0u8;
        for k in 0..8u64 {
            let o = c.out_at(start + k * c.ui + c.ui / 2);
            assert_eq!(o.edc_oe >> lane & 1, 1);
            got |= ((o.edc.val >> lane & 1) as u8) << k;
        }
        assert_eq!(got, exp, "write CRC lane {lane}");
    }
    // idle: the EDC hold pattern 1111 = high
    let o = c.out_at(start + 20 * c.tck + c.ui / 2);
    assert_eq!(o.edc.val & 0xF, 0xF);
    // read CRC with CRCRL
    let (t1, got) = c.rd(2, 4, false);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let crcrl = c.dev.mode_registers().crcrl(&c.cfg.opts) as u64;
    let start = t1 + (cl + crcrl) * c.tck;
    let mut wd = [0u32; 8];
    for k in 0..8 {
        wd[k] = got[k].0;
    }
    for lane in 0..4 {
        let exp = crc_of(&wd, &[0xF; 8], lane, false);
        let mut g = 0u8;
        for k in 0..8u64 {
            let o = c.out_at(start + k * c.ui + c.ui / 2);
            g |= ((o.edc.val >> lane & 1) as u8) << k;
        }
        assert_eq!(g, exp, "read CRC lane {lane}");
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

#[test]
fn edc_hold_pattern_and_invert() {
    let mut c = up(Width::X32, 1);
    // hold pattern 1010 (bit k at UI phase k), EDC1/3 inverted
    c.mrs(4, 0x9A | 0x800);
    c.nop(8);
    let t = c.slot - 4 * c.tck;
    // the pattern repeats each CK cycle; sample UI phases of one cycle
    let base = t;
    let mut seen = [[false; 4]; 2];
    for ph in 0..4u64 {
        let o = c.out_at(base + ph * c.ui + c.ui / 2);
        seen[0][ph as usize] = o.edc.val & 1 == 1;
        seen[1][ph as usize] = o.edc.val >> 1 & 1 == 1;
    }
    for ph in 0..4 {
        assert_ne!(seen[0][ph], seen[1][ph], "EDC1 is the inverse of EDC0 at phase {ph}: {seen:?}");
    }
    assert!(seen[0].iter().any(|b| *b) && seen[0].iter().any(|b| !*b), "{seen:?}");
}

#[test]
fn write_masks_wdm_wsm() {
    for (w, mf) in [(Width::X32, false), (Width::X16, false), (Width::X16, true)] {
        let mut c = up_d(w, Density::Gb4, 1, mf);
        let m = active_mask(&c);
        c.cmd(C::Act { bank: 1, row: 3 });
        c.nop(c.nck("tRCDWR"));
        let w0 = words(11);
        c.wr(1, 0, false, &w0);
        c.nop(c.nck("tCCDL") + 4);
        c.nop(c.nck("tWTRL") + 8);
        // WDM: DM bits: pin 0 (A10) of the first half -> bytes 0/1 UI 0; pin 4 (BA2) -> bytes 2/3 UI 0; second half pin 1 -> UI 5 bytes 0/1
        let w1 = words(12);
        let t0 = c.slot;
        let wl = c.dev.mode_registers().wlmrs() as u64;
        c.write_data(t0 + wl * c.tck, &w1, &[0xF; 8]);
        c.cmd(C::Wr { bank: 1, col: 0, ap: false, mask: Mask::Double });
        // the DM cycle: first half pins 0 and 4, second half pin 1 and 7
        let dm_first: u16 = 1 << 0 | 1 << 4;
        let dm_second: u16 = 1 << 1 | 1 << 9;
        c.dm_cycle(dm_first, dm_second);
        c.nop(c.nck("tWTRL") + 8);
        let (_, got) = c.rd(1, 0, false);
        for k in 0..8 {
            let mut exp = w1[k];
            // masked (kept old): UI0 groups {0,1} and {2,3}; UI5 group {0,1}; UI 7 (pin 7 second half) -> group {2,3} UI 7
            let g01 = 0x0000FFFFu32;
            let g23 = 0xFFFF0000u32;
            let keep = match k {
                0 => g01 | g23,
                5 => g01,
                7 => g23,
                _ => 0,
            };
            exp = (exp & !keep) | (w0[k] & keep);
            assert_eq!(got[k].0, exp & m, "{w:?} mf={mf} WDM UI {k}");
        }
        assert!(c.violations().is_empty(), "{:?}", c.violations());
    }
}

#[test]
fn write_mask_single_byte() {
    let mut c = up(Width::X32, 1);
    c.cmd(C::Act { bank: 1, row: 3 });
    c.nop(c.nck("tRCDWR"));
    let w0 = words(21);
    c.wr(1, 0, false, &w0);
    c.nop(c.nck("tWTRL") + 12);
    let w1 = words(22);
    let t0 = c.slot;
    let wl = c.dev.mode_registers().wlmrs() as u64;
    c.write_data(t0 + wl * c.tck, &w1, &[0xF; 8]);
    c.cmd(C::Wr { bank: 1, col: 0, ap: false, mask: Mask::Single });
    // cycle 1 covers bytes 0 and 2: first-half pin 1 -> UI 1 bytes {0}; pin 5 -> UI 1 byte {2}; cycle 2 covers bytes 1 and 3: second-half pin 3 -> UI 7 byte 1
    c.dm_cycle(1 << 1 | 1 << 5, 0);
    c.dm_cycle(0, 1 << 3);
    c.nop(c.nck("tWTRL") + 8);
    let (_, got) = c.rd(1, 0, false);
    for k in 0..8 {
        let mut keep = 0u32;
        if k == 1 {
            keep |= 0x000000FF | 0x00FF0000;
        }
        if k == 7 {
            keep |= 0x0000FF00;
        }
        let exp = (w1[k] & !keep) | (w0[k] & keep);
        assert_eq!(got[k].0, exp, "WSM UI {k}");
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

#[test]
fn ldff_rdtr_and_wrtr_rdtr() {
    let mut c = up(Width::X32, 1);
    c.mrs(1, 0x000);
    c.cmd(C::Act { bank: 0, row: 0 });
    c.nop(c.nck("tRCDLTR"));
    // LDFF: eight positions of one stage, pattern per UI on DQ0-7
    let pat = [0xA5u8, 0x3C, 0xFF, 0x00, 0x81, 0x7E, 0x55, 0xAA];
    for p in 0..8u32 {
        c.cmd(C::Ldff { pos: p, dq: pat[p as usize] as u32, dbi: p % 2 == 0, edc: p % 3 == 0 });
        c.nop(c.nck("tLTLTR") - 1);
    }
    c.nop(c.nck("tLTRTR"));
    // read back with DBI and CRC enabled to read the DBI / EDC bits
    let t0 = c.cmd(C::Rdtr);
    c.nop(24);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let crcrl = c.dev.mode_registers().crcrl(&c.cfg.opts) as u64;
    for u in 0..8u64 {
        let o = c.out_at(t0 + cl * c.tck + u * c.ui + c.ui / 2);
        for lane in 0..4 {
            assert_eq!((o.dq.val >> (8 * lane)) & 0xFF, pat[u as usize] as u32, "UI {u} lane {lane}");
            assert_eq!(o.dbi_n.val >> lane & 1, (u % 2 == 0) as u32);
        }
        let e = c.out_at(t0 + (cl + crcrl) * c.tck + u * c.ui + c.ui / 2);
        assert_eq!(e.edc.val & 1, (u % 3 == 0) as u32, "EDC UI {u}");
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

#[test]
fn address_training_returns_the_addresses() {
    let mut c = up(Width::X32, 1);
    // MR15: ADT on (A10)
    c.mrs(15, 0x400);
    // special READ with chosen address pins: first half 0b1_0101_0101, second half 0b0_1100_0011 (raw pins, ABI off to see them raw)
    c.mrs(1, 0x700);
    c.nop(2);
    c.adt_read(0x3A5, 0x1C3);
    let o = c.out_at(c.slot - 1);
    let first = 0x3A5u16;
    let second = 0x1C3u16;
    let (dq, dbi, edc) = gddr5x::data::adt_map(first, second);
    assert_eq!(o.dq.val, dq);
    assert_eq!(o.dbi_n.val as u8 & 0xF, dbi);
    assert_eq!(o.edc.val as u8 & 0xF, edc);
    assert_eq!(o.dq_oe, u32::MAX);
    c.mrs(15, 0);
    assert!(c.violations().is_empty(), "{:?}", c.violations());
    assert_eq!(c.out_at(c.slot).dq_oe, 0);
}

#[test]
fn vendor_id_and_temperature() {
    for (mf, mfn) in [(false, "mf0"), (true, "mf1")] {
        let mut c = up_d(Width::X32, Density::Gb4, 1, mf);
        c.mrs(3, 0x40);
        c.nop(2);
        let o = c.out_at(c.slot - 1);
        let vendor = c.cfg.opts.vendor_code as u32;
        let rev = c.cfg.opts.revision as u32;
        let (lo_byte, hi_byte) = if mf { (3, 1) } else { (0, 2) };
        let lo = (o.dq.val >> (8 * lo_byte)) & 0xFF;
        let hi = (o.dq.val >> (8 * hi_byte)) & 0xFF;
        assert_eq!(lo & 0xF, vendor, "{mfn}");
        assert_eq!(lo >> 4, rev);
        assert_eq!(hi & 0x7, 0, "4 Gb density code (Table 15)");
        assert_eq!(hi >> 3, 0x1F, "RFU bits 15:11 read 11111 (Table 13)");
        c.mrs(3, 0);
        assert_eq!(c.out_at(c.slot).dq_oe, 0);
        // temperature: 45 C -> (45 + 40) / 2 = 42
        c.mrs(3, 0x80);
        let o = c.out_at(c.slot - 1);
        let byte = if mf { 3 } else { 0 };
        assert_eq!((o.dq.val >> (8 * byte)) & 0xFF, 42);
        assert!(c.violations().is_empty(), "{:?}", c.violations());
    }
}

#[test]
fn refresh_power_down_self_refresh() {
    let mut c = up(Width::X32, 1);
    c.cmd(C::Act { bank: 0, row: 5 });
    c.nop(c.nck("tRCDWR"));
    let w = words(3);
    c.wr(0, 1, false, &w);
    c.nop(c.nck("tWR") + 16);
    c.cmd(C::PreAll);
    c.nop(c.nck("tRP"));
    // per-bank refresh needs MR8 A3
    for b in 0..16 {
        c.cmd(C::RefPb { bank: b });
        c.nop(c.nck("tRREFD"));
    }
    c.nop(c.nck("tRFCPB"));
    c.cmd(C::Ref);
    c.nop(c.nck("tRFC"));
    // precharge power-down
    c.nop(4);
    c.cmd(C::Pde);
    c.nop(8);
    c.cmd(C::Pdx);
    c.nop(c.nck("tXP"));
    // self refresh
    c.nop(4);
    c.cmd(C::Sre);
    c.nop(c.nck("tCKE") + 8);
    c.cmd(C::Pdx);
    c.nop(c.nck("tXS"));
    assert_eq!(c.dev.power(), gddr5x::Power::On);
    assert!(!c.dev.trained(), "WCK2CK training is required after self refresh exit");
    assert!(c.violations().is_empty(), "{:?}", c.violations());
    // data survives self refresh
    c.train_wck();
    c.cmd(C::Ref);
    c.nop(c.nck("tRFC"));
    c.cmd(C::Act { bank: 0, row: 5 });
    c.nop(c.nck("tRCDRD"));
    let (_, got) = c.rd(0, 1, false);
    for k in 0..8 {
        assert_eq!(got[k], (w[k], 0));
    }
}

#[test]
fn bank_groups_tccdl() {
    let mut c = up(Width::X32, 1);
    c.mrs(3, 1 << 11); // bank groups on, tCCDL 4
    c.cmd(C::Act { bank: 0, row: 1 });
    c.nop(c.nck("tRRDS"));
    c.cmd(C::Act { bank: 4, row: 1 });
    c.nop(c.nck("tRCDRD"));
    let (_, _) = c.rd(0, 0, false);
    c.nop(8);
    let t = c.cmd(C::Rd { bank: 0, col: 1, ap: false });
    c.nop(c.nck("tCCDL") - 1);
    c.cmd(C::Rd { bank: 0, col: 2, ap: false });
    c.nop(c.nck("tCCDS") - 1);
    c.cmd(C::Rd { bank: 4, col: 2, ap: false });
    let _ = t;
    c.nop(40);
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

/// The DQ preamble exists in QDR mode only (clause 7.9.1: "it must be disabled in DDR mode", tests/qdr.rs has the QDR pattern): in DDR mode nothing is
/// driven before the burst and the data command is reported.
#[test]
fn dq_preamble_in_ddr_mode_is_reported_and_not_driven() {
    let mut c = up(Width::X32, 1);
    c.mrs(7, 0x20);
    c.cmd(C::Act { bank: 0, row: 1 });
    c.nop(c.nck("tRCDWR"));
    let w = words(9);
    c.wr(0, 0, false, &w);
    c.nop(c.nck("tWTRL") + 12);
    let t0 = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
    c.nop(30);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let start = t0 + cl * c.tck;
    for k in 0..4u64 {
        let o = c.out_at(start - (4 - k) * c.ui + c.ui / 2);
        assert_eq!(o.dq_oe & 0xFF, 0, "no preamble UI {k} in DDR mode");
    }
    assert!(c.rules().contains(&gddr5x::Rule::preamble_ddr), "{:?}", c.violations());
}

#[test]
fn rdqs_mode_strobe() {
    let mut c = up(Width::X32, 1);
    c.mrs(3, 0x20);
    c.cmd(C::Act { bank: 0, row: 1 });
    c.nop(c.nck("tRCDRD"));
    let t0 = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
    c.nop(30);
    let cl = c.dev.mode_registers().clmrs() as u64;
    let start = t0 + cl * c.tck;
    for k in 0..8u64 {
        let o = c.out_at(start + k * c.ui + c.ui / 2);
        assert_eq!(o.edc.val & 1, (k % 2 == 0) as u32, "RDQS UI {k}");
    }
}

#[test]
fn pasr_masks_lose_data() {
    let mut c = up(Width::X32, 1);
    let w = words(5);
    let got = rt(&mut c, 0, 0x10, 0, &w);
    assert_eq!(got[0].1, 0);
    // mask banks 0 and 1 in self refresh
    c.mrs(11, 0x001);
    c.cmd(C::Sre);
    c.nop(c.nck("tCKE") + 8);
    c.cmd(C::Pdx);
    c.nop(c.nck("tXS"));
    c.train_wck();
    c.cmd(C::Ref);
    c.nop(c.nck("tRFC"));
    c.cmd(C::Act { bank: 0, row: 0x10 });
    c.nop(c.nck("tRCDRD"));
    let (_, got) = c.rd(0, 0, false);
    assert!(got.iter().all(|g| g.1 == u32::MAX), "masked bank loses its data: {got:?}");
}

#[test]
fn woml_womu_and_the_two_column_addresses() {
    let mut c = up(Width::X32, 1);
    let (cal, cau) = (5u32, 6u32);
    let (w1, w2) = (words(41), words(42));
    c.cmd(C::Act { bank: 2, row: 7 });
    c.nop(c.nck("tRCDWR"));
    let wl = c.dev.mode_registers().wlmrs() as u64;
    // WOML writes bytes 0 and 1 at CAL only, WOMU bytes 2 and 3 at CAU only
    let t0 = c.slot;
    c.write_data(t0 + wl * c.tck, &w1, &[0xF; 8]);
    c.cmd(C::Woml { bank: 2, col: cal, ap: false });
    c.nop(c.nck("tCCDS"));
    let t0 = c.slot;
    c.write_data(t0 + wl * c.tck, &w2, &[0xF; 8]);
    c.cmd(C::Womu { bank: 2, col: cau << 7, ap: false });
    c.nop(c.nck("tWTRL") + 8);
    let (_, got) = c.rd(2, cal | cau << 7, false);
    for k in 0..8 {
        assert_eq!(got[k].0, (w1[k] & 0xFFFF) | (w2[k] & 0xFFFF_0000), "UI {k}");
        assert_eq!(got[k].1, 0);
    }
    // the lower half of a different CAL was never written: it reads unknown, the upper half (CAU written) is known
    c.nop(8);
    let (_, got) = c.rd(2, 9 | cau << 7, false);
    for k in 0..8 {
        assert_eq!(got[k].1 & 0xFFFF, 0xFFFF, "unwritten CAL reads X");
        assert_eq!(got[k].0 & 0xFFFF_0000, w2[k] & 0xFFFF_0000);
    }
    assert!(c.violations().is_empty(), "{:?}", c.violations());
}

#[test]
fn mr8_a9_selects_the_qdr_mode_and_is_no_longer_reserved() {
    let mut c = up(Width::X32, 1);
    c.mrs(1, 0x380);
    c.mrs(8, 0x200);
    assert!(c.rules().is_empty(), "{:?}", c.violations());
    assert!(c.dev.mode_registers().qdr());
    // the change requires WCK2CK training
    assert!(!c.dev.trained());
}

#[test]
fn six_and_twelve_gb_have_a_hole_in_the_row_range() {
    for (d, ok, bad) in [(Density::Gb6, 0x2FFFu32, 0x3000u32), (Density::Gb12, 0x5FFF, 0x6000), (Density::Gb16, 0x7FFF, 0x7FFF)] {
        let mut c = up_d(Width::X32, d, 1, false);
        c.cmd(C::Act { bank: 0, row: ok });
        c.nop(c.nck("tRAS"));
        c.cmd(C::Pre { bank: 0 });
        c.nop(c.nck("tRP"));
        assert!(c.violations().is_empty(), "{d:?}: {:?}", c.violations());
        c.cmd(C::Act { bank: 1, row: bad });
        c.nop(4);
        let hole = d != Density::Gb16;
        assert_eq!(c.rules().contains(&gddr5x::Rule::addr_range), hole, "{d:?} row {bad:#x}");
    }
}
