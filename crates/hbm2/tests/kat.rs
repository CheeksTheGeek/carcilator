// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-HBM2: known-answer tests of the tables of `docs/ref/hbm2` (JESD235D Tables 11, 12, 30, 31, 36, 67, 68, 103): timing resolution per bin with
//! its rounding, mode register decode, the row and column command encodings and their parity, lane repair register layout, the generated tables
//! against the TOML files and the provenance gate.

use hbm2::command::{self, ColCmd, RowCmd, Target};
use hbm2::mr::ModeRegisters;
use hbm2::pins::Bits;
use hbm2::remap::LaneRepair;
use hbm2::generated::{BINS, TIMING_ROWS};
use hbm2::timing::{Timings, frac_max, frac_min, nck_ru};
use hbm2::{Config, Mode, Options, Rule, Variant};

fn cfg(var: Variant, mode: Mode, org: &str, grade: &str) -> Config {
    Config::new(var, mode, org, grade, 0, Options::default()).unwrap()
}

#[test]
fn rounding_is_plain_round_up_in_integer_ps() {
    assert_eq!(nck_ru(48_000, 1000), 48);
    assert_eq!(nck_ru(48_001, 1000), 49);
    assert_eq!(nck_ru(1, 1000), 1);
    assert_eq!(nck_ru(0, 1000), 0);
    // fractional minimums round up, maximums down
    assert_eq!(frac_min(450_000, 1250), 563);
    assert_eq!(frac_max(450_000, 1250), 562);
    assert_eq!(frac_min(200_000, 1000), 200);
    assert_eq!(frac_max(200_000, 1000), 200);
}

#[test]
fn speed_bins_are_table_67() {
    let want = [("1.0G", 2000), ("1.6G", 1250), ("2.0G", 1000), ("2.4G", 833), ("2.8G", 714), ("3.2G", 625), ("3.6G", 555)];
    assert_eq!(BINS.len(), want.len());
    for (b, (id, tck)) in BINS.iter().zip(want) {
        assert_eq!(b.id, id);
        assert!((b.tck_min_ps - tck).abs() <= 1, "{id}: tCK(min) {} ps, want ~{tck}", b.tck_min_ps);
    }
}

#[test]
fn timing_resolution_matches_the_generated_toml_for_every_bin() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/hbm2/timing.toml")).unwrap();
    let mut checked = 0;
    for blk in text.split("[[param]]").skip(1) {
        let get = |k: &str| blk.lines().find_map(|l| l.strip_prefix(&format!("{k} = ")).map(|v| v.trim().trim_matches('"').to_string()));
        let (name, bin, var, key) = (get("name").unwrap(), get("bin").unwrap(), get("variant").unwrap(), get("key").unwrap_or_default());
        let Some(min) = get("min") else { continue };
        let Some(nck) = get("nck_at_tck_min").and_then(|v| v.parse::<i64>().ok()) else { continue };
        if !(min.starts_with("ps:") || min.starts_with("nck:")) {
            continue;
        }
        let variants: &[Variant] = match var.as_str() {
            "hbm1" => &[Variant::Hbm1],
            "hbm2" => &[Variant::Hbm2],
            _ => &[Variant::Hbm2, Variant::Hbm1],
        };
        for &v in variants {
            // an organisation carrying the row's density key
            let org = hbm2::ORGS
                .iter()
                .find(|o| match key.as_str() {
                    "" => o.legacy || v == Variant::Hbm2,
                    k if k.ends_with("Gb-die") => format!("{}Gb-die", if o.die_gb == 6 { 8 } else { o.die_gb }) == k,
                    k => format!("{}Gb", o.ch_gb) == k,
                })
                .unwrap_or_else(|| panic!("no organisation for key {key}"));
            let mode = if org.legacy { Mode::Legacy } else { Mode::PseudoChannel };
            let Ok(c) = Config::new(v, mode, org.name, &bin, 0, Options::default()) else { continue };
            let t = Timings::resolve(&c);
            let val = t.min(&name).unwrap_or_else(|| panic!("{name} {bin} {var}: no MIN"));
            assert_eq!(val.nck, nck, "{name} {bin} {var} {key}: nCK at tCK(min) {}", c.tck_ps);
            checked += 1;
        }
    }
    assert!(checked > 600, "only {checked} timing values checked");
}

#[test]
fn provenance_gate_every_value_is_cited_or_defined_here_and_overridable() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/hbm2/timing.toml")).unwrap();
    let (mut cited, mut here) = (0, 0);
    for blk in text.split("[[param]]").skip(1) {
        let prov = blk.lines().find_map(|l| l.strip_prefix("provenance = ")).unwrap().trim().trim_matches('"').to_string();
        match prov.as_str() {
            "cited" => {
                cited += 1;
                assert!(blk.contains("src = \"JESD235"), "cited row without a source:\n{blk}");
            }
            "defined-here" => here += 1,
            p => panic!("unknown provenance {p}"),
        }
    }
    assert_eq!(cited + here, TIMING_ROWS.len(), "TOML and generated.rs disagree on the number of rows");
    assert!(cited > 0 && here > 0);
    assert_eq!(TIMING_ROWS.iter().filter(|r| r.defined_here).count(), here);
    // every defined-here value can be overridden
    let o = Options { overrides: vec![("tRC".to_string(), 12_345)], ..Options::default() };
    let c = Config::new(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", 0, o).unwrap();
    assert_eq!(Timings::resolve(&c).ps("tRC"), 12_345);
}

#[test]
fn rule_registry_matches_rules_toml() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/hbm2/rules.toml")).unwrap();
    let ids: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("id = ")).map(|v| v.trim().trim_matches('"')).collect();
    assert_eq!(ids.len(), Rule::ALL.len());
    for id in ids {
        let r = Rule::by_id(id).unwrap_or_else(|| panic!("rule {id} missing from the registry"));
        assert_eq!(r.id(), id);
        assert!(!r.src().is_empty(), "rule {id} has no citation");
    }
    assert!(Rule::by_id("not_a_rule").is_none());
}

#[test]
fn mode_register_decode_table_11_and_12() {
    let mut m = ModeRegisters::default();
    // RL: OP[7:3] = n -> n + 2 nCK (n >= 1), 0 reserved; with MR4 OP5 -> n + 34 up to 14; WL OP[2:0] + 1 (+8 with MR4 OP4)
    m.v[2] = 0b0000_1000;
    assert_eq!(m.rl(Variant::Hbm2), Some(3));
    m.v[2] = 0b1111_1111;
    assert_eq!(m.rl(Variant::Hbm2), Some(33));
    assert_eq!(m.wl(Variant::Hbm2), 8);
    m.v[2] = 0;
    assert_eq!(m.rl(Variant::Hbm2), None);
    m.v[4] = 1 << 5 | 1 << 4;
    m.v[2] = 0b0111_0111;
    assert_eq!(m.rl(Variant::Hbm2), Some(48));
    assert_eq!(m.wl(Variant::Hbm2), 16);
    m.v[2] = 0b0111_1000;
    assert_eq!(m.rl(Variant::Hbm2), None);
    // MR3: BL, bank group enable, RAS
    m.v[3] = 0b1100_0011;
    assert_eq!((m.bl(), m.bank_groups(), m.ras()), (4, true, Some(3)));
    m.v[3] = 0b0000_0010;
    assert_eq!((m.bl(), m.bank_groups(), m.ras()), (2, false, None));
    // power-on defaults: bank groups enabled, DBIac enabled
    let d = ModeRegisters::default();
    assert!(d.bank_groups() && d.dbi_write() && d.dbi_read());
    // HBM1: RL = code + 2, no ERL / EWL
    let mut h = ModeRegisters::default();
    h.v[2] = 0;
    assert_eq!(h.rl(Variant::Hbm1), Some(2));
    h.v[4] = 0xff;
    assert!(!h.erl(Variant::Hbm1) && !h.ewl(Variant::Hbm1));
}

fn bits(v: u128) -> Bits {
    Bits::known(v)
}

#[test]
fn row_command_encodings_table_30() {
    let c = cfg(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G");
    // PRE bank 6 of PC1: R[2:0] = H H L, BA0..BA2 on R3..R5 (0,1,1), BA4 = 1 on R3 of the falling edge, R4 = L, BA3 = 0 on R5
    let e = command::enc_row(&c, &RowCmd::Pre { t: Target { pc: 1, bank: 6 } });
    assert_eq!((e.rise, e.fall), (0b110011, 0b001000));
    // PREA of PC0: R4 of the falling edge HIGH
    let e = command::enc_row(&c, &RowCmd::Prea { pc: 0 });
    assert_eq!((e.rise, e.fall), (0b000011, 0b010000));
    // REFSB bank 10 of PC0: L L H, BA0..BA2 = 0,1,0, falling R4 L, R5 = BA3 = 1
    let e = command::enc_row(&c, &RowCmd::Refsb { t: Target { pc: 0, bank: 10 } });
    assert_eq!((e.rise, e.fall), (0b010100, 0b100000));
    // REF of PC1: L L H, falling BA4 = 1 (R3), R4 H
    let e = command::enc_row(&c, &RowCmd::Ref { pc: 1 });
    assert_eq!((e.rise, e.fall), (0b000100, 0b011000));
    // RNOP: H H H
    assert_eq!(command::enc_row(&c, &RowCmd::Rnop).rise & 7, 0b111);
    // ACT row 0x1234 bank 9 PC1 (4 Gb: 14 row bits, no SID)
    let [a, b] = command::enc_act(&c, Target { pc: 1, bank: 9 }, 0x1234);
    assert_eq!((a.rise, a.fall), (0b001010, 0b101010));
    assert_eq!((b.rise, b.fall), (0b010001, 0b101000));
    // round trips through the decoder (CKE high on both edges)
    for cmd in [RowCmd::Pre { t: Target { pc: 1, bank: 6 } }, RowCmd::Prea { pc: 1 }, RowCmd::Refsb { t: Target { pc: 0, bank: 10 } }, RowCmd::Ref { pc: 0 }, RowCmd::Rnop] {
        let e = command::enc_row(&c, &cmd);
        assert_eq!(command::decode_row(&c, &bits(e.rise), &bits(e.fall), true, true), cmd);
    }
    assert!(matches!(command::decode_row(&c, &bits(a.rise), &bits(a.fall), true, true), RowCmd::Act1 { t: Target { pc: 1, bank: 9 }, .. }));
    assert_eq!(command::act_row(&bits(b.rise), &bits(b.fall), 0x1234 >> 11), 0x1234);
    // CKE transitions: PDE = RNOP with CKE H->L, exit with L->H, SRE = REF with H->L
    let r = bits(0b111);
    assert_eq!(command::decode_row(&c, &r, &bits(0), true, false), RowCmd::Pde);
    assert_eq!(command::decode_row(&c, &r, &bits(0), false, true), RowCmd::Exit);
    let e = command::enc_row(&c, &RowCmd::Ref { pc: 0 });
    assert_eq!(command::decode_row(&c, &bits(e.rise), &bits(e.fall), true, false), RowCmd::Sre);
    // a reserved encoding: R[2:0] = L L L
    assert!(matches!(command::decode_row(&c, &bits(0), &bits(0), true, true), RowCmd::Reserved(_)));
}

#[test]
fn column_command_encodings_table_31() {
    let c = cfg(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G");
    // RD bank 5 of PC1, column 0b10110 (CA1..CA5 on C1, C3..C6 of the falling edge), AP low: H L H, C3 = AP, BA0..BA3 = C4..C7
    let e = command::enc_col(&c, &ColCmd::Rd { t: Target { pc: 1, bank: 5 }, col: 0b10110, ap: false });
    assert_eq!(e.rise, 0b0101_0101);
    let ca = 0b10110u128;
    assert_eq!(e.fall, 1 << 7 | (ca & 1) << 1 | (ca >> 1 & 1) << 3 | (ca >> 2 & 1) << 4 | (ca >> 3 & 1) << 5 | (ca >> 4 & 1) << 6);
    // WR with AP: H L L, C3 high
    let e = command::enc_col(&c, &ColCmd::Wr { t: Target { pc: 0, bank: 0 }, col: 0, ap: true });
    assert_eq!(e.rise & 0xf, 0b1001);
    // MRS MR7 op 0xA5: L L L, C3 = OP7, BA = MR number on C4..C7, falling OP0 OP1 . OP2..OP6
    let e = command::enc_col(&c, &ColCmd::Mrs { mr: 7, op: 0xa5 });
    assert_eq!(e.rise, 1 << 3 | 0b0111 << 4);
    assert_eq!(e.fall & 0b11, 0b01);
    for cmd in [
        ColCmd::Rd { t: Target { pc: 1, bank: 5 }, col: 0b10110, ap: false },
        ColCmd::Wr { t: Target { pc: 0, bank: 12 }, col: 31, ap: true },
        ColCmd::Mrs { mr: 7, op: 0xa5 },
        ColCmd::Mrs { mr: 15, op: 0x80 },
        ColCmd::Cnop,
    ] {
        let e = command::enc_col(&c, &cmd);
        assert_eq!(command::decode_col(&c, &bits(e.rise), &bits(e.fall)), cmd);
    }
    // legacy mode: CA0 exists and there is no pseudo channel
    let l = cfg(Variant::Hbm2, Mode::Legacy, "4Gb", "1.6G");
    let cmd = ColCmd::Rd { t: Target { pc: 0, bank: 9 }, col: 0b101101, ap: true };
    let e = command::enc_col(&l, &cmd);
    assert_eq!(command::decode_col(&l, &bits(e.rise), &bits(e.fall)), cmd);
    // HBM1 has the 6/8-bit buses
    let h = cfg(Variant::Hbm1, Mode::Legacy, "2Gb", "1.0G");
    let cmd = ColCmd::Wr { t: Target { pc: 0, bank: 3 }, col: 17, ap: false };
    let e = command::enc_col(&h, &cmd);
    assert_eq!(command::decode_col(&h, &bits(e.rise), &bits(e.fall)), cmd);
    let e = command::enc_row(&h, &RowCmd::Pre { t: Target { pc: 0, bank: 2 } });
    assert_eq!(command::decode_row(&h, &bits(e.rise), &bits(e.fall), true, true), RowCmd::Pre { t: Target { pc: 0, bank: 2 } });
}

#[test]
fn command_address_parity_table_36() {
    // PAR (bit 2 of the falling edge) makes the number of H over both edges even
    for (rise, fall, n) in [(0b0000011u128, 0u128, 7u32), (0b1111111, 0b1111011, 7), (0x1ff, 0, 9), (0x155, 0xaa & !4, 9)] {
        let (r, f) = command::with_parity(rise, fall, n, true);
        assert!(command::parity_ok(&r, &f, n), "{rise:#x}/{fall:#x}");
        let (r, f) = command::with_parity(rise, fall, n, false);
        assert!(!command::parity_ok(&r, &f, n));
    }
    // a single flipped bit anywhere is detected
    let (r, f) = command::with_parity(0b0101011, 0b0100010, 7, true);
    for i in 0..7 {
        let bad = Bits::known(r.val ^ (1 << i));
        assert!(!command::parity_ok(&bad, &f, 7), "rising bit {i}");
    }
}

#[test]
fn lane_repair_register_layout_table_103() {
    let r = LaneRepair { aword_ra: 3, aword_ca: 8, dword: [[1, 2, 3, 4], [5, 6, 7, 8], [0, 9, 0xe, 0xf], [0xf, 0xf, 0xf, 2]] };
    let v = r.to_wdr();
    // DWORD3[71:56], DWORD2[55:40], AWORD_RA[39:36], AWORD_CA[35:32], DWORD1[31:16], DWORD0[15:0]
    assert_eq!(v & 0xffff, 0x4321);
    assert_eq!(v >> 16 & 0xffff, 0x8765);
    assert_eq!(v >> 32 & 0xf, 8);
    assert_eq!(v >> 36 & 0xf, 3);
    assert_eq!(v >> 40 & 0xffff, 0xfe90);
    assert_eq!(v >> 56 & 0xffff, 0x2fff);
    assert_eq!(LaneRepair::from_wdr(v), r);
    assert!(LaneRepair::default().is_none());
    assert_eq!(LaneRepair::default().to_wdr(), (1u128 << 72) - 1);
}

#[test]
fn organisations_table_4() {
    let by = |n: &str| hbm2::ORGS.iter().find(|o| o.name == n).unwrap();
    assert_eq!((by("4Gb").banks(), by("4Gb").bank_groups()), (16, 4));
    assert_eq!((by("2Gb").banks(), by("2Gb").bank_groups()), (8, 4));
    assert!(by("8Gb").banks() >= 16);
    assert!(by("8H-8Gb").sid_bits == 1 && by("12H-8Gb").sid_bits == 2);
    // the 4 Gb channel has 14 row address bits (RA0..RA13)
    assert_eq!(by("4Gb").row_bits, 14);
}
