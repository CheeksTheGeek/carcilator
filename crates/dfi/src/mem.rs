// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The memory types the DFI 6.0 interface set covers for the families being built (DDR5, LPDDR5, LPDDR6).

/// A memory type. HBM4 and MRDIMM mux mode (also in DFI 6.0.1) are not modelled: no device crate needs them yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemType {
    /// DDR5, `rcd`: with a registering clock driver (RDIMM / LRDIMM; DFI 6.0.1 s3.1.2.3).
    Ddr5 { rcd: bool },
    Lpddr5,
    Lpddr6,
}

impl MemType {
    pub fn name(self) -> &'static str {
        match self {
            MemType::Ddr5 { rcd: false } => "DDR5",
            MemType::Ddr5 { rcd: true } => "DDR5 RCD",
            MemType::Lpddr5 => "LPDDR5",
            MemType::Lpddr6 => "LPDDR6",
        }
    }

    /// The write clock interface (`dfi_wck_*`) exists for LPDDR5 and LPDDR6 (DFI 6.0.1 Table 13); DDR5 has no WCK.
    pub fn has_wck(self) -> bool {
        matches!(self, MemType::Lpddr5 | MemType::Lpddr6)
    }

    /// Command clock cycles (phases) one command occupies on `dfi_cmdaddr`: a DDR5 command is two CA cycles (`RD1`, `RD2`) on consecutive phases, four
    /// in 2N mode (DFI 6.0.1 s3.1.2.3, s4.3.5.3 Figures 39 / 40: `dfi_cs` low on the first phase only); LPDDR5 puts the rising and falling
    /// edge of a command in one phase (s3.1.2.1, s4.3.5.1). LPDDR6: one phase (defined here: the multi-phase LPDDR6 command sequences are
    /// not checked until its device crate exists).
    pub fn cmd_phases(self, two_n: bool) -> u32 {
        match self {
            MemType::Ddr5 { .. } => {
                if two_n {
                    4
                } else {
                    2
                }
            }
            _ => 1,
        }
    }

    /// Bits of `dfi_cmdaddr` for the memory (DFI 6.0.1 s3.1.2, Tables 15 to 18): LPDDR5 14 (7-bit DDR CA), LPDDR6 8 (4-bit DDR CA, 4 used in SDR
    /// mode), DDR5 14 without RCD (14-bit SDR CA), 14 with RCD in 1N mode (7-bit DDR CA) and 7 in 2N mode.
    pub fn cmdaddr_bits(self, two_n: bool) -> u32 {
        match self {
            MemType::Lpddr5 => 14,
            MemType::Lpddr6 => 8,
            MemType::Ddr5 { rcd: false } => 14,
            MemType::Ddr5 { rcd: true } => {
                if two_n {
                    7
                } else {
                    14
                }
            }
        }
    }
}
