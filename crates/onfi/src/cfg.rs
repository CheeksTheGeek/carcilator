// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: array geometry, the vendor-specific busy times (Table 4-64 leaves tR / tPROG / tBERS / tCCS to the vendor
//! datasheet: "defined here"), and the injectable device faults used to prove the checker catches device-side rule breaks.

use crate::spec::Iface;
use crate::{NS, Ps, US};

#[derive(Clone, Debug)]
pub struct Geometry {
    pub page_bytes: usize,
    pub spare_bytes: usize,
    pub pages_per_block: u32,
    pub blocks_per_lun: u32,
}

impl Geometry {
    pub fn small() -> Geometry {
        Geometry { page_bytes: 512, spare_bytes: 16, pages_per_block: 8, blocks_per_lun: 16 }
    }
    pub fn page_total(&self) -> usize {
        self.page_bytes + self.spare_bytes
    }
}

/// Array busy times (defined here; Table 4-65 gives typ/max of the short busies, the long ones are vendor values).
#[derive(Clone, Debug)]
pub struct Busy {
    pub t_r: Ps,
    pub t_prog: Ps,
    pub t_bers: Ps,
    /// tR of the Read Parameter Page command before initialisation completes: 200 us (Table 4-63 text).
    pub t_r_param: Ps,
    pub t_pcbsy: Ps,
    pub t_rcbsy: Ps,
    pub t_plpbsy: Ps,
    pub t_plrbsy: Ps,
    pub t_plebsy: Ps,
    /// tCCS: vendor specific; 500 ns before initialisation completes (Table 4-63 text).
    pub t_ccs: Ps,
    /// Reset busy time in the idle state (the rest of tRST is by operation: Tables 4-72..4-79).
    pub t_rst_idle: Ps,
}

impl Busy {
    pub fn fast() -> Busy {
        Busy {
            t_r: 25 * US,
            t_prog: 200 * US,
            t_bers: 700 * US,
            t_r_param: 200 * US,
            t_pcbsy: 3 * US,
            t_rcbsy: 3 * US,
            t_plpbsy: 500 * NS,
            t_plrbsy: 500 * NS,
            t_plebsy: 500 * NS,
            t_ccs: 500 * NS,
            t_rst_idle: 5 * US,
        }
    }
}

/// Device-side rule breaks the tests and the E2E fault runs inject: each moves ONE output by one picosecond past its limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DevFault {
    None,
    /// R/B_n falls tWB(max) + 1 ps after the confirming WE_n edge.
    TwbLate,
    /// DQ valid tREA(max) + 1 ps after RE_n falls.
    TreaLate,
    /// DQ driven tRHZ(max) + 1 ps after RE_n rises.
    TrhzLate,
    /// DQ driven tCHZ(max) + 1 ps after CE_n rises.
    TchzLate,
    /// A Set / Get Features busy of tFEAT(max) + 1 ps.
    TfeatLate,
    /// A ZQ calibration busy of tZQCL / tZQCS (max) + 1 ps.
    TzqLate,
    /// A reset busy of tRST(max) + 1 ps.
    TrstLate,
    /// DQ goes unknown before tRLOH(min) elapsed since RE_n fell (SDR) / the data changes tRHOH(min) - 1 ps after RE_n rises.
    TrlohEarly,
    /// DQS driven tDQSD(max) + 1 ps after RE_n falls (NV-DDR2/3).
    TdqsdLate,
    /// DQS edge tDQSRE(max) + 1 ps after its RE_n edge (NV-DDR2/3).
    TdqsreLate,
    /// NV-DDR: DQS edge tDQSCK(max) + 1 ps after its CLK edge.
    TdqsckLate,
    /// NV-DDR: DQS edge tDQSCK(min) - 1 ps after its CLK edge.
    TdqsckEarly,
    /// NV-DDR2/3: DQS edge tDQSRE(min) - 1 ps after its RE_n edge.
    TdqsreEarly,
    /// NV-DDR: DQ valid tDQSQ(max) + 1 ps after the DQS edge.
    TdqsqLate,
    /// NV-DDR: DQ goes unknown tQH(min) - 1 ps after the DQS edge.
    TqhEarly,
    /// NV-DDR: DQ / DQS released tDQSHZ(max) + 1 ps after W/R_n rose.
    TdqshzLate,
    /// The device drives a wrong status bit pattern (functional fault for scoreboards): SR[6] stays high during busy.
    RdyStuck,
}

#[derive(Clone, Debug)]
pub struct Cfg {
    pub geo: Geometry,
    pub busy: Busy,
    /// Interface the target powers up in (SDR at VccQ 3.3/1.8 V; NV-DDR3 mode 0 at VccQ 1.2 V: Section 4.5.4).
    pub power_up: Iface,
    pub supported_sdr: u16,
    pub supported_nvddr: u8,
    pub supported_nvddr2: u16,
    pub fault: DevFault,
    /// How far past its limit a faulty device output lands (1 ps in the unit tests; a few ns under Carcilator, whose wake clock is coarser).
    pub fault_ps: Ps,
    /// Picoseconds taken back off a faulty output (a device exactly at / inside its limit in the at-limit tests): `fault_ps - fault_sub`.
    pub fault_sub: Ps,
}

impl Cfg {
    pub fn new() -> Cfg {
        Cfg {
            geo: Geometry::small(),
            busy: Busy::fast(),
            power_up: Iface::Sdr,
            supported_sdr: 0x3f,
            supported_nvddr: 0x3f,
            supported_nvddr2: 0x7ff,
            fault: DevFault::None,
            fault_ps: 1,
            fault_sub: 0,
        }
    }
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg::new()
    }
}
