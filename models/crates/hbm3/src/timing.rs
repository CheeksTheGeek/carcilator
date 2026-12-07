// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Resolution of every JESD238B.01 limit into half-cycle counts (the command lattice is half-cycles: rows and column commands are
//! latched on both CK edges). `Limits::hc(rule, mr)` is the single source of every gap limit the checker uses; the CHK tests derive
//! their boundaries from the same call (`Channel::limit_hc`), the mutation hook offsets it.

use crate::config::Config;
use crate::mr::ModeRegisters;
use crate::rules::Rule;

/// Resolved limits for one configuration.
#[derive(Clone, Debug)]
pub struct Limits {
    c: u64,
    cfg: Config,
}

impl Limits {
    pub fn new(cfg: &Config) -> Limits {
        Limits { c: cfg.tck_ps as u64, cfg: cfg.clone() }
    }
    /// ceil(ps / tCK) in nCK.
    pub fn nck_up(&self, ps: u64) -> u64 {
        ps.div_ceil(self.c)
    }
    /// ceil(2 ps / tCK) in half cycles (the 0.5 x RU(2 t / tCK) rule of §6.3.2.4).
    pub fn hc_up(&self, ps: u64) -> u64 {
        (2 * ps).div_ceil(self.c)
    }
    /// tDQSS(max) = Min(200 ps, 0.2 tCK) (Table 93).
    pub fn tdqss_max_ps(&self) -> u64 {
        200u64.min(self.c / 5)
    }
    /// Max(10 x tCK, 7.5 ns): tXP and tCPDED.
    pub fn tcpded_ps(&self) -> u64 {
        (10 * self.c).max(7_500)
    }

    /// The limit of a gap rule in half cycles under the current mode registers (None: the rule is not a gap rule).
    pub fn hc(&self, r: Rule, mr: &ModeRegisters) -> Option<u64> {
        let v = &self.cfg.vendor;
        let (rl, wl, pl) = (mr.rl() as i64, mr.wl() as i64, mr.pl() as i64);
        let c = self.c;
        let rdmrs_nck = (rl + pl + 2) as u64 + self.nck_up(self.tdqss_max_ps() + 2_500);
        Some(match r {
            Rule::tRC => 2 * self.nck_up(v.trc_ps),
            Rule::tRAS => self.hc_up(v.tras_ps),
            Rule::tRCDRD => 2 * self.nck_up(v.trcdrd_ps),
            Rule::tRCDWR => 2 * self.nck_up(v.trcdwr_ps),
            Rule::tRRDL => 2 * self.nck_up(v.trrdl_ps),
            Rule::tRRDS => 2 * self.nck_up(v.trrds_ps),
            Rule::tFAW => 2 * self.nck_up(v.tfaw_ps),
            Rule::tRTP => 2 * v.trtp_nck,
            Rule::tRP => self.hc_up(v.trp_ps),
            // WRITE to PRECHARGE: WL + 2 + RU(tWR / tCK) from the WRITE (Table 33), in half cycles with the 0.5 rule
            Rule::tWR => 2 * (wl as u64 + 2) + self.hc_up(v.twr_ps),
            // auto precharge: ACT after WRA = WL + 2 + WR + RU(tRP/tCK); ACT after RDA = RTP + RU(tRP/tCK); the WRA case is the one limit
            Rule::tDAL => 2 * (wl as u64 + 2 + mr.wr() as u64 + self.nck_up(v.trp_ps)),
            Rule::tPPD => 4,
            Rule::tCCDL => 2 * 4u64.max(self.nck_up(2_500)),
            Rule::tCCDS => 4,
            Rule::tCCDR => 2 * v.tccdr_nck,
            Rule::tWTRL => 2 * (wl as u64 + 2 + v.twtrl_nck),
            Rule::tWTRS => 2 * (wl as u64 + 2 + v.twtrs_nck),
            Rule::tRTW => {
                // (RL + BL/4 - WL + 0.5) x tCK + tWDQS2DQ_O(max) - tWDQS2DQ_I(min), rounded up (Table 93 note 18)
                let ps = (rl + 2 - wl) * c as i64 + c as i64 / 2 + 2_500 - 150;
                2 * self.nck_up(ps.max(0) as u64)
            }
            Rule::tRFCab => 2 * self.nck_up(self.cfg.trfcab_ps()),
            Rule::tRFCpb => 2 * self.nck_up(self.cfg.trfcpb_ps()),
            Rule::tRREFD => 2 * 3u64.max(self.nck_up(8_000)),
            Rule::tMOD => 2 * v.tmod_nck,
            Rule::tMRD => 2 * v.tmrd_nck,
            Rule::tRDMRS => 2 * rdmrs_nck,
            Rule::tWRMRS => 2 * self.nck_up(v.twr_ps + v.trp_ps).max(pl as u64 + self.nck_up(v.tpardq_ps)).max(6),
            Rule::tXP => self.hc_up(self.tcpded_ps()),
            Rule::tCPDED => self.hc_up(self.tcpded_ps()),
            Rule::tCKPDE | Rule::tCKSRE => 2 * (self.nck_up(self.tcpded_ps()) + 1),
            Rule::tCKPDX | Rule::tCKSRX => 10,
            Rule::tACTPDE | Rule::tPRPDER | Rule::tREFPDE | Rule::tREFPBPDE => 2,
            Rule::tPRPDEF => 3,
            Rule::tMRSPDE => 2 * v.tmod_nck,
            Rule::tRDPDE => 2 * rdmrs_nck,
            Rule::tWRPDE => 2 * ((wl + pl + 3) as u64 + self.nck_up(v.twr_ps)),
            Rule::tWRAPDE => 2 * (wl + pl + 3) as u64 + 2 * mr.wr() as u64,
            Rule::tPD | Rule::tCKSR => self.hc_up(self.tcpded_ps() + 6 * c),
            Rule::tRDSRE => 2 * (rl + pl + 3) as u64,
            Rule::tXS => self.hc_up((10 * c).max(self.cfg.trfcab_ps() + 10_000)),
            Rule::tXSMRS => self.hc_up((10 * c).max(15_000)),
            Rule::tXSMRSF => self.hc_up(v.txsmrsf_ps),
            _ => return None,
        })
    }
}
