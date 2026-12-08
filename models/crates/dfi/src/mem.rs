// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The memory types the DFI 6.0 interface set covers for the families being built (DDR5, LPDDR5, LPDDR6).

/// A memory type. HBM4 and MRDIMM mux mode (also in DFI 6.0.1) are not modelled: no device crate needs them yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemType {
    /// DDR5, `rcd`: with a registering clock driver (RDIMM / LRDIMM; DFI 6.0.1 s3.1.2.3).
    Ddr5 { rcd: bool },
    /// LPDDR4 (JESD209-4, one channel). DFI 6.0.1 removed LPDDR4; this follows DFI 4.0 / 5.x: the 6-bit SDR CA bus is mapped onto `dfi_address` (4.0 s3.1.1, 5.2 s3.1.1: "the CA bus is a SDR
    /// CA bus and is only 6 bits wide"), here carried in the low bits of `dfi_cmdaddr`, one memory clock per command phase. The memory command is a group of two clocks with
    /// CS high in the first; a column command is two groups, {WRITE-1 or READ-1, CAS-2} (5.2 Table 48: "4 clock SDR command {CMD-1, CMD-1, CAS-2, CAS-2}").
    Lpddr4,
    Lpddr5,
    /// LPDDR6; `sdr`: SDR command mode (4 clocks), otherwise DDR command mode (2 clocks) (Table 54).
    Lpddr6 { sdr: bool },
}

impl MemType {
    pub fn name(self) -> &'static str {
        match self {
            MemType::Ddr5 { rcd: false } => "DDR5",
            MemType::Ddr5 { rcd: true } => "DDR5 RCD",
            MemType::Lpddr4 => "LPDDR4",
            MemType::Lpddr5 => "LPDDR5",
            MemType::Lpddr6 { sdr: false } => "LPDDR6 DDR",
            MemType::Lpddr6 { sdr: true } => "LPDDR6 SDR",
        }
    }

    /// The write clock interface (`dfi_wck_*`) exists for LPDDR5 and LPDDR6 (DFI 6.0.1 Table 34 and Table 13: "Required for LPDDR5 and LPDDR6");
    /// DDR5 has no WCK.
    pub fn has_wck(self) -> bool {
        matches!(self, MemType::Lpddr5 | MemType::Lpddr6 { .. })
    }

    /// Command clock cycles (phases) one command occupies on `dfi_cmdaddr` (Table 54): DDR5 2 (1N) or 4 (2N, s4.3.5.3), `dfi_cs` low on the
    /// first clock only; LPDDR5 1 (rising and falling edge in one phase, s3.1.2.1); LPDDR6 2 (DDR mode) or 4 (SDR mode).
    pub fn cmd_phases(self, two_n: bool) -> u32 {
        match self {
            MemType::Ddr5 { .. } => {
                if two_n {
                    4
                } else {
                    2
                }
            }
            MemType::Lpddr4 => 2,
            MemType::Lpddr5 => 1,
            MemType::Lpddr6 { sdr } => {
                if sdr {
                    4
                } else {
                    2
                }
            }
        }
    }

    /// Offset, in command clocks from the first clock of a command, of the DFI timing reference point of Table 54: the clock of CMD2 (DDR5 1N:
    /// 2nd clock, 2N: 3rd clock), of CMD2 of two (LPDDR6 DDR), of CMD4 (LPDDR6 SDR), the only clock (LPDDR5). `tphy_wrlat` and `trddata_en` count from it.
    pub fn cmd_ref_offset(self, two_n: bool) -> u32 {
        match self {
            MemType::Ddr5 { .. } => {
                if two_n {
                    2
                } else {
                    1
                }
            }
            // DFI 5.2 Table 48 and s4.7.6.2, 4.0 s4.5.1 / s4.7.1: "referenced from the second tick of the second command": the 2nd CAS-2 clock, three clocks after the WRITE-1 / READ-1 group starts
            MemType::Lpddr4 => 3,
            MemType::Lpddr5 => 0,
            MemType::Lpddr6 { sdr } => {
                if sdr {
                    3
                } else {
                    1
                }
            }
        }
    }

    /// Width of `dfi_cmdaddr` (s3.1.2, Tables 15 to 20): LPDDR5 14 (7-bit DDR CA), LPDDR6 8 (4-bit CA, in SDR mode bits 7:4 are don't care),
    /// DDR5 14 (SDR CA without RCD, 7-bit DDR CA with RCD in 1N mode, 7-bit SDR CA with RCD in 2N mode where bits 13:7 replicate 6:0).
    pub fn cmdaddr_width(self) -> u32 {
        match self {
            MemType::Lpddr6 { .. } => 8,
            MemType::Lpddr4 => 6,
            _ => 14,
        }
    }
}
