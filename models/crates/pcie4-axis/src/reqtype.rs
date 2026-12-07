// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PG213 Request Type[3:0] encoding (`docs/ref/pg213-axis.md` section 2.1, [A] Table 6) and its mapping to/from the
//! TLP Fmt/Type fields (PCIe Base Specification header formats).

/// Request Type[3:0], shared by the CQ and RQ descriptors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestType {
    MemRead = 0,
    MemWrite = 1,
    IoRead = 2,
    IoWrite = 3,
    FetchAdd = 4,
    Swap = 5,
    CompareSwap = 6,
    LockedRead = 7,
    Cfg0Read = 8,
    Cfg1Read = 9,
    Cfg0Write = 10,
    Cfg1Write = 11,
    /// Any message except ATS and Vendor-Defined.
    Message = 12,
    VendorMessage = 13,
    AtsMessage = 14,
}

impl RequestType {
    pub const ALL: [RequestType; 15] = [
        RequestType::MemRead,
        RequestType::MemWrite,
        RequestType::IoRead,
        RequestType::IoWrite,
        RequestType::FetchAdd,
        RequestType::Swap,
        RequestType::CompareSwap,
        RequestType::LockedRead,
        RequestType::Cfg0Read,
        RequestType::Cfg1Read,
        RequestType::Cfg0Write,
        RequestType::Cfg1Write,
        RequestType::Message,
        RequestType::VendorMessage,
        RequestType::AtsMessage,
    ];

    pub fn bits(self) -> u8 {
        self as u8
    }

    /// `None` for 1111 (reserved) and for values above 15.
    pub fn from_bits(b: u8) -> Option<Self> {
        Self::ALL.get(usize::from(b)).copied()
    }

    pub fn is_message(self) -> bool {
        matches!(self, Self::Message | Self::VendorMessage | Self::AtsMessage)
    }

    pub fn is_config(self) -> bool {
        matches!(self, Self::Cfg0Read | Self::Cfg1Read | Self::Cfg0Write | Self::Cfg1Write)
    }

    /// Memory, I/O, atomic and locked-read requests: the descriptor carries Address Type + Address.
    pub fn has_address(self) -> bool {
        !self.is_message() && !self.is_config()
    }

    /// Request types whose TLP carries a payload (messages: decided by the Dword count instead).
    pub fn carries_data(self) -> bool {
        matches!(
            self,
            Self::MemWrite
                | Self::IoWrite
                | Self::FetchAdd
                | Self::Swap
                | Self::CompareSwap
                | Self::Cfg0Write
                | Self::Cfg1Write
        )
    }

    /// Classify a TLP header by Fmt[2:0], Type[4:0] and (for messages) the message code. `None` if it is not a request
    /// PG213 carries (completions, TLP prefixes, reserved combinations).
    pub fn from_fmt_type(fmt: u8, typ: u8, msg_code: u8) -> Option<Self> {
        let data = fmt & 2 != 0;
        let wide = fmt & 1 != 0;
        if fmt > 3 {
            return None;
        }
        match typ {
            0b00000 => Some(if data { Self::MemWrite } else { Self::MemRead }),
            0b00001 if !data => Some(Self::LockedRead),
            0b00010 if !wide => Some(if data { Self::IoWrite } else { Self::IoRead }),
            0b00100 if !wide => Some(if data { Self::Cfg0Write } else { Self::Cfg0Read }),
            0b00101 if !wide => Some(if data { Self::Cfg1Write } else { Self::Cfg1Read }),
            0b01100 if data => Some(Self::FetchAdd),
            0b01101 if data => Some(Self::Swap),
            0b01110 if data => Some(Self::CompareSwap),
            t if t & 0x18 == 0x10 && wide => Some(match msg_code {
                0x7e | 0x7f => Self::VendorMessage,
                // ATS Invalidate Request / Invalidate Completion / Page Request / PRG Response (PCIe Base Spec)
                0x01 | 0x02 | 0x04 | 0x05 => Self::AtsMessage,
                _ => Self::Message,
            }),
            _ => None,
        }
    }

    /// (Fmt, Type) of the TLP this request type produces. `routing` is r[2:0] for messages.
    pub fn fmt_type(self, addr64: bool, has_data: bool, routing: u8) -> (u8, u8) {
        let a = u8::from(addr64);
        match self {
            Self::MemRead => (a, 0b00000),
            Self::MemWrite => (2 | a, 0b00000),
            Self::LockedRead => (a, 0b00001),
            Self::IoRead => (0, 0b00010),
            Self::IoWrite => (2, 0b00010),
            Self::FetchAdd => (2 | a, 0b01100),
            Self::Swap => (2 | a, 0b01101),
            Self::CompareSwap => (2 | a, 0b01110),
            Self::Cfg0Read => (0, 0b00100),
            Self::Cfg0Write => (2, 0b00100),
            Self::Cfg1Read => (0, 0b00101),
            Self::Cfg1Write => (2, 0b00101),
            Self::Message | Self::VendorMessage | Self::AtsMessage => {
                (1 | (u8::from(has_data) << 1), 0b10000 | (routing & 7))
            }
        }
    }
}
