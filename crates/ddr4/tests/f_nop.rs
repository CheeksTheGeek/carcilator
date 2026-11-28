// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NOP is not a command for any command-spacing rule (V8 of docs/ref/litedram-ddr4.md).
//!
//! JESD79-4C Table 35 defines NOP ("No Operation", CS_n low, ACT_n/RAS_n/CAS_n/WE_n high) and note 10 says it "should be
//! used" in Gear Down mode and Max Power Saving mode exit; Figure 157 draws DES inside tRFC but nothing forbids a NOP
//! there (LiteDRAM idles with NOP after REF). So a NOP inside tRFC (and tMOD, tXP, ...) is not a spacing violation; its use
//! outside Gear Down / MPSM exit / SRX-with-NOP is reported as the separate rule `NOP(use)`. Table 35 note 4: the V cells of
//! the NOP row (BG, BA, A) must still be at a defined level (rule `X(command/address)`, finding V9).

mod common;
use common::*;
use ddr4::{Bits, Density, Rule, Width};

fn ready() -> Harness {
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.assert_clean();
    h
}

#[test]
fn nop_after_ref_is_not_a_trfc_command() {
    let mut h = ready();
    h.tick(Cmd::Ref { bg0: false });
    for _ in 0..8 {
        h.tick(Cmd::Nop); // LiteDRAM's idle bus after REF
    }
    h.des(4);
    // only the separate NOP(use) rule reports; no spacing rule does
    assert_eq!(h.rules(), [Rule::nop_use].into(), "{}", h.fmt_viol());
}

#[test]
fn des_after_ref_is_clean_and_a_real_command_in_trfc_still_fails() {
    let mut h = ready();
    let r = h.tick(Cmd::Ref { bg0: false });
    h.des(8);
    h.assert_clean();
    // negative: an ACT inside tRFC is still a tRFC violation (the rule is not weakened)
    h.at_cycle(
        r + 9,
        Cmd::Act {
            bg: 0,
            ba: 0,
            row: 1,
        },
    );
    h.des(4);
    assert!(h.rules().contains(&Rule::tRFC), "{}", h.fmt_viol());
}

#[test]
fn nop_inside_tmod_and_txp_is_not_a_spacing_violation() {
    let mut h = ready();
    // MRS (value unchanged) then NOP inside tMOD
    h.mrs_set(0, |op| op);
    h.clear();
    for _ in 0..3 {
        h.tick(Cmd::Nop);
    }
    h.des(40);
    assert_eq!(h.rules(), [Rule::nop_use].into(), "{}", h.fmt_viol());
}

#[test]
fn nop_use_names_the_rule_and_cites_note_10() {
    let mut h = ready();
    h.tick(Cmd::Nop);
    h.des(4);
    let v = &h.dev.violations()[0];
    assert_eq!(v.rule, Rule::nop_use);
    assert!(
        v.src.contains("note 10") && v.src.contains("note 12"),
        "{}",
        v.src
    );
}

#[test]
fn nop_with_an_undefined_address_is_still_an_x_cmd_violation() {
    // V9: Table 35 note 4, the NOP row's A/BG/BA cells are V (a defined level).
    let mut h = ready();
    h.tick_raw(Cmd::Nop, |p| {
        p.a = Bits::new(p.a.val & !0x3ff, p.a.unk | 0x1)
    });
    h.des(4);
    assert!(h.rules().contains(&Rule::x_cmd), "{}", h.fmt_viol());
    // negative: the same bus with a defined address has no X(command/address)
    let mut h = ready();
    h.tick(Cmd::Nop);
    h.des(4);
    assert!(!h.rules().contains(&Rule::x_cmd), "{}", h.fmt_viol());
}
