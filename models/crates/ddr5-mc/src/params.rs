// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The controller's timing limits in nCK, resolved from the JESD79-5 tables (`ddr5::Timings`, JESD79-5 2020 Jul Tables 467-475, 520-522 and
//! the 13.2 rounding) for one device configuration, plus the mode register codes the controller programs.

use ddr5::mr::{MR13_TABLE, RTP_CODES, WR_CODES};
use ddr5::{Config, Timings, Width};
use dfi::LinkCfg;

/// Read preamble 1 tCK / write preamble 2 tCK / postambles 0.5 tCK: the MR8 value the controller programs (Table 9 default), `0b0000_1000`.
pub const MR8_VALUE: u8 = 0b0000_1000;
/// Write preamble in tCK that MR8 selects (OP[4:3] = 01, JESD79-5 3.5.9).
pub const WPRE_TCK: i64 = 2;
/// Data clocks of one BL16 burst.
pub const BURST_CLOCKS: i64 = 8;

#[derive(Clone, Debug)]
pub struct Params {
    pub cfg: Config,
    pub tck_ps: i64,
    pub rl: i64,
    pub wl: i64,
    pub trcd: i64,
    pub trp: i64,
    pub tras: i64,
    pub trc: i64,
    pub trrd_s: i64,
    pub trrd_l: i64,
    pub tfaw: i64,
    pub tccd_s: i64,
    pub tccd_l: i64,
    /// tCCD_L_WR2 on x8/x16, tCCD_L_WR on x4 (non-RMW writes only: the controller issues no partial writes).
    pub tccd_l_wr: i64,
    pub twtr_s: i64,
    pub twtr_l: i64,
    /// WR code of MR6 (nCK) the controller programs and tRTP likewise: the device takes the larger of the code and the table row.
    pub nwr: i64,
    pub nrtp: i64,
    pub tppd: i64,
    pub trfc1: i64,
    pub trfc2: i64,
    pub trfcsb: i64,
    pub trefsbrd: i64,
    pub tmrd: i64,
    pub tmrw: i64,
    pub tmpc: i64,
    pub tmrr: i64,
    pub tzqcal: i64,
    pub tzqlat: i64,
    pub tdllk: i64,
    /// tREFI1 / tREFI2 (<= 85 C) in nCK, rounded down.
    pub trefi1: i64,
    pub trefi2: i64,
    pub wr_code: u8,
    pub rtp_code: u8,
    pub mr13_code: u8,
    pub mr0_value: u8,
    pub banks_per_group: u32,
    pub bank_groups: u32,
    pub x4: bool,
    /// DFI timing of the PHY (data clocks).
    pub tphy_wrlat: i64,
    pub trddata_en: i64,
    /// Longest DFI clocks from `dfi_phyupd_req` to `dfi_phyupd_ack`.
    pub tphyupd_resp: u64,
}

impl Params {
    pub fn new(cfg: Config, link: &LinkCfg) -> Params {
        let t = Timings::resolve(&cfg);
        let n = |s: &str| t.min(s).nck;
        let kb = if cfg.geometry().page_kb == 1 { "1K" } else { "2K" };
        let tck = cfg.tck_ps;
        let rl = cfg.bin_cl() as i64;
        let wr = n("tWR");
        let rtp = n("tRTP");
        let wr_code = WR_CODES.iter().position(|&c| c >= wr).unwrap() as u8;
        let rtp_code = RTP_CODES.iter().position(|&c| c >= rtp).unwrap() as u8;
        let c13 = MR13_TABLE.iter().position(|&(l, _, _)| l >= n("tCCD_L")).unwrap() as u8;
        let g = cfg.geometry();
        let x4 = cfg.width == Width::X4;
        Params {
            cfg,
            tck_ps: tck,
            rl,
            wl: rl - 2,
            trcd: n("tRCD"),
            trp: n("tRP"),
            tras: n("tRAS"),
            trc: n("tRC"),
            trrd_s: n(&format!("tRRD_S({kb})")),
            trrd_l: n(&format!("tRRD_L({kb})")),
            tfaw: n(&format!("tFAW_{kb}")),
            tccd_s: n("tCCD_S"),
            tccd_l: n("tCCD_L"),
            tccd_l_wr: if x4 { n("tCCD_L_WR") } else { n("tCCD_L_WR2") },
            twtr_s: n("tWTR_S"),
            twtr_l: n("tWTR_L"),
            nwr: WR_CODES[wr_code as usize],
            nrtp: RTP_CODES[rtp_code as usize],
            tppd: n("tPPD"),
            trfc1: n("tRFC1"),
            trfc2: n("tRFC2"),
            trfcsb: n("tRFCsb"),
            trefsbrd: n("tREFSBRD"),
            tmrd: n("tMRD"),
            tmrw: n("tMRW"),
            tmpc: n("tMPC_Delay"),
            tmrr: n("tMRR"),
            tzqcal: n("tZQCAL"),
            tzqlat: n("tZQLAT"),
            tdllk: MR13_TABLE[c13 as usize].2,
            trefi1: t.trefi_ps(false, false) / tck,
            trefi2: t.trefi_ps(true, false) / tck,
            wr_code,
            rtp_code,
            mr13_code: c13,
            mr0_value: (((rl - 22) / 2) as u8) << 2,
            banks_per_group: g.banks_per_group,
            bank_groups: g.bank_groups,
            x4,
            tphy_wrlat: link.timing.tphy_wrlat as i64,
            trddata_en: link.timing.trddata_en as i64,
            tphyupd_resp: link.timing.tphyupd_resp as u64,
        }
    }

    /// MR6 value: WR code in OP[3:0], tRTP code in OP[7:4].
    pub fn mr6_value(&self) -> u8 {
        self.wr_code | (self.rtp_code << 4)
    }

    /// RD to WR spacing (Table 252): CL - CWL + RBL/2 + 2 + (tRPST - 0.5) + tWPRE with the 0.5 tCK read postamble and the MR8 write preamble.
    pub fn trtw(&self) -> i64 {
        (self.rl - self.wl) + BURST_CLOCKS + 2 + WPRE_TCK
    }
}
