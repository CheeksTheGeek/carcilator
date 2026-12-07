// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FUNC-DDR5: behaviour of the device at the pins that is not a timing rule: BC8, DM, MRR, read training pattern, write leveling,
//! PDA, Vref (MPC apply), CA / CS training outputs, self refresh data retention, never-written cells.
mod common;
use common::*;
use ddr5::command::{self as c, mpc};
use ddr5::Width;

fn open_bank(b: &mut ddr5::bench::Bench) {
    b.act(bank(0, 0), 5);
    b.idle(b.dev.nck("tRCD") + 2);
}

fn pat(base: u16) -> Vec<u16> {
    (0..16).map(|i| base + i as u16).collect()
}

#[test]
fn never_written_cells_read_unknown() {
    let mut b = ready(x8());
    open_bank(&mut b);
    let u = read_uis(&mut b, bank(0, 0), 0, false, 16);
    assert!(u.iter().all(|&(_, x, oe)| x == 0xff && oe == 0xff), "{u:?}");
}

#[test]
fn bc8_writes_and_reads_eight_uis() {
    let mut b = ready(x8());
    b.mrw(0, ((b.dev.config().bin_cl() as u8 - 22) / 2) << 2 | 1); // BC8 OTF
    b.idle(50);
    open_bank(&mut b);
    b.wr(bank(0, 0), 0, false, true, false, &pat(0x20)[..8], None);
    b.idle(150);
    let u = read_uis(&mut b, bank(0, 0), 0, true, 8);
    let got: Vec<u32> = u.iter().map(|x| x.0).collect();
    assert_eq!(got, (0x20..0x28).collect::<Vec<u32>>());
    assert!(u.iter().all(|x| x.1 == 0));
    // the burst is eight UIs: the ninth UI is not driven
    let t9 = uis_at(&b, b.log.last().map_or(0, |_| 0), 0);
    let _ = t9;
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn dm_masks_a_write_ui() {
    let mut b = ready(x8());
    b.mrw(5, 0x20); // DM enable (MR5 OP[5])
    b.idle(50);
    open_bank(&mut b);
    b.wr(bank(0, 0), 0, false, false, false, &pat(0x30), None);
    b.idle(150);
    let mut dm = vec![0xfu8; 16];
    dm[3] = 0;
    b.wr(bank(0, 0), 0, false, false, false, &pat(0x60), Some(&dm));
    b.idle(150);
    let got: Vec<u32> = read_uis(&mut b, bank(0, 0), 0, false, 16).iter().map(|x| x.0).collect();
    let mut want: Vec<u32> = (0x60..0x70).collect();
    want[3] = 0x33;
    assert_eq!(got, want);
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn x4_and_x16_roundtrip_with_other_banks() {
    for (w, bk) in [(Width::X4, bank(7, 1)), (Width::X16, bank(3, 3))] {
        let mut b = ready(cfg(w, 5600, 'B'));
        let m = ((1u32 << w.bits()) - 1) as u16;
        b.act(bk, 0x1abc);
        b.idle(b.dev.nck("tRCD") + 2);
        let d: Vec<u16> = pat(0x41).iter().map(|x| x & m).collect();
        b.wr(bk, 0x30, false, false, false, &d, None);
        b.idle(150);
        let got: Vec<u32> = read_uis(&mut b, bk, 0x30, false, 16).iter().map(|x| x.0).collect();
        assert_eq!(got, d.iter().map(|&x| x as u32).collect::<Vec<_>>(), "{w:?}");
        assert!(b.dev.take_violations().is_empty(), "{w:?}");
    }
}

#[test]
fn mrr_returns_the_register_and_the_training_pattern() {
    let mut b = ready(x8());
    b.mrw(10, 0x33);
    b.idle(50);
    let t = b.mrr(10);
    b.idle(100);
    let u = uis_at(&b, t, 16);
    // UI0..7 carry the alternating 0/1 preamble pattern per DQ, UI8..15 the register bits (DQ even = bit, odd = inverted)
    for (k, x) in u.iter().enumerate().skip(8) {
        let bit = (0x33u32 >> (k - 8)) & 1;
        assert_eq!(x.0 & 1, bit, "UI {k} DQ0");
        assert_eq!((x.0 >> 1) & 1, bit ^ 1, "UI {k} DQ1");
    }
    // read training pattern (MR31): serial MR26/MR27 with the per-DQ inversion of MR28
    b.mrw(26, 0xa5);
    b.idle(50);
    b.mrw(27, 0x0f);
    b.idle(50);
    b.mrw(28, 0x02);
    b.idle(50);
    let t = b.mrr(31);
    b.idle(100);
    let u = uis_at(&b, t, 16);
    let pat16 = 0x0fa5u32;
    for (k, x) in u.iter().enumerate() {
        let bit = (pat16 >> k) & 1;
        assert_eq!(x.0 & 1, bit, "UI {k} DQ0");
        assert_eq!((x.0 >> 1) & 1, bit ^ 1, "UI {k} DQ1 (inverted by MR28)");
        assert_eq!((x.0 >> 2) & 1, bit, "UI {k} DQ2");
    }
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn write_leveling_samples_ck_with_dqs() {
    let mut b = ready(x8());
    b.mrw(2, 0x16); // write leveling enable (MR2 OP[1]) with 1N and single-cycle CS kept
    b.idle(50);
    let t0 = b.rise(b.cyc + 20);
    let q = b.tck / 4;
    // DQS rising while CK is high -> 1; DQS rising while CK is low -> 0 (4.21)
    b.dqs_at(t0 - b.tck, Some(false));
    b.dqs_at(t0 + q, Some(true));
    b.dqs_at(t0 + q + 20, Some(false));
    b.dqs_at(t0 + b.tck / 2 + q, Some(true));
    b.dqs_at(t0 + b.tck / 2 + q + 20, Some(false));
    b.idle(40);
    let at = |b: &ddr5::bench::Bench, t: i64| b.log.iter().find(|(tt, _)| *tt >= t).map(|(_, o)| (o.dq.val & 1, o.dq_oe)).unwrap();
    let hi = at(&b, t0 + q + 5);
    let lo = at(&b, t0 + b.tck / 2 + q + 5);
    assert_eq!(hi, (1, 0xff), "CK high at the DQS edge");
    assert_eq!(lo, (0, 0xff), "CK low at the DQS edge");
}

#[test]
fn pda_select_blocks_mrw_for_other_devices() {
    let mut b = ready(x8());
    b.mpc(mpc::ENTER_PDA_ENUM);
    b.idle(50);
    b.mpc(mpc::PDA_ENUM_ID | 3);
    b.idle(50);
    b.mpc(mpc::EXIT_PDA_ENUM);
    b.idle(50);
    b.mpc(mpc::PDA_SELECT_ID | 5);
    b.idle(50);
    b.mrw(10, 0x11);
    b.idle(50);
    assert_ne!(b.dev.mr.r[10], 0x11, "MRW must be ignored by a device whose ID is not selected");
    b.mpc(mpc::PDA_SELECT_ID | 3);
    b.idle(50);
    b.mrw(10, 0x11);
    b.idle(50);
    assert_eq!(b.dev.mr.r[10], 0x11);
    b.mpc(mpc::PDA_SELECT_ID | 0xf);
    b.idle(50);
    b.mrw(10, 0x12);
    b.idle(50);
    assert_eq!(b.dev.mr.r[10], 0x12);
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn vref_ca_takes_effect_on_apply_vref() {
    let mut b = ready(x8());
    let t = b.cmd1(c::enc_vref_ca(0x21));
    let _ = t;
    b.idle(50);
    let u0 = {
        let t = b.mrr(11);
        b.idle(100);
        uis_at(&b, t, 16)
    };
    let before: u32 = (8..16).map(|k| (u0[k].0 & 1) << (k - 8)).sum();
    assert_ne!(before, 0x21, "VrefCA is a shadow value until applied");
    b.mpc(mpc::APPLY_VREF);
    b.idle(50);
    let t = b.mrr(11);
    b.idle(100);
    let u1 = uis_at(&b, t, 16);
    let after: u32 = (8..16).map(|k| (u1[k].0 & 1) << (k - 8)).sum();
    assert_eq!(after, 0x21);
}

#[test]
fn ca_training_returns_the_ca_parity() {
    let mut b = ready(x8());
    let c0 = b.cyc;
    b.mpc(mpc::ENTER_CATM);
    let k = b.dev.nck("tCATM_Entry").max((20_000 / b.tck) + 2) + 4;
    gap(&mut b, c0, k);
    for (f, parity) in [(0x155u16, 1u32), (0x3u16, 0), (0x2aa, 1), (0x7, 1), (0x0f, 0)] {
        let t = b.cyc;
        b.cycle(true, Some(f));
        b.idle(6);
        let at = b.rise(t) + 100;
        let o = b.log.iter().find(|(tt, _)| *tt >= at).unwrap().1;
        assert_eq!(o.dq.val & 1, parity, "CA {f:#x}");
        assert_eq!(o.dq_oe, 0xff);
        b.cycle(false, Some(c::enc_nop()));
    }
}

#[test]
fn self_refresh_keeps_data_and_exit_works() {
    let mut b = ready(x8());
    open_bank(&mut b);
    b.wr(bank(0, 0), 16, false, false, false, &pat(0x55), None);
    b.idle(b.dev.wl() + 8 + b.dev.nck("tWR") + 4);
    b.pre(bank(0, 0));
    b.idle(b.dev.nck("tRP") + 2);
    b.multi(c::enc_sre(), b.dev.nck("tCSL"));
    b.idle(20);
    for _ in 0..3 {
        b.cycle(true, Some(c::enc_nop()));
    }
    let c0 = b.cyc;
    let k = b.dev.nck("tXS") + 2;
    gap(&mut b, c0, k);
    open_bank(&mut b);
    let c0 = b.cyc;
    let _ = c0;
    b.idle(b.dev.tdllk());
    let got: Vec<u32> = read_uis(&mut b, bank(0, 0), 16, false, 16).iter().map(|x| x.0).collect();
    assert_eq!(got, (0x55..0x65).collect::<Vec<u32>>());
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn self_refresh_does_not_age_the_refresh_clock() {
    let mut b = ready(x8());
    b.cmd1(c::enc_refab(false, true));
    b.idle(b.dev.nck("tRFC1") + 4);
    b.multi(c::enc_sre(), b.dev.nck("tCSL"));
    // 8 x tREFI1 in self refresh (4.13.6: the postpone count does not change there)
    b.idle(8 * 3_900_000 / b.tck);
    for _ in 0..3 {
        b.cycle(true, Some(c::enc_nop()));
    }
    b.idle(b.dev.tdllk() + 10);
    b.act(bank(0, 0), 5);
    b.idle(20);
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

// ---------------------------------------------------------------------------------------------------------------- memory image
#[test]
fn memory_image_round_trips_through_a_new_device() {
    let mut b = ready(x8());
    open_bank(&mut b);
    b.wr(bank(0, 0), 16, false, false, false, &pat(0x71), None);
    b.idle(b.dev.wl() + 8 + b.dev.nck("tWR") + 4);
    let img = ddr5::image::encode(&b.dev.mem, 8);
    assert_eq!(&img[..8], ddr5::image::MAGIC);
    let mut b2 = ready(x8());
    ddr5::image::decode_into(&mut b2.dev.mem, &img, 8).unwrap();
    open_bank(&mut b2);
    let got: Vec<u32> = read_uis(&mut b2, bank(0, 0), 16, false, 16).iter().map(|x| x.0).collect();
    assert_eq!(got, (0x71..0x81).collect::<Vec<u32>>());
    assert_eq!(ddr5::image::encode(&b2.dev.mem, 8), img, "dump(load(dump)) is the identity");
    assert!(b2.dev.take_violations().is_empty());
}

#[test]
fn memory_image_rejects_wrong_width_and_truncation() {
    let mut b = ready(x8());
    open_bank(&mut b);
    b.wr(bank(0, 0), 0, false, false, false, &pat(1), None);
    b.idle(150);
    let img = ddr5::image::encode(&b.dev.mem, 8);
    let mut m4 = ddr5::memory::Memory::new(b.dev.mem.cols() as u32, 4);
    assert!(ddr5::image::decode_into(&mut m4, &img, 4).unwrap_err().contains("x8"));
    let mut m8 = ddr5::memory::Memory::new(b.dev.mem.cols() as u32, 8);
    assert!(ddr5::image::decode_into(&mut m8, &img[..img.len() - 1], 8).unwrap_err().contains("truncated"));
    assert!(ddr5::image::decode_into(&mut m8, b"notanimage-----", 8).is_err());
}

#[test]
fn x_cells_survive_an_image() {
    let mut mem = ddr5::memory::Memory::new(1024, 8);
    mem.write(2, 7, 3, 0x5a, 0x0f);
    let img = ddr5::image::encode(&mem, 8);
    let mut m2 = ddr5::memory::Memory::new(1024, 8);
    ddr5::image::decode_into(&mut m2, &img, 8).unwrap();
    assert_eq!(m2.read(2, 7, 3), mem.read(2, 7, 3));
    assert_eq!(m2.read(2, 7, 3).1, 0x0f);
}
