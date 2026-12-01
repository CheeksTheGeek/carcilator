// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UCSI data structure helpers: bit-exact layouts of Tables 4-3, 4-4 and 6-43 and the PPM command flow.
use usbpd::ucsi::{Cci, ConnectorStatus, Control, Ppm, change, cmd};

#[test]
fn cci_bit_positions() {
    let c = Cci { connector_change: 1, data_length: 0x10, command_completed: true, ..Default::default() };
    assert_eq!(c.pack(), 0x8000_1002);
    assert_eq!(Cci::unpack(0x8000_1002), c);
    assert_eq!(Cci { busy: true, ..Default::default() }.pack(), 1 << 28);
    assert_eq!(Cci { reset_completed: true, ..Default::default() }.pack(), 1 << 27);
    assert_eq!(Cci { error: true, command_completed: true, ..Default::default() }.pack(), 0xC000_0000);
    for v in [0u32, 0xffff_ffff, 0x1234_5678, 0xa5a5_a5a5] {
        // reserved bits (17..22) do not survive a round trip, everything else does
        assert_eq!(Cci::unpack(v).pack(), v & !(0x3f << 17));
    }
}

#[test]
fn cci_consistency() {
    assert!(Cci { command_completed: true, data_length: 4, ..Default::default() }.consistent().is_ok());
    assert!(Cci { busy: true, command_completed: true, ..Default::default() }.consistent().is_err());
    assert!(Cci { reset_completed: true, connector_change: 1, ..Default::default() }.consistent().is_err());
    assert!(Cci { ack_completed: true, connector_change: 1, ..Default::default() }.consistent().is_ok());
    assert!(Cci { ack_completed: true, command_completed: true, ..Default::default() }.consistent().is_err());
    assert!(Cci { error: true, ..Default::default() }.consistent().is_err());
}

#[test]
fn control_layout() {
    let c = Control::for_connector(cmd::GET_CONNECTOR_STATUS, 1);
    assert_eq!(c.pack(), 0x0001_0012);
    assert_eq!(Control::unpack(0x0001_0012), c);
    assert_eq!(Control::unpack(0xffff_ffff_ffff_ffff).connector(), 0x7f);
}

#[test]
fn connector_status_layout() {
    let s = ConnectorStatus { change: change::CONNECT | change::NEGOTIATED_POWER_LEVEL, power_operation_mode: 3, connected: true, provider: true, operating_mode: 1, partner_type: 2, rdo: 0x1004_b0c8, battery_charging: 0 };
    let b = s.pack();
    assert_eq!(u32::from_le_bytes([b[0], b[1], b[2], b[3]]), 0x4000 | 0x40 | (3 << 16) | (1 << 19) | (1 << 20) | (1 << 21) | (2 << 29));
    assert_eq!(ConnectorStatus::unpack(&b), Some(s));
}

#[test]
fn ppm_flow() {
    let mut p = Ppm::default();
    let (cci, _) = p.execute(&Control { command: cmd::PPM_RESET, ..Default::default() });
    assert!(cci.reset_completed && cci.consistent().is_ok());
    let (cci, _) = p.execute(&Control { command: cmd::SET_NOTIFICATION_ENABLE, data_length: 0, data: [0xff, 0xff, 0x00, 0, 0, 0] });
    assert!(cci.command_completed);
    p.status = ConnectorStatus { connected: true, power_operation_mode: 3, ..Default::default() };
    let (cci, d) = p.execute(&Control::for_connector(cmd::GET_CONNECTOR_STATUS, 1));
    assert_eq!(cci.data_length as usize, d.len());
    assert!(ConnectorStatus::unpack(&d).unwrap().connected);
    let (cci, _) = p.execute(&Control::for_connector(cmd::GET_CONNECTOR_STATUS, 2));
    assert!(cci.error && cci.command_completed);
    let (cci, _) = p.execute(&Control { command: 0x7e, ..Default::default() });
    assert!(cci.not_supported);
}
