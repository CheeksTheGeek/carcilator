// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Resolution of the parameter tables (`generated.rs`) to the limits the checker uses, for one configuration:
//! clocks `nCK = max(printed min nCK, RU(ps / tCK))` (JESD209-2F 12.2.1) and picoseconds for the absolute limits.

use crate::config::{Config, Kind};
use crate::spec::{Cell, row};

/// The resolved limits of one configuration (and one de-rating state of MR4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timings {
    pub tck_ps: u32,
    /// Bin minimum RL / WL (Table 103); the programmed values must be at least these.
    pub rl_min: u32,
    pub wl_min: u32,
    // --- core, in clocks
    pub trcd: u32,
    pub trppb: u32,
    pub trpab: u32,
    pub tras: u32,
    pub tras_max_ps: u64,
    pub trc_pb: u32,
    pub trc_ab: u32,
    pub trrd: u32,
    pub tfaw: u32,
    pub tccd: u32,
    pub trtp: u32,
    pub twr: u32,
    pub twtr: u32,
    pub twra: u32,
    pub trp_nvm: u32,
    pub tmrw: u32,
    pub tmrr: u32,
    pub tcke: u32,
    pub txp: u32,
    pub tzqinit: u32,
    pub tzqcl: u32,
    pub tzqcs: u32,
    pub tzqreset: u32,
    // --- refresh (clocks) and absolute (ps)
    pub trfcab: u32,
    pub trfcpb: u32,
    pub txsr: u32,
    pub trfcab_ps: u64,
    pub tckesr_ps: u64,
    pub tdpd_ps: u64,
    pub trefi_ps: u64,
    pub trefw_ps: u64,
    pub r_refresh: u32,
    pub tinit1_ps: u64,
    pub tinit2: u32,
    pub tinit3_ps: u64,
    pub tinit4_ps: u64,
    pub tinit5_max_ps: u64,
    /// Output access time maximum (RU(tDQSCKmax/tCK) enters read-to-write): 5500 ps, de-rated 5620 / 6000 ps.
    pub tdqsck_max_ps: u64,
    // --- input timing (ps)
    pub tis_ps: u64,
    pub tih_ps: u64,
    pub tiscke_ps: u64,
    pub tihcke_ps: u64,
    pub tis_boot_ps: u64,
    pub tih_boot_ps: u64,
    pub tiscke_boot_ps: u64,
    pub tihcke_boot_ps: u64,
    pub tipw_ps: u64,
    pub tds_ps: u64,
    pub tdh_ps: u64,
    pub tdipw_ps: u64,
    pub tdqss_min_ps: u64,
    pub tdqss_max_ps: u64,
    pub tdqsh_ps: u64,
    pub tdqsl_ps: u64,
    pub tdss_ps: u64,
    pub tdsh_ps: u64,
    pub twpre_ps: u64,
    pub twpst_ps: u64,
    // --- clock
    pub tck_abs_min_ps: u64,
    pub tck_max_ps: u64,
    pub tch_abs_min_ps: u64,
    pub tch_abs_max_ps: u64,
    pub tckb_min_ps: u64,
    pub tckb_max_ps: u64,
    // --- NVM
    pub trcd_nvm: u32,
    pub trrd_nvm: u32,
    pub trc_nvm: u32,
    pub tras_nvm: u32,
}

fn mutated(cell: Cell, name: &str, max: bool, m: bool, tck: u32) -> Cell {
    if !m {
        return cell;
    }
    let d = crate::mutation::param_delta(name, max);
    if d == 0 {
        return cell;
    }
    match cell {
        Cell::Ps(p) => Cell::Ps(p + d),
        Cell::Max(n, p) => Cell::Max((n as i64 + d).max(0) as u32, p + d),
        Cell::Nck(n) => Cell::Nck((n as i64 + d).max(0) as u32),
        Cell::Tck(ppm) => Cell::Tck(ppm + d * 1_000_000 / tck as i64),
        c => c,
    }
}

impl Timings {
    /// `derate`: MR4 = 110 (SDRAM tRCD / tRC / tRAS / tRP / tRRD + 1.875 ns; NVM + tNVMDERATING; tDQSCK de-rated). `m`: apply the
    /// mutation hook (only the device's own checker does).
    pub fn resolve(cfg: &Config, derate: bool, m: bool) -> Timings {
        let tck = cfg.tck_ps;
        let bin = cfg.bin;
        let nvm = cfg.kind == Kind::Nvm;
        let min = |name: &str| -> Cell {
            let r = row(name).unwrap_or_else(|| panic!("no parameter row {name}"));
            mutated(r.min[bin], name, false, m, tck)
        };
        let max = |name: &str| -> Cell {
            let r = row(name).unwrap_or_else(|| panic!("no parameter row {name}"));
            mutated(r.max[bin], name, true, m, tck)
        };
        let nck = |c: Cell| c.nck(tck).unwrap_or(0);
        let ps = |c: Cell| c.ps(tck).unwrap_or(0).max(0) as u64;
        // effective time of a max(nCK, ps) cell, with `extra` ps added to its time part
        let eff = |c: Cell, extra: i64| -> i64 {
            match c {
                Cell::Max(n, p) => (n as i64 * tck as i64).max(p + extra),
                Cell::Ps(p) => p + extra,
                Cell::Nck(n) => n as i64 * tck as i64,
                _ => 0,
            }
        };
        let ru = |p: i64| -> u32 { ((p + tck as i64 - 1).div_euclid(tck as i64)).max(0) as u32 };
        let g = cfg.grade.label();
        let dsd = if derate && !nvm { row("tDERATE(SDRAM)").unwrap().min[bin].ps(tck).unwrap_or(0) } else { 0 };
        let dnv = if derate && nvm { [0, 1875, 3750, 7500][cfg.opt.nvm.derating as usize & 3] } else { 0 };
        let der = dsd + dnv;

        let (rl_min, wl_min) = if nvm {
            (nck(min("RL(NVM)")), nck(min("WL(NVM)")))
        } else {
            (nck(min("RL(SDRAM)")), nck(min("WL(SDRAM)")))
        };
        let bank8 = cfg.geo.banks == 8;
        let mut t = Timings {
            tck_ps: tck,
            rl_min,
            wl_min,
            trcd: 0,
            trppb: 0,
            trpab: 0,
            tras: 0,
            tras_max_ps: 0,
            trc_pb: 0,
            trc_ab: 0,
            trrd: 0,
            tfaw: 0,
            tccd: 0,
            trtp: 0,
            twr: 0,
            twtr: 0,
            twra: 0,
            trp_nvm: 0,
            tmrw: nck(min("tMRW")),
            tmrr: nck(min("tMRR")),
            tcke: nck(min("tCKE")),
            txp: 0,
            tzqinit: 0,
            tzqcl: 0,
            tzqcs: 0,
            tzqreset: 0,
            trfcab: 0,
            trfcpb: 0,
            txsr: 0,
            trfcab_ps: 0,
            tckesr_ps: 0,
            tdpd_ps: 0,
            trefi_ps: 0,
            trefw_ps: 32_000_000_000,
            r_refresh: 0,
            tinit1_ps: ps(min("tINIT1")),
            tinit2: nck(min("tINIT2")),
            tinit3_ps: ps(min("tINIT3")),
            tinit4_ps: ps(min("tINIT4")),
            tinit5_max_ps: ps(max("tINIT5")),
            tdqsck_max_ps: ps(max(if derate { "tDQSCK(derated)" } else { "tDQSCK" })),
            tis_ps: ps(min("tIS")),
            tih_ps: ps(min("tIH")),
            tiscke_ps: ps(min("tISCKE")),
            tihcke_ps: ps(min("tIHCKE")),
            tis_boot_ps: ps(min("tISb")),
            tih_boot_ps: ps(min("tIHb")),
            tiscke_boot_ps: ps(min("tISCKEb")),
            tihcke_boot_ps: ps(min("tIHCKEb")),
            tipw_ps: ps(min("tIPW")),
            tds_ps: ps(min("tDS")),
            tdh_ps: ps(min("tDH")),
            tdipw_ps: ps(min("tDIPW")),
            tdqss_min_ps: ps(min("tDQSS")),
            tdqss_max_ps: ps(max("tDQSS")),
            tdqsh_ps: ps(min("tDQSH")),
            tdqsl_ps: ps(min("tDQSL")),
            tdss_ps: ps(min("tDSS")),
            tdsh_ps: ps(min("tDSH")),
            twpre_ps: ps(min("tWPRE")),
            twpst_ps: ps(min("tWPST")),
            tck_abs_min_ps: ps(min("tCK(abs)")),
            tck_max_ps: ps(max("tCK(avg)")),
            tch_abs_min_ps: ps(min("tCH(abs)")),
            tch_abs_max_ps: ps(max("tCH(abs)")),
            tckb_min_ps: ps(min("tCKb")),
            tckb_max_ps: ps(max("tCKb")),
            trcd_nvm: 0,
            trrd_nvm: 0,
            trc_nvm: 0,
            tras_nvm: 0,
        };
        if nvm {
            let trcdmin = cfg.opt.nvm.trcd_ps as i64 + der;
            t.trcd_nvm = nck(mutated(Cell::Max(5, trcdmin), "tRCD(NVM)", false, m, tck));
            t.trrd_nvm = nck(mutated(Cell::Max(5, trcdmin), "tRRD(NVM)", false, m, tck));
            t.trc_nvm = nck(mutated(Cell::Max(5, trcdmin), "tRC(NVM)", false, m, tck));
            t.tras_nvm = nck(mutated(Cell::Max(5, trcdmin), "tRAS(NVM)", false, m, tck));
            t.tccd = nck(min("tCCD(NVM)"));
            t.twra = nck(min("tWRA"));
            t.twtr = nck(min("tWTR(NVM)"));
            t.trp_nvm = nck(min("tRP(NVM)"));
            t.txp = nck(min("tXP(NVM)"));
            t.tzqinit = nck(min("tZQINIT"));
            t.tzqcl = nck(min("tZQCL"));
            t.tzqcs = nck(min("tZQCS"));
            t.tzqreset = nck(min("tZQRESET"));
            t.trrd = t.trrd_nvm;
            t.trcd = t.trcd_nvm;
            t.tras = t.tras_nvm;
            t.trppb = t.trp_nvm;
            t.trpab = t.trp_nvm;
            t.trc_pb = t.trc_nvm;
            t.trc_ab = t.trc_nvm;
        } else {
            let rcd = min(&format!("tRCD({g})"));
            let rp = min(&format!("tRPpb({g})"));
            let rpab = min(&format!("{}({g})", if bank8 { "tRPab8" } else { "tRPab4" }));
            let ras = min("tRAS");
            t.trcd = ru(eff(rcd, der));
            t.trppb = ru(eff(rp, der));
            t.trpab = ru(eff(rpab, der));
            t.tras = ru(eff(ras, der));
            t.tras_max_ps = ps(max("tRAS"));
            // tRC = tRAS + tRP (printed as the sum, in ns)
            t.trc_pb = ru(eff(ras, der) + eff(rp, der));
            t.trc_ab = ru(eff(ras, der) + eff(rpab, der));
            t.trrd = ru(eff(min("tRRD"), der));
            t.tfaw = nck(min("tFAW"));
            t.tccd = if cfg.kind == Kind::S4 { nck(min("tCCD(S4)")) } else { nck(min("tCCD(S2)")) };
            t.trtp = nck(min("tRTP"));
            t.twr = nck(min("tWR"));
            t.twtr = nck(min("tWTR"));
            t.txp = nck(min("tXP"));
            if cfg.kind == Kind::S4 {
                t.tzqinit = nck(min("tZQINIT"));
                t.tzqcl = nck(min("tZQCL"));
                t.tzqcs = nck(min("tZQCS"));
                t.tzqreset = nck(min("tZQRESET"));
            }
            t.tckesr_ps = eff(min("tCKESR"), 0) as u64;
            t.tdpd_ps = ps(min("tDPD"));
            let r = cfg.refresh().expect("SDRAM refresh row");
            t.trfcab_ps = r.trfcab_ps;
            t.trfcab = ru(r.trfcab_ps as i64);
            t.trfcpb = ru(r.trfcpb_ps as i64);
            t.txsr = ru(r.trfcab_ps as i64 + 10_000);
            t.trefi_ps = r.trefi_ps;
            t.r_refresh = r.r;
        }
        t
    }

    /// Clocks of a time in ps: `RU(ps / tCK)`.
    pub fn ru(&self, ps: u64) -> u32 {
        ps.div_ceil(self.tck_ps as u64) as u32
    }
}
