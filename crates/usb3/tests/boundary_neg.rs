// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SuperSpeedPlus negotiation limit pairs (LBPM burst spacing, the number of logic values in an LBPM, the idle after an end-of-SCD burst, the symbol rate after
//! the negotiation). Written after a mutation run (tools/mutate, docs/ref/usb3/mutation-report.md) showed the model-driven tests left them free.

mod negneg;

use negneg::N;
use usb3::Rule;
use usb3::mac::TICK_PS;
use usb3::neg::*;

fn has(ids: &[&'static str], r: Rule) -> bool {
    ids.contains(&r.id())
}

/// Burst-to-burst spacing inside an LBPM: tPWM 2.0..2.4 us; after a delimiter 2 x tPWM = 4.0..4.8 us.
#[test]
fn lbpm_spacing_limits() {
    let after_delim = |gap: u64| {
        let mut n = N::new();
        n.burst(0, 1_000_000, PWM_PS);
        n.burst(0, 1_000_000 + gap, lbps_burst_ps(Lb::Zero));
        has(&n.run(100_000_000).0, Rule::LbpmFormat)
    };
    // the checker's time base is the 2 ns Gen 1 tick, so the spacings that exist are multiples of 2000 ps and the limits are tested at the tick on either side
    assert!(after_delim(3_998_000) && !after_delim(4_000_000) && !after_delim(4_800_000) && after_delim(4_802_000));
    let after_bit = |gap: u64| {
        let mut n = N::new();
        n.burst(0, 1_000_000, PWM_PS);
        n.burst(0, 5_400_000, lbps_burst_ps(Lb::Zero));
        n.burst(0, 5_400_000 + gap, lbps_burst_ps(Lb::Zero));
        has(&n.run(100_000_000).0, Rule::LbpmFormat)
    };
    assert!(after_bit(1_998_000) && !after_bit(2_000_000) && !after_bit(2_400_000) && after_bit(2_402_000));
    // 10 us after the previous burst the message is over: the spacing is not judged (the limit itself is a gap, not a spacing)
    let gap = |g: u64| {
        let mut n = N::new();
        n.burst(0, 1_000_000, PWM_PS);
        n.burst(0, 1_000_000 + g, lbps_burst_ps(Lb::Zero));
        has(&n.run(100_000_000).0, Rule::LbpmFormat)
    };
    assert!(gap(9_998_000) && !gap(10_000_000));
}

/// A burst in the LBPM phase that is neither a logic value nor a delimiter, and an LBPM of more than eight logic values.
#[test]
fn lbpm_burst_class_and_length_of_the_message() {
    let mut n = N::new();
    n.burst(0, 1_000_000, PWM_PS);
    n.burst(0, 5_400_000, 100_000); // 100 ns
    assert!(has(&n.run(100_000_000).0, Rule::LbpmFormat), "an LBPS burst of 100 ns");
    for (bits, bad) in [(8u32, false), (9, true)] {
        let mut n = N::new();
        n.burst(0, 1_000_000, PWM_PS);
        let mut t = 5_400_000;
        for _ in 0..bits {
            n.burst(0, t, lbps_burst_ps(Lb::Zero));
            t += PWM_PS;
        }
        assert_eq!(has(&n.run(t + 100_000_000).0, Rule::LbpmFormat), bad, "{bits} logic values");
    }
}

/// An SCD train that is not whole SCD1 / SCD2 units: four values that are neither.
#[test]
fn scd_unit_must_be_scd1_or_scd2() {
    let mut n = N::new();
    let t = n.scd(0, 1_000_000, &[false; 4]);
    n.end_scd(0, t, END_SCD_BURST_PS);
    assert!(has(&n.run(t + 200_000_000).0, Rule::ScdFormat));
    let mut n = N::new();
    let t = n.scd(0, 1_000_000, &SCD1);
    n.end_scd(0, t, END_SCD_BURST_PS);
    assert!(!has(&n.run(t + 200_000_000).0, Rule::ScdFormat));
}

/// After an end-of-SCD burst the line is idle for at least 28 us.
#[test]
fn idle_after_end_of_scd_is_28_us() {
    let run = |gap: u64| {
        let mut n = N::new();
        let t = n.scd(0, 1_000_000, &SCD1);
        let e = n.end_scd(0, t, END_SCD_BURST_PS);
        n.burst(0, e + gap, 1_000_000);
        has(&n.run(e + gap + 100_000_000).0, Rule::ScdEnd)
    };
    assert!(run(END_SCD_MIN_PS - 2000) && !run(END_SCD_MIN_PS));
}

/// After the negotiation the symbols come at the negotiated rate: a spacing that differs and is below four Gen 1 ticks is a violation.
#[test]
fn symbol_spacing_window() {
    let run = |step: u64| {
        let mut n = N::new();
        n.symbols(0, 1_000_000, 4, step, false);
        has(&n.run(1_000_000 + 10 * step.max(TICK_PS)).0, Rule::NegRate)
    };
    assert!(!run(TICK_PS));
    assert!(run(TICK_PS + 1) && run(4 * TICK_PS - 1) && !run(4 * TICK_PS) && run(TICK_PS - 1));
}
