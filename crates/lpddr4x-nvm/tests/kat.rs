// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-LP4NVM: known answers typed by hand from JESD326-4A against the generated tables and the model.
mod common;
use common::*;
use lpddr4x_nvm::command::{decode_first, First};
use lpddr4x_nvm::generated::{CMD_ROWS, SOURCE_HASHES, TIMING_ROWS};
use lpddr4x_nvm::rules::{ParamUse, Rule, classify_param};
use lpddr4x_nvm::spec::Proto;
use lpddr4x_nvm::timing::Limit;
use lpddr4x_nvm::{BlSupport, Bits, ReadProto};

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, x| (h ^ *x as u64).wrapping_mul(0x100_0000_01B3))
}

#[test]
fn generated_tables_match_toml() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/ref/lpddr4x-nvm");
    for (f, h) in SOURCE_HASHES {
        let raw = std::fs::read(dir.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
        assert_eq!(fnv(&raw), *h, "{f} changed since generated.rs was generated (run tools/lpddr4x-nvm/gen_tables.py)");
    }
}

#[test]
fn every_timing_row_is_a_rule_or_a_documented_non_check() {
    let mut seen = std::collections::BTreeSet::new();
    for r in TIMING_ROWS {
        if seen.insert(r.name) {
            let u = classify_param(r.name).unwrap_or_else(|| panic!("timing.toml parameter {} has no classification", r.name));
            if let ParamUse::Gap(why) = u {
                assert!(!why.is_empty());
            }
        }
    }
    assert!(seen.len() >= 100, "{} parameters", seen.len());
}

#[test]
fn every_rule_is_cited_and_named_once() {
    let mut ids = std::collections::BTreeSet::new();
    for r in Rule::ALL {
        assert!(r.src().starts_with("JESD326-4A") || r.src().starts_with("docs/design"), "{:?} has no citation", r);
        assert!(!r.name().is_empty());
        assert!(ids.insert(r.id()), "duplicate id {}", r.id());
        assert_eq!(Rule::by_id(r.id()), Some(*r));
    }
}

/// (name, protocol set, minimum as Limit at tCK 625 ps with the default MSV values tRCD 30 ns / tRC 40 ns / tSPR 100 us).
fn limit_table() -> Vec<(&'static str, ReadProto, Limit)> {
    use ReadProto::*;
    let l = Limit::new;
    vec![
        ("tXP", Modified, l(7_500, 5)),
        ("tRC", Legacy, l(40_000, 8)),
        ("tRC", ModifiedPre, l(40_000, 10)),
        ("tRCD", Legacy, l(0, 4)),
        ("tRCD", Modified, l(30_000, 4)),
        ("tRRD", Legacy, l(0, 4)),
        ("tRRD", ModifiedPre, l(0, 6)),
        ("tRCN", Nvr, l(40_000, 8)),
        ("tINIT1", Modified, l(1_000_000, 0)),
        ("tINIT2", Modified, l(10_000, 0)),
        ("tINIT3", Modified, l(400_000_000, 0)),
        ("tINIT4", Modified, l(0, 5)),
        ("tINIT5", Modified, l(2_000_000, 0)),
        ("tZQCAL", Modified, l(1_000_000, 0)),
        ("tZQLAT", Modified, l(30_000, 8)),
        ("tZQRESET", Modified, l(50_000, 3)),
        ("tLP4RH", Modified, l(20_000, 0)),
        ("tLP4RP", Modified, l(100_000, 0)),
        ("tPW_RST", Modified, l(200_000, 0)),
        ("tCKE_DEVRST", Modified, l(10_000, 0)),
        ("tSPR", Modified, l(100_000_000, 0)),
        ("tMRR", Modified, l(0, 8)),
        ("tMRW", Modified, l(10_000, 10)),
        ("tMRD", Modified, l(14_000, 10)),
        ("tDStrain", Modified, l(2_000, 0)),
        ("tDHtrain", Modified, l(2_000, 0)),
        ("tDQSCKE", Modified, l(10_000, 0)),
        ("tCAENT", Modified, l(250_000, 0)),
        ("tCS_VREF", Modified, l(0, 2)),
        ("tCKCKEH", Modified, l(1_750, 3)),
        ("tCKPSTCS", Modified, l(7_500, 5)),
        ("tXCBT_Short", Modified, l(200_000, 5)),
        ("tXCBT_Long", Modified, l(250_000, 5)),
        ("tFC_Short", Modified, l(200_000, 0)),
        ("tFC_Long", Modified, l(250_000, 0)),
        ("tCKFSPE", Modified, l(7_500, 4)),
        ("tSDO", Modified, l(20_000, 12)),
        ("tCKE", Modified, l(7_500, 4)),
        ("tCMDCKE", Modified, l(1_750, 3)),
        ("tCKELCK", Modified, l(5_000, 5)),
        ("tCSCKE", Modified, l(1_750, 0)),
        ("tCKELCS", Modified, l(5_000, 5)),
        ("tCSCKEH", Modified, l(1_750, 0)),
        ("tCKEHCS", Modified, l(7_500, 5)),
        ("tMRWCKEL", Modified, l(14_000, 10)),
        ("tSPI_CK", Modified, l(10_000, 0)),
        ("tCSHI_1", Modified, l(100_000, 0)),
        ("tCSHI_2", Modified, l(100_000, 0)),
        ("tCKLCSL", Modified, l(8_000, 0)),
        ("tCSLCKH", Modified, l(8_000, 0)),
        ("tCKLCSH", Modified, l(8_000, 0)),
        ("tCSHCKH", Modified, l(8_000, 0)),
        ("tISU", Modified, l(2_000, 0)),
        ("tIHD", Modified, l(2_000, 0)),
    ]
}

#[test]
fn limits_equal_the_printed_tables_at_two_clocks() {
    for (rate, tck) in [(3200u32, 625u32), (4266, 468), (533, 3750)] {
        for (name, proto, want) in limit_table() {
            let cfg = cfg_for(proto, bls_for(proto), 256, rate, tck);
            let tim = lpddr4x_nvm::Timings::resolve(&cfg);
            assert_eq!(tim.min(name), want, "{name} {proto:?} at {rate}");
        }
    }
}

fn bls_for(p: ReadProto) -> BlSupport {
    if p == ReadProto::Legacy { BlSupport::Both } else { BlSupport::Bl16 }
}

#[test]
fn maxima_of_the_settling_times() {
    let cfg = cfg_for(ReadProto::Modified, BlSupport::Bl16, 256, 3200, 625);
    let t = lpddr4x_nvm::Timings::resolve(&cfg);
    for (n, ps) in [("tVRCG_ENABLE", 200_000), ("tVRCG_DISABLE", 100_000), ("VREF_time-Short", 100_000), ("VREF_time_Middle", 200_000), ("VREF_time-Long", 250_000), ("tVREFCA_LONG", 250_000), ("tVREFCA_SHORT", 100_000)] {
        assert_eq!(t.max(n), Limit::new(ps, 0), "{n}");
    }
}

#[test]
fn read_latency_bands_of_table_63() {
    assert_eq!(lpddr4x_nvm::mr::RL_BY_CODE, [6, 12, 16, 22, 28, 32, 36, 40]);
    let g = lpddr4x_nvm::generated::GRADES;
    let rl: Vec<u8> = g.iter().map(|x| x.rl).collect();
    assert_eq!(rl, vec![6, 12, 16, 22, 28, 32, 36, 40]);
    let tck: Vec<u32> = g.iter().map(|x| x.tck_min_ps).collect();
    assert_eq!(tck, vec![3750, 1875, 1250, 938, 750, 625, 536, 468]);
}

#[test]
fn burst_order_of_tables_16_and_17() {
    use lpddr4x_nvm::memory::burst_beat;
    let seq = |bl: u32, start: u32| -> Vec<u32> { (0..bl).map(|i| burst_beat(bl, start, i)).collect() };
    assert_eq!(seq(16, 0), (0..16).collect::<Vec<_>>());
    assert_eq!(seq(16, 8), (8..16).chain(0..8).collect::<Vec<_>>());
    assert_eq!(seq(16, 4), (4..16).chain(0..4).collect::<Vec<_>>());
    assert_eq!(seq(32, 0), (0..32).collect::<Vec<_>>());
    assert_eq!(seq(32, 16), (16..32).chain(0..16).collect::<Vec<_>>());
}

#[test]
fn temperature_code_of_table_84() {
    use lpddr4x_nvm::mr::temp_code;
    assert_eq!(temp_code(-40), 1);
    assert_eq!(temp_code(25), 66);
    assert_eq!(temp_code(85), 126);
    assert_eq!(temp_code(-41), 0);
}

#[test]
fn every_first_cycle_decodes_to_its_row_in_its_own_set() {
    for proto in [ReadProto::Legacy, ReadProto::Modified, ReadProto::ModifiedPre, ReadProto::Nvr] {
        let set = proto.cmd_set(16);
        let mut n = 0;
        for r in CMD_ROWS.iter().filter(|r| lpddr4x_nvm::command::in_set(r.proto, set)) {
            if r.abbr.ends_with('2') || r.abbr == "DES" || r.abbr == "NOP" {
                continue; // a second cycle is recognised only after its first
            }
            let c1 = Bench::enc(&r.c1, &lpddr4x_nvm::command::Fields::default());
            match decode_first(set, &c1) {
                First::Row(x) => assert_eq!(x.abbr, r.abbr, "{proto:?}: {} decodes as {}", r.abbr, x.abbr),
                other => panic!("{proto:?}: {} decodes as {:?}", r.abbr, other),
            }
            n += 1;
        }
        assert!(n >= 4, "{proto:?}: only {n} rows");
    }
    let _ = Proto::Common;
}

#[test]
fn rd_dq_calibration_bit_order_of_table_79() {
    let cfg = cfg_for(ReadProto::Modified, BlSupport::Bl16, 256, 3200, 625);
    let mut b = Bench::up(cfg);
    b.mpc_dqcal();
    b.des(80);
    let beats = b.beats();
    assert_eq!(beats.len(), 16);
    // MR32 = 5Ah then MR40 = 3Ch, least significant bit first on every DQ, inverted on the DQs of the default MR15 / MR20 masks (55h)
    let want: Vec<u16> = (0..8).map(|k| (0x5A >> k) & 1).chain((0..8).map(|k| (0x3C >> k) & 1)).collect();
    for (k, w) in want.iter().enumerate() {
        let dq = beats[k].0;
        assert_eq!(dq, if *w == 1 { 0xFFFF ^ 0x5555 } else { 0x5555 }, "beat {k}");
    }
}

#[test]
fn cbt_reflects_ca_on_dq13_to_dq8_table_71() {
    let cfg = cfg_for(ReadProto::Modified, BlSupport::Bl16, 256, 3200, 625);
    let mut b = Bench::up(cfg);
    b.p.dqs_t = Bits::new(0, 0b10);
    b.p.dqs_c = Bits::new(1, 0b10);
    b.ev();
    b.idle(50_000);
    b.mrw(13, 0x01);
    b.idle(60_000);
    b.quiet(3);
    b.advance_to(b.t + 80);
    b.cke_set(false);
    let f = b.t;
    b.advance_to(f + 300_000);
    b.p.dq = Bits::new(0x1D, 0xFF80);
    b.ev();
    b.advance_to(f + 310_000);
    b.p.dqs_t = Bits::new(1, 0b10);
    b.p.dqs_c = Bits::new(0, 0b10);
    b.ev();
    b.advance_to(f + 700_000);
    b.quiet(1);
    let o = b.cycle(true, 0b10_0110);
    // the capture is reflected asynchronously after the rising edge
    let _ = o;
    let out = b.out;
    assert_eq!((out.dq.val >> 8) & 0x3F, 0b10_0110, "DQ[13:8] = CA[5:0]");
    assert_eq!(out.dq_oe & 0x3F00, 0x3F00);
}
