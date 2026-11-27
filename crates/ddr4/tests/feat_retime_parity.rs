// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CA parity behind the frame re-timers: CAL delays CS_n by tCAL and gear-down samples every second edge, and the
//! parity check must run on the frame the DRAM actually decodes (the re-timers are registered before the CRC / parity
//! / MPR / ... set, `features::add_retimers` then `features::add_all`).

mod common;
mod featutil;
use common::feat::*;
use common::*;
use ddr4::features::gear_down::{GearDown, Mode};
use ddr4::{BankState, Bits, Density, Rule, Width, features, mr};
use featutil::*;

fn harness(bin: &str, tck: u32) -> Harness {
    let mut h = Harness::fast_at(Width::X8, Density::Gb8, bin, tck);
    features::add_retimers(&mut h.dev);
    features::add_all(&mut h.dev);
    h
}

fn pulse(h: &mut Harness) -> u64 {
    h.tick_raw(Cmd::Des, |p| p.cs_n = Bits::known(0))
}

/// `c` under CAL with parity: CS_n pulse, then the command pins with PAR `cal` edges later.
fn cal_cmd_par(h: &mut Harness, cal: u64, c: Cmd, ex: Ex) -> u64 {
    h.cs_high = true;
    pulse(h);
    for _ in 1..cal {
        h.tick(Cmd::Des);
    }
    h.tick_ex(c, ex)
}

#[test]
fn parity_is_checked_on_the_command_cs_n_delayed_by_cal() {
    for bad in [false, true] {
        let mut h = harness("DDR4-2400R", 833);
        h.init(&MrSetup::default());
        h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", 2));
        h.assert_clean();
        let cal = 5u64;
        let m = h.mrs_set(4, |op| {
            mr::encode_field(mr::field(4, "CS to CMD"), op, 3)
        });
        h.cs_high = true;
        let tmod_cal = nck(&h, "tMOD") + cal + h.dev.latency().pl as u64;
        h.until(m + tmod_cal + 2);
        let ex = if bad { Ex::bad_par() } else { Ex::default() };
        let a = cal_cmd_par(&mut h, cal, act0(), ex);
        h.des(30);
        let parity = h.rules().contains(&Rule::ca_parity_error);
        assert_eq!(parity, bad, "{}", h.fmt_viol());
        if bad {
            assert_eq!(h.dev.bank_state(0, 0), BankState::Idle, "the erroneous ACT is ignored");
        } else {
            h.assert_clean();
            assert_ne!(h.dev.bank_state(0, 0), BankState::Idle);
            let _ = a;
        }
    }
}

fn static_cmd(h: &mut Harness, c: Cmd, setup: u64, hold: u64) -> u64 {
    h.cs_high = true;
    for _ in 0..setup {
        h.tick(c);
    }
    h.cs_high = false;
    let e = h.tick(c);
    h.cs_high = true;
    for _ in 0..hold {
        h.tick(c);
    }
    h.cs_high = false;
    e
}

#[test]
fn parity_is_checked_on_even_edges_in_gear_down_only() {
    for bad in [false, true] {
        let mut h = harness("DDR4-3200AA", 625);
        h.init(&MrSetup::default());
        h.assert_clean();
        let c = mrs_with(&h, 3, |op| op | 8);
        let m = static_cmd(&mut h, c, 2, 2);
        let s = m + nck(&h, "tSYNC_GEAR");
        h.until(s - 2);
        static_cmd(&mut h, Cmd::Nop, 2, 2);
        assert!(matches!(h.dev.feature::<GearDown>().unwrap().mode(), Mode::TwoN { .. }));
        // enable parity (PL = 6, even) in 2N after tCMD_GEAR
        h.until(s + nck(&h, "tCMD_GEAR"));
        let cmd = mrs_with(&h, 5, |op| set(op, 5, "C/A Parity Latency", 3));
        h.tick(cmd);
        h.tick(cmd);
        h.assert_clean();
        let tmod_par = nck(&h, "tMOD") + h.dev.latency().pl as u64;
        let mut at = h.dev.cycle() + tmod_par + 2;
        at += (at - s) % 2;
        h.until(at);
        // ACT on an even (sampled) edge with its PAR; the held second clock carries a wrong PAR that must not count
        h.tick_ex(act0(), if bad { Ex::bad_par() } else { Ex::default() });
        h.tick_ex(act0(), Ex::bad_par());
        h.des(40);
        let parity = h.rules().contains(&Rule::ca_parity_error);
        assert_eq!(parity, bad, "{}", h.fmt_viol());
        if !bad {
            h.assert_clean();
            assert_ne!(h.dev.bank_state(0, 0), BankState::Idle);
        }
    }
}
