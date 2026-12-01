// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Type-C Connector System Software Interface (UCSI Revision 3.2) data structures as host-program helpers: the command codes (Table A-1), the CCI data structure
//! (Table 4-3), the CONTROL data structure (Table 4-4) and the GET_CONNECTOR_STATUS data (Table 6-43), packed and unpacked bit-exactly, plus a small PPM that fills the
//! status from the state of a Type-C / PD port so that a program driving the UCSI mailbox of an RTL OPM has something to talk to.

pub mod cmd {
    pub const PPM_RESET: u8 = 0x01;
    pub const CANCEL: u8 = 0x02;
    pub const CONNECTOR_RESET: u8 = 0x03;
    pub const ACK_CC_CI: u8 = 0x04;
    pub const SET_NOTIFICATION_ENABLE: u8 = 0x05;
    pub const GET_CAPABILITY: u8 = 0x06;
    pub const GET_CONNECTOR_CAPABILITY: u8 = 0x07;
    pub const SET_CCOM: u8 = 0x08;
    pub const SET_UOR: u8 = 0x09;
    pub const SET_PDR: u8 = 0x0B;
    pub const GET_ALTERNATE_MODES: u8 = 0x0C;
    pub const GET_CAM_SUPPORTED: u8 = 0x0D;
    pub const GET_CURRENT_CAM: u8 = 0x0E;
    pub const SET_NEW_CAM: u8 = 0x0F;
    pub const GET_PDOS: u8 = 0x10;
    pub const GET_CABLE_PROPERTY: u8 = 0x11;
    pub const GET_CONNECTOR_STATUS: u8 = 0x12;
    pub const GET_ERROR_STATUS: u8 = 0x13;
    pub const SET_POWER_LEVEL: u8 = 0x14;
    pub const GET_PD_MESSAGE: u8 = 0x15;
    pub const GET_ATTENTION_VDO: u8 = 0x16;
    pub const GET_CAM_CS: u8 = 0x18;
    pub const SET_SINK_PATH: u8 = 0x1C;
    pub const READ_POWER_LEVEL: u8 = 0x1E;
    pub const SET_USB: u8 = 0x21;
    pub const GET_LPM_PPM_INFO: u8 = 0x22;
    pub const LAST: u8 = 0x24;
}

/// MAX_DATA_LENGTH (Table A-2).
pub const MAX_DATA_LENGTH: u8 = 0xFF;

/// The CCI data structure (Table 4-3): 32 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cci {
    pub end_of_message: bool,
    pub connector_change: u8,
    pub data_length: u8,
    pub vendor_defined: bool,
    pub security_request: bool,
    pub fw_update_request: bool,
    pub not_supported: bool,
    pub cancel_completed: bool,
    pub reset_completed: bool,
    pub busy: bool,
    pub ack_completed: bool,
    pub error: bool,
    pub command_completed: bool,
}

impl Cci {
    pub fn pack(&self) -> u32 {
        u32::from(self.end_of_message)
            | (u32::from(self.connector_change & 0x7f) << 1)
            | (u32::from(self.data_length) << 8)
            | (u32::from(self.vendor_defined) << 16)
            | (u32::from(self.security_request) << 23)
            | (u32::from(self.fw_update_request) << 24)
            | (u32::from(self.not_supported) << 25)
            | (u32::from(self.cancel_completed) << 26)
            | (u32::from(self.reset_completed) << 27)
            | (u32::from(self.busy) << 28)
            | (u32::from(self.ack_completed) << 29)
            | (u32::from(self.error) << 30)
            | (u32::from(self.command_completed) << 31)
    }

    pub fn unpack(v: u32) -> Cci {
        let b = |n: u32| (v >> n) & 1 != 0;
        Cci {
            end_of_message: b(0),
            connector_change: ((v >> 1) & 0x7f) as u8,
            data_length: (v >> 8) as u8,
            vendor_defined: b(16),
            security_request: b(23),
            fw_update_request: b(24),
            not_supported: b(25),
            cancel_completed: b(26),
            reset_completed: b(27),
            busy: b(28),
            ack_completed: b(29),
            error: b(30),
            command_completed: b(31),
        }
    }

    /// Is the structure one a PPM may produce? A Busy or a Reset Completed indication excludes every other bit (Table 4-3); an Acknowledge Command Completed leaves only the
    /// Connector Change Indicator; Not Supported, Cancel Completed and Error are only valid together with Command Completed.
    pub fn consistent(&self) -> Result<(), &'static str> {
        let others = |c: &Cci| Cci { busy: false, reset_completed: false, ..*c }.pack();
        if self.busy && others(self) != 0 {
            return Err("Busy Indicator set together with other indications");
        }
        if self.reset_completed && (Cci { reset_completed: false, ..*self }).pack() != 0 {
            return Err("Reset Completed Indicator set together with other indications");
        }
        if self.ack_completed && (Cci { ack_completed: false, connector_change: 0, ..*self }).pack() != 0 {
            return Err("Acknowledge Command Completed Indicator set together with fields other than the Connector Change Indicator");
        }
        if (self.not_supported || self.cancel_completed || self.error) && !self.command_completed {
            return Err("Not Supported / Cancel Completed / Error Indicator without Command Completed Indicator");
        }
        Ok(())
    }
}

/// The CONTROL data structure (Table 4-4): the command, the data length and 6 bytes of command specific data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Control {
    pub command: u8,
    pub data_length: u8,
    pub data: [u8; 6],
}

impl Control {
    pub fn pack(&self) -> u64 {
        u64::from(self.command) | (u64::from(self.data_length) << 8) | (self.data.iter().enumerate().fold(0u64, |a, (i, &b)| a | (u64::from(b) << (8 * i))) << 16)
    }
    pub fn unpack(v: u64) -> Control {
        let mut data = [0u8; 6];
        for (i, d) in data.iter_mut().enumerate() {
            *d = (v >> (16 + 8 * i)) as u8;
        }
        Control { command: v as u8, data_length: (v >> 8) as u8, data }
    }
    /// A command that addresses a connector: the Connector Number is the low 7 bits of the first data byte (bit 16 of CONTROL).
    pub fn for_connector(command: u8, connector: u8) -> Control {
        Control { command, data_length: 0, data: [connector & 0x7f, 0, 0, 0, 0, 0] }
    }
    pub fn connector(&self) -> u8 {
        self.data[0] & 0x7f
    }
}

/// Connector Status Change bits (Table 6-44).
pub mod change {
    pub const EXTERNAL_SUPPLY: u16 = 1 << 1;
    pub const POWER_OPERATION_MODE: u16 = 1 << 2;
    pub const SUPPORTED_PROVIDER_CAPABILITIES: u16 = 1 << 5;
    pub const NEGOTIATED_POWER_LEVEL: u16 = 1 << 6;
    pub const PD_RESET_COMPLETE: u16 = 1 << 7;
    pub const SUPPORTED_CAM: u16 = 1 << 8;
    pub const BATTERY_CHARGING: u16 = 1 << 9;
    pub const CONNECTOR_PARTNER: u16 = 1 << 11;
    pub const POWER_DIRECTION: u16 = 1 << 12;
    pub const CONNECT: u16 = 1 << 14;
    pub const ERROR: u16 = 1 << 15;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnectorStatus {
    pub change: u16,
    /// 1 USB default, 2 BC, 3 PD, 4 Type-C 1.5 A, 5 Type-C 3 A, 6 Type-C 5 A.
    pub power_operation_mode: u8,
    pub connected: bool,
    /// true: provider.
    pub provider: bool,
    pub operating_mode: u8,
    /// 1 DFP attached, 2 UFP attached, 3 powered cable no UFP, 4 powered cable with UFP, 5 debug accessory, 6 audio adapter.
    pub partner_type: u8,
    pub rdo: u32,
    pub battery_charging: u8,
}

impl ConnectorStatus {
    /// The 5 (or 9) bytes of the GET_CONNECTOR_STATUS data structure (Table 6-43), little endian, first 4 bytes the status bits and the RDO.
    pub fn pack(&self) -> Vec<u8> {
        let lo: u32 = u32::from(self.change)
            | (u32::from(self.power_operation_mode & 7) << 16)
            | (u32::from(self.connected) << 19)
            | (u32::from(self.provider) << 20)
            | (u32::from(self.operating_mode) << 21)
            | (u32::from(self.partner_type & 7) << 29);
        let mut v = lo.to_le_bytes().to_vec();
        v.extend_from_slice(&self.rdo.to_le_bytes());
        v.push(self.battery_charging & 3);
        v
    }

    pub fn unpack(b: &[u8]) -> Option<ConnectorStatus> {
        if b.len() < 9 {
            return None;
        }
        let lo = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        Some(ConnectorStatus {
            change: lo as u16,
            power_operation_mode: ((lo >> 16) & 7) as u8,
            connected: (lo >> 19) & 1 != 0,
            provider: (lo >> 20) & 1 != 0,
            operating_mode: (lo >> 21) as u8,
            partner_type: (lo >> 29) as u8,
            rdo: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            battery_charging: b[8] & 3,
        })
    }
}

/// A PPM of one connector: it answers the commands a program running on an OPM sends through the mailbox.
pub struct Ppm {
    pub status: ConnectorStatus,
    pub notifications: u32,
    in_reset: bool,
    pub pending_change: bool,
}

impl Default for Ppm {
    fn default() -> Ppm {
        Ppm { status: ConnectorStatus::default(), notifications: 0, in_reset: false, pending_change: false }
    }
}

impl Ppm {
    /// Execute `c`; returns the CCI the PPM sets and the MESSAGE_IN data.
    pub fn execute(&mut self, c: &Control) -> (Cci, Vec<u8>) {
        let done = Cci { command_completed: true, ..Default::default() };
        match c.command {
            cmd::PPM_RESET => {
                self.in_reset = true;
                self.status.change = 0;
                self.notifications = 0;
                (Cci { reset_completed: true, ..Default::default() }, vec![])
            }
            cmd::SET_NOTIFICATION_ENABLE => {
                self.notifications = u32::from_le_bytes([c.data[0], c.data[1], c.data[2], 0]);
                (done, vec![])
            }
            cmd::GET_CONNECTOR_STATUS => {
                if c.connector() != 1 {
                    return (Cci { error: true, ..done }, vec![]);
                }
                let d = self.status.pack();
                (Cci { data_length: d.len() as u8, ..done }, d)
            }
            cmd::ACK_CC_CI => {
                self.status.change = 0;
                (Cci { ack_completed: true, connector_change: if self.pending_change { 1 } else { 0 }, ..Default::default() }, vec![])
            }
            cmd::CANCEL => (Cci { cancel_completed: true, ..done }, vec![]),
            x if x == 0 || x > cmd::LAST => (Cci { not_supported: true, ..done }, vec![]),
            _ => (Cci { not_supported: true, ..done }, vec![]),
        }
    }
}
