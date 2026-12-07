// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The timing limits of one speed grade, resolved from the generated tables (JESD251D Tables 23, 24, 25).

use crate::generated::{Grade, LIMITS, Limits};
use crate::{mutation, Ps};

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub grade: Grade,
    l: Limits,
}

fn adj(name: &str, v: u64) -> u64 {
    (v as i64 + mutation::delta(name)).max(0) as u64
}

impl Timing {
    pub fn new(grade: Grade) -> Timing {
        Timing { grade, l: LIMITS[grade.index()] }
    }
    /// tPERIOD minimum (ps), unmutated (used to build waveforms).
    pub fn period_nominal(&self) -> Ps {
        self.l.tperiod_min.unwrap()
    }
    /// tPERIOD minimum (ps) as the checker applies it.
    pub fn period(&self) -> Ps {
        adj("tPERIOD", self.l.tperiod_min.unwrap())
    }
    pub fn ckdcd(&self) -> Ps {
        adj("tCKDCD", self.l.tckdcd_max.unwrap())
    }
    pub fn ckmpw(&self) -> Ps {
        adj("tCKMPW", self.l.tckmpw_min.unwrap())
    }
    pub fn isu(&self) -> Ps {
        adj("tISUddr", self.l.tisuddr_min.unwrap())
    }
    pub fn ih(&self) -> Ps {
        adj("tIHddr", self.l.tihddr_min.unwrap())
    }
    pub fn dsdcd(&self) -> Ps {
        adj("tDSDCD", self.l.tdsdcd_max.unwrap())
    }
    pub fn dsmpw(&self) -> Ps {
        adj("tDSMPW", self.l.tdsmpw_min.unwrap())
    }
    pub fn rq(&self) -> Ps {
        adj("tRQ", self.l.trq_max.unwrap())
    }
    pub fn rqh(&self) -> Ps {
        adj("tRQH", self.l.trqh_max.unwrap())
    }
    pub fn ckl_csl(&self) -> Ps {
        adj("tCKLCSL", self.l.tcklcsl_min.unwrap())
    }
    pub fn csl_ckh(&self) -> Ps {
        adj("tCSLCKH", self.l.tcslckh_min.unwrap())
    }
    pub fn ckl_csh(&self) -> Ps {
        adj("tCKLCSH", self.l.tcklcsh_min.unwrap())
    }
    pub fn csh_ckh(&self) -> Ps {
        adj("tCSHCKH", self.l.tcshckh_min.unwrap())
    }
    /// tDSLCSH: 80 % of the grade's tPERIOD minimum (defined here).
    pub fn dsl_csh(&self) -> Ps {
        adj("tDSLCSH", self.l.tperiod_min.unwrap() * 4 / 5)
    }
    /// tCSHDST maximum.
    pub fn csh_dst(&self) -> Ps {
        adj("tCSHDST", self.l.tcshdst_max.unwrap())
    }
    pub fn csl_dsl(&self) -> Ps {
        adj("tCSLDSL", self.l.tcsldsl_min.unwrap())
    }
    pub fn dst_csl(&self) -> Ps {
        adj("tDSTCSL", self.l.tdstcsl_min.unwrap())
    }
    /// DS duty-cycle distortion limit: tCKDCD + tDSDCD (defined here, see timing.toml).
    pub fn ds_dcd(&self) -> Ps {
        self.ckdcd() + self.dsdcd()
    }
}
