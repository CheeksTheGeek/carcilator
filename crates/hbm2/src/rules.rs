// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (H6): every check the model performs is a named [`Rule`] (generated from `docs/ref/hbm2/rules.toml` data by
//! `tools/hbm2/gen_ref.py`) with its JESD235D citation and provenance, and every violation is reported with the rule, time and detail.

use crate::generated::RULE_ROWS;
pub use crate::generated::Rule;
use crate::spec::RuleRow;
use std::fmt;

/// Who reports a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A violation by the controller.
    Check,
    /// An error the device is SUPPOSED to detect and report on AERR / DERR (not a violation).
    Detect,
}

impl Rule {
    pub fn row(self) -> &'static RuleRow {
        &RULE_ROWS[self as usize]
    }
    /// The printed parameter name or the rule label.
    pub fn name(self) -> &'static str {
        self.row().name
    }
    pub fn id(self) -> &'static str {
        self.row().id
    }
    /// JESD235D citation.
    pub fn src(self) -> &'static str {
        self.row().src
    }
    /// The rule's value / behaviour is fixed by this model, not printed in the specification.
    pub fn defined_here(self) -> bool {
        self.row().defined_here
    }
    pub fn owner(self) -> Owner {
        if self.row().group == "detect" { Owner::Detect } else { Owner::Check }
    }
    pub fn by_id(id: &str) -> Option<Rule> {
        Rule::ALL.iter().copied().find(|r| r.id() == id)
    }
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the sampled edge / event in ps.
    pub t_ps: u64,
    /// Clock cycle (count of CK rising edges) of the event.
    pub cyc: u64,
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HBM2 {} violated at {} ps (cycle {}): {} [{}]", self.rule.id(), self.t_ps, self.cyc, self.detail, self.rule.src())
    }
}
