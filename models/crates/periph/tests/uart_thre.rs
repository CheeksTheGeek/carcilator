// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The THRE interrupt delay rule of the TL16C550D ("FIFO interrupt mode operation", transmitter rule 2) in the 16550 model.

use periph::US;
use periph::uart::u16550::{Pins16550, U16550};

const CLK: u64 = 542_535; // 1.8432 MHz

fn dut(fcr: u8) -> U16550 {
    let mut u = U16550::new(CLK);
    u.write(0, 3, 0x83);
    u.write(0, 0, 1);
    u.write(0, 1, 0);
    u.write(0, 3, 0x03);
    u.write(0, 2, fcr);
    u.write(0, 1, 0x02); // IER: THRE (an empty FIFO raises the first interrupt at once)
    assert_eq!(u.read(0, 2) & 0x0F, 0x02);
    assert_eq!(u.read(0, 2) & 0x0F, 0x01, "the IIR read cleared it");
    u
}

fn ev(u: &mut U16550, t: u64) -> bool {
    u.eval(t, Pins16550::default()).intr
}

/// FIFO mode, one byte only ever in the FIFO: the interrupt comes one character time minus one bit time after the byte moved to the
/// shift register. The LSR THRE bit is not delayed.
#[test]
fn thre_interrupt_is_delayed_in_fifo_mode() {
    let mut u = dut(0x01);
    let t0 = 10 * US;
    u.write(t0, 0, 0x5A);
    let ch = u.char_ps();
    let bit = u.bit_ps();
    assert_eq!(u.read(t0 + 1, 5) & 0x60, 0x20, "THRE set at once, TEMT not");
    assert!(!ev(&mut u, t0 + ch - bit - 1), "not yet");
    assert_eq!(u.read(t0 + ch - bit - 1, 2) & 0x0F, 0x01);
    assert_eq!(u.thre_due(), Some(t0 + ch - bit));
    assert!(ev(&mut u, t0 + ch - bit), "due");
    assert_eq!(u.read(t0 + ch - bit, 2), 0xC2);
    assert!(!ev(&mut u, t0 + ch - bit + 1), "cleared by the IIR read");
}

/// Two bytes in the FIFO at once: no delay, the interrupt comes when the second byte moves to the shift register (the end of the first).
#[test]
fn thre_interrupt_is_immediate_with_two_bytes_in_the_fifo() {
    let mut u = dut(0x01);
    let t0 = 10 * US;
    u.write(t0, 0, 1);
    u.write(t0 + 10, 0, 2);
    let ch = u.char_ps();
    assert!(!ev(&mut u, t0 + ch - 1), "the second byte is still in the FIFO");
    assert!(ev(&mut u, t0 + ch), "the FIFO emptied: no delay");
    assert_eq!(u.read(t0 + ch, 2) & 0x0F, 0x02);
    // the flag is per emptying: a single byte afterwards is delayed again
    let t1 = t0 + 3 * ch;
    u.write(t1, 0, 3);
    assert!(!ev(&mut u, t1 + 1));
    assert!(u.thre_due().is_some_and(|d| d > t1 + ch / 2));
}

/// 16450 mode: no delay; the first interrupt after changing FCR0 is immediate, the next one is delayed.
#[test]
fn thre_interrupt_without_delay_in_16450_mode_and_after_fcr_change() {
    let mut u = dut(0x00);
    let t0 = 10 * US;
    u.write(t0, 0, 0x33);
    assert!(ev(&mut u, t0 + 1), "16450 mode: the THR emptied");
    let _ = u.read(t0 + 2, 2);
    let t1 = t0 + 100 * US;
    u.write(t1, 2, 0x01);
    u.write(t1 + 1, 0, 0x44);
    assert!(ev(&mut u, t1 + 2), "first after the FCR0 change");
    let _ = u.read(t1 + 3, 2);
    let ch = u.char_ps();
    let t2 = t1 + 3 * ch;
    u.write(t2, 0, 0x55);
    assert!(!ev(&mut u, t2 + 1), "the second is delayed");
}

/// Writing the THR while the delay runs cancels the pending interrupt.
#[test]
fn thre_write_during_the_delay_cancels_it() {
    let mut u = dut(0x01);
    let t0 = 10 * US;
    u.write(t0, 0, 7);
    assert!(u.thre_due().is_some());
    u.write(t0 + 1_000, 0, 8);
    assert!(u.thre_due().is_none());
}
