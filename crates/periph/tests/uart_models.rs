// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UART model-to-model runs: transmitter against the oversampling receiver in every format and sampling phase, baud tolerance, error
//! flags, break, glitch rejection; the 16550 register model: reset values, divisor and DLAB, loopback, FIFO and trigger levels,
//! interrupt identification, time-out, line and modem status.

use periph::uart::rx::{Rx, RxCfg};
use periph::uart::tx::{CharFault, Item, Tx, TxCfg};
use periph::uart::u16550::{Pins16550, U16550};
use periph::uart::{Format, Parity, Stop, bit_ps};
use periph::{NS, Ps, Rng, US};

const BIT: Ps = 1_000 * NS;

fn link(fmt: Format, tx_ppm: i64, rx_ppm: i64, offset: Ps, items: &[Item], quantum: Ps) -> Vec<periph::uart::RxChar> {
    let mut tx = Tx::new(TxCfg { bit_ps: BIT, ppm: tx_ppm, format: fmt });
    let mut rx = Rx::new(RxCfg { bit_ps: BIT, ppm: rx_ppm, format: fmt });
    tx.push(Item::Gap(offset));
    for i in items {
        tx.push(i.clone());
    }
    let mut t: Ps = 0;
    loop {
        let l = tx.eval(t);
        rx.eval(t, l);
        let n = [tx.wake(), rx.wake()].into_iter().flatten().min();
        match n {
            Some(w) => {
                t = w.max(t + 1);
                if quantum > 0 {
                    t = t.div_ceil(quantum) * quantum;
                }
            }
            None => break,
        }
    }
    // a few more bit times of idle line
    rx.eval(t + 40 * BIT, true);
    rx.chars.clone()
}

fn chars(f: Format, n: usize, seed: u64) -> Vec<Item> {
    let mut r = Rng::new(seed);
    (0..n).map(|_| Item::Char(r.byte() & f.mask(), CharFault::None)).collect()
}

fn data_of(items: &[Item]) -> Vec<u8> {
    items.iter().filter_map(|i| if let Item::Char(d, _) = i { Some(*d) } else { None }).collect()
}

#[test]
fn every_format_at_many_sampling_phases() {
    for bits in 5..=8u8 {
        for parity in [Parity::None, Parity::Odd, Parity::Even, Parity::Mark, Parity::Space] {
            for stop in [Stop::One, Stop::OnePointFive, Stop::Two] {
                let f = Format { data_bits: bits, parity, stop };
                for k in 0..16u64 {
                    let items = chars(f, 5, 9 + k);
                    let rx = link(f, 0, 0, 3 * BIT + k * BIT / 16 + 17, &items, 0);
                    let got: Vec<u8> = rx.iter().map(|c| c.data).collect();
                    assert_eq!(got, data_of(&items), "{f:?} phase {k}");
                    assert!(rx.iter().all(|c| !c.parity_error && !c.framing_error && !c.brk), "{f:?} phase {k}: {rx:?}");
                }
            }
        }
    }
}

#[test]
fn baud_tolerance_of_the_receiver() {
    let f = Format { data_bits: 8, parity: Parity::Even, stop: Stop::One };
    // each side 2 % off in opposite directions (4 % between them) still receives every character, at every phase
    for (tp, rp) in [(20_000, -20_000), (-20_000, 20_000), (30_000, 0), (0, -30_000)] {
        for k in 0..16u64 {
            let items = chars(f, 4, 3 + k);
            let rx = link(f, tp, rp, 2 * BIT + k * BIT / 16, &items, 0);
            let got: Vec<u8> = rx.iter().map(|c| c.data).collect();
            assert_eq!(got, data_of(&items), "tx {tp} rx {rp} phase {k}");
            assert!(rx.iter().all(|c| !c.parity_error && !c.framing_error), "tx {tp} rx {rp} phase {k}");
        }
    }
    // 8 % between transmitter and receiver is beyond what a 16x receiver can follow: some character is wrong
    let items = chars(f, 20, 1);
    let rx = link(f, 40_000, -40_000, 2 * BIT, &items, 0);
    let got: Vec<u8> = rx.iter().map(|c| c.data).collect();
    let bad = got != data_of(&items) || rx.iter().any(|c| c.parity_error || c.framing_error);
    assert!(bad, "an 8 % baud mismatch must break reception");
}

#[test]
fn error_flags_break_and_glitches() {
    let f = Format { data_bits: 8, parity: Parity::Odd, stop: Stop::One };
    let items = vec![
        Item::Char(0x41, CharFault::None),
        Item::Char(0x42, CharFault::BadParity),
        Item::Char(0x43, CharFault::None),
        Item::Char(0x44, CharFault::BadStop),
        Item::Gap(3 * BIT),
        Item::Char(0x45, CharFault::None),
        Item::Break(30),
        Item::Gap(2 * BIT),
        Item::Char(0x46, CharFault::None),
    ];
    let rx = link(f, 0, 0, 5 * BIT, &items, 0);
    assert_eq!(rx.len(), 7, "{rx:?}");
    assert!(!rx[0].parity_error && !rx[0].framing_error);
    assert!(rx[1].parity_error && !rx[1].framing_error && rx[1].data == 0x42);
    assert!(!rx[2].parity_error);
    assert!(rx[3].framing_error && !rx[3].brk && rx[3].data == 0x44);
    assert_eq!(rx[4].data, 0x45);
    assert!(rx[5].brk && rx[5].data == 0 && rx[5].framing_error, "a break loads one zero character with the break flag: {:?}", rx[5]);
    assert_eq!(rx[6].data, 0x46, "the receiver resumes after the line returns to the marking state");
    assert!(!rx[6].parity_error && !rx[6].framing_error);
}

#[test]
fn a_short_low_pulse_is_not_a_start_bit() {
    let f = Format::N81;
    let mut rx = Rx::new(RxCfg::new(BIT, f));
    let mut t: Ps = 0;
    // 0.25 bit of LOW: the start-bit re-check at the middle of the bit sees HIGH again
    rx.eval(t, true);
    t += 5 * BIT;
    rx.eval(t, false);
    t += BIT / 4;
    rx.eval(t, true);
    while let Some(w) = rx.wake() {
        t = w.max(t + 1);
        rx.eval(t, true);
    }
    t += 20 * BIT;
    rx.eval(t, true);
    assert!(rx.chars.is_empty(), "{:?}", rx.chars);
}

#[test]
fn cadence_independence() {
    let f = Format { data_bits: 7, parity: Parity::Space, stop: Stop::Two };
    let items = chars(f, 8, 77);
    let base = link(f, 0, 0, 4 * BIT, &items, 0);
    for q in [1u64, 10 * NS, 50 * NS, 120 * NS] {
        let got = link(f, 0, 0, 4 * BIT, &items, q);
        let a: Vec<u8> = base.iter().map(|c| c.data).collect();
        let b: Vec<u8> = got.iter().map(|c| c.data).collect();
        assert_eq!(a, b, "q={q}");
        assert!(got.iter().all(|c| !c.parity_error && !c.framing_error), "q={q}");
    }
}

// ----------------------------------------------------------------------------------------------------------------- 16550

const CLK: Ps = 542_535; // 1.8432 MHz

struct Pair {
    a: U16550,
    b: U16550,
    t: Ps,
    ao: bool,
    bo: bool,
}

impl Pair {
    fn new() -> Pair {
        Pair { a: U16550::new(CLK), b: U16550::new(CLK), t: 100 * US, ao: true, bo: true }
    }
    fn setup(u: &mut U16550, t: Ps, lcr: u8, div: u16, fcr: u8) {
        u.write(t, 3, 0x80 | lcr);
        u.write(t, 0, div as u8);
        u.write(t, 1, (div >> 8) as u8);
        u.write(t, 3, lcr);
        u.write(t, 2, fcr);
    }
    fn step(&mut self, t_end: Ps) {
        loop {
            let pa = Pins16550 { sin: self.bo, ..Default::default() };
            let pb = Pins16550 { sin: self.ao, ..Default::default() };
            let oa = self.a.eval(self.t, pa);
            let ob = self.b.eval(self.t, pb);
            if oa.sout != self.ao || ob.sout != self.bo {
                self.ao = oa.sout;
                self.bo = ob.sout;
                continue;
            }
            let n = [self.a.wake(), self.b.wake()].into_iter().flatten().min();
            match n {
                Some(w) if w <= t_end => self.t = w.max(self.t + 1),
                _ => {
                    self.t = t_end;
                    self.a.eval(self.t, pa);
                    self.b.eval(self.t, pb);
                    return;
                }
            }
        }
    }
}

#[test]
fn reset_values_and_scratch() {
    let mut u = U16550::new(CLK);
    assert_eq!(u.read(0, 5), 0x60, "LSR after reset: THRE and TEMT");
    assert_eq!(u.read(0, 2), 0x01, "IIR: no interrupt pending");
    assert_eq!(u.read(0, 3), 0);
    assert_eq!(u.read(0, 4), 0);
    assert_eq!(u.read(0, 6) & 0x0F, 0);
    u.write(0, 7, 0xA5);
    assert_eq!(u.read(0, 7), 0xA5);
    // divisor latches behind DLAB
    u.write(0, 3, 0x80);
    u.write(0, 0, 0x34);
    u.write(0, 1, 0x12);
    assert_eq!((u.read(0, 0), u.read(0, 1)), (0x34, 0x12));
    assert_eq!(u.divisor(), 0x1234);
    u.write(0, 3, 0x03);
    assert_eq!(u.read(0, 1), 0, "IER, not DLM, with DLAB clear");
    // IER keeps the low nibble only
    u.write(0, 1, 0xFF);
    assert_eq!(u.read(0, 1), 0x0F);
}

#[test]
fn two_uarts_exchange_characters_with_fifos_and_triggers() {
    let mut p = Pair::new();
    let (lcr, div) = (0x1B, 1); // 8 data bits, parity enabled even, 1 stop
    Pair::setup(&mut p.a, p.t, lcr, div, 0x01);
    Pair::setup(&mut p.b, p.t, lcr, div, 0x41); // trigger 4
    p.b.write(p.t, 1, 0x01); // IER: received data available
    for i in 0..3u8 {
        p.a.write(p.t, 0, 0x10 + i);
    }
    let ch = p.b.format().char_ps(p.b.bit_ps());
    p.step(p.t + 3 * ch + 2 * ch);
    assert_eq!(p.b.read(p.t, 5) & 0x01, 1, "DR");
    assert!(!p.b.out().intr || p.b.rx_level() >= 4, "below the trigger level of 4 there is no interrupt");
    assert_eq!(p.b.rx_level(), 3);
    p.step(p.t + 3 * ch);
    assert_eq!(p.b.read(p.t, 2) & 0x0F, 0x0C, "three characters, trigger 4, no reception for 4 character times: time-out interrupt");
    p.a.write(p.t, 0, 0x13);
    p.step(p.t + 2 * ch);
    assert_eq!(p.b.read(p.t, 2), 0xC4, "trigger level reached: received data available (FIFOs enabled: bits 7:6)");
    assert!(p.b.out().intr);
    let got: Vec<u8> = (0..4).map(|_| p.b.read(p.t, 0)).collect();
    assert_eq!(got, vec![0x10, 0x11, 0x12, 0x13]);
    assert_eq!(p.b.read(p.t, 2), 0xC1);
    assert!(!p.b.out().intr);
    assert_eq!(p.b.read(p.t, 5) & 0x01, 0);
}

#[test]
fn trigger_levels_and_timeout() {
    for (fcr, level) in [(0x01u8, 1usize), (0x41, 4), (0x81, 8), (0xC1, 14)] {
        let mut p = Pair::new();
        Pair::setup(&mut p.a, p.t, 0x03, 1, 0x01);
        Pair::setup(&mut p.b, p.t, 0x03, 1, fcr);
        p.b.write(p.t, 1, 0x01);
        let ch = p.b.format().char_ps(p.b.bit_ps());
        for n in 1..=level {
            p.a.write(p.t, 0, n as u8);
            p.step(p.t + ch + ch / 4);
            let rda = p.b.read(p.t, 2) & 0x0F == 0x04;
            assert_eq!(rda, n >= level, "level {level}: {n} characters in the FIFO");
            if n < level {
                // keep the time-out from firing before the next character
                p.step(p.t);
            }
        }
    }
}

#[test]
fn thre_interrupt_and_temt() {
    let mut p = Pair::new();
    Pair::setup(&mut p.a, p.t, 0x03, 1, 0x01);
    p.a.write(p.t, 1, 0x02);
    assert_eq!(p.a.read(p.t, 2) & 0x0F, 0x02, "enabling the THRE interrupt with an empty FIFO raises it");
    assert_eq!(p.a.read(p.t, 2) & 0x0F, 0x01, "reading the IIR clears the THRE source");
    p.a.write(p.t, 0, 0x55);
    p.a.write(p.t, 0, 0x56);
    assert_eq!(p.a.read(p.t, 5) & 0x60, 0x00, "THRE and TEMT clear while sending");
    let ch = p.a.format().char_ps(p.a.bit_ps());
    p.step(p.t + 10 * ch);
    assert_eq!(p.a.read(p.t, 5) & 0x60, 0x60);
    assert_eq!(p.a.read(p.t, 2) & 0x0F, 0x02, "the FIFO emptied: THRE interrupt");
    p.a.write(p.t, 0, 0x57);
    assert_eq!(p.a.read(p.t, 2) & 0x0F, 0x01, "writing THR clears it");
}

#[test]
fn line_status_errors_overrun_and_break() {
    let mut p = Pair::new();
    // B receives 8E1 from A who sends 8O1: parity errors; then a break
    Pair::setup(&mut p.a, p.t, 0x0B, 1, 0x01);
    Pair::setup(&mut p.b, p.t, 0x1B, 1, 0x01);
    p.b.write(p.t, 1, 0x04); // IER: receiver line status
    p.a.write(p.t, 0, 0x01); // odd parity of 0x01 = 0, even parity = 1: mismatch
    let ch = p.b.format().char_ps(p.b.bit_ps());
    p.step(p.t + 2 * ch);
    assert_eq!(p.b.read(p.t, 2) & 0x0F, 0x06, "line status interrupt");
    let lsr = p.b.read(p.t, 5);
    assert_eq!(lsr & 0x04, 0x04, "PE");
    assert_eq!(lsr & 0x80, 0x80, "an error character in the FIFO");
    assert_eq!(p.b.read(p.t, 5) & 0x1E, 0, "LSR read clears the error bits");
    assert_eq!(p.b.read(p.t, 2) & 0x0F, 0x01);
    assert_eq!(p.b.read(p.t, 0), 0x01);
    assert_eq!(p.b.read(p.t, 5) & 0x80, 0, "the error character was read: bit 7 clears");

    // overrun: 17 characters into a 16-deep FIFO
    let mut p = Pair::new();
    Pair::setup(&mut p.a, p.t, 0x03, 1, 0x01);
    Pair::setup(&mut p.b, p.t, 0x03, 1, 0x01);
    let ch = p.b.format().char_ps(p.b.bit_ps());
    for _ in 0..3 {
        for i in 0..6u8 {
            p.a.write(p.t, 0, i);
        }
        p.step(p.t + 7 * ch);
    }
    assert_eq!(p.b.read(p.t, 5) & 0x02, 0x02, "OE: 18 characters did not fit");
    assert_eq!(p.b.rx_level(), 16);

    // break: A holds SOUT low via LCR bit 6
    let mut p = Pair::new();
    Pair::setup(&mut p.a, p.t, 0x03, 1, 0x01);
    Pair::setup(&mut p.b, p.t, 0x03, 1, 0x01);
    p.a.write(p.t, 3, 0x43);
    let ch = p.b.format().char_ps(p.b.bit_ps());
    p.step(p.t + 3 * ch);
    p.a.write(p.t, 3, 0x03);
    p.step(p.t + 2 * ch);
    let lsr = p.b.read(p.t, 5);
    assert_eq!(lsr & 0x10, 0x10, "BI");
    assert_eq!(lsr & 0x01, 0x01);
    assert_eq!(p.b.read(p.t, 0), 0, "a break loads a zero character");
}

#[test]
fn loopback_and_modem_status() {
    let mut u = U16550::new(CLK);
    Pair::setup(&mut u, 0, 0x03, 1, 0x01);
    u.write(0, 4, 0x10 | 0x0F); // loopback, DTR RTS OUT1 OUT2
    let ch = u.format().char_ps(u.bit_ps());
    // the outputs are forced inactive in loopback, SOUT high
    let o = u.eval(10, Pins16550::default());
    assert!(o.sout && !o.rts && !o.dtr && !o.out1 && !o.out2);
    let msr = u.read(10, 6);
    assert_eq!(msr & 0xF0, 0xF0, "CTS DSR RI DCD follow RTS DTR OUT1 OUT2");
    assert_eq!(msr & 0x0F, 0x0B, "DCTS DDSR DDCD (TERI is the trailing edge of RI only)");
    assert_eq!(u.read(11, 6) & 0x0F, 0, "reading MSR clears the deltas");
    u.write(12, 0, 0x5A);
    let mut t = 12;
    while t < 12 + 3 * ch {
        t += 1_000_000;
        u.eval(t, Pins16550::default());
    }
    assert_eq!(u.read(t, 5) & 1, 1);
    assert_eq!(u.read(t, 0), 0x5A, "the transmitted character came back through the internal loopback");
    // trailing edge of RI: OUT1 off
    u.write(t, 4, 0x10 | 0x0B);
    assert_eq!(u.read(t, 6) & 0x04, 0x04, "TERI");
}

#[test]
fn bit_rate_comes_from_the_divisor() {
    let mut u = U16550::new(CLK);
    Pair::setup(&mut u, 0, 0x03, 12, 0x01); // 9600 baud from 1.8432 MHz
    assert_eq!(u.bit_ps(), 12 * 16 * CLK);
    let want = bit_ps(9600);
    assert!(u.bit_ps().abs_diff(want) * 1000 < want, "{} vs {}", u.bit_ps(), want);
}
