// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The single funnel every checker of this crate reports through, and the mutation hooks that sit on it.

use crate::mutation;
use crate::rules::Rule;
use periph::{Ps, Violation};

/// Collects violations. Every rule of every checker goes through [`Reporter::chk`] (the rule holds when `ok`) or [`Reporter::fail`] (the rule is broken), so a
/// mutant that deletes or inverts a rule is one hook here.
#[derive(Clone, Debug, Default)]
pub struct Reporter {
    pub v: Vec<Violation<Rule>>,
    /// Current time of the observation (ps), stamped into violations.
    pub now: Ps,
}

impl Reporter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The rule `rule` holds when `ok`; a violation with `msg()` otherwise.
    pub fn chk(&mut self, rule: Rule, ok: bool, msg: impl FnOnce() -> String) {
        if mutation::on(rule.id()) || !ok {
            self.fail(rule, msg);
        }
    }

    /// The rule `rule` is broken.
    pub fn fail(&mut self, rule: Rule, msg: impl FnOnce() -> String) {
        if mutation::off(rule.id()) {
            return;
        }
        self.v.push(Violation { rule, t: self.now, msg: msg() });
    }

    /// The sorted distinct rule IDs reported so far.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    /// The distinct rules reported so far, in catalogue order.
    pub fn rules(&self) -> Vec<Rule> {
        let mut s: Vec<Rule> = self.v.iter().map(|x| x.rule).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    pub fn is_clean(&self) -> bool {
        self.v.is_empty()
    }

    pub fn has(&self, r: Rule) -> bool {
        self.v.iter().any(|x| x.rule == r)
    }
}
