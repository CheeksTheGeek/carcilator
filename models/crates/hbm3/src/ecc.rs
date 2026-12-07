// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! On-die ECC bookkeeping: the error counter behind the SEV transparency threshold and the ECS error log (JESD238B.01 §6.9.3-§6.9.5).

use crate::memory::{CellAddr, Severity};

/// ECS error log (Table 57): the counts of each class and the address of the highest-priority error (UE > CEm > CEs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EcsLog {
    pub ces: u32,
    pub cem: u32,
    pub ue: u32,
    pub worst: Option<(CellAddr, Severity)>,
}

#[derive(Clone, Debug, Default)]
pub struct Ecc {
    /// ERRCNT: corrected single-bit errors seen (reads and ECS).
    pub errcnt: u32,
    pub log: EcsLog,
    pub(crate) scan: [Option<CellAddr>; 2],
    /// The highest-priority error per {SID, PC} for the ECS_ERROR_LOG instruction (Table 129): index `sid * 2 + pc`.
    pub per: [Option<(CellAddr, Severity)>; 8],
}

impl Ecc {
    pub fn new() -> Ecc {
        Ecc::default()
    }
    pub fn reset_log(&mut self) {
        self.log = EcsLog::default();
        self.per = [None; 8];
    }
    pub(crate) fn record(&mut self, a: CellAddr, s: Severity) {
        match s {
            Severity::Ne => return,
            Severity::Ces => self.log.ces += 1,
            Severity::Cem => self.log.cem += 1,
            Severity::Ue => self.log.ue += 1,
        }
        if self.log.worst.is_none_or(|(_, w)| s >= w) {
            self.log.worst = Some((a, s));
        }
        let slot = ((a.1 >> 4) as usize & 3) * 2 + a.0 as usize;
        if self.per[slot].is_none_or(|(_, w)| s >= w) {
            self.per[slot] = Some((a, s));
        }
    }
}
