// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CONNECTED_OFF (DP-W6) judged from the wires: the IRQ_HPD pulse, the AUX read of 02005h and the AUX write that clears bit 4. Entry only after the upstream device cleared the request
//! within 1 s, HPD kept asserted in the state, HPD de-asserted after the 1 s otherwise, to the ps.

use dp::Rule;
use dp::aux::{Rep, Req};
use dp::connoff::*;

const S: u64 = 1_000_000_000_000;
const US: u64 = 1_000_000;

fn viol(c: &ConnOff) -> usize {
    c.viol.len()
}

/// An IRQ_HPD pulse of 750 us starting at `t`.
fn irq(c: &mut ConnOff, t: u64) {
    c.hpd(t, false);
    c.hpd(t + 750 * US, true);
}

fn clear(c: &mut ConnOff, t: u64) {
    c.aux(t, &Req::native_write(ESI0, &[ENTRY_REQUESTED]), &Rep::ack(&[]));
}

fn read(c: &mut ConnOff, t: u64, v: u8) {
    c.aux(t, &Req::native_read(ESI0, 1), &Rep::ack(&[v]));
}

#[test]
fn a_cleared_request_keeps_hpd() {
    let mut c = ConnOff::new();
    irq(&mut c, 10 * S);
    read(&mut c, 10 * S + 2_000 * US, ENTRY_REQUESTED);
    clear(&mut c, 10 * S + 500_000_000_000);
    read(&mut c, 10 * S + 500_000_000_000 + 100 * US, 0);
    c.finish(30 * S);
    assert_eq!((viol(&c), c.entered, c.timed_out, c.bit_reads, c.clears), (0, 1, 0, 1, 1));
    // the upstream device was disconnected: the sink goes OFF and HPD may fall
    c.upstream_gone();
    c.hpd(31 * S, false);
    c.finish(32 * S);
    assert_eq!(viol(&c), 0);
}

#[test]
fn hpd_falling_in_connected_off_is_w6() {
    let mut c = ConnOff::new();
    irq(&mut c, 0);
    clear(&mut c, S / 2);
    c.hpd(S, false);
    assert_eq!(viol(&c), 0, "a fall is only a de-assertion once it lasted more than 2 ms");
    c.finish(S + 3 * S / 1000);
    assert_eq!(c.viol.len(), 1);
    assert_eq!(c.viol[0].0, Rule::ConnectedOff);
}

#[test]
fn the_clear_at_exactly_one_second_counts_one_ps_later_does_not() {
    let mut c = ConnOff::new();
    irq(&mut c, 5 * S);
    clear(&mut c, 6 * S);
    assert_eq!(c.entered, 1, "at 1 s");
    let mut c = ConnOff::new();
    irq(&mut c, 5 * S);
    clear(&mut c, 6 * S + 1);
    assert_eq!(c.entered, 0, "1 ps late");
}

#[test]
fn an_uncleared_request_ends_with_hpd_low_between_1s_and_1s_plus_slack() {
    let go = |dt: u64| {
        let mut c = ConnOff::new();
        irq(&mut c, 2 * S);
        c.hpd(2 * S + dt, false);
        c.finish(2 * S + dt + 3 * S / 1000);
        (viol(&c), c.timed_out)
    };
    assert_eq!(go(S - 1), (1, 0), "1 ps before the 1 s ended");
    assert_eq!(go(S), (0, 1), "at 1 s");
    assert_eq!(go(S + SLACK_PS), (0, 1), "at the end of the slack");
    assert_eq!(go(S + SLACK_PS + 1), (1, 0), "1 ps later");
}

#[test]
fn hpd_still_asserted_after_the_timeout_is_w6() {
    let mut c = ConnOff::new();
    irq(&mut c, 0);
    c.finish(S + SLACK_PS);
    assert_eq!(viol(&c), 0);
    c.finish(S + SLACK_PS + 1);
    assert_eq!(c.viol.iter().map(|v| v.0).collect::<Vec<_>>(), vec![Rule::ConnectedOff]);
}

#[test]
fn a_low_of_two_ms_is_an_irq_one_ps_more_is_a_de_assertion() {
    // the IRQ_HPD pulse starts the 1 s window; the same low one ps longer is a de-assertion, before the 1 s ended
    let go = |low: u64| {
        let mut c = ConnOff::new();
        c.hpd(S, false);
        c.hpd(S + low, true);
        c.finish(S + low + 1);
        // a later de-assertion judged against the IRQ_HPD window (a pulse) or against nothing (a disconnect)
        c.hpd(S + low + 10 * US, false);
        c.finish(S + low + 10 * US + DISC_PS + 1);
        viol(&c)
    };
    assert_eq!(go(DISC_PS), 1, "an IRQ_HPD of 2 ms: the later fall is before its 1 s ended");
    assert_eq!(go(DISC_PS + 1), 0, "2 ms + 1 ps is a disconnect: no request is pending");
}

#[test]
fn the_request_bit_read_back_after_the_clear_is_w6() {
    let mut c = ConnOff::new();
    irq(&mut c, 0);
    read(&mut c, 2_000 * US, ENTRY_REQUESTED);
    clear(&mut c, S / 4);
    read(&mut c, S / 4 + 100 * US, ENTRY_REQUESTED);
    assert_eq!(c.viol.iter().map(|v| v.0).collect::<Vec<_>>(), vec![Rule::ConnectedOff]);
}

#[test]
fn only_a_write_of_one_to_bit_4_of_02005h_clears() {
    for (req, rep) in [
        (Req::native_write(ESI0, &[0x0f]), Rep::ack(&[])),                 // bit 4 is 0
        (Req::native_write(ESI0 + 1, &[ENTRY_REQUESTED]), Rep::ack(&[])), // another register
        (Req::native_write(ESI0, &[ENTRY_REQUESTED]), Rep::nack(Some(0))), // not acknowledged
        (Req::native_read(ESI0, 1), Rep::ack(&[0])),                       // a read
        (Req::i2c_write(0x25, false, &[ENTRY_REQUESTED]), Rep::ack(&[])),  // an I2C write
    ] {
        let mut c = ConnOff::new();
        irq(&mut c, 0);
        c.aux(S / 4, &req, &rep);
        assert_eq!(c.entered, 0, "{req:?}");
    }
    let mut c = ConnOff::new();
    irq(&mut c, 0);
    c.aux(S / 4, &Req::native_write(ESI0, &[0xff]), &Rep::ack(&[]));
    assert_eq!(c.entered, 1, "any write with bit 4 = 1");
}

#[test]
fn a_clear_without_an_irq_hpd_is_nothing() {
    let mut c = ConnOff::new();
    clear(&mut c, S / 4);
    c.finish(5 * S);
    assert_eq!((viol(&c), c.entered), (0, 0));
}
