// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution (JESD270-4A §10 Tables 107/108, §6.3.2.4 rounding): the limits of a configuration at a given tCK, in half clocks (`*_hc`,
//! 1 nCK = 2 half clocks) for command-to-command spacing and in femtoseconds (`*_fs`) for pin timing. Vendor-specific rows come from
//! `Options::vendor` (HD5).

use crate::config::{Config, Stack};
use crate::generated as g;

const FS_PER_NS: f64 = 1_000_000.0;

pub fn ns_fs(ns: f64) -> u64 {
    (ns * FS_PER_NS).round() as u64
}

/// RU(x / tck).
pub fn ru(x_fs: u64, tck_fs: u64) -> u64 {
    x_fs.div_ceil(tck_fs)
}

/// nXX = 0.5 x RU(2 x tXX / tCK) of §6.3.2.4, in half clocks.
pub fn ru_hc(x_fs: u64, tck_fs: u64) -> u64 {
    (2 * x_fs).div_ceil(tck_fs)
}

#[derive(Clone, Debug)]
pub struct Timings {
    pub tck_fs: u64,
    pub ui_fs: u64,
    // ---- spacing in half clocks
    pub trc: u64,
    pub tras: u64,
    pub tras_max: u64,
    pub trcdrd: u64,
    pub trcdwr: u64,
    pub trrdl: u64,
    pub trrds: u64,
    pub tfaw: u64,
    pub trtp: u64,
    pub trp: u64,
    pub twr: u64,
    pub tppd: u64,
    pub tccdl: u64,
    pub tccds: u64,
    pub tccdr: u64,
    pub twtrl: u64,
    pub twtrs: u64,
    pub trfcab: u64,
    pub trfcpb: u64,
    pub trrefd: u64,
    pub trefi: u64,
    pub tmod: u64,
    pub tmrd: u64,
    pub tcpded: u64,
    pub tckpde: u64,
    pub tckpdx: u64,
    pub tcksre: u64,
    pub tcksrx: u64,
    pub txp: u64,
    pub txs: u64,
    pub txsmrs: u64,
    pub txsmrsf: u64,
    pub tpd: u64,
    pub tpd_max: u64,
    pub tcksr: u64,
    pub tdrfm2pre: u64,
    pub trraasrf: u64,
    pub tparac: u64,
    pub tpardq: u64,
    pub tdrfm_per_row: u64,
    // ---- pin timing in fs
    pub tis_fs: u64,
    pub tih_fs: u64,
    pub tcipw_fs: u64,
    pub tck_min_fs: u64,
    pub twdqs_min_fs: u64,
    pub tdqss_fs: u64,
    pub tdivw_fs: u64,
    pub tdipw_fs: u64,
    pub wdqs2dq_i_fs: u64,
    pub wdqs2dq_o_max_fs: u64,
    pub wdqs2dq_i_min_fs: u64,
    pub trfcab_fs: u64,
    pub trp_fs: u64,
    pub twr_fs: u64,
    pub trtp_fs: u64,
    pub tras_fs: u64,
    pub trefi_fs: u64,
    pub tosca_fs: u64,
    pub tdcmm_fs: u64,
    // ---- strobe counts (tWDQS pulses)
    pub twpre1: u32,
    pub twpre2: u32,
    pub twpst1: u32,
    pub twpst2: u32,
    pub trpre: u32,
    pub trpst: [u32; 2],
}

impl Timings {
    pub fn resolve(cfg: &Config, tck_fs: u64) -> Timings {
        let bin = cfg.bin().expect("rate bin");
        let v = &cfg.options.vendor;
        let tck = tck_fs;
        let ns = |n: &str| ns_fs(v.get(n));
        let nck_hc = |n: &str| 2 * ru(ns(n), tck);
        let ch = cfg.stack.channel_gb();
        let trfcab_ns = if cfg.stack.die_gb() == 24 {
            g::TRFCAB_24.iter().find(|(d, _)| *d == ch).unwrap().1
        } else {
            g::TRFCAB_32.iter().find(|(d, _)| *d == ch).unwrap().1
        } as f64;
        let trfcpb_ns = if cfg.stack.die_gb() == 24 { g::TRFCPB_24_NS } else { g::TRFCPB_32_NS } as f64;
        let trfcab_fs = ns_fs(trfcab_ns);
        let tcpded_fs = (10 * tck).max(ns_fs(7.5));
        let tcpded = 2 * ru(tcpded_fs, tck);
        // tRTP of Table 108 is in nCK (vendor): the profile gives it in ns and MR5 holds RU(tRTP/tCK) (§5 Table 15); the half-clock rule applies.
        let trtp_fs = ns("tRTP");
        let trefi_fs = ns_fs(g::TREFI_NS as f64);
        let brc_rows = 2 * ns_fs(g::TRRF_NS as f64);
        Timings {
            tck_fs: tck,
            ui_fs: tck / 4,
            trc: 2 * ru(ns("tRC"), tck),
            tras: ru_hc(ns("tRAS"), tck),
            tras_max: 2 * ru(9 * trefi_fs, tck),
            trcdrd: 2 * ru(ns("tRCDRD"), tck),
            trcdwr: 2 * ru(ns("tRCDWR"), tck),
            trrdl: 2 * ru(ns("tRRDL"), tck),
            trrds: 2 * ru(ns("tRRDS"), tck),
            tfaw: 2 * ru(ns("tFAW"), tck),
            trtp: ru_hc(trtp_fs, tck),
            trp: ru_hc(ns("tRP"), tck),
            twr: ru_hc(ns("tWR"), tck),
            tppd: 2 * g::TPPD_NCK as u64,
            tccdl: 2 * (4u64).max(ru(ns_fs(2.5), tck)),
            tccds: 2 * g::TCCDS_NCK as u64,
            tccdr: (2 * ns_n(v.get("tCCDR"))).max(2 * (g::TCCDS_NCK as u64 + 1)),
            twtrl: nck_hc("tWTRL"),
            twtrs: nck_hc("tWTRS"),
            trfcab: 2 * ru(trfcab_fs, tck),
            trfcpb: 2 * ru(ns_fs(trfcpb_ns), tck),
            trrefd: 2 * ru((3 * tck).max(ns_fs(8.0)), tck),
            trefi: 2 * ru(trefi_fs, tck),
            tmod: 2 * ns_n(v.get("tMOD")),
            tmrd: 2 * ns_n(v.get("tMRD")),
            tcpded,
            tckpde: 2 * (ru(tcpded_fs, tck) + 1),
            tckpdx: 2 * g::TCKPDX_NCK as u64,
            tcksre: 2 * (ru(tcpded_fs, tck) + 1),
            tcksrx: 2 * g::TCKSRX_NCK as u64,
            txp: 2 * ru(tcpded_fs, tck),
            txs: 2 * ru((10 * tck).max(trfcab_fs + ns_fs(10.0)), tck),
            txsmrs: 2 * ru((10 * tck).max(ns_fs(15.0)), tck),
            txsmrsf: nck_hc("tXSMRSF"),
            tpd: 2 * ru(tcpded_fs + 6 * tck, tck),
            tpd_max: 2 * ru(9 * trefi_fs, tck),
            tcksr: 2 * ru(tcpded_fs + 6 * tck, tck),
            tdrfm2pre: 2 * ru(ns("tDRFM2PRE"), tck),
            trraasrf: 2 * ru(ns("tRAASRF"), tck),
            tparac: 2 * ns_n(v.get("tPARAC")).max(1),
            tpardq: 2 * ns_n(v.get("tPARDQ")).max(1),
            tdrfm_per_row: 2 * ru(brc_rows, tck),
            tis_fs: g::TIS_PS[bin] as u64 * 1000,
            tih_fs: g::TIS_PS[bin] as u64 * 1000,
            tcipw_fs: g::TCIPW_PS[bin] as u64 * 1000,
            tck_min_fs: g::TCK_MIN_PS[bin] as u64 * 1000,
            // the printed tWDQS(min) is the half of tCK(min) rounded to 3 decimals (0.385 ns for 5.2 Gbps, the half of 0.7692 ns): the nominal
            // clock of the data rate must not violate it
            twdqs_min_fs: (g::TWDQS_MIN_FS[bin] as u64).min(Config::tck_of_rate(cfg.rate_mbps) / 2),
            tdqss_fs: (200_000u64).min(tck * g::TDQSS_REL_X1000 as u64 / 1000),
            tdivw_fs: tck / 4 * g::TDIVW_X1000 as u64 / 1000,
            tdipw_fs: tck / 4 * g::TDIPW_X1000 as u64 / 1000,
            wdqs2dq_i_fs: cfg.options.wdqs2dq_i_ps as u64 * 1000,
            wdqs2dq_o_max_fs: g::TWDQS2DQ_O_MAX_PS as u64 * 1000,
            wdqs2dq_i_min_fs: g::TWDQS2DQ_I_MIN_PS as u64 * 1000,
            trfcab_fs,
            trp_fs: ns("tRP"),
            twr_fs: ns("tWR"),
            trtp_fs,
            tras_fs: ns("tRAS"),
            trefi_fs,
            tosca_fs: 6_000_000_000,
            tdcmm_fs: 1_000_000_000,
            twpre1: g::TWPRE1,
            twpre2: g::TWPRE2,
            twpst1: g::TWPST1,
            twpst2: g::TWPST2,
            trpre: g::TRPRE,
            trpst: [g::TRPST0, g::TRPST1],
        }
    }
    /// tRFCab / tRFCpb for the stack (convenience for tests).
    pub fn banks_check(stack: Stack) -> u32 {
        stack.banks()
    }
}

/// A vendor row given in nCK in the profile ("nCK" unit): its integer value.
fn ns_n(x: f64) -> u64 {
    x.ceil() as u64
}

#[cfg(feature = "mutation")]
impl Timings {
    /// Test-only (tools/hbm4/mutate.sh): offset the named resolved limit by `d` half clocks (spacing fields), `d` ps (`*_fs` fields) or `d` counts.
    pub fn mutate(&mut self, field: &str, d: i64) -> bool {
        let add = |x: u64, k: i64| (x as i64 + k).max(0) as u64;
        match field {
            "trc" => self.trc = add(self.trc, d),
            "tras" => self.tras = add(self.tras, d),
            "tras_max" => self.tras_max = add(self.tras_max, d),
            "trcdrd" => self.trcdrd = add(self.trcdrd, d),
            "trcdwr" => self.trcdwr = add(self.trcdwr, d),
            "trrdl" => self.trrdl = add(self.trrdl, d),
            "trrds" => self.trrds = add(self.trrds, d),
            "tfaw" => self.tfaw = add(self.tfaw, d),
            "trtp" => self.trtp = add(self.trtp, d),
            "trp" => self.trp = add(self.trp, d),
            "twr" => self.twr = add(self.twr, d),
            "tppd" => self.tppd = add(self.tppd, d),
            "tccdl" => self.tccdl = add(self.tccdl, d),
            "tccds" => self.tccds = add(self.tccds, d),
            "tccdr" => self.tccdr = add(self.tccdr, d),
            "twtrl" => self.twtrl = add(self.twtrl, d),
            "twtrs" => self.twtrs = add(self.twtrs, d),
            "trfcab" => self.trfcab = add(self.trfcab, d),
            "trfcpb" => self.trfcpb = add(self.trfcpb, d),
            "trrefd" => self.trrefd = add(self.trrefd, d),
            "tmod" => self.tmod = add(self.tmod, d),
            "tmrd" => self.tmrd = add(self.tmrd, d),
            "tcpded" => self.tcpded = add(self.tcpded, d),
            "tckpde" => self.tckpde = add(self.tckpde, d),
            "tckpdx" => self.tckpdx = add(self.tckpdx, d),
            "tcksre" => self.tcksre = add(self.tcksre, d),
            "tcksrx" => self.tcksrx = add(self.tcksrx, d),
            "txp" => self.txp = add(self.txp, d),
            "txs" => self.txs = add(self.txs, d),
            "txsmrs" => self.txsmrs = add(self.txsmrs, d),
            "txsmrsf" => self.txsmrsf = add(self.txsmrsf, d),
            "tpd" => self.tpd = add(self.tpd, d),
            "tcksr" => self.tcksr = add(self.tcksr, d),
            "tdrfm2pre" => self.tdrfm2pre = add(self.tdrfm2pre, d),
            "trraasrf" => self.trraasrf = add(self.trraasrf, d),
            "tparac" => self.tparac = add(self.tparac, d),
            "tpardq" => self.tpardq = add(self.tpardq, d),
            "tdrfm_per_row" => self.tdrfm_per_row = add(self.tdrfm_per_row, d),
            "tis_fs" => self.tis_fs = add(self.tis_fs, 1000 * d),
            "tih_fs" => self.tih_fs = add(self.tih_fs, 1000 * d),
            "tcipw_fs" => self.tcipw_fs = add(self.tcipw_fs, 1000 * d),
            "tck_min_fs" => self.tck_min_fs = add(self.tck_min_fs, 1000 * d),
            "twdqs_min_fs" => self.twdqs_min_fs = add(self.twdqs_min_fs, 1000 * d),
            "tdqss_fs" => self.tdqss_fs = add(self.tdqss_fs, 1000 * d),
            "tdivw_fs" => self.tdivw_fs = add(self.tdivw_fs, 1000 * d),
            "tdipw_fs" => self.tdipw_fs = add(self.tdipw_fs, 1000 * d),
            "wdqs2dq_i_fs" => self.wdqs2dq_i_fs = add(self.wdqs2dq_i_fs, 1000 * d),
            "wdqs2dq_o_max_fs" => self.wdqs2dq_o_max_fs = add(self.wdqs2dq_o_max_fs, 1000 * d),
            "wdqs2dq_i_min_fs" => self.wdqs2dq_i_min_fs = add(self.wdqs2dq_i_min_fs, 1000 * d),
            "trp_fs" => self.trp_fs = add(self.trp_fs, 1000 * d),
            "twr_fs" => self.twr_fs = add(self.twr_fs, 1000 * d),
            "trtp_fs" => self.trtp_fs = add(self.trtp_fs, 1000 * d),
            "tras_fs" => self.tras_fs = add(self.tras_fs, 1000 * d),
            "tdcmm_fs" => self.tdcmm_fs = add(self.tdcmm_fs, 1000 * d),
            "trefi_fs" => self.trefi_fs = add(self.trefi_fs, 1000 * d),
            "twpre1" => self.twpre1 = add(self.twpre1 as u64, d) as u32,
            "twpre2" => self.twpre2 = add(self.twpre2 as u64, d) as u32,
            "twpst1" => self.twpst1 = add(self.twpst1 as u64, d) as u32,
            "twpst2" => self.twpst2 = add(self.twpst2 as u64, d) as u32,
            _ => return false,
        }
        true
    }
    /// The names `mutate` accepts: every limit the checker reads (fields only tests read, such as the half-clock `trefi` / `tpd_max` and the unchecked `tosca_fs` / `trpre`, are left out).
    pub const MUTABLE: &'static [&'static str] = &["trc", "tras", "tras_max", "trcdrd", "trcdwr", "trrdl", "trrds", "tfaw", "trtp", "trp", "twr", "tppd", "tccdl", "tccds", "tccdr", "twtrl", "twtrs", "trfcab", "trfcpb", "trrefd", "tmod", "tmrd", "tcpded", "tckpde", "tckpdx", "tcksre", "tcksrx", "txp", "txs", "txsmrs", "txsmrsf", "tpd", "tcksr", "tdrfm2pre", "trraasrf", "tparac", "tpardq", "tdrfm_per_row", "tis_fs", "tih_fs", "tcipw_fs", "tck_min_fs", "twdqs_min_fs", "tdqss_fs", "tdivw_fs", "tdipw_fs", "wdqs2dq_i_fs", "wdqs2dq_o_max_fs", "wdqs2dq_i_min_fs", "trp_fs", "twr_fs", "trtp_fs", "tras_fs", "tdcmm_fs", "trefi_fs", "twpre1", "twpre2", "twpst1", "twpst2", ];
}
