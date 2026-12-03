// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHI protocol checker's legality tables (`chi.rs`) swept exhaustively over every opcode / state / response combination: spot rows restated from
//! IHI0050 E.b (Tables 4-4, 4-5, 4-10, 4-11, 4-16, 4-25, 4-26, 4-41 .. 4-44, 4-53, 4-54, 13-12) as independent predicates, and the whole sweep pinned.

use amba::chi::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("chi_chk_logic.pins").into_iter().collect()
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn feed(&mut self, v: &dyn std::fmt::Debug) {
        for b in format!("{v:?}").bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        self.0 = (self.0 ^ 0xff).wrapping_mul(0x100_0000_01b3);
    }
}

fn pin(name: &str, got: u64) {
    if std::env::var("COH_PINS_PRINT").is_ok() {
        println!("PIN (\"{name}\", {got:#018x}),");
        return;
    }
    let want = pins().get(name).copied().unwrap_or_else(|| panic!("no pin for {name}: got {got:#018x}"));
    if got != want && std::env::var("COH_FAILFAST").is_ok() {
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

const STATES: [St; 7] = [St::I, St::UC, St::UCE, St::UD, St::UDP, St::SC, St::SD];

#[test]
fn state_predicates_follow_e_b_4_1() {
    for s in STATES {
        assert_eq!(s.unique(), matches!(s, St::UC | St::UCE | St::UD | St::UDP), "{s:?}");
        assert_eq!(s.dirty(), matches!(s, St::UD | St::UDP | St::SD), "{s:?}");
        assert_eq!(s.valid(), s != St::I, "{s:?}");
    }
}

#[test]
fn opcode_classes_and_atomics_follow_table_13_12() {
    for opc in 0..=255u8 {
        let c = req_class(opc);
        if opc & 0x40 == 0 {
            let want = match opc {
                0x00 => Some(RClass::Ext),
                0x01 | 0x02 | 0x03 | 0x04 | 0x07 | 0x26 | 0x24 | 0x25 | 0x11 => Some(RClass::Read),
                0x08..=0x0D | 0x13 | 0x27 => Some(RClass::Dataless),
                0x05 => Some(RClass::PCrdReturn),
                0x28..=0x39 => Some(RClass::Atomic),
                0x14 => Some(RClass::Dvm),
                0x20..=0x23 => Some(RClass::Ext),
                0x15 | 0x17 | 0x1A | 0x1B => Some(RClass::WriteCb),
                0x18 | 0x19 | 0x1C | 0x1D => Some(RClass::WriteNcb),
                0x3A => Some(RClass::Prefetch),
                _ => None,
            };
            assert_eq!(c, want, "opcode {opc:#04x}");
        } else {
            let low = opc & 0x3F;
            let ext = [1u8, 2, 3, 4, 7, 8, 0xC, 0x10, 0x11, 0x12, 0x14, 0x16, 0x18, 0x19, 0x1A, 0x1C, 0x1E, 0x20, 0x21, 0x22, 0x24, 0x26].contains(&low);
            assert_eq!(c, ext.then_some(RClass::Ext), "opcode {opc:#04x}");
        }
        assert_eq!(is_atomic(opc), (0x28..=0x39).contains(&opc));
        assert_eq!(is_atomic_store(opc), (0x28..=0x2F).contains(&opc));
    }
    // E.b 2.10.5: the data window of an atomic of 1 << size bytes aligned to its size; AtomicCompare returns half
    assert_eq!(atomic_geom(0x38, 0x08, 3), (8, 8, (0, 8), (0, 8)));
    assert_eq!(atomic_geom(0x38, 0x24, 2), (4, 4, (1, 4), (1, 4)));
    assert_eq!(atomic_geom(0x38, 0x24 + 32, 2), (4, 4, (0, 4), (0, 4)));
    assert_eq!(atomic_geom(0x39, 0x10, 4), (8, 16, (0, 16), (0, 16)));
    assert_eq!(atomic_geom(0x39, 0x10, 0), (1, 1, (0, 16), (0, 16)));
    assert_eq!(atomic_geom(0x30, 0x1000 + 0x28, 3), (8, 8, (1, 8), (1, 8)));
    assert_eq!(atomic_geom(0x38, 0x00, 6).1, 32, "the window is at most the 32-byte data channel");
}

#[test]
fn requester_state_tables_follow_e_b_4_4_4_5_4_10_4_11_4_16() {
    use St::*;
    // Tables 4-4 / 4-10 / 4-16: the state a requester may be in when it sends each request
    for s in STATES {
        assert_eq!(start_ok(op::READ_NO_SNP, s), s == I);
        assert_eq!(start_ok(op::READ_ONCE, s), matches!(s, I | UCE));
        assert_eq!(start_ok(op::READ_SHARED, s), matches!(s, I | UCE));
        assert_eq!(start_ok(op::READ_NOT_SHARED_DIRTY, s), matches!(s, I | UCE));
        assert!(start_ok(op::READ_CLEAN, s) && start_ok(op::READ_UNIQUE, s));
        assert_eq!(start_ok(op::CLEAN_UNIQUE, s), s != UDP);
        assert_eq!(start_ok(op::MAKE_UNIQUE, s), matches!(s, UC | SD | SC | I | UCE));
        assert_eq!(start_ok(op::EVICT, s), s == I);
        assert_eq!(start_ok(op::CLEAN_SHARED, s), matches!(s, UC | SC | I));
        assert_eq!(start_ok(op::WRITE_BACK_FULL, s), matches!(s, UD | SD));
        assert_eq!(start_ok(op::WRITE_CLEAN_FULL, s), matches!(s, UD | SD));
        assert_eq!(start_ok(op::WRITE_BACK_PTL, s), s == UDP);
        assert_eq!(start_ok(op::WRITE_EVICT_FULL, s), s == UC);
        assert_eq!(start_ok(op::WRITE_UNIQUE_FULL, s), s == I);
        assert!(start_ok(0x3A, s));
    }
    // Tables 4-5 / 4-11 / 4-26: the state it may end in
    for s in STATES {
        assert_eq!(final_ok(op::READ_ONCE, s, 0), s == I);
        assert_eq!(final_ok(op::READ_CLEAN, s, 2), matches!(s, UC | SC));
        assert_eq!(final_ok(op::MAKE_UNIQUE, s, 6), s == UD);
        assert_eq!(final_ok(op::CLEAN_UNIQUE, s, 0), matches!(s, UD | UC | UCE));
        assert_eq!(final_ok(op::WRITE_BACK_FULL, s, 0), s == I);
        assert_eq!(final_ok(op::WRITE_CLEAN_FULL, s, 0), matches!(s, UC | SC | I));
        assert_eq!(final_ok(op::CLEAN_SHARED, s, 0), matches!(s, UC | SC | I));
        // Table 4-25: the Resp of a read's data fixes the final state
        for (resp, ok) in [(0b000u8, [I].as_slice()), (0b001, &[SC, I]), (0b010, &[UC, UCE, SC, I]), (0b110, &[UD, SD]), (0b111, &[SD]), (0b011, &[]), (0b100, &[]), (0b101, &[])] {
            let want_shared = matches!(s, UD | UC | SD | SC) && ok.contains(&s);
            assert_eq!(final_ok(op::READ_SHARED, s, resp), want_shared, "ReadShared end {s:?} resp {resp:#05b}");
            assert_eq!(final_ok(op::READ_UNIQUE, s, resp), matches!(s, UD | UC) && ok.contains(&s), "ReadUnique end {s:?} resp {resp:#05b}");
            assert_eq!(final_ok(op::READ_NOT_SHARED_DIRTY, s, resp), matches!(s, UD | UC | SC) && ok.contains(&s), "ReadNotSharedDirty end {s:?} resp {resp:#05b}");
        }
    }
}

#[test]
fn snoop_tables_follow_e_b_4_41_to_4_44_and_4_53_4_54() {
    use St::*;
    let snoops = [op::SNP_SHARED, op::SNP_CLEAN, op::SNP_ONCE, op::SNP_NOT_SHARED_DIRTY, op::SNP_UNIQUE, op::SNP_CLEAN_SHARED, op::SNP_CLEAN_INVALID, op::SNP_MAKE_INVALID, op::SNP_SHARED_FWD, op::SNP_CLEAN_FWD, op::SNP_ONCE_FWD, op::SNP_NOT_SHARED_DIRTY_FWD, op::SNP_UNIQUE_FWD, op::SNP_QUERY];
    // an Invalid line stays Invalid under every snoop, with no data and no PassDirty
    for opc in snoops {
        assert!(snoop_row_ok(opc, I, I, false, false, false), "{opc:#x}");
        assert!(!snoop_row_ok(opc, I, SC, false, false, false), "{opc:#x}");
    }
    // SnpUnique / SnpCleanInvalid / SnpMakeInvalid: every line ends Invalid; a dirty line returns its data with PassDirty (not for SnpMakeInvalid)
    for opc in [op::SNP_UNIQUE, op::SNP_CLEAN_INVALID, op::SNP_UNIQUE_FWD] {
        for from in STATES {
            for to in STATES {
                for dat in [false, true] {
                    for pd in [false, true] {
                        let want = to == I && (!from.dirty() || dat) && pd == from.dirty() && !(from == UDP && !dat);
                        assert_eq!(snoop_row_ok(opc, from, to, dat, pd, false), want || (from == I && to == I && !dat && !pd), "{opc:#x} {from:?}->{to:?} dat {dat} pd {pd}");
                    }
                }
            }
        }
    }
    for from in STATES {
        for to in STATES {
            for dat in [false, true] {
                // SnpMakeInvalid never returns data
                assert_eq!(snoop_row_ok(op::SNP_MAKE_INVALID, from, to, dat, false, false), to == I && !dat, "MakeInvalid {from:?}->{to:?} dat {dat}");
            }
        }
    }
    // SnpShared: a Unique-Clean line may end SC or I; a dirty line may stay SD unless DoNotGoToSD
    assert!(snoop_row_ok(op::SNP_SHARED, UC, SC, false, false, false));
    assert!(!snoop_row_ok(op::SNP_SHARED, UC, UC, false, false, false));
    assert!(snoop_row_ok(op::SNP_SHARED, UD, SD, true, false, false));
    assert!(!snoop_row_ok(op::SNP_SHARED, UD, SD, true, false, true));
    assert!(snoop_row_ok(op::SNP_SHARED, UD, SC, true, true, true));
    assert!(!snoop_row_ok(op::SNP_SHARED, UD, SC, false, false, false), "a dirty line must return its data");
    assert!(snoop_row_ok(op::SNP_ONCE, UD, UD, true, false, false));
    assert!(snoop_row_ok(op::SNP_ONCE, UC, UC, false, false, false));
    assert!(snoop_row_ok(op::SNP_CLEAN_SHARED, UD, UC, true, true, false));
    assert!(!snoop_row_ok(op::SNP_CLEAN_SHARED, UDP, UC, true, true, false));
    // Forwarding snoops (Tables 4-53 / 4-54): exactly one of {line kept dirty, PassDirty to the Home, PassDirty to the Requester} for a dirty line
    for from in STATES {
        for to in STATES {
            for pd_home in [false, true] {
                for pd_req in [false, true] {
                    for dat in [false, true] {
                        let base = snoop_row_ok(op::SNP_SHARED_FWD, from, to, true, from.dirty() && !to.dirty(), false);
                        let want = base && !(pd_home && !dat) && if from.dirty() { u8::from(to.dirty()) + u8::from(pd_home) + u8::from(pd_req) == 1 } else { !pd_home && !pd_req };
                        assert_eq!(snoop_row_ok_fwd(op::SNP_SHARED_FWD, from, to, dat, pd_home, pd_req, false), want);
                    }
                }
            }
        }
    }
    // Table 4-29 / 4-31: the Forwarding snoop responses
    for dat in [false, true] {
        for resp in 0..8u8 {
            for fwd in 0..8u8 {
                assert_eq!(fwd_row_ok(op::SNP_UNIQUE_FWD, dat, resp, fwd), !dat && resp == 0 && (fwd == 0b010 || fwd == 0b110), "SnpUniqueFwd dat {dat} resp {resp} fwd {fwd}");
                let shared = matches!((resp, fwd), (0 | 1 | 3, 1) | (0 | 1, 7)) || (dat && matches!((resp, fwd), (4 | 5, 1)));
                for opc in [op::SNP_SHARED_FWD, op::SNP_CLEAN_FWD, op::SNP_NOT_SHARED_DIRTY_FWD] {
                    assert_eq!(fwd_row_ok(opc, dat, resp, fwd), shared, "{opc:#x} dat {dat} resp {resp} fwd {fwd}");
                }
                assert!(fwd_row_ok(op::SNP_ONCE_FWD, dat, resp, fwd));
                // the upper bits are ignored: Resp and FwdState are 3 bits
                assert_eq!(fwd_row_ok(op::SNP_UNIQUE_FWD, dat, resp | 8, fwd | 8), fwd_row_ok(op::SNP_UNIQUE_FWD, dat, resp, fwd));
            }
        }
    }
}

#[test]
fn opcode_names_and_the_whole_sweep_are_pinned() {
    let mut h = Fnv::new();
    for opc in 0..=255u8 {
        h.feed(&(opc, req_class(opc), req_name(opc), is_atomic(opc), is_atomic_store(opc)));
        for addr in [0u64, 4, 8, 0x1c, 0x20, 0x28, 0x3f] {
            for size in 0..8u8 {
                h.feed(&atomic_geom(opc, addr, size));
            }
        }
        for s in STATES {
            h.feed(&(opc, s, start_ok(opc, s)));
            for resp in 0..8u8 {
                h.feed(&(opc, s, resp, final_ok(opc, s, resp)));
            }
            for to in STATES {
                for flags in 0..8u8 {
                    h.feed(&(opc, s, to, flags, snoop_row_ok(opc, s, to, flags & 1 != 0, flags & 2 != 0, flags & 4 != 0)));
                    for fwd in 0..4u8 {
                        h.feed(&snoop_row_ok_fwd(opc, s, to, flags & 1 != 0, flags & 2 != 0, fwd & 1 != 0, flags & 4 != 0));
                    }
                }
            }
        }
        for dat in [false, true] {
            for resp in 0..8u8 {
                for fwd in 0..8u8 {
                    h.feed(&fwd_row_ok(opc, dat, resp, fwd));
                }
            }
        }
        if opc % 16 == 15 {
            pin(&format!("sweep/{}", opc / 16), h.0);
        }
    }
    for r in Rule::all() {
        h.feed(&(r, r.id(), r.cite()));
    }
    pin("sweep", h.0);
}
