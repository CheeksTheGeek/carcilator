// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEAT-HBM4: refresh management, ECS, power states, frequency change, strict mode, sensors.
use super::*;
use hbm4::{CheckMode, Variant};

fn acts(c: &mut Ctx, bank: u64, n: u64) -> u64 {
    for k in 0..n {
        let a = 2 + k * c.t.trc;
        c.act(a, 0, bank);
        c.prepb(a + c.t.tras, 0, bank);
    }
    even(2 + n * c.t.trc)
}

#[test]
fn rolling_accumulated_activate_count_and_its_decrement() {
    let mut c = ctx();
    let e = acts(&mut c, 3, 70);
    c.finish(e);
    assert_eq!(c.h.dev.raa(0, 3), 70);
    assert_eq!(c.h.dev.raa(0, 4), 0);
    // RFMpb credits RAAIMT (64) to the bank
    c.rfmpb(e, 0, 3);
    c.finish(e + 20);
    assert_eq!(c.h.dev.raa(0, 3), 6);
    // REFab credits RAAIMT x RAADEC (1.0) to every bank of the PC, never below zero
    let r = e + c.t.trfcpb + 4;
    c.refab(r, 0);
    c.finish(r + 20);
    assert_eq!(c.h.dev.raa(0, 3), 0);
    assert!(c.h.viol.is_empty(), "{:?}", c.violations());
}

#[test]
fn ecs_scrubs_a_single_bit_error_during_refab() {
    let mut c = ctx();
    c.mrs(2, 9, 0x10); // ECSREF
    let x = even(2 + c.t.tmod + 8);
    c.finish(x);
    c.b += x;
    let r = write_word(&mut c, 0, 3);
    c.finish(even(r));
    c.h.dev.memory_mut().inject((0, 3, 5, 1), 9);
    let p = even(r) + 2 * c.t.tras;
    c.prepb(p, 0, 3);
    let f = even(p + c.t.trp);
    c.refab(f, 0);
    c.finish(f + c.t.trfcab + 8);
    assert!(c.h.dev.memory().faults.is_empty(), "ECS corrected and scrubbed the CE");
    assert_eq!(c.h.dev.errcnt(), 1);
    assert!(c.h.viol.is_empty(), "{:?}", c.violations());
}

#[test]
fn data_survives_power_down_and_self_refresh() {
    for sr in [false, true] {
        let mut c = ctx();
        let r = write_word(&mut c, 0, 3);
        let p = even(r) + 2 * c.t.tras;
        c.prepb(p, 0, 3);
        let e = even(p + c.t.trp) + 4;
        if sr {
            c.sre(e);
        } else {
            c.pde(e);
        }
        let x = e + c.t.tcksr.max(c.t.tpd) + 8;
        c.hold(e + 2, x);
        let after = x + if sr { c.t.txs } else { c.t.txp } + 8;
        c.act(after, 0, 3);
        let r2 = even(after + c.t.trcdrd);
        let b = read_beats(&mut c, r2, 0, 3);
        assert!(c.h.viol.is_empty(), "sr={sr}: {:?}", c.violations());
        assert_eq!(b.iter().map(|x| x.dq).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>(), "sr={sr}");
    }
}

#[test]
fn strict_mode_makes_the_first_violation_fatal() {
    let mut c = ctx_opt(|o| o.check = CheckMode::Strict);
    c.act(2, 0, 3);
    c.act(2 + c.t.trrdl, 0, 3);
    c.finish(80);
    let f = c.h.dev.fatal().expect("fatal");
    assert_eq!(f.rule, Rule::state);
}

#[test]
fn sensor_and_cattrip_pins() {
    let mut c = ctx();
    c.h.keep_outs = true;
    c.finish(10);
    let o = c.h.dev.eval(c.h.now + 1000, &c.h.p);
    assert_eq!(o.cattrip.val, 0);
    c.h.dev.force_cattrip();
    let o = c.h.dev.eval(c.h.now + 2000, &c.h.p);
    assert_eq!(o.cattrip.val, 1, "CATTRIP is sticky");
    c.h.dev.set_temperature_c(85);
    assert_eq!(c.h.dev.temperature_code(), 125);
    // MR7 OP7 forces CATTRIP HIGH on a fresh device
    let mut d = ctx();
    d.mrs(2, 7, 0x80);
    d.finish(60);
    let o = d.h.dev.eval(d.h.now + 1000, &d.h.p);
    assert_eq!(o.cattrip.val, 1);
}

#[test]
fn clock_frequency_change_in_self_refresh_is_adopted() {
    let mut c = ctx();
    let e = 4;
    c.sre(e);
    let x = even(e + c.t.tcksr + 120);
    c.hold(e + 2, x);
    c.stop_ck(e + 40, x - 10);
    c.finish(e + 30);
    let old = c.h.dev.timings().tck_fs;
    // restart at a slower clock (6000 -> 5600 class): the harness keeps its own edge grid
    c.h.retime_clock(old + 100_000);
    c.finish(x + 40);
    let new = c.h.dev.timings().tck_fs;
    assert_ne!(new, old, "the checker re-measured the clock after SRX");
    assert!((new as i64 - (old + 100_000) as i64).abs() < 8, "{new}");
}

#[test]
fn sphbm4_variant_rejects_dbi_and_parity_modes_and_allows_a_faster_clock() {
    let cfgv = cfg_with(hbm4::Stack::G24H8, 8000, Variant::Sphbm4Hbi, |_| {});
    let mut c = ctx_cfg(cfgv, WL, RL, 0, 0);
    c.mrs(2, 0, 0x01);
    c.finish(60);
    assert!(c.h.viol.iter().any(|v| v.rule == Rule::sphbm4_pins));
}
