// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PHY modes and architectures (PIPE 7.1 Table 6-5 sheet 1: `PHY mode[3:0]`, `SerDesArch`).

/// `PHY mode[3:0]`: 0 PCIe, 1 USB, 2 SATA, 3 DisplayPort, 7 USB4; 4..6 and all others reserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Pcie,
    Usb,
    Sata,
    Dp,
    Usb4,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Pcie, Mode::Usb, Mode::Sata, Mode::Dp, Mode::Usb4];

    /// The `PHY mode[3:0]` encoding.
    pub fn code(self) -> u8 {
        match self {
            Mode::Pcie => 0,
            Mode::Usb => 1,
            Mode::Sata => 2,
            Mode::Dp => 3,
            Mode::Usb4 => 7,
        }
    }

    /// `None` for the reserved encodings (4, 5, 6 and 8..15).
    pub fn from_code(c: u8) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.code() == c)
    }

    /// Modes that exist on the SerDes architecture only (Table 2-1: original PIPE "not allowed"; Table 6-5 sheet 1: "DisplayPort and USB4 must always set this to 1").
    pub fn serdes_only(self) -> bool {
        matches!(self, Mode::Dp | Mode::Usb4)
    }
}

/// `SerDesArch`: the original PIPE architecture (encode / decode, elastic buffer, loopback in the PHY) or the SerDes architecture (all of that in the MAC).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arch {
    Original,
    SerDes,
}
