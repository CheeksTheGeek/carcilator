// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The image rules: a clean twin and an exact negative per rule and module kind, every reserved bit, the boundary of every threshold, and
//! the per-parameter variants of the rules that cover several fields.

use periph::Rng;
use spd::image::Annex;
use spd::layout::{FIELDS, Kind, ModuleKind};
use spd::part::reference;
use spd::rules::{Rule, check, check_spd, negative, reserved_rule, rules_of};
use spd::{IMAGE_LEN, Spd};

const ALL: [ModuleKind; 3] = ModuleKind::DEFINED;

/// The rules an edited reference image breaks (the CRC is recomputed first).
fn broken(kind: ModuleKind, f: impl Fn(&mut Spd)) -> Vec<Rule> {
    let mut s = reference(kind);
    f(&mut s);
    s.seal();
    rules_of(&check_spd(&s))
}

fn clean(kind: ModuleKind, f: impl Fn(&mut Spd)) {
    assert_eq!(broken(kind, f), vec![], "{kind:?}: expected a clean image");
}

fn only(kind: ModuleKind, rule: Rule, f: impl Fn(&mut Spd)) {
    assert_eq!(broken(kind, f), vec![rule], "{kind:?}: expected exactly {rule:?}");
}

#[test]
fn the_reference_images_are_clean() {
    for k in ALL {
        let f = check(&reference(k).to_bytes()).unwrap();
        assert!(f.is_empty(), "{k:?}: {f:?}");
    }
    // another key byte 3: only the missing-annex rule
    let f = rules_of(&check(&reference(ModuleKind::Other(1)).to_bytes()).unwrap());
    assert_eq!(f, vec![Rule::ModuleTypeHasAnnex]);
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &rule in Rule::ALL {
        assert!(!rule.neg_kinds().is_empty(), "{rule:?} has no negative kind");
        for &kind in rule.neg_kinds() {
            let ok = check(&reference(kind).to_bytes()).unwrap();
            assert!(ok.is_empty(), "{rule:?}/{kind:?}: the clean twin must not violate anything, got {ok:?}");
            let bad = negative(rule, kind).unwrap_or_else(|| panic!("{rule:?}/{kind:?}: no negative"));
            let f = check(&bad).unwrap();
            assert!(!f.is_empty(), "{rule:?}/{kind:?}: the negative was not caught");
            assert_eq!(rules_of(&f), vec![rule], "{rule:?}/{kind:?}: the negative must break only its own rule, got {f:?}");
            assert!(f.iter().all(|x| usize::from(x.offset) < IMAGE_LEN));
        }
        // a kind that is not listed has no negative
        for kind in ALL.iter().filter(|k| !rule.neg_kinds().contains(k)) {
            assert!(negative(rule, *kind).is_none());
        }
    }
}

#[test]
fn rule_ids_are_stable_and_unique() {
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n);
    assert!(ids.iter().all(|i| i.starts_with("SPD-")));
    assert_eq!(Rule::Crc.id(), "SPD-S5");
    assert_eq!(Rule::DensityCode.id(), "SPD-D1");
}

#[test]
fn every_reserved_bit_is_judged_by_its_rule() {
    // flipping any bit of any reserved row, on every module kind that has the row, breaks exactly the rule that owns the row
    let mut n = 0;
    for kind in ALL {
        let base = reference(kind).to_bytes();
        for f in FIELDS.iter().filter(|f| f.kind == Kind::R && kind.has(f.applies)) {
            for i in usize::from(f.first)..=usize::from(f.last) {
                for bit in f.lo..=f.hi {
                    let mut b = base;
                    b[i] ^= 1 << bit;
                    let mut s = Spd::from_bytes(&b).unwrap();
                    s.seal();
                    let got = rules_of(&check_spd(&s));
                    assert_eq!(got, vec![reserved_rule(f)], "{kind:?}: {} byte {i} bit {bit}", f.id);
                    n += 1;
                }
            }
        }
    }
    assert!(n > 3000, "{n} reserved bits tried");
}

#[test]
fn free_fields_are_never_judged() {
    let mut rng = Rng::new(77);
    for kind in ALL {
        for f in FIELDS.iter().filter(|f| f.kind == Kind::F && kind.has(f.applies)) {
            let mut s = reference(kind);
            let mut b = s.to_bytes();
            for x in &mut b[usize::from(f.first)..=usize::from(f.last)] {
                *x = rng.byte();
            }
            s = Spd::from_bytes(&b).unwrap();
            s.seal();
            // the free bytes of blocks 0~509 are in the CRC span: sealed, so clean (module data and user area are free)
            assert_eq!(rules_of(&check_spd(&s)), vec![], "{kind:?}: {}", f.id);
        }
    }
}

#[test]
fn the_crc_covers_bytes_0_to_509_only() {
    for kind in ALL {
        let base = reference(kind).to_bytes();
        for i in (0..IMAGE_LEN).step_by(7).chain([0, 509, 510, 511, 512, 1023]) {
            let mut b = base;
            b[i] ^= 0x01;
            let crc_fired = check(&b).unwrap().iter().any(|f| f.rule == Rule::Crc);
            assert_eq!(crc_fired, i < 512 || i == 510 || i == 511, "{kind:?} byte {i}");
            if i >= 512 {
                assert!(!crc_fired);
            }
        }
    }
}

#[test]
fn nothing_panics_on_random_bytes() {
    let mut rng = Rng::new(3);
    for _ in 0..500 {
        let mut b = [0u8; IMAGE_LEN];
        b.iter_mut().for_each(|x| *x = rng.byte());
        if rng.below(2) == 0 {
            b[3] = (b[3] & 0xF0) | [0xB, 0x8, 0x9][rng.below(3) as usize];
        }
        let f = check(&b).unwrap();
        assert!(f.iter().all(|x| usize::from(x.offset) < IMAGE_LEN));
        assert!(f.iter().any(|x| x.rule == Rule::Crc) || b[510..] == spd::crc::image_crc(&b).to_le_bytes());
    }
}

// ------------------------------------------------------------------------------------------------ thresholds: one value clean, the next breaks

#[test]
fn code_range_boundaries() {
    for k in ALL {
        // byte 0 size code: 011 and 100 hold the map; 010 is a defined size that is too small; 101 is reserved
        clean(k, |s| s.base.size_code = 3);
        clean(k, |s| s.base.size_code = 4);
        only(k, Rule::SizeHoldsMap, |s| s.base.size_code = 2);
        only(k, Rule::SizeHoldsMap, |s| s.base.size_code = 1);
        only(k, Rule::SizeCodeDefined, |s| s.base.size_code = 0);
        only(k, Rule::SizeCodeDefined, |s| s.base.size_code = 5);
        // byte 1 encoding level: 0 and 1 known, 2 not
        clean(k, |s| {
            s.base.rev_enc = 0;
            s.base.rev_add = 9;
        });
        clean(k, |s| {
            s.base.rev_enc = 1;
            s.base.rev_add = 15;
        });
        only(k, Rule::RevEncodingKnown, |s| s.base.rev_enc = 2);
        only(k, Rule::RevEncodingKnown, |s| s.base.rev_enc = 0xE);
        // byte 2
        for v in 0..=255u8 {
            let ok = matches!(v, 0x13 | 0x15);
            let r = broken(k, |s| s.base.key_dram = v);
            assert_eq!(r.is_empty(), ok, "key byte 2 = {v:#04x}");
        }
        // byte 4 density: 0010..1011 valid
        for v in 0..16u8 {
            let r = broken(k, |s| s.base.density = v);
            assert_eq!(r.is_empty(), (2..=11).contains(&v), "density {v}");
        }
        for v in 0..4u8 {
            assert_eq!(broken(k, |s| s.base.bank_groups = v).is_empty(), v != 3);
            assert_eq!(broken(k, |s| s.base.bank_addr = v).is_empty(), v != 3);
        }
        for v in 0..8u8 {
            assert_eq!(broken(k, |s| s.base.rows = v).is_empty(), v <= 6, "rows {v}");
            assert_eq!(broken(k, |s| s.base.bank_col = v).is_empty(), v <= 1, "bank_col {v}");
            assert_eq!(broken(k, |s| s.base.dq_ratio = v).is_empty(), matches!(v, 0 | 1 | 2 | 4 | 6), "dq_ratio {v}");
            assert_eq!(broken(k, |s| s.base.die_width = v).is_empty(), v <= 3, "die width {v}");
            if k == ModuleKind::SolderDown {
                assert_eq!(broken(k, |s| s.common.bus_width = v).is_empty(), v == 1, "bus width {v} (byte 13 is 16 bits)");
            }
        }
        for v in 0..4u8 {
            assert_eq!(broken(k, |s| s.base.ppr = v).is_empty(), v <= 1, "ppr {v}");
        }
        for v in 0..8u8 {
            // keep byte 12 and byte 234 equal when valid so only the code rule can fire
            let r = broken(k, |s| {
                s.base.pkg_ranks = v;
                s.common.mod_ranks = v;
            });
            assert_eq!(r.is_empty(), v <= 3, "ranks {v}");
            if v > 3 {
                assert_eq!(r, vec![Rule::PkgRanksCode]);
            }
        }
        for v in 0..8u8 {
            assert_eq!(broken(k, |s| s.common.hash_seq = v).is_empty(), v <= 1, "hash seq {v}");
        }
        for v in 0..16u8 {
            assert_eq!(broken(k, |s| s.common.temp_range = v).is_empty(), v <= 8, "temp range {v}");
        }
        assert!(broken(k, |s| s.common.bus_ext = 2).is_empty());
        only(k, Rule::BusWidthCodes, |s| s.common.bus_ext = 3);
        // annex revision encoding
        clean(k, |s| s.common.annex_enc = 0);
        clean(k, |s| s.common.annex_enc = 1);
        only(k, Rule::AnnexEncodingKnown, |s| s.common.annex_enc = 2);
        // raw card: reserved design 11110, reserved revision 111 except 0xFF
        clean(k, |s| {
            s.common.card_rev = 6;
            s.common.card_ref = 29;
        });
        clean(k, |s| {
            s.common.card_rev = 7;
            s.common.card_ref = 31;
        });
        only(k, Rule::RawCardCode, |s| {
            s.common.card_rev = 7;
            s.common.card_ref = 0;
        });
        only(k, Rule::RawCardCode, |s| {
            s.common.card_rev = 0;
            s.common.card_ref = 30;
        });
        only(k, Rule::RawCardCode, |s| {
            s.common.card_rev = 7;
            s.common.card_ref = 30;
        });
    }
}

#[test]
fn hybrid_coding() {
    for k in ALL {
        clean(k, |s| {
            s.base.hybrid = 1;
            s.base.hybrid_media = 1;
        });
        clean(k, |s| {
            s.base.hybrid = 1;
            s.base.hybrid_media = 2;
        });
        only(k, Rule::HybridCoding, |s| {
            s.base.hybrid = 1;
            s.base.hybrid_media = 3;
        });
        only(k, Rule::HybridCoding, |s| {
            s.base.hybrid = 0;
            s.base.hybrid_media = 1;
        });
        only(k, Rule::HybridCoding, |s| {
            s.base.hybrid = 1;
            s.base.hybrid_media = 0;
        });
    }
}

#[test]
fn module_type_selects_an_annex() {
    for code in 0..16u8 {
        let mut s = reference(ModuleKind::Camm2);
        s.base.module_type = code;
        s.seal();
        let r = rules_of(&check_spd(&s));
        let ok = matches!(code, 8 | 9 | 0xB);
        // CAMM2 bytes under another annex layout: key byte 3 = 9 has no CAMM2 clock driver bytes etc. (checked on the bytes as read)
        if !ok {
            assert_eq!(r, vec![Rule::ModuleTypeHasAnnex], "type {code:#x}");
        } else {
            assert!(!r.contains(&Rule::ModuleTypeHasAnnex), "type {code:#x}");
        }
    }
}

#[test]
fn package_type_rules() {
    for k in ALL {
        // monolithic: one die, loading index 0
        clean(k, |s| {
            s.base.nonmono = 0;
            s.base.dies = 0;
            s.base.loading_idx = 0;
            s.base.load_dq = 0;
            s.base.load_ca = 0;
            s.base.load_cs = 0;
        });
        for dies in 1..8u8 {
            only(k, Rule::MonolithicOneDie, |s| {
                s.base.nonmono = 0;
                s.base.dies = dies;
                s.base.loading_idx = 0;
                s.base.load_dq = 0;
                s.base.load_ca = 0;
                s.base.load_cs = 0;
            });
        }
        // a monolithic device that codes the loading index
        only(k, Rule::MonolithicOneDie, |s| {
            s.base.nonmono = 0;
            s.base.dies = 0;
            s.base.loading_idx = 1;
            s.base.load_dq = 0;
            s.base.load_ca = 0;
            s.base.load_cs = 0;
        });
        // loading matrix 1: dq 0..2, ca 0..3, cs 0..3
        for (dq, ca, cs, ok) in [(2, 3, 3, true), (3, 0, 0, false), (0, 4, 0, false), (0, 0, 4, false), (0, 7, 0, false), (0, 0, 7, false)] {
            let r = broken(k, |s| {
                s.base.nonmono = 1;
                s.base.dies = 1;
                s.base.loading_idx = 1;
                s.base.load_dq = dq;
                s.base.load_ca = ca;
                s.base.load_cs = cs;
            });
            assert_eq!(r.is_empty(), ok, "loading {dq} {ca} {cs}");
        }
        // byte 16 is zero when the index is 0 (each of its three fields)
        for (dq, ca, cs) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
            only(k, Rule::LoadingUnused, |s| {
                s.base.nonmono = 0;
                s.base.dies = 0;
                s.base.loading_idx = 0;
                s.base.load_dq = dq;
                s.base.load_ca = ca;
                s.base.load_cs = cs;
            });
        }
    }
}

#[test]
fn ranks_must_agree() {
    for k in ALL {
        for a in 0..4u8 {
            for b in 0..8u8 {
                let r = broken(k, |s| {
                    s.base.pkg_ranks = a;
                    s.common.mod_ranks = b;
                });
                assert_eq!(r.is_empty(), a == b, "byte 12 {a} byte 234 {b}");
                if a != b {
                    assert_eq!(r, vec![Rule::RanksAgree]);
                }
            }
        }
    }
}

#[test]
fn timing_rules_per_parameter() {
    for k in ALL {
        type Setter = fn(&mut Spd, u8);
        let mtb: [(&str, Setter); 7] = [
            ("tCKAVGmin", |s, v| s.base.tck_min_mtb = v),
            ("tAAmin", |s, v| s.base.taa_mtb = v),
            ("tRCDmin", |s, v| s.base.trcd_mtb = v),
            ("tRPabmin", |s, v| s.base.trpab_mtb = v),
            ("tRPpbmin", |s, v| s.base.trppb_mtb = v),
            ("tRFCabmin", |s, v| {
                s.base.trfcab_lsb = v;
                s.base.trfcab_msb = 0;
            }),
            ("tRFCpbmin", |s, v| {
                s.base.trfcpb_lsb = v;
                s.base.trfcpb_msb = 0;
            }),
        ];
        for (n, set) in mtb {
            only(k, Rule::TimingNonZero, |s| set(s, 0));
            clean(k, |s| set(s, 1));
            clean(k, |s| set(s, 255));
            assert!(!n.is_empty());
        }
        // the 16 bit tRFC: a zero low byte with a non-zero high byte is not zero
        clean(k, |s| {
            s.base.trfcab_lsb = 0;
            s.base.trfcab_msb = 1;
        });
        clean(k, |s| {
            s.base.trfcpb_lsb = 0;
            s.base.trfcpb_msb = 1;
        });
        only(k, Rule::TimingNonZero, |s| {
            s.base.trfcab_lsb = 0;
            s.base.trfcab_msb = 0;
        });
        // tCKAVGmax: 0 is reserved (T2 only), anything but 0xFF / 0x7F is T3
        only(k, Rule::TimingNonZero, |s| s.base.tck_max_mtb = 0);
        only(k, Rule::TckMaxCoding, |s| s.base.tck_max_mtb = 0xFE);
        only(k, Rule::TckMaxCoding, |s| s.base.tck_max_mtb = 1);
        only(k, Rule::TckMaxCoding, |s| s.base.tck_max_ftb = 0x7E);
        only(k, Rule::TckMaxCoding, |s| s.base.tck_max_ftb = 0);
        only(k, Rule::TckMaxCoding, |s| s.base.tck_max_ftb = 0x80);
        // timebases
        clean(k, |s| {
            s.base.mtb = 0;
            s.base.ftb = 0;
        });
        for v in 1..4u8 {
            only(k, Rule::TimebaseCoding, |s| s.base.mtb = v);
            only(k, Rule::TimebaseCoding, |s| s.base.ftb = v);
        }
        // the FTB offsets: -124..=0 is allowed, +1 and -125 are not, for each of the five bytes
        type FSet = fn(&mut Spd, u8);
        let ftb: [(&str, FSet); 5] = [
            ("tCKAVGmin", |s, v| s.base.tck_min_ftb = v),
            ("tAAmin", |s, v| s.base.taa_ftb = v),
            ("tRCDmin", |s, v| s.base.trcd_ftb = v),
            ("tRPabmin", |s, v| s.base.trpab_ftb = v),
            ("tRPpbmin", |s, v| s.base.trppb_ftb = v),
        ];
        for (n, set) in ftb {
            clean(k, |s| set(s, 0));
            clean(k, |s| set(s, (-1i8) as u8));
            clean(k, |s| set(s, (-124i8) as u8));
            only(k, Rule::FtbNotPositive, |s| set(s, 1));
            only(k, Rule::FtbNotPositive, |s| set(s, 127));
            only(k, Rule::FtbWithinMtb, |s| set(s, (-125i8) as u8));
            only(k, Rule::FtbWithinMtb, |s| set(s, (-128i8) as u8));
            assert!(!n.is_empty());
        }
    }
}

#[test]
fn annex_revision_and_hashing() {
    for k in ALL {
        only(k, Rule::AnnexRevUndefined, |s| {
            s.common.annex_enc = 0xF;
            s.common.annex_add = 0xF;
        });
        // 0xF0 / 0x0F are not undefined, only 0xFF is
        only(k, Rule::AnnexEncodingKnown, |s| {
            s.common.annex_enc = 0xF;
            s.common.annex_add = 0;
        });
        clean(k, |s| {
            s.common.annex_enc = 0;
            s.common.annex_add = 0xF;
        });
        only(k, Rule::RevUndefined, |s| {
            s.base.rev_enc = 0xF;
            s.base.rev_add = 0xF;
        });
        only(k, Rule::RevEncodingKnown, |s| {
            s.base.rev_enc = 0xF;
            s.base.rev_add = 0;
        });
    }
}

#[test]
fn device_rules() {
    for k in ALL {
        // type code limits per device class
        for v in 0..16u8 {
            assert_eq!(broken(k, |s| s.common.spd_type = v).is_empty(), v <= 1, "SPD type {v}");
            let r = broken(k, |s| {
                s.common.pmic0_inst = 1;
                s.common.pmic0_mfr0 = 0x80;
                s.common.pmic0_mfr1 = 0xAD;
                s.common.pmic0_type = v;
            });
            assert_eq!(r.is_empty(), v <= 6, "PMIC type {v}");
            let r = broken(k, |s| {
                s.common.ts0 = 1;
                s.common.ts_mfr0 = 0x80;
                s.common.ts_mfr1 = 0xAD;
                s.common.ts_type = v;
            });
            assert_eq!(r.is_empty(), v <= 3, "TS type {v}");
        }
        // an uninstalled device with any data
        only(k, Rule::NotInstalledZero, |s| s.common.pmic1_mfr0 = 0x80);
        only(k, Rule::NotInstalledZero, |s| s.common.pmic1_mfr1 = 0x01);
        only(k, Rule::NotInstalledZero, |s| s.common.pmic1_type = 1);
        only(k, Rule::NotInstalledZero, |s| s.common.pmic1_rev = 1);
        only(k, Rule::NotInstalledZero, |s| s.common.pmic2_rev = 1);
        only(k, Rule::NotInstalledZero, |s| s.common.pmic2_type = 1);
        only(k, Rule::NotInstalledZero, |s| {
            s.common.spd_inst = 0;
        });
        // an installed device needs an ID with odd parity, a non-zero second byte and a BCD revision
        let install_pmic1 = |s: &mut Spd, m0: u8, m1: u8, rev: u8| {
            s.common.pmic1_inst = 1;
            s.common.pmic1_mfr0 = m0;
            s.common.pmic1_mfr1 = m1;
            s.common.pmic1_rev = rev;
        };
        clean(k, |s| install_pmic1(s, 0x80, 0xAD, 0x99));
        clean(k, |s| install_pmic1(s, 0x04, 0xA8, 0x00));
        only(k, Rule::MfrIdParity, |s| install_pmic1(s, 0x00, 0xAD, 0x10));
        only(k, Rule::MfrIdParity, |s| install_pmic1(s, 0x03, 0xAD, 0x10));
        only(k, Rule::MfrIdLastByte, |s| install_pmic1(s, 0x80, 0x00, 0x10));
        only(k, Rule::DeviceRevBcd, |s| install_pmic1(s, 0x80, 0xAD, 0x1A));
        only(k, Rule::DeviceRevBcd, |s| install_pmic1(s, 0x80, 0xAD, 0xA1));
        only(k, Rule::DeviceRevBcd, |s| install_pmic1(s, 0x80, 0xAD, 0xFF));
        // the module and DRAM ID bytes
        only(k, Rule::MfrIdParity, |s| s.tail.mod_mfr0 = 0x00);
        only(k, Rule::MfrIdParity, |s| s.tail.dram_mfr0 = 0x81);
        only(k, Rule::MfrIdLastByte, |s| s.tail.dram_mfr1 = 0);
        only(k, Rule::MfrIdLastByte, |s| s.tail.mod_mfr1 = 0);
        // thermal sensor: either sensor installs the entry
        if k == ModuleKind::Camm2 {
            // the CAMM2 reference has sensor 0 installed: removing it leaves its ID bytes behind
            only(k, Rule::NotInstalledZero, |s| {
                s.common.ts0 = 0;
                s.common.ts1 = 0;
            });
            clean(k, |s| {
                s.common.ts0 = 0;
                s.common.ts1 = 1;
            });
        }
    }
}

#[test]
fn camm2_rules() {
    let k = ModuleKind::Camm2;
    let cap = |v: u8| move |s: &mut Spd| {
        if let Annex::Camm2(a) = &mut s.annex {
            a.vddq_cap = v;
        }
    };
    for v in 0..32u8 {
        assert_eq!(broken(k, cap(v)).is_empty(), v <= 19, "capacitance {v}");
    }
    // clock drivers: type 0000 only; an uninstalled one has no data
    let ck = |f: fn(&mut spd::image::Camm2Annex)| move |s: &mut Spd| {
        if let Annex::Camm2(a) = &mut s.annex {
            f(a)
        }
    };
    only(k, Rule::DeviceTypeCode, ck(|a| a.ck0_type = 1));
    only(k, Rule::DeviceTypeCode, ck(|a| a.ck1_type = 1));
    only(k, Rule::NotInstalledZero, ck(|a| a.ck1_inst = 0));
    only(k, Rule::NotInstalledZero, ck(|a| a.ck0_inst = 0));
    only(k, Rule::MfrIdParity, ck(|a| a.ck1_mfr0 = 0x00));
    only(k, Rule::MfrIdLastByte, ck(|a| a.ck0_mfr1 = 0x00));
    only(k, Rule::DeviceRevBcd, ck(|a| a.ck1_rev = 0x0B));
    // eight 16-bit sub-channels
    for sub in 0..4u8 {
        let r = broken(k, |s| s.common.subchannels = sub);
        assert_eq!(r.is_empty(), sub == 3, "sub-channels {sub}");
    }
    only(k, Rule::CammSubchannels, |s| s.common.bus_width = 2);
    only(k, Rule::CammSubchannels, |s| s.base.subch_width = 2);
    only(k, Rule::DramRowsOnCamm, |s| s.common.dram_rows = 0);
    only(k, Rule::DramRowsOnCamm, |s| s.common.dram_rows = 3);
}

#[test]
fn socamm2_rules() {
    let k = ModuleKind::Socamm2;
    let vr = |f: fn(&mut spd::image::Socamm2Annex)| move |s: &mut Spd| {
        if let Annex::Socamm2(a) = &mut s.annex {
            f(a)
        }
    };
    // combined VDD2 with separate rails set, per regulator
    only(k, Rule::VrRailCoding, vr(|a| a.vr0_vdd2l = 1));
    only(k, Rule::VrRailCoding, vr(|a| a.vr0_vdd2h = 1));
    only(k, Rule::VrRailCoding, vr(|a| {
        a.vr2_inst = 1;
        a.vr2_mfr0 = 0x80;
        a.vr2_mfr1 = 1;
        a.vr2_vdd2 = 1;
        a.vr2_vdd2h = 1;
    }));
    only(k, Rule::VrRailCoding, vr(|a| {
        a.vr3_inst = 1;
        a.vr3_mfr0 = 0x80;
        a.vr3_mfr1 = 1;
        a.vr3_vdd2 = 1;
        a.vr3_vdd2l = 1;
    }));
    only(k, Rule::VrRailCoding, vr(|a| {
        a.vr1_vdd2 = 1;
    }));
    // separate rails without the combined bit are fine, and so is an installed regulator with every rail set
    clean(k, vr(|a| {
        a.vr2_inst = 1;
        a.vr2_mfr0 = 0x80;
        a.vr2_mfr1 = 1;
        a.vr2_vdd2l = 1;
        a.vr2_vdd2h = 1;
    }));
    only(k, Rule::NotInstalledZero, vr(|a| a.vr3_vdd1 = 1));
    only(k, Rule::NotInstalledZero, vr(|a| a.vr2_rev = 0x10));
    only(k, Rule::NotInstalledZero, vr(|a| a.vr3_mfr0 = 0x80));
    only(k, Rule::NotInstalledZero, vr(|a| a.vr3_mfr1 = 0x01));
    only(k, Rule::MfrIdParity, vr(|a| a.vr1_mfr0 = 0x03));
    only(k, Rule::MfrIdLastByte, vr(|a| a.vr0_mfr1 = 0));
    only(k, Rule::DeviceRevBcd, vr(|a| a.vr1_rev = 0x1F));
}

#[test]
fn solder_down_width_rules() {
    let k = ModuleKind::SolderDown;
    for (w13, w235, ok) in [(1, 1, true), (2, 2, true), (1, 2, false), (2, 1, false), (1, 0, false), (1, 3, false)] {
        let r = broken(k, |s| {
            s.base.subch_width = w13;
            s.common.bus_width = w235;
        });
        assert_eq!(r.is_empty(), ok, "byte 13 {w13} byte 235 {w235}");
        if !ok {
            assert_eq!(r, vec![Rule::WidthAgree]);
        }
    }
    // an invalid byte 13 code is the code rule, not the agreement rule
    only(k, Rule::SubChWidthCode, |s| s.base.subch_width = 0);
    only(k, Rule::SubChWidthCode, |s| s.base.subch_width = 4);
    // CAMM2 / SOCAMM2 dram rows are not required on solder down
    clean(k, |s| s.common.dram_rows = 0);
    clean(k, |s| s.common.dram_rows = 2);
    clean(k, |s| s.common.subchannels = 1);
}

#[test]
fn manufacturing_rules() {
    for k in ALL {
        clean(k, |s| s.tail.mod_date = [0x99, 0x99]);
        only(k, Rule::DateBcd, |s| s.tail.mod_date = [0x9A, 0x00]);
        only(k, Rule::DateBcd, |s| s.tail.mod_date = [0x00, 0xA0]);
        only(k, Rule::DateBcd, |s| s.tail.mod_date = [0xFF, 0xFF]);
        // part number: Table 8 set, byte by byte
        for v in 0..=255u8 {
            let ok = matches!(v, 0x20 | 0x28 | 0x29 | 0x2D | 0x2E | 0x30..=0x39 | 0x41..=0x5A | 0x5F | 0x61..=0x7A);
            let r = broken(k, |s| s.tail.mod_part[29] = v);
            assert_eq!(r.is_empty(), ok, "part number byte {v:#04x}");
        }
        // other free bytes are never judged
        clean(k, |s| s.tail.mod_loc = 0xFF);
        clean(k, |s| s.tail.mod_serial = [0xFF; 4]);
        clean(k, |s| s.tail.dram_step = 0x00);
        clean(k, |s| s.tail.dram_step = 0xFF);
        clean(k, |s| s.tail.mod_rev = 0xFF);
    }
}

#[test]
fn nothing_else_is_ever_required_of_the_free_bytes() {
    // writing the end-user area never invalidates the image: it is not in the CRC span
    for k in ALL {
        let mut b = reference(k).to_bytes();
        for x in &mut b[640..] {
            *x = 0xA5;
        }
        assert!(check(&b).unwrap().is_empty());
    }
}
