// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level sideband engines: a hub on the wired bus in I2C mode and in I3C Basic SDR mode, CCCs, PEC, the interrupt; the pin monitor
//! stays clean on every legal transaction.

use ddr5mod::i3c::Timing;
use ddr5mod::i3c::ctl::{Op, Res};
use ddr5mod::i3c::sim::{Sim, seq};
use ddr5mod::i3c::tgt::Tgt;
use ddr5mod::sb::ccc;
use ddr5mod::spd5118::Hub;

const Q: i64 = 1000;

fn sim() -> Sim {
    let mut s = Sim::new(Timing::new(1_000_000, 1_000_000, Q), Q);
    s.add(Tgt::new(Hub::new(0)));
    s
}

fn bytes(s: &Sim) -> Vec<u8> {
    s.ctl.res.iter().filter_map(|r| if let Res::Byte(b, _) = r.1 { Some(b) } else { None }).collect()
}

fn clean(s: &mut Sim) {
    let f = s.findings();
    assert!(f.is_empty(), "{f:?}");
    assert_eq!(s.contention, 0);
    assert!(s.mon.checks() > 0);
}

const DEVCTRL_PEC: [u8; 3] = [0xE0, 0x00, 0x80]; // broadcast, StartOffset 0, DevID don't care, Byte 0: PEC enable

#[test]
fn i2c_mode_read_of_the_hub_identity() {
    let mut s = sim();
    s.ops(seq::i2c_read(0x50, &[0x00], 2));
    s.run(3_000_000_000);
    clean(&mut s);
    assert_eq!(bytes(&s), vec![0x51, 0x18]);
}

#[test]
fn setaasa_then_sdr_read_with_the_controller_ending_the_read() {
    let mut s = sim();
    s.ops(seq::bcast(ccc::SETAASA, &[], false));
    s.ops(seq::sdr_read(0x50, &[0x00], 2, false));
    s.run(4_000_000_000);
    clean(&mut s);
    assert_eq!(bytes(&s), vec![0x51, 0x18]);
}

#[test]
fn sdr_write_then_read_back() {
    let mut s = sim();
    s.ops(seq::bcast(ccc::SETAASA, &[], false));
    // MR19 (clear) is not a data register; write the low limit MR30 (0x1E) and read it back
    s.ops(seq::sdr_write(0x50, &[0x1E, 0x34, 0x12], false));
    s.ops(seq::sdr_read(0x50, &[0x1E], 2, false));
    s.run(6_000_000_000);
    clean(&mut s);
    assert_eq!(bytes(&s), vec![0x34, 0x12]);
}

#[test]
fn devctrl_enables_pec_and_pec_framed_traffic_is_clean() {
    let mut s = sim();
    s.ops(seq::bcast(ccc::SETAASA, &[], false));
    s.ops(seq::bcast(0x62, &DEVCTRL_PEC, false));
    // PEC write of MR30 and a PEC read of two bytes (the hub's MR18[1] = 0: 2 bytes then the PEC)
    s.ops(seq::sdr_write(0x50, &[0x1E, 0x34, 0x12], true));
    s.ops(seq::sdr_read(0x50, &[0x1E], 2, true));
    s.run(12_000_000_000);
    clean(&mut s);
    let b = bytes(&s);
    assert_eq!(&b[..2], &[0x34, 0x12]);
    // the third byte is the PEC of {address R, 0x34, 0x12}
    assert_eq!(b[2], ddr5mod::sb::crc8(&[0xA1, 0x34, 0x12]));
}

#[test]
fn direct_getstatus_and_devcap_return_their_bytes() {
    let mut s = sim();
    s.ops(seq::bcast(ccc::SETAASA, &[], false));
    s.ops(seq::direct_get(ccc::GETSTATUS, 0x50, 2, false));
    s.ops(seq::direct_get(ccc::DEVCAP, 0x50, 2, false));
    s.run(8_000_000_000);
    clean(&mut s);
    assert_eq!(bytes(&s), vec![0x00, 0x00, 0x03, 0x01]);
}

#[test]
fn rstdaa_returns_to_i2c_mode() {
    let mut s = sim();
    s.ops(seq::bcast(ccc::SETAASA, &[], false));
    s.ops(seq::bcast(ccc::RSTDAA, &[], false));
    s.ops(seq::i2c_read(0x50, &[0x00], 1));
    s.run(8_000_000_000);
    clean(&mut s);
    assert_eq!(bytes(&s), vec![0x51]);
}

#[test]
fn two_devices_share_the_bus() {
    let mut s = sim();
    s.add(Tgt::new(Hub::new(3)));
    s.ops(seq::i2c_read(0x53, &[0x00], 1));
    s.ops(seq::i2c_read(0x50, &[0x01], 1));
    s.run(8_000_000_000);
    clean(&mut s);
    assert_eq!(bytes(&s), vec![0x51, 0x18]);
}

#[test]
fn nack_of_an_absent_address() {
    let mut s = sim();
    s.ops(vec![Op::Start, Op::Addr(0x2A, false), Op::Stop]);
    s.run(3_000_000_000);
    clean(&mut s);
    assert_eq!(s.ctl.res[0].1, Res::Ack(false));
}
