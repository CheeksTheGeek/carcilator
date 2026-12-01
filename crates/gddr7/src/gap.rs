// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The command-to-command delay matrix: JESD239F §6.11 Table 90 (p.192) and the command-delay rows of Table 150 (p.298-302), as one
//! function from (previous command, next command, same bank?) to the named rules and their limits in nCK4. Limits that come from blank
//! (vendor) cells are the profile's values in [`Timings`]; the formulas are exactly the printed ones.

use crate::profile::Timings;
use crate::rules::Rule;

/// Command kinds the delay matrix distinguishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum K {
    Act,
    Rd,
    Rda,
    Wr,
    Wra,
    Pre,
    Preab,
    Refpb,
    Refab,
    Rfmpb,
    Rfmab,
    Mrs,
    Ldff,
    Rdtr,
    Wrtr,
    Rdwtec,
    Ird,
    Pde,
    Sle,
    Rckstrt,
    Rckstop,
}

impl K {
    pub const ALL: [K; 21] = [
        K::Act, K::Rd, K::Rda, K::Wr, K::Wra, K::Pre, K::Preab, K::Refpb, K::Refab, K::Rfmpb, K::Rfmab, K::Mrs, K::Ldff, K::Rdtr, K::Wrtr, K::Rdwtec, K::Ird,
        K::Pde, K::Sle, K::Rckstrt, K::Rckstop,
    ];
    pub fn name(self) -> &'static str {
        match self {
            K::Act => "ACT",
            K::Rd => "RD",
            K::Rda => "RDA",
            K::Wr => "WR",
            K::Wra => "WRA",
            K::Pre => "PREpb",
            K::Preab => "PREab",
            K::Refpb => "REFpb",
            K::Refab => "REFab",
            K::Rfmpb => "RFMpb",
            K::Rfmab => "RFMab",
            K::Mrs => "MRS",
            K::Ldff => "LDFF",
            K::Rdtr => "RDTR",
            K::Wrtr => "WRTR",
            K::Rdwtec => "RDWTEC",
            K::Ird => "IRD",
            K::Pde => "PDE",
            K::Sle => "SLE",
            K::Rckstrt => "RCKSTRT",
            K::Rckstop => "RCKSTOP",
        }
    }
    /// Does the command carry a bank address (the delay matrix distinguishes same / other bank only for these)?
    pub fn has_bank(self) -> bool {
        matches!(self, K::Act | K::Rd | K::Rda | K::Wr | K::Wra | K::Pre | K::Refpb | K::Rfmpb)
    }
}

/// MR-programmed values (nCK4) the matrix needs, read from the mode registers by the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lat {
    pub rl: i64,
    pub dqerl: i64,
    pub wl: i64,
    /// BL / 8: 2 in PAM3 (BL16), 4 in NRZ (BL32) (Table 150 note 47).
    pub bl8: i64,
    pub wrcrc2err: i64,
    pub ras: i64,
    pub wr: i64,
    pub rtpsb: i64,
    /// RCKEN + CAPARBLK_LAT (explicit CAPARBLK latency), RCK_LS and RCKSTOP_LAT + CAPARBLK_LAT in nCK4 (§6.9 p.168-169).
    pub rcken: i64,
    pub rck_ls: i64,
    pub rckstop_lat: i64,
}

/// `(rule, limit)` pairs that apply from a `prev` command to a `next` command; `same` = both address the same bank. `prev_tr` is the TR bit
/// of a REFab / SRE (training allowed during the refresh).
pub fn gaps(prev: K, prev_tr: bool, next: K, same: bool, tm: &Timings, l: &Lat) -> Vec<(Rule, i64)> {
    let mut v: Vec<(Rule, i64)> = Vec::new();
    let rdlat = l.rl + l.dqerl + l.bl8; // RL + DQERL + BL/8
    let rtw = rdlat + 3 - l.wl; // tRTW with tBTT = 0 (a profile value, defined here)
    let rtrw = l.rl + l.bl8 + 3 - l.wl;
    let wrlat = l.wl + l.bl8;
    match prev {
        K::Act => match next {
            K::Rd | K::Rda if same => v.push((Rule::tRCDRD, tm.trcdrd)),
            K::Wr | K::Wra if same => v.push((Rule::tRCDWR, tm.trcdwr)),
            K::Ldff => v.push((Rule::tRCDLTR, tm.trcdtr)),
            K::Rdtr | K::Rdwtec => v.push((Rule::tRCDRTR, tm.trcdtr)),
            K::Wrtr => v.push((Rule::tRCDWTR, tm.trcdtr)),
            K::Pre if same => v.push((Rule::tRAS, l.ras.max(tm.tras_min))),
            K::Act if same => v.push((Rule::tRC, l.ras.max(tm.tras_min) + tm.trp)),
            K::Act => v.push((Rule::tRRD, tm.trrd)),
            K::Refpb | K::Rfmpb if !same => v.push((Rule::tRRD, tm.trrd)),
            K::Mrs => v.push((Rule::tACTMRS, tm.tmrd)),
            K::Pde => v.push((Rule::tACTPDE, 2)),
            _ => {}
        },
        K::Rd | K::Rda => {
            match next {
                K::Pre if same && prev == K::Rd => v.push((Rule::tRTPSB, tm.trtpsb)),
                K::Preab => v.push((Rule::tRTPSB, tm.trtpsb)),
                K::Mrs => v.push((Rule::tRDMRS, rdlat + 2)),
                K::Wr | K::Wra => v.push((Rule::tRTW, rtw)),
                K::Rd | K::Rda => v.push(if same { (Rule::tCCDSB, 4) } else { (Rule::tCCD, l.bl8) }),
                K::Rdtr | K::Rdwtec | K::Ird => v.push((Rule::tRDRTR, rdlat + 2)),
                K::Rckstop => v.push((Rule::tRD2RCKSTOP, rdlat + 2 - l.rckstop_lat)),
                K::Wrtr => v.push((Rule::tRTW, rtw)),
                K::Ldff => v.push((Rule::tRDTLT, rdlat + 2)),
                K::Refab => v.push((Rule::tRDREFab, rdlat + 2)),
                K::Pde => v.push((Rule::tRDPDE, rdlat + 2)),
                _ => {}
            }
            if prev == K::Rda && matches!(next, K::Act | K::Refpb | K::Rfmpb) && same {
                v.push((Rule::tRP, l.rtpsb + tm.trp));
            }
            if prev == K::Rda && next == K::Sle {
                v.push((Rule::tRDASLE, (rdlat + 4).max(l.rtpsb + tm.trp)));
            }
        }
        K::Wr | K::Wra => {
            match next {
                K::Pre if same && prev == K::Wr => v.push((Rule::tWR, wrlat + tm.twr)),
                K::Preab => v.push((Rule::tWR, wrlat + tm.twr)),
                K::Mrs => v.push(if prev == K::Wr { (Rule::tWRMRS, wrlat + l.wrcrc2err + 2) } else { (Rule::tWRAMRS, wrlat + l.wrcrc2err + 2 + tm.twr + tm.trp) }),
                K::Wr | K::Wra => v.push(if same { (Rule::tCCDSB, 4) } else { (Rule::tCCD, l.bl8) }),
                K::Rd => v.push(if same { (Rule::tWTRSB, wrlat + tm.twtrsb) } else { (Rule::tWTR, wrlat + tm.twtr) }),
                K::Rda if same => v.push((Rule::tWTRSB, wrlat + (tm.twr - tm.trtpsb).max(tm.twtrsb))),
                K::Rda => v.push((Rule::tWTR, wrlat + tm.twtr)),
                K::Ldff => v.push((Rule::tWRTLT, wrlat + tm.twtr)),
                K::Rdtr | K::Rdwtec | K::Ird => v.push((Rule::tWRRTR, wrlat + tm.twtr)),
                K::Wrtr => v.push((Rule::tWRWTR, wrlat + 2)),
                K::Pde => v.push((Rule::tWRPDE, wrlat + 2 + l.wrcrc2err)),
                _ => {}
            }
            if prev == K::Wra && matches!(next, K::Act | K::Refpb | K::Rfmpb) && same {
                v.push((Rule::tRP, wrlat + l.wr + tm.trp));
            }
            if prev == K::Wra && next == K::Sle {
                v.push((Rule::tWRASLE, wrlat + 2 + l.wrcrc2err.max(l.wr + tm.trp)));
            }
        }
        K::Pre | K::Preab => match next {
            K::Act if same || prev == K::Preab => v.push((Rule::tRP, tm.trp)),
            K::Refpb | K::Rfmpb if same || prev == K::Preab => v.push((Rule::tRP, tm.trp)),
            K::Refab | K::Rfmab => v.push((Rule::tRP, tm.trp)),
            K::Pre | K::Preab if !prev_tr => v.push((Rule::tPPD, 2)),
            // an auto precharge (recorded with `prev_tr`, no CA command) is exempt like it is from tPPD
            K::Act | K::Refpb if !same && prev == K::Pre && !prev_tr => v.push((Rule::tRPD, 2)),
            K::Mrs if prev == K::Pre && !prev_tr => v.push((Rule::tRPD, 2)),
            K::Sle => v.push((Rule::tPRESLE, tm.trp + 2)),
            K::Pde => v.push((Rule::tPREPDE, 2)),
            _ => {}
        },
        K::Refpb | K::Rfmpb => {
            let (rfc, rfcr) = if prev == K::Refpb { (tm.trfcpb, Rule::tRFCpb) } else { (tm.trfmpb, Rule::tRFMpb) };
            match next {
                K::Act | K::Refpb | K::Rfmpb if same => v.push((rfcr, rfc)),
                K::Act | K::Refpb | K::Rfmpb => v.push((Rule::tRREFD, tm.trrefd)),
                K::Refab | K::Rfmab | K::Preab => v.push((rfcr, rfc)),
                K::Sle => v.push((Rule::tREFpbSLE, rfc + 2)),
                K::Pde => v.push((Rule::tREFPDE, 2)),
                _ => {}
            }
        }
        K::Refab | K::Rfmab => {
            let (rfc, rfcr) = if prev == K::Refab { (tm.trfcab, Rule::tRFCab) } else { (tm.trfmab, Rule::tRFMab) };
            match next {
                K::Pde => v.push((Rule::tREFPDE, 2)),
                K::Sle => v.push((Rule::tREFabSLE, rfc + 2)),
                K::Mrs if prev_tr => v.push((Rule::tREFMRS, tm.tko.max(tm.tmrd))),
                K::Ldff if prev_tr => v.push((Rule::tREFLDFF, tm.tko.max(tm.trrefd))),
                K::Rdtr | K::Wrtr | K::Rdwtec if prev_tr => v.push((Rule::tKO, tm.tko)),
                _ => v.push((rfcr, rfc)),
            }
        }
        K::Mrs => {
            if next == K::Mrs {
                v.push((Rule::tMRD, tm.tmrd));
            } else if next != K::Pde {
                v.push((Rule::tMOD, tm.tmod));
            } else {
                v.push((Rule::tMRSPDE, tm.tmod));
            }
            if next == K::Sle {
                v.push((Rule::tMRSSLE, tm.tmod));
            }
        }
        K::Ldff => match next {
            K::Ldff => v.push((Rule::tLTLTR, tm.tltltr)),
            K::Rdtr => v.push((Rule::tLTRTR, tm.tltrtr)),
            K::Refpb | K::Rfmpb | K::Refab => v.push((Rule::tLTRR, tm.trrefd)),
            _ => {}
        },
        K::Rdtr | K::Rdwtec | K::Ird => {
            match next {
                K::Rd | K::Rda => v.push((Rule::tRTRRD, l.rl + l.bl8 + 2)),
                K::Rdtr | K::Rdwtec => v.push((Rule::tRTRRTR, l.rl + l.bl8 + 2)),
                K::Ird if prev == K::Ird && same => v.push((Rule::tIRD2IRDSA, l.bl8)),
                K::Ird if prev == K::Ird => v.push((Rule::tIRD2IRD, tm.tird2ird)),
                K::Rckstop => v.push((Rule::tRD2RCKSTOP, rdlat + 2 - l.rckstop_lat)),
                K::Ird => v.push((Rule::tRTRRTR, l.rl + l.bl8 + 2)),
                K::Ldff => v.push((Rule::tRTRTLT, l.rl + l.bl8 + 2)),
                K::Wr | K::Wra | K::Wrtr => v.push((Rule::tRTRWR, rtrw)),
                K::Mrs => v.push((Rule::tRDMRS, l.rl + l.bl8 + 2)),
                K::Pde => v.push((Rule::tRDPDE, l.rl + l.bl8 + 2)),
                _ => {}
            }
        }
        K::Wrtr => match next {
            K::Rdtr | K::Rdwtec | K::Ird => v.push((Rule::tWTRTR, wrlat + 2)),
            K::Rd | K::Rda => v.push((Rule::tWTRTR, wrlat + 2)),
            K::Wr | K::Wra => v.push((Rule::tWTRWR, wrlat + 2)),
            K::Wrtr => v.push((Rule::tCCD, l.bl8)),
            K::Mrs => v.push((Rule::tWRMRS, wrlat + l.wrcrc2err + 2)),
            K::Pde => v.push((Rule::tWRPDE, wrlat + 2 + l.wrcrc2err)),
            _ => {}
        },
        K::Rckstrt => match next {
            K::Rd | K::Rda | K::Rdtr | K::Rdwtec | K::Ird => v.push((Rule::tRCKSTRT2RD, 2)),
            K::Rckstop => v.push((Rule::tRCKST2SP, l.rcken + l.rck_ls + tm.rck_hs_min)),
            K::Pde => v.push((Rule::tRCKSTRT2PDE, l.rcken + l.rck_ls + 2)),
            K::Mrs => v.push((Rule::tRCKSTRT2MRS, l.rcken + 2)),
            _ => {}
        },
        K::Rckstop => match next {
            K::Rckstrt | K::Rd | K::Rda | K::Rdtr | K::Rdwtec | K::Ird => v.push((Rule::tRCKSP2ST, tm.trcksp2st.max(l.rckstop_lat - tm.rck_lz_ps / tm.tck4_ps as i64))),
            K::Pde => v.push((Rule::tRCKSTOP2PDE, l.rckstop_lat + 2)),
            K::Mrs => v.push((Rule::tRCKSTOP2MRS, l.rckstop_lat + 2)),
            _ => {}
        },
        K::Pde | K::Sle => {}
    }
    v
}
