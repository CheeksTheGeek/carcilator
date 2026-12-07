// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB packets (USB 2.0 8.3, 8.4): PIDs, token / data / handshake / special packets and their byte codec.
//!
//! A packet's wire form here is the byte string after SYNC and before EOP, after bit unstuffing: PID byte (type | !type << 4), then the
//! fields and CRCs, each byte sent LSb first.

use crate::crc::{CRC16_RESIDUAL, crc5_wire, crc16_bytes, crc16_run, crc5_run, CRC5_RESIDUAL};

/// Packet identifier type values, PID<3:0> (Table 8-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pid {
    Ext = 0b0000,
    Out = 0b0001,
    Ack = 0b0010,
    Data0 = 0b0011,
    Ping = 0b0100,
    Sof = 0b0101,
    Nyet = 0b0110,
    Data2 = 0b0111,
    Split = 0b1000,
    In = 0b1001,
    Nak = 0b1010,
    Data1 = 0b1011,
    /// PRE (token) and ERR (handshake) share the value.
    Pre = 0b1100,
    Setup = 0b1101,
    Stall = 0b1110,
    MData = 0b1111,
}

/// The packet type groups (8.3.1: PID<1:0>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Special,
    Token,
    Handshake,
    Data,
}

impl Pid {
    pub const ALL: [Pid; 16] = [
        Pid::Ext, Pid::Out, Pid::Ack, Pid::Data0, Pid::Ping, Pid::Sof, Pid::Nyet, Pid::Data2, Pid::Split, Pid::In, Pid::Nak,
        Pid::Data1, Pid::Pre, Pid::Setup, Pid::Stall, Pid::MData,
    ];

    pub fn from_nibble(n: u8) -> Pid {
        Pid::ALL[(n & 0xF) as usize]
    }

    pub fn nibble(self) -> u8 {
        self as u8
    }

    /// The PID byte: type in the low nibble, its complement in the high nibble (8.3.1, Figure 8-1).
    pub fn byte(self) -> u8 {
        self.nibble() | (!self.nibble() << 4)
    }

    pub fn group(self) -> Group {
        match self.nibble() & 3 {
            0 => Group::Special,
            1 => Group::Token,
            2 => Group::Handshake,
            _ => Group::Data,
        }
    }

    pub fn is_data(self) -> bool {
        self.group() == Group::Data
    }

    pub fn is_handshake(self) -> bool {
        // PRE/ERR (1100B) is group 00 (special); ACK NAK STALL NYET are group 10
        self.group() == Group::Handshake
    }

    /// OUT, IN, SETUP, SOF and the special tokens carry a token body.
    pub fn is_token(self) -> bool {
        matches!(self, Pid::Out | Pid::In | Pid::Setup | Pid::Sof | Pid::Ping)
    }

    /// High-speed-only PIDs (Table 8-1, 8.4.5).
    pub fn hs_only(self) -> bool {
        matches!(self, Pid::Data2 | Pid::MData | Pid::Nyet | Pid::Ping | Pid::Split)
    }

    pub fn name(self) -> &'static str {
        match self {
            Pid::Ext => "EXT",
            Pid::Out => "OUT",
            Pid::Ack => "ACK",
            Pid::Data0 => "DATA0",
            Pid::Ping => "PING",
            Pid::Sof => "SOF",
            Pid::Nyet => "NYET",
            Pid::Data2 => "DATA2",
            Pid::Split => "SPLIT",
            Pid::In => "IN",
            Pid::Nak => "NAK",
            Pid::Data1 => "DATA1",
            Pid::Pre => "PRE",
            Pid::Setup => "SETUP",
            Pid::Stall => "STALL",
            Pid::MData => "MDATA",
        }
    }
}

/// A packet at the field level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    /// IN, OUT, SETUP or PING token.
    Token { pid: Pid, addr: u8, ep: u8 },
    Sof { frame: u16 },
    Data { pid: Pid, data: Vec<u8> },
    /// ACK, NAK, STALL, NYET (and ERR / PRE, which are PID-only packets).
    Handshake(Pid),
}

impl Packet {
    pub fn token(pid: Pid, addr: u8, ep: u8) -> Packet {
        Packet::Token { pid, addr: addr & 0x7F, ep: ep & 0xF }
    }

    pub fn data(pid: Pid, data: &[u8]) -> Packet {
        Packet::Data { pid, data: data.to_vec() }
    }

    pub fn pid(&self) -> Pid {
        match self {
            Packet::Token { pid, .. } | Packet::Data { pid, .. } => *pid,
            Packet::Sof { .. } => Pid::Sof,
            Packet::Handshake(p) => *p,
        }
    }

    /// The 11-bit field of a token or SOF.
    pub fn token_field(&self) -> Option<u16> {
        match self {
            Packet::Token { addr, ep, .. } => Some(u16::from(*addr) | (u16::from(*ep) << 7)),
            Packet::Sof { frame } => Some(*frame & 0x7FF),
            _ => None,
        }
    }

    /// Encode to bytes: PID byte, fields, CRC.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_bytes_with(Fault::None)
    }

    /// Encode with a deliberate defect.
    pub fn to_bytes_with(&self, fault: Fault) -> Vec<u8> {
        let mut b = match self {
            Packet::Token { .. } | Packet::Sof { .. } => {
                let v = self.token_field().unwrap_or(0);
                vec![self.pid().byte(), v as u8, (crc5_wire(v) << 3) | (v >> 8) as u8]
            }
            Packet::Data { pid, data } => {
                let mut v = vec![pid.byte()];
                v.extend_from_slice(data);
                v.extend_from_slice(&crc16_bytes(data));
                v
            }
            Packet::Handshake(p) => vec![p.byte()],
        };
        match fault {
            Fault::None => {}
            Fault::BadCrc => {
                let n = b.len();
                if n >= 3 {
                    b[n - 1] ^= 0x10;
                }
            }
            Fault::BadPidCheck => b[0] ^= 0x10,
            Fault::TruncateOneByte => {
                b.pop();
            }
            Fault::ExtraByte => b.push(0x55),
        }
        b
    }

    /// The text form used in logs.
    pub fn describe(&self) -> String {
        match self {
            Packet::Token { pid, addr, ep } => format!("{} addr={addr} ep={ep}", pid.name()),
            Packet::Sof { frame } => format!("SOF frame={frame}"),
            Packet::Data { pid, data } => format!("{} len={} {:02x?}", pid.name(), data.len(), &data[..data.len().min(8)]),
            Packet::Handshake(p) => p.name().to_string(),
        }
    }
}

/// Deliberate packet defects for fault injection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    BadCrc,
    BadPidCheck,
    TruncateOneByte,
    ExtraByte,
}

/// What a byte string looked like when parsed (the checker reports each as its own rule; receivers ignore the packet).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parsed {
    Ok(Packet),
    PidCheck,
    /// A token / SOF of the wrong length.
    TokenLength(usize),
    BadCrc5(Pid),
    HandshakeLength(usize),
    /// A data packet shorter than PID + CRC16.
    DataLength(usize),
    BadCrc16(Pid),
    /// A PID that carries no packet format here (EXT, SPLIT).
    Unsupported(Pid),
    Empty,
}

/// Parse a received byte string (PID first) into a packet, or say what is wrong with it.
pub fn parse(bytes: &[u8]) -> Parsed {
    let Some(&p0) = bytes.first() else { return Parsed::Empty };
    if (p0 & 0xF) != (!p0 >> 4) & 0xF {
        return Parsed::PidCheck;
    }
    let pid = Pid::from_nibble(p0);
    match pid {
        Pid::Out | Pid::In | Pid::Setup | Pid::Sof | Pid::Ping => {
            if bytes.len() != 3 {
                return Parsed::TokenLength(bytes.len());
            }
            let v = u16::from(bytes[1]) | (u16::from(bytes[2] & 7) << 8);
            let crc_bits = bytes[2] >> 3;
            // received CRC5: run the register over the 11 bits and then the 5 CRC bits (first bit sent first = the field MSb)
            let mut reg = crc5_run(0x1F, u32::from(v), 11);
            for i in 0..5 {
                let bit = u32::from((crc_bits >> i) & 1);
                reg = crc5_run(reg, bit, 1);
            }
            if reg != CRC5_RESIDUAL {
                return Parsed::BadCrc5(pid);
            }
            if pid == Pid::Sof {
                Parsed::Ok(Packet::Sof { frame: v })
            } else {
                Parsed::Ok(Packet::Token { pid, addr: (v & 0x7F) as u8, ep: ((v >> 7) & 0xF) as u8 })
            }
        }
        Pid::Data0 | Pid::Data1 | Pid::Data2 | Pid::MData => {
            if bytes.len() < 3 {
                return Parsed::DataLength(bytes.len());
            }
            if crc16_run(0xFFFF, &bytes[1..]) != CRC16_RESIDUAL {
                return Parsed::BadCrc16(pid);
            }
            Parsed::Ok(Packet::Data { pid, data: bytes[1..bytes.len() - 2].to_vec() })
        }
        Pid::Ack | Pid::Nak | Pid::Stall | Pid::Nyet | Pid::Pre => {
            if bytes.len() != 1 {
                return Parsed::HandshakeLength(bytes.len());
            }
            Parsed::Ok(Packet::Handshake(pid))
        }
        Pid::Ext | Pid::Split => Parsed::Unsupported(pid),
    }
}
