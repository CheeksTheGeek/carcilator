// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The generator: random part descriptions build clean images that decode back to what was asked; invalid descriptions are errors.

use periph::Rng;
use spd::part::{AnnexPart, Dev, GenError, Jep, Part, Rails, Speed, Timing, Ts, Vr};
use spd::{ModuleKind, check};

fn pick<T: Copy>(rng: &mut Rng, v: &[T]) -> T {
    v[rng.below(v.len() as u64) as usize]
}

fn jep(rng: &mut Rng) -> Jep {
    Jep { continuation: rng.below(16) as u8, code: 1 + rng.below(255) as u8 }
}

fn random_part(rng: &mut Rng) -> Part {
    let base = match rng.below(3) {
        0 => Part::camm2_16gb(),
        1 => Part::socamm2_16gb(),
        _ => Part::solder_down_8gb(),
    };
    let mut p = base;
    p.lpddr5x = rng.below(2) == 0;
    p.density_gbit = pick(rng, &[1, 2, 3, 4, 6, 8, 12, 16, 24, 32]);
    p.bank_groups = pick(rng, &[0, 2, 4]);
    p.banks = pick(rng, &[4, 8, 16]);
    p.row_bits = 12 + rng.below(7) as u8;
    p.bank_col = rng.below(2) as u8;
    p.die_width = pick(rng, &[4, 8, 16, 32]);
    p.byte_mode = rng.below(2) == 0;
    p.ranks = 1 + rng.below(4) as u8;
    p.ppr = rng.below(2) == 0;
    p.soft_ppr = rng.below(2) == 0;
    p.bus_ext = pick(rng, &[0, 4, 8]);
    p.rank_mix_asym = rng.below(2) == 0;
    p.dies = pick(rng, &[1, 2, 3, 4, 5, 6, 8, 16]);
    p.pkg_dq_div = pick(rng, &[1, 2, 4, 8, 16]);
    p.loading = if p.dies == 1 { None } else if rng.below(2) == 0 { Some([pick(rng, &[1, 2, 4]), pick(rng, &[1, 2, 4, 8]), pick(rng, &[1, 2, 4, 8])]) } else { None };
    if !matches!(p.annex, AnnexPart::SolderDown) {
        // CAMM2 / SOCAMM2 geometry is fixed by the spec
        p.subchannels = 8;
        p.subch_width = 16;
        p.primary_width = 16;
    } else {
        p.subchannels = pick(rng, &[1, 2, 4, 8]);
        p.subch_width = pick(rng, &[16, 32]);
        p.primary_width = p.subch_width;
    }
    p.timing = Timing {
        tck_min_ps: 700 + rng.below(700) as u32,
        taa_ps: 15_000 + rng.below(12_000) as u32,
        trcd_ps: 10_000 + rng.below(12_000) as u32,
        trpab_ps: 10_000 + rng.below(12_000) as u32,
        trppb_ps: 10_000 + rng.below(12_000) as u32,
        trfcab_ps: 60_000 + rng.below(400_000) as u32,
        trfcpb_ps: 60_000 + rng.below(400_000) as u32,
    };
    p.spd = Dev { id: jep(rng), ty: rng.below(2) as u8, rev: 0x10 + rng.below(9) as u8 };
    p.pmic = [None, Some(Dev { id: jep(rng), ty: rng.below(7) as u8, rev: 0x21 }), None];
    p.ts = Some(Ts { id: jep(rng), ts0: rng.below(2) == 0, ts1: true, ty: rng.below(4) as u8, rev: 0x12 });
    p.hash_seq = rng.below(2) as u8;
    p.height_mm = rng.below(5000) as f32 / 100.0;
    p.thick_back_mm = rng.below(2000) as f32 / 100.0;
    p.thick_front_mm = rng.below(2000) as f32 / 100.0;
    p.raw_card = if rng.below(2) == 0 { None } else { Some((rng.below(7) as u8, rng.below(30) as u8)) };
    p.temp_range = rng.below(9) as u8;
    p.heat_spreader = rng.below(2) == 0;
    match &mut p.annex {
        AnnexPart::SolderDown => {
            p.dram_rows = rng.below(4) as u8;
        }
        AnnexPart::Camm2 { ck, vddq_uf } => {
            *ck = [if rng.below(2) == 0 { Some(Dev { id: jep(rng), ty: 0, rev: 0x10 }) } else { None }, Some(Dev { id: jep(rng), ty: 0, rev: 0x99 })];
            *vddq_uf = rng.below(501) as u32;
        }
        AnnexPart::Socamm2 { vr } => {
            for v in vr.iter_mut() {
                *v = if rng.below(2) == 0 {
                    let comb = rng.below(2) == 0;
                    Some(Vr { id: jep(rng), rails: Rails { vddq: rng.below(2) == 0, vdd2: comb, vdd2l: !comb && rng.below(2) == 0, vdd2h: !comb && rng.below(2) == 0, vdd1: rng.below(2) == 0 }, rev: 0x32 })
                } else {
                    None
                };
            }
        }
    }
    p.mfg.module_mfr = jep(rng);
    p.mfg.dram_mfr = jep(rng);
    p.mfg.year = rng.below(100) as u8;
    p.mfg.week = rng.below(100) as u8;
    p.mfg.serial = rng.next_u64() as u32;
    p.mfg.location = rng.byte();
    p.mfg.module_rev = rng.byte();
    p.mfg.dram_step = if rng.below(2) == 0 { None } else { Some(rng.byte()) };
    p.mfg.data = (0..rng.below(86)).map(|_| rng.byte()).collect();
    p
}

#[test]
fn random_parts_build_clean_images_that_decode_back() {
    let mut rng = Rng::new(0xC0FFEE);
    for i in 0..400 {
        let p = random_part(&mut rng);
        let s = p.build().unwrap_or_else(|e| panic!("part {i}: {e}"));
        let f = check(&s.to_bytes()).unwrap();
        assert!(f.is_empty(), "part {i}: {f:?}");
        assert_eq!(s.kind(), p.kind());
        // the timings read back as asked (tRFC rounds up to the next 125 ps)
        let t = &p.timing;
        assert_eq!(s.base.tck_min_ps(), t.tck_min_ps as i32);
        assert_eq!(s.base.taa_ps(), t.taa_ps as i32);
        assert_eq!(s.base.trcd_ps(), t.trcd_ps as i32);
        assert_eq!(s.base.trpab_ps(), t.trpab_ps as i32);
        assert_eq!(s.base.trppb_ps(), t.trppb_ps as i32);
        assert!(s.base.trfcab_ps() >= i64::from(t.trfcab_ps) && s.base.trfcab_ps() < i64::from(t.trfcab_ps) + 125);
        assert!(s.base.trfcpb_ps() >= i64::from(t.trfcpb_ps) && s.base.trfcpb_ps() < i64::from(t.trfcpb_ps) + 125);
        assert_eq!(s.base.density_gbit(), Some(p.density_gbit));
        assert_eq!(s.base.tck_max_ps(), 255 * 125 + 127);
        assert_eq!(s.base.key_dram, if p.lpddr5x { 0x15 } else { 0x13 });
        assert_eq!(s.common.subchannel_count(), Some(u32::from(p.subchannels)));
        assert_eq!(s.common.bus_width_bits(), Some(u32::from(p.primary_width)));
        assert_eq!(s.base.nonmono == 1, p.dies != 1);
        assert_eq!(s.base.loading_idx == 1, p.loading.is_some());
        assert_eq!(s.tail.mod_serial, p.mfg.serial.to_be_bytes());
        assert_eq!(s.tail.dram_step, p.mfg.dram_step.unwrap_or(0xFF));
        assert_eq!(&s.tail.mod_data[..p.mfg.data.len()], &p.mfg.data[..]);
        assert_eq!(s.stored_crc(), s.computed_crc());
    }
}

#[test]
fn invalid_parts_are_errors() {
    let ok = Part::camm2_16gb();
    type Edit = Box<dyn Fn(&mut Part)>;
    let bad: Vec<(&str, Edit)> = vec![
        ("density", Box::new(|p| p.density_gbit = 5)),
        ("bank groups", Box::new(|p| p.bank_groups = 3)),
        ("banks", Box::new(|p| p.banks = 12)),
        ("rows low", Box::new(|p| p.row_bits = 11)),
        ("rows high", Box::new(|p| p.row_bits = 19)),
        ("bank_col", Box::new(|p| p.bank_col = 2)),
        ("dies", Box::new(|p| p.dies = 7)),
        ("dq div", Box::new(|p| p.pkg_dq_div = 3)),
        ("loading on a monolithic device", Box::new(|p| p.loading = Some([1, 1, 1]))),
        ("loading value", Box::new(|p| {
            p.dies = 2;
            p.loading = Some([3, 1, 1]);
        })),
        ("die width", Box::new(|p| p.die_width = 12)),
        ("ranks 0", Box::new(|p| p.ranks = 0)),
        ("ranks 5", Box::new(|p| p.ranks = 5)),
        ("sub-channel width", Box::new(|p| p.subch_width = 8)),
        ("sub-channels", Box::new(|p| p.subchannels = 3)),
        ("primary width", Box::new(|p| p.primary_width = 12)),
        ("bus extension", Box::new(|p| p.bus_ext = 2)),
        ("raw card revision", Box::new(|p| p.raw_card = Some((7, 0)))),
        ("raw card design", Box::new(|p| p.raw_card = Some((0, 30)))),
        ("part number long", Box::new(|p| p.mfg.part_number = "X".repeat(31))),
        ("part number non-ascii", Box::new(|p| p.mfg.part_number = "\u{e9}".into())),
        ("manufacturer data", Box::new(|p| p.mfg.data = vec![0; 86])),
        ("capacitance", Box::new(|p| p.annex = AnnexPart::Camm2 { ck: [None, None], vddq_uf: 501 })),
        ("tCK zero", Box::new(|p| p.timing.tck_min_ps = 0)),
        ("tAA too big", Box::new(|p| p.timing.taa_ps = 31_876)),
        ("tRFC too big", Box::new(|p| p.timing.trfcab_ps = 65535 * 125 + 1)),
    ];
    assert!(ok.build().is_ok());
    for (n, f) in bad {
        let mut p = ok.clone();
        f(&mut p);
        let r = p.build();
        assert!(r.is_err(), "{n}: should be an error");
        let e: GenError = r.unwrap_err();
        assert!(!e.to_string().is_empty(), "{n}");
    }
}

#[test]
fn every_preset_builds_clean_in_every_module_kind() {
    for speed in [Speed::Lpddr5_6400, Speed::Lpddr5x7500, Speed::Lpddr5x8533, Speed::Lpddr5x9600] {
        for d in [8, 12, 16, 24, 32] {
            for bm in [false, true] {
                for mut p in [Part::camm2_16gb(), Part::socamm2_16gb(), Part::solder_down_8gb()] {
                    p.density_gbit = d;
                    p.lpddr5x = speed.lpddr5x();
                    p.byte_mode = bm;
                    p.timing = Timing::preset(speed, d, bm).unwrap();
                    let s = p.build().unwrap();
                    assert!(check(&s.to_bytes()).unwrap().is_empty(), "{speed:?} {d} Gb");
                    assert_eq!(s.base.tck_min_ps(), speed.tck_ps() as i32);
                }
            }
        }
    }
}

#[test]
fn reference_images_cover_every_annex() {
    for k in ModuleKind::DEFINED {
        let s = spd::part::reference(k);
        assert_eq!(s.kind(), k);
        assert!(check(&s.to_bytes()).unwrap().is_empty());
    }
    let o = spd::part::reference(ModuleKind::Other(5));
    assert_eq!(o.kind(), ModuleKind::Other(5));
}

#[test]
fn hybrid_modules_keep_their_annex() {
    // Annex A.1: 0xHB, any hybrid architecture with the solder-down annex
    let mut b = Part::solder_down_8gb().build().unwrap().to_bytes();
    b[3] = 0x9B;
    let mut s = spd::Spd::from_bytes(&b).unwrap();
    s.seal();
    assert_eq!(s.kind(), ModuleKind::SolderDown);
    assert!(check(&s.to_bytes()).unwrap().is_empty());
}
