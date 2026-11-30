// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-slot coverage of the device rules: every installed device slot is judged for its ID bytes (SPD-C6 / SPD-C7) and its type code (SPD-C4), every
//! byte 235 field is judged at its boundary (SPD-C12), and every rail bit of every combined-VDD2 regulator is judged (SPD-A2). Found by the mutation
//! run (tools/spd/mutate.sh): each of these was a mutant no earlier test killed.

use spd::image::Annex;
use spd::layout::ModuleKind;
use spd::part::reference;
use spd::rules::{Rule, check_spd, rules_of};
use spd::Spd;

const ALL: [ModuleKind; 3] = ModuleKind::DEFINED;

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

/// Install a device in one of the module device slots with the given ID bytes and type code (regulators have no type code).
fn install(s: &mut Spd, slot: usize, m0: u8, m1: u8, ty: u8) {
    macro_rules! put {
        ($o:expr, $i:ident, $a:ident, $b:ident, $t:ident) => {{
            $o.$i = 1;
            $o.$a = m0;
            $o.$b = m1;
            $o.$t = ty;
        }};
    }
    macro_rules! vr {
        ($i:ident, $a:ident, $b:ident) => {
            if let Annex::Socamm2(a) = &mut s.annex {
                a.$i = 1;
                a.$a = m0;
                a.$b = m1;
            }
        };
    }
    match slot {
        0 => put!(s.common, spd_inst, spd_mfr0, spd_mfr1, spd_type),
        1 => put!(s.common, pmic0_inst, pmic0_mfr0, pmic0_mfr1, pmic0_type),
        2 => put!(s.common, pmic1_inst, pmic1_mfr0, pmic1_mfr1, pmic1_type),
        3 => put!(s.common, pmic2_inst, pmic2_mfr0, pmic2_mfr1, pmic2_type),
        4 => put!(s.common, ts0, ts_mfr0, ts_mfr1, ts_type),
        5 => {
            if let Annex::Camm2(a) = &mut s.annex {
                put!(a, ck0_inst, ck0_mfr0, ck0_mfr1, ck0_type)
            }
        }
        6 => {
            if let Annex::Camm2(a) = &mut s.annex {
                put!(a, ck1_inst, ck1_mfr0, ck1_mfr1, ck1_type)
            }
        }
        7 => vr!(vr0_inst, vr0_mfr0, vr0_mfr1),
        8 => vr!(vr1_inst, vr1_mfr0, vr1_mfr1),
        9 => vr!(vr2_inst, vr2_mfr0, vr2_mfr1),
        _ => vr!(vr3_inst, vr3_mfr0, vr3_mfr1),
    }
}

/// Slots 0~4 exist on every module kind, 5~6 only on CAMM2 (clock drivers), 7~10 only on SOCAMM2 (voltage regulators).
fn slot_exists(kind: ModuleKind, slot: usize) -> bool {
    match slot {
        0..=4 => true,
        5 | 6 => kind == ModuleKind::Camm2,
        _ => kind == ModuleKind::Socamm2,
    }
}

#[test]
fn every_installed_device_slot_is_judged_for_its_id_bytes() {
    for k in ALL {
        for slot in (0..=10).filter(|&n| slot_exists(k, n)) {
            clean(k, |s| install(s, slot, 0x80, 0xAD, 0));
            // SPD-C6: even parity of the first byte, per slot
            only(k, Rule::MfrIdParity, |s| install(s, slot, 0x00, 0xAD, 0));
            only(k, Rule::MfrIdParity, |s| install(s, slot, 0x81, 0xAD, 0));
            // SPD-C7: a zero second byte, per slot
            only(k, Rule::MfrIdLastByte, |s| install(s, slot, 0x80, 0x00, 0));
        }
    }
}

#[test]
fn device_type_code_limit_of_every_slot() {
    for k in ALL {
        // (slot, largest valid code): SPD 1, PMIC 6, thermal sensor 3, CAMM2 clock driver 0
        for (slot, max) in [(0usize, 1u8), (1, 6), (2, 6), (3, 6), (4, 3), (5, 0), (6, 0)] {
            if !slot_exists(k, slot) {
                continue;
            }
            for v in 0..16u8 {
                let r = broken(k, |s| install(s, slot, 0x80, 0xAD, v));
                if v <= max {
                    assert_eq!(r, vec![], "{k:?} slot {slot} type {v}");
                } else {
                    assert_eq!(r, vec![Rule::DeviceTypeCode], "{k:?} slot {slot} type {v}");
                }
            }
        }
    }
}

#[test]
fn byte_235_codes_each_field_and_boundary() {
    for k in ALL {
        for v in 0..8u8 {
            let r = broken(k, |s| s.common.subchannels = v);
            assert_eq!(r.contains(&Rule::BusWidthCodes), v > 3, "{k:?} sub-channels {v}");
            let r = broken(k, |s| s.common.bus_width = v);
            assert_eq!(r.contains(&Rule::BusWidthCodes), v > 3, "{k:?} bus width {v}");
        }
        for v in 0..4u8 {
            let r = broken(k, |s| s.common.bus_ext = v);
            assert_eq!(r.contains(&Rule::BusWidthCodes), v > 2, "{k:?} bus width extension {v}");
        }
    }
}

#[test]
fn every_rail_bit_of_a_combined_vdd2_regulator_is_judged() {
    let k = ModuleKind::Socamm2;
    for reg in 0..4usize {
        for rail in 0..2usize {
            let set = move |s: &mut Spd, comb: u8, v: u8| {
                let Annex::Socamm2(a) = &mut s.annex else { return };
                macro_rules! go {
                    ($i:ident, $m0:ident, $m1:ident, $c:ident, $l:ident, $h:ident) => {{
                        a.$i = 1;
                        a.$m0 = 0x80;
                        a.$m1 = 1;
                        a.$c = comb;
                        a.$l = 0;
                        a.$h = 0;
                        if rail == 0 {
                            a.$l = v
                        } else {
                            a.$h = v
                        }
                    }};
                }
                match reg {
                    0 => go!(vr0_inst, vr0_mfr0, vr0_mfr1, vr0_vdd2, vr0_vdd2l, vr0_vdd2h),
                    1 => go!(vr1_inst, vr1_mfr0, vr1_mfr1, vr1_vdd2, vr1_vdd2l, vr1_vdd2h),
                    2 => go!(vr2_inst, vr2_mfr0, vr2_mfr1, vr2_vdd2, vr2_vdd2l, vr2_vdd2h),
                    _ => go!(vr3_inst, vr3_mfr0, vr3_mfr1, vr3_vdd2, vr3_vdd2l, vr3_vdd2h),
                }
            };
            only(k, Rule::VrRailCoding, |s| set(s, 1, 1));
            clean(k, |s| set(s, 1, 0));
            clean(k, |s| set(s, 0, 1));
        }
    }
}
