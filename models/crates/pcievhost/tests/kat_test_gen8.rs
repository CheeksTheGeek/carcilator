// SPDX-License-Identifier: GPL-3.0-or-later
//! Known-answer tests of the Gen8 (256 GT/s) additions: the TS data-rate identifier encoding/decoding, rate negotiation with
//! older partners, the constants' non-collision, and the SI loss scaling. NEW (no C test exists); the expected values are the
//! literals of docs/design/pcie-gen8.md, pinned here, not recomputed from the implementation.
#![allow(clippy::excessive_precision)]

use pcievhost::consts as k;
use pcievhost::gen6_nego::{gen6_is_flit_mode, gen6_negotiate_rate, gen6_rate_downshift};
use pcievhost::gen8::{CONFIG_DATA_RATE_GEN8, TS_DATA_RATE_GEN8};
use pcievhost::ltssm_rate::*;
use pcievhost::si::codec_si::{si_init, SiNodeState};
use pcievhost::si::gen7::{si_gen7_eval, si_gen7_loss_scale, SiGen7Result};
use pcievhost::si::gen8::*;
use pcievhost::skp_sched::{skp_encoding_for_rate, skp_os_alternates, skp_sched_interval_symbols, SkpEncoding};

const ALL: [PcieGen; 8] =
    [PcieGen::Gen1, PcieGen::Gen2, PcieGen::Gen3, PcieGen::Gen4, PcieGen::Gen5, PcieGen::Gen6, PcieGen::Gen7, PcieGen::Gen8];

#[test]
fn rate_id_literal_and_uniqueness() {
    assert_eq!(TS_DATA_RATE_GEN8, 0x37);
    assert_eq!(gen_to_ts_rate(PcieGen::Gen8), 0x37);
    let ids: Vec<i32> = ALL.iter().map(|g| gen_to_ts_rate(*g)).collect();
    assert_eq!(ids, [0x02, 0x06, 0x0E, 0x1E, 0x3E, 0x2F, 0x3F, 0x37]);
    for (i, a) in ids.iter().enumerate() {
        assert_eq!(a & !TS_DATA_RATE_MASK, 0, "id {a:#x} outside the 6-bit rate field");
        for b in &ids[i + 1..] {
            assert_ne!(a, b);
        }
    }
    // Flit Mode Supported (Symbol 4 bit 0) is set for exactly the flit rates Gen6/Gen7/Gen8.
    for g in ALL {
        assert_eq!(gen_to_ts_rate(g) & 1 != 0, g >= PcieGen::Gen6, "{g:?}");
    }
}

#[test]
fn decode_roundtrip_with_flag_bits() {
    for g in ALL {
        let id = gen_to_ts_rate(g);
        for flags in [0, TS_DATA_RATE_CHANGE_AUTO, TS_DATA_RATE_CHANGE_SPEED, TS_DATA_RATE_CHANGE_AUTO | TS_DATA_RATE_CHANGE_SPEED] {
            assert_eq!(ts_rate_to_gen(id | flags), g, "{g:?} flags {flags:#x}");
        }
        assert_eq!(is_gen6_plus(id), g >= PcieGen::Gen6, "{g:?}");
    }
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN8, 1, 1), 0xF7);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN8, 1, 0), 0xB7);
    assert_eq!(ts_rate_symbol(TS_DATA_RATE_GEN8, 0, 0), 0x37);
    // every other 6-bit encoding still decodes exactly as before (to Gen1 when unknown)
    let known = [0x02, 0x06, 0x0E, 0x1E, 0x3E, 0x2F, 0x3F, 0x37];
    for id in 0..=0x3F {
        if !known.contains(&id) {
            assert_eq!(ts_rate_to_gen(id), PcieGen::Gen1, "id {id:#x}");
        }
    }
}

#[test]
fn pre_gen8_decoders_see_gen1() {
    // The C reference (and so any pre-Gen8 engine) does not know 0x37: it decodes it as Gen1 (documented in the design doc).
    assert_eq!(unsafe { pcievhost_cref::ltssm_rate::cref_TsRateToGen(0x37) }, PcieGen::Gen1 as i32);
}

#[test]
fn negotiation_is_the_lower_rate() {
    for a in ALL {
        for b in ALL {
            let want = gen_to_ts_rate(a.min(b));
            assert_eq!(negotiate_rate(gen_to_ts_rate(a), gen_to_ts_rate(b)), want, "{a:?} {b:?}");
            assert_eq!(gen6_negotiate_rate(gen_to_ts_rate(a), gen_to_ts_rate(b)), want, "{a:?} {b:?}");
        }
    }
    // a Gen7-max partner pulls a Gen8 end down to Gen7, whichever side advertises what, with flag bits on the wire
    assert_eq!(negotiate_rate(0x37, 0x3F), 0x3F);
    assert_eq!(negotiate_rate(0x3F | 0x80, 0x37 | 0x40), 0x3F);
    assert_eq!(negotiate_rate(0x37, 0x37), 0x37);
    assert_eq!(negotiate_rate(0x37, 0x3E), 0x3E);
}

#[test]
fn flit_mode_downshift_and_skp() {
    assert_ne!(gen6_is_flit_mode(TS_DATA_RATE_GEN8), 0);
    assert_eq!(gen6_rate_downshift(0x37), 0x3F);
    assert_eq!(gen6_rate_downshift(0x3F), 0x2F);
    assert_eq!(skp_encoding_for_rate(0x37), SkpEncoding::Enc1b1b);
    assert_eq!(skp_os_alternates(0x37, 1), 0);
    assert_eq!(skp_sched_interval_symbols(0x37, 0), skp_sched_interval_symbols(0x3F, 0));
    assert_eq!(skp_sched_interval_symbols(0x37, 1), skp_sched_interval_symbols(0x2F, 1));
}

#[test]
fn config_selector_collides_with_nothing() {
    assert_eq!(CONFIG_DATA_RATE_GEN8, 202);
    // the C range of consts.rs is 0..=99 (CONFIG_MOD_TS_AP_DETAILS is its last); tl.rs takes 200 and 201
    assert_eq!(k::CONFIG_MOD_TS_AP_DETAILS, 99);
    assert!(!(0..=99).contains(&CONFIG_DATA_RATE_GEN8));
    assert_ne!(CONFIG_DATA_RATE_GEN8, pcievhost::tl::CONFIG_TL_PASSTHROUGH);
    assert_ne!(CONFIG_DATA_RATE_GEN8, pcievhost::tl::CONFIG_TL_FC_BY_CONSUMPTION);
}

#[test]
fn display_names() {
    let names: Vec<&str> = ALL.iter().map(|g| pcie_gen_name(*g)).collect();
    assert_eq!(names, ["Gen1", "Gen2", "Gen3", "Gen4", "Gen5", "Gen6", "Gen7", "Gen8"]);
    assert_eq!(pcie_gen_rate_str(PcieGen::Gen7), "128 GT/s");
    assert_eq!(pcie_gen_rate_str(PcieGen::Gen8), "256 GT/s");
}

#[test]
fn si_gen8_loss_scaling() {
    // IL(f) = L*(0.6*sqrt(f/fN)+0.4*f/fN) at f = 4 fN (Gen8 Nyquist over Gen6): 0.6*2 + 0.4*4 = 2.8 (hand-computed literal).
    assert!((si_gen8_loss_scale() - 2.8).abs() < 1e-12);
    assert!((si_gen8_nyquist_loss_db(4.0) - 11.2).abs() < 1e-12);
    assert_eq!(si_gen8_nyquist_loss_db(0.0), 0.0);
    // Gen7 literal (pinned in kat_test_si_gen7) and the Gen8/Gen7 ratio 2.8/1.6485281374238571 = 1.698485, which is
    // NOT the square of the Gen7 factor (2.7175...): the loss model is not multiplicative across octaves.
    assert!((si_gen7_loss_scale() - 1.6485281374238571).abs() < 1e-12);
    let ratio = si_gen8_loss_scale() / si_gen7_loss_scale();
    assert!((ratio - 1.698_484_81).abs() < 1e-7, "ratio {ratio}");
    assert!((ratio - si_gen7_loss_scale()).abs() > 0.04);
    assert_eq!(SI_GEN8_GT_PER_S, 2.0 * 128.0);
}

#[test]
fn si_gen8_eval_is_worse_than_gen7() {
    let mut sn = SiNodeState::new(0);
    si_init(&mut sn);
    let mut g7 = SiGen7Result::default();
    let mut g8 = SiGen8Result::default();
    si_gen7_eval(&mut sn, 0, 3.0, 0.0, 16, 0.04, &mut g7);
    si_gen8_eval(&mut sn, 0, 3.0, 0.0, 16, 0.04, &mut g8);
    assert!((g8.nyquist_loss_db - 8.4).abs() < 1e-9);
    assert!(g8.worst_eye_v < g7.worst_eye_v, "gen8 eye {} gen7 eye {}", g8.worst_eye_v, g7.worst_eye_v);
    assert!(g8.ber >= g7.ber);
    // deterministic: the same call twice gives the same result
    let mut again = SiGen8Result::default();
    si_gen8_eval(&mut sn, 0, 3.0, 0.0, 16, 0.04, &mut again);
    assert_eq!(g8, again);
}
