// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Frequency ratios (DFI 6.0.1 Table 36, s3.5.3, s4.8).
//!
//! DFI 5.2 split the single ratio into a command and a data ratio (`dfi_cmd_freq_ratio`, `dfi_data_freq_ratio`, 3 bits each); before 5.2 the command
//! ratio was fixed at 1:1 (s4.3.5.1). Phase `p` of the command interface in DFI clock `n` is command clock `n * Rc + p`, phase `q` of the data interface is
//! data clock `n * Rd + q` (s3.1.1, s3.2.6, s3.3.8).

/// A frequency ratio MC : PHY, i.e. phases per DFI clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ratio {
    R1,
    R2,
    R3,
    R4,
    R6,
    R8,
}

impl Ratio {
    /// The encoding of Table 36: 'b000 = 1:1, 'b001 = 1:2, 'b010 = 1:4, 'b011 = 1:8, 'b100 = 1:3, 'b101 = 1:6; 'b110 and 'b111 are reserved.
    pub fn code(self) -> u8 {
        match self {
            Ratio::R1 => 0,
            Ratio::R2 => 1,
            Ratio::R4 => 2,
            Ratio::R8 => 3,
            Ratio::R3 => 4,
            Ratio::R6 => 5,
        }
    }

    pub fn from_code(c: u8) -> Option<Ratio> {
        Some(match c {
            0 => Ratio::R1,
            1 => Ratio::R2,
            2 => Ratio::R4,
            3 => Ratio::R8,
            4 => Ratio::R3,
            5 => Ratio::R6,
            _ => return None,
        })
    }

    /// Phases per DFI clock.
    pub fn phases(self) -> usize {
        match self {
            Ratio::R1 => 1,
            Ratio::R2 => 2,
            Ratio::R3 => 3,
            Ratio::R4 => 4,
            Ratio::R6 => 6,
            Ratio::R8 => 8,
        }
    }
}

/// Least common multiple of two phase counts: the number of common ticks per DFI clock when the command and data ratios differ.
pub fn lcm(a: usize, b: usize) -> usize {
    fn gcd(a: usize, b: usize) -> usize {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    a / gcd(a, b) * b
}
