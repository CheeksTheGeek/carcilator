// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The controller's limits, all resolved from `lpddr4::Timings` (the device checker's own tables) at the running clock, and the mode register values.

use lpddr4::spec::{LAT_X16, band_of_tck, geometry};
use lpddr4::{Config, Timings};

/// Every number the scheduler uses. `*_ps` fields are picoseconds, the rest are nCK. A limit that the device derives as a sum of two table rows is resolved as the sum in
/// ps and rounded up once (`trc_*`), exactly as the device does.
#[derive(Clone, Debug)]
pub struct Params {
    pub rate: u32,
    pub density: u32,
    pub tck: i64,
    pub band: usize,
    pub rl: i64,
    pub wl: i64,
    pub nwr: i64,
    pub nrtp: i64,
    pub rows: u32,
    pub row_bits: u32,
    pub trcd_ps: i64,
    pub trp_pb_ps: i64,
    pub trp_ab_ps: i64,
    pub tras_ps: i64,
    pub trrd_ps: i64,
    pub tfaw_ps: i64,
    pub tppd_ps: i64,
    /// The column to column spacing of BL16 in nCK: max(BL/2, tCCD).
    pub tccd: i64,
    pub trtp_ps: i64,
    pub twr_ps: i64,
    pub twtr_ps: i64,
    /// READ to WRITE in nCK: RL + RU(tDQSCK(max)/tCK) + BL/2 + RD(tRPST) - WL + tWPRE (Table 112; defined by the device's `do_col`).
    pub trtw: i64,
    pub trfc_ab_ps: i64,
    pub trfc_pb_ps: i64,
    pub tpbr2pbr_ps: i64,
    pub tmrd_ps: i64,
    pub tmrw_ps: i64,
    pub tzqcal_ps: i64,
    pub tzqlat_ps: i64,
    pub tinit5_ps: i64,
    pub trefi_ps: i64,
    pub t_init1_ps: i64,
    pub t_init3_ps: i64,
    /// The mode register writes of the initialization: (MA, OP).
    pub mrs: Vec<(u8, u8)>,
}

impl Params {
    pub fn new(cfg: &Config) -> Params {
        let tck = cfg.tck_ps;
        let tm: Timings = cfg.timings();
        let band = band_of_tck(tck).expect("clock outside the LPDDR4 latency bands");
        let lat = LAT_X16[band];
        let nwr = lat.nwr as i64;
        let g = geometry(cfg.density_gb).expect("density");
        let ps = |n: &str| tm.min_ps(n, tck);
        let ck = |x: i64| (x + tck - 1) / tck;
        let (rl, wl) = (lat.rl as i64, lat.wl_a as i64);
        let tdqsck = ck(tm.max_ps("tDQSCK", tck));
        let b = band as u8;
        Params {
            rate: cfg.rate,
            density: cfg.density_gb,
            tck,
            band,
            rl,
            wl,
            nwr,
            nrtp: lat.nrtp as i64,
            rows: g.rows,
            row_bits: g.row_bits,
            trcd_ps: ps("tRCD"),
            trp_pb_ps: ps("tRPpb"),
            trp_ab_ps: ps("tRPab"),
            tras_ps: ps("tRAS"),
            trrd_ps: ps("tRRD"),
            tfaw_ps: ps("tFAW"),
            tppd_ps: ps("tPPD"),
            tccd: 8.max(ck(ps("tCCD"))),
            trtp_ps: ps("tRTP"),
            twr_ps: ps("tWR"),
            twtr_ps: ps("tWTR"),
            trtw: rl + tdqsck + 8 - wl + 2,
            trfc_ab_ps: ps("tRFCab"),
            trfc_pb_ps: ps("tRFCpb"),
            tpbr2pbr_ps: ps("tpbR2pbR"),
            tmrd_ps: ps("tMRD"),
            tmrw_ps: ps("tMRW"),
            tzqcal_ps: ps("tZQCAL"),
            tzqlat_ps: ps("tZQLAT"),
            tinit5_ps: ps("tINIT5"),
            trefi_ps: tm.max_ps("tREFI", tck),
            t_init1_ps: cfg.opts.t_init1_ps as i64,
            t_init3_ps: cfg.opts.t_init3_ps as i64,
            // MR1: nWR code (OP[6:4]) of the band, BL16, RD preamble / post-amble 0; MR2: WL code OP[5:3] (set A), RL code OP[2:0]
            mrs: vec![(1, b << 4), (2, (b << 3) | b)],
        }
    }

    /// `ps` rounded up to whole clocks.
    pub fn ck(&self, ps: i64) -> i64 {
        (ps + self.tck - 1) / self.tck
    }

    /// Bursts per row: 64 (C[9:4] of a BL16 column address).
    pub const BURSTS_PER_ROW: u32 = 64;
}
