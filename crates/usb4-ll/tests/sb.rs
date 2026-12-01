// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Sideband codec known answers (USB4 App. A.3 Tables A-2 / A-3), the receive state machine of Table 4-14 and the register processing of Table 4-17.
use usb4_ll::sb::*;

fn feed(rx: &mut SbRx, bytes: &[u8]) -> Vec<RxEvent> {
    bytes.iter().filter_map(|&b| rx.push(b)).collect()
}

#[test]
fn app_a3_read_example() {
    let t = Txn::at_read(0x0A, 1);
    assert_eq!(t.encode(), vec![0xFE, 0x05, 0x0A, 0x01, 0xA6, 0xA1, 0xFE, 0x40]);
}

#[test]
fn app_a3_write_example_with_stuffed_fe() {
    let t = Txn::at_write(0x62, &[0x43, 0x0A, 0x80, 0x51, 0xFE]);
    assert_eq!(t.encode(), vec![0xFE, 0x05, 0x62, 0x85, 0x43, 0x0A, 0x80, 0x51, 0xFE, 0xFE, 0x27, 0x88, 0xFE, 0x40]);
    let mut rx = SbRx::new();
    let ev = feed(&mut rx, &t.encode());
    assert_eq!(ev, vec![RxEvent::Txn(t)]);
}

#[test]
fn lt_and_elt_formats() {
    // Table 4-3: LT_Resume lane 1 = 10 1 0 0 010
    assert_eq!(lse(LtKind::Resume, 1), 0b1010_0010);
    assert_eq!(lse(LtKind::Fall, 0), 0x80);
    assert_eq!(lse(LtKind::SwitchAck, 1), 0b1010_0111);
    assert_eq!(else_sym(EltKind::Recovery), 0b1010_1000);
    assert_eq!(else_sym(EltKind::OpDone), 0b1000_1000);
    assert_eq!(Txn::lt(LtKind::Resume, 0).encode(), vec![0xFE, 0x82, 0x7D]);
    let mut rx = SbRx::new();
    assert_eq!(feed(&mut rx, &[0xFE, 0x82, 0x7D]), vec![RxEvent::Txn(Txn::Lt { lse: 0x82 })]);
    assert_eq!(feed(&mut rx, &[0xFE, 0xA8, 0x57]), vec![RxEvent::Txn(Txn::Elt { els: 0xA8 })]);
    // a CLSE that is not the complement drops the Transaction (4.1.1.2.1)
    assert_eq!(feed(&mut rx, &[0xFE, 0x82, 0x7C]), vec![RxEvent::BadComplement]);
}

#[test]
fn leading_dles_are_collapsed_and_crc_errors_ignored() {
    let mut rx = SbRx::new();
    assert_eq!(feed(&mut rx, &[0xFE, 0xFE, 0xFE, 0x82, 0x7D]), vec![RxEvent::Txn(Txn::Lt { lse: 0x82 })]);
    let mut v = Txn::at_read(1, 4).encode();
    v[3] ^= 1;
    let ev = feed(&mut rx, &v);
    assert_eq!(ev, vec![RxEvent::BadCrc]);
    // no data and no CRC field: STX only
    assert_eq!(feed(&mut rx, &[0xFE, 0x05, 0xFE, 0x40]), vec![RxEvent::BadCrc]);
    // an LT aborting an AT after its first DLE (4.1.1.2.5): DLE then a full LT is processed
    assert_eq!(feed(&mut rx, &[0xFE, 0xFE, 0x80, 0x7F]), vec![RxEvent::Txn(Txn::Lt { lse: 0x80 })]);
}

#[test]
fn size_limits_of_the_receive_state_machine() {
    // 66 data symbols (+ STX + 2 CRC = 69) is the maximum; 67 are discarded
    let mut rx = SbRx::new();
    let ok = Txn::At { stx: stx_at(true), data: (0..MAX_DATA as u8).map(|i| i % 0x40).collect() };
    assert_eq!(feed(&mut rx, &ok.encode()), vec![RxEvent::Txn(ok.clone())]);
    let big = Txn::At { stx: stx_at(true), data: (0..MAX_DATA as u8 + 1).map(|i| i % 0x40).collect() };
    let ev = feed(&mut rx, &big.encode());
    assert!(!ev.contains(&RxEvent::Txn(big.clone())), "an overlong transaction is not accepted: {ev:?}");
    // a Broadcast RT is at most 5 symbols (STX + 2 + CRC 2)
    let b = Txn::rt_broadcast(0x05, 0x40);
    assert_eq!(b.encode().len(), 8);
    assert_eq!(feed(&mut rx, &b.encode()), vec![RxEvent::Txn(b)]);
    let long_b = Txn::Rt { stx: STX_RT_BROADCAST, data: vec![1, 2, 3] };
    assert!(!feed(&mut rx, &long_b.encode()).contains(&RxEvent::Txn(long_b)));
}

#[test]
fn stuffing_of_every_dle_position_round_trips() {
    for data in [vec![0xFE], vec![0xFE, 0xFE], vec![1, 0xFE, 2], vec![0xFE, 0x40, 0xFE]] {
        let t = Txn::Rt { stx: stx_rt(3, true), data };
        let mut rx = SbRx::new();
        assert_eq!(feed(&mut rx, &t.encode()), vec![RxEvent::Txn(t)]);
    }
}

fn regs() -> SbRegs {
    SbRegs::new(0x8086, 0x1234, lc::EN_REQ_L0 | lc::EN_REQ_L1 | lc::BONDING | lc::SB_SUPPORT | lc::GEN4)
}

#[test]
fn table_4_17_read_cases() {
    let mut r = regs();
    // read of the whole Vendor ID
    assert_eq!(r.process(&[0, 4]).data, vec![0, 4, 0x86, 0x80, 0, 0]);
    // fewer bytes than the register: the bytes requested
    assert_eq!(r.process(&[0, 2]).data, vec![0, 2, 0x86, 0x80]);
    // more bytes than the register: the whole register, LEN = register size
    assert_eq!(r.process(&[0, 9]).data, vec![0, 4, 0x86, 0x80, 0, 0]);
    // undefined register, or a vendor-defined one: LEN 0, no data
    assert_eq!(r.process(&[3, 4]).data, vec![3, 0]);
    assert_eq!(r.process(&[130, 4]).data, vec![130, 0]);
    // a read with more than two Data Symbols
    assert_eq!(r.process(&[0, 4, 9]).data, vec![0, 0]);
    // a single Data Symbol
    assert_eq!(r.process(&[0]).data, vec![0]);
    // Link Configuration is 3 bytes
    let lc = r.process(&[12, 3]).data;
    assert_eq!(lc.len(), 5);
    assert_eq!(lc[..2], [12, 3]);
}

#[test]
fn table_4_17_write_cases() {
    let mut r = regs();
    // an RW register: success, LEN = register size, result code 00h
    assert_eq!(r.process(&[8, 0x84, b'T', b'X', b'C', b'M']).data, vec![8, 0x84, 0]);
    assert_eq!(r.read(8).unwrap(), b"TXCM");
    // fewer bytes than the register: only those bytes, the response LEN is still the register size
    assert_eq!(r.process(&[8, 0x82, b'R', b'X']).data, vec![8, 0x84, 0]);
    assert_eq!(r.read(8).unwrap(), b"RXCM");
    // more bytes than the register, LEN != transaction size, RO register, undefined register: not written, result 01h, LEN 0
    assert_eq!(r.process(&[8, 0x85, 1, 2, 3, 4, 5]).data, vec![8, 0x80, 1]);
    assert_eq!(r.process(&[8, 0x84, 1, 2, 3]).data, vec![8, 0x80, 1]);
    assert_eq!(r.process(&[0, 0x84, 1, 2, 3, 4]).data, vec![0, 0x80, 1]);
    assert_eq!(r.process(&[12, 0x83, 1, 2, 3]).data, vec![12, 0x80, 1]);
    assert_eq!(r.process(&[3, 0x81, 1]).data, vec![3, 0x80, 1]);
    assert_eq!(r.read(8).unwrap(), b"RXCM");
    // register 5: only bits 7:4 of byte 0 are RW
    r.process(&[5, 0x81, 0xFF]);
    assert_eq!(r.read(5).unwrap()[0], 0xF0);
}

#[test]
fn gen4_txffe_mapping_changes_reset_the_register() {
    let mut r = regs();
    r.process(&[14, 0x84, 0x85, 0x86, 0x07, 0x08]);
    assert_eq!(r.read(14).unwrap(), &[0x85 & 0xBF, 0x86 & 0xBF, 0x07, 0x08]);
    r.set_map14(Map14::ThreeRx);
    assert_eq!(r.read(14).unwrap(), &[0, 0, 0, 0]);
    r.set_map14(Map14::ThreeTx);
    assert_eq!(r.read(14).unwrap(), &[0, 0, 0, 0]);
}
