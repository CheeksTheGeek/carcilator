// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per UART rule (line rules by driving the checker from the transmitter model with one defect, software rules
//! through the 16550 model), each with a clean twin.

use periph::uart::checker::{Checker, CheckerCfg, Rule};
use periph::uart::tx::{CharFault, Item, Tx, TxCfg};
use periph::uart::mirror::Mirror16550;
use periph::uart::u16550::{Pins16550, U16550};
use periph::uart::{Format, Parity, Stop};
use periph::{NS, Ps, US};

const BIT: Ps = 1_000 * NS; // 1 Mbaud

fn run_line(fmt: Format, ppm: i64, items: &[Item], allow_break: bool, tail: Ps) -> Vec<Rule> {
    let mut tx = Tx::new(TxCfg { bit_ps: BIT, ppm, format: fmt });
    for i in items {
        tx.push(i.clone());
    }
    let mut cfg = CheckerCfg::new(BIT, fmt);
    cfg.allow_break = allow_break;
    let mut ck = Checker::new(cfg);
    let mut t: Ps = 10 * US;
    let mut level = true;
    ck.eval(0, true);
    loop {
        let l = tx.eval(t);
        if l != level {
            level = l;
            ck.eval(t, l);
        } else {
            ck.eval(t, l);
        }
        match tx.wake() {
            Some(w) => t = w.max(t + 1),
            None => break,
        }
    }
    // let the checker see the idle line for a while (stop-bit and break judgement)
    ck.eval(t + tail, level);
    ck.take_violations().into_iter().map(|v| v.rule).collect()
}

/// The mirror against a "device" that is a second model instance, with one mutation of the device's observable behaviour:
/// ThreEarly = INTRPT raised at once instead of after the one-character delay; ThreLate = INTRPT never raised;
/// IntrIdentification = a wrong IIR value; StatusRegisters = a wrong LSR value.
fn mirror_scene(rule: Rule, m: bool) -> Vec<Rule> {
    const CLK: Ps = 10_000;
    let bit: Ps = 2 * 16 * CLK;
    let mut mi = Mirror16550::new(CLK, 2 * bit);
    let mut dut = U16550::new(CLK);
    let mut t: Ps = 0;
    for (a, v) in [(3u8, 0x83u8), (0, 2), (1, 0), (3, 0x03), (2, 0x01), (1, 0x02)] {
        t += 1_000;
        mi.write(t, a, v);
        dut.write(t, a, v);
    }
    // the IIR read clears the interrupt that enabling THRE with an empty FIFO raised
    t += 1_000;
    let e = mi.read_begin(t, 2);
    let d = dut.read(t, 2);
    mi.read_end(t, e, d);
    let t0 = t + 10 * bit;
    let pins = Pins16550::default();
    let mut now = t;
    while now < t0 {
        now += bit / 4;
        let o = dut.eval(now, pins);
        mi.observe(now, pins, o.intr, o);
    }
    mi.write(t0, 0, 0x55);
    dut.write(t0, 0, 0x55);
    let end = t0 + 20 * bit;
    while now < end {
        now += bit / 16;
        let o = dut.eval(now, pins);
        let intr = match (rule, m) {
            (Rule::ThreEarly, true) => now > t0,
            (Rule::ThreLate, true) => false,
            _ => o.intr,
        };
        mi.observe(now, pins, intr, o);
    }
    let (a, flip) = match rule {
        Rule::IntrIdentification => (2, if m { 0x04 } else { 0 }),
        Rule::StatusRegisters => (5, if m { 0x01 } else { 0 }),
        _ => (7, 0),
    };
    let e = mi.read_begin(now, a);
    let d = dut.read(now, a) ^ flip;
    mi.read_end(now, e, d);
    let (v, mism) = mi.take();
    assert!(mism.is_empty(), "{mism:?}");
    v.into_iter().map(|v| v.rule).collect()
}

fn scen(rule: Rule, m: bool) -> Vec<Rule> {
    let n81 = Format::N81;
    let even = Format { data_bits: 8, parity: Parity::Even, stop: Stop::One };
    let ch = |d: u8, f: CharFault| Item::Char(d, f);
    match rule {
        Rule::StopBit => run_line(n81, 0, &[ch(0x55, if m { CharFault::BadStop } else { CharFault::None }), ch(0xA3, CharFault::None)], false, 20 * BIT),
        Rule::Parity => run_line(even, 0, &[ch(0x55, if m { CharFault::BadParity } else { CharFault::None })], false, 20 * BIT),
        // 4 % slow: the last edge of a character is 0.36 bit off: beyond 3 % of its position plus one 16x tick
        Rule::BitTime => run_line(n81, if m { 40_000 } else { 0 }, &[ch(0x01, CharFault::None)], false, 20 * BIT),
        Rule::StopTime => run_line(
            n81,
            0,
            &[ch(0x55, if m { CharFault::ShortStop(4) } else { CharFault::None }), ch(0x55, CharFault::None)],
            false,
            20 * BIT,
        ),
        Rule::BreakUnexpected => run_line(n81, 0, &[Item::Break(20)], !m, 20 * BIT),
        Rule::ThrOverflow => {
            let mut u = U16550::new(542_535);
            u.write(0, 3, 0x83);
            u.write(0, 0, 1);
            u.write(0, 1, 0);
            u.write(0, 3, 0x03);
            // FIFO mode: 16 characters fit, the 17th does not (the first character leaves the FIFO for the shift register at once,
            // so 17 bytes are held; the 18th overflows)
            u.write(0, 2, 0x01);
            let n = if m { 18 } else { 17 };
            for i in 0..n {
                u.write(10, 0, i as u8);
            }
            u.take_violations().into_iter().map(|v| v.rule).collect()
        }
        Rule::RbrUnderrun => {
            let mut u = U16550::new(542_535);
            u.write(0, 3, 0x83);
            u.write(0, 0, 1);
            u.write(0, 3, 0x03);
            if m {
                u.read(10, 0);
            } else {
                let _ = u.read(10, 5);
            }
            u.take_violations().into_iter().map(|v| v.rule).collect()
        }
        Rule::ThreEarly | Rule::ThreLate | Rule::IntrIdentification | Rule::StatusRegisters => mirror_scene(rule, m),
        Rule::DivisorZero => {
            let mut u = U16550::new(542_535);
            if !m {
                u.write(0, 3, 0x83);
                u.write(0, 0, 1);
                u.write(0, 3, 0x03);
            }
            u.write(10, 0, 0x55);
            u.eval(20, Default::default());
            u.take_violations().into_iter().map(|v| v.rule).collect()
        }
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &rule in Rule::ALL {
        let clean = scen(rule, false);
        assert!(clean.is_empty(), "{rule:?}: the clean twin must not violate anything, got {clean:?}");
        let bad = scen(rule, true);
        assert!(!bad.is_empty(), "{rule:?}: the mutation was not caught");
        assert!(bad.iter().all(|r| *r == rule), "{rule:?}: only its own rule may fire, got {bad:?}");
    }
}

#[test]
fn every_format_is_clean_and_decoded() {
    for bits in 5..=8u8 {
        for parity in [Parity::None, Parity::Odd, Parity::Even, Parity::Mark, Parity::Space] {
            for stop in [Stop::One, Stop::OnePointFive, Stop::Two] {
                let f = Format { data_bits: bits, parity, stop };
                let items: Vec<Item> = (0..6u8).map(|i| Item::Char(i.wrapping_mul(37).wrapping_add(5) & f.mask(), CharFault::None)).collect();
                let v = run_line(f, 0, &items, false, 20 * BIT);
                assert!(v.is_empty(), "{f:?}: {v:?}");
            }
        }
    }
}

/// A transmitter 2.9 % fast or slow is accepted; the same line at the limit of the tolerance still decodes every character.
#[test]
fn baud_error_inside_the_tolerance_is_clean() {
    for ppm in [-29_000, -10_000, 10_000, 29_000] {
        let items: Vec<Item> = (0..8u8).map(|i| Item::Char(i.wrapping_mul(53), CharFault::None)).collect();
        let v = run_line(Format::N81, ppm, &items, false, 20 * BIT);
        assert!(v.is_empty(), "ppm {ppm}: {v:?}");
    }
}
