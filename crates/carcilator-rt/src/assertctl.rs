// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Assertion control (IEEE 1800-2023 20.11, Tables 20-5 to 20-7): the state behind `$asserton`,
//! `$assertoff`, `$assertkill` and `$assertcontrol`, a port of `VerilatedContext::assertCtl`,
//! `assertCtlGet` and `assertOnMask` (`include/verilated.h:521-552,1396-1428`,
//! `include/verilated.cpp:3199-3262`).
//!
//! Every mask holds 3 directive bits (assert 1, cover 2, assume 4) for each of the 8 assertion
//! types (concurrent 1, simple immediate 2, observed deferred 4, final deferred 8, expect 16,
//! unique 32, unique0 64, priority 128), plus one bit for Verilator's internal checks.

use crate::context::{Context, FileLine};

/// Directive bits per assertion type (`ASSERT_DIRECTIVE_TYPE_MASK_WIDTH`).
const DIRECTIVE_WIDTH: u32 = 3;
/// Bits in a mask (`ASSERT_ON_WIDTH`): 8 types of 3 directives, and the internal bit.
const ON_WIDTH: u32 = 8 * DIRECTIVE_WIDTH + 1;
/// Kill counters, one per type/directive pair (`ASSERT_CONTROL_SLOT_COUNT`).
const SLOTS: usize = (ON_WIDTH - 1) as usize;
const ALL: u32 = (1 << ON_WIDTH) - 1;

/// What an assertion asks of the control state (`VerilatedAssertCtlQuery`), plus `AnyOn`
/// (`VerilatedContext::assertOn()`, the check of unique/priority violations and internal
/// assertions).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssertQuery {
    On,
    Kill,
    PassOnVacuous,
    PassOnNonvacuous,
    FailOn,
    AnyOn,
    /// No control has run (the state is the initial one): every assertion is on and no kill counter has moved. A unit that sees
    /// it skips the per-assertion bookkeeping of the kill counter and the on-state.
    Pristine,
}

/// `m_assertOn`, `m_assertLock`, the pass/fail masks, the kill counters and
/// `m_assertCtlsLocked` (`+verilator+assert+lock`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssertState {
    on: u32,
    lock: u32,
    pass_vacuous: u32,
    pass_nonvacuous: u32,
    fail_on: u32,
    kill: [u32; SLOTS],
    /// `+verilator+assert+lock`: every later control is ignored.
    pub locked: bool,
    /// Some control (or `+verilator+noassert`, or the model API's `set_all`) has run: the state may differ from the initial one.
    touched: bool,
    /// The state when the first control with a scope list ran (`$assertoff(0, t.dut)`, IEEE 1800-2023
    /// 20.11): every later control is in `rules`, and an assertion's state is this one with the rules
    /// that select it applied in order. `None` while every control has been global.
    base: Option<Box<AssertState>>,
    rules: Vec<ScopedRule>,
}

/// One control applied after the first scoped one: the Table 20-5 control type, the type and directive
/// masks, the hierarchy `levels` below each target (0: all) and the targets (hierarchical paths; empty
/// means the whole model).
#[derive(Clone, Debug, PartialEq, Eq)]
struct ScopedRule {
    ctl: u32,
    types: u32,
    directives: u32,
    levels: u32,
    targets: Vec<String>,
}

impl ScopedRule {
    /// Does the rule select the assertion labelled `label` (may be empty) in the instance `inst`?
    /// A target is an instance (the assertions in it and, within `levels`, below it) or the label of
    /// one assertion. Paths compare by whole components; the instance path may carry one more leading
    /// component than a target (the model's name).
    fn selects(&self, inst: &str, label: &str) -> bool {
        if self.targets.is_empty() {
            return true;
        }
        let comps: Vec<&str> = inst.split('.').collect();
        self.targets.iter().any(|t| {
            let tc: Vec<&str> = t.split('.').collect();
            (0..=1).any(|p| {
                let at = |c: &[&str]| c.len() >= p + tc.len() && c[p..p + tc.len()] == tc[..];
                if at(&comps) {
                    let depth = (comps.len() - p - tc.len()) as u32;
                    if self.levels == 0 || depth < self.levels {
                        return true;
                    }
                }
                if !label.is_empty() {
                    let mut named = comps.clone();
                    named.push(label);
                    return at(&named) && named.len() == p + tc.len();
                }
                false
            })
        })
    }
}

impl Default for AssertState {
    fn default() -> Self {
        Self {
            on: u32::MAX,
            lock: 0,
            pass_vacuous: u32::MAX,
            pass_nonvacuous: u32::MAX,
            fail_on: u32::MAX,
            kill: [0; SLOTS],
            locked: false,
            touched: false,
            base: None,
            rules: Vec::new(),
        }
    }
}

/// `assertOnMask`: the directive bits at each selected type's group.
///
/// `#[inline]` with `get` and `assert_ctl_get`: generated code passes constants, which then fold to one mask
/// test (an assertion in a clocked unit asks every cycle: 7 % of BlackParrot cmark before).
#[inline]
pub fn assert_mask(types: u32, directives: u32) -> u32 {
    (0..8)
        .filter(|i| types >> i & 1 == 1)
        .fold(0, |m, i| m | directives << (i * DIRECTIVE_WIDTH))
}

impl AssertState {
    /// `VerilatedContext::assertOn(flag)` (`verilated.cpp:3200`): every type and directive on
    /// or off; ignored once the controls are locked.
    pub fn set_all(&mut self, flag: bool) {
        self.touched = true;
        if !self.locked {
            self.on = if flag { ALL } else { 0 };
        }
    }

    /// `VerilatedContext::assertOn()`: any type or directive is on.
    pub fn any_on(&self) -> bool {
        self.on != 0
    }

    /// `+verilator+noassert`: everything off, set directly so a lock does not stop it.
    pub fn no_assert(&mut self) {
        self.touched = true;
        self.on = 0;
    }

    /// `assertCtlGet<types, directives>(query)`.
    #[inline]
    pub fn get(&self, query: AssertQuery, types: u32, directives: u32) -> u32 {
        let mask = assert_mask(types, directives);
        if query == AssertQuery::AnyOn {
            return u32::from(self.on != 0);
        }
        if query == AssertQuery::Pristine {
            return u32::from(!self.touched);
        }
        if mask == 0 {
            return 0;
        }
        match query {
            AssertQuery::On => u32::from(self.on & mask != 0),
            // A kill counter is per single type/directive pair.
            AssertQuery::Kill => self.kill[mask.trailing_zeros() as usize],
            AssertQuery::PassOnVacuous => u32::from(self.pass_vacuous & mask != 0),
            AssertQuery::PassOnNonvacuous => u32::from(self.pass_nonvacuous & mask != 0),
            AssertQuery::FailOn => u32::from(self.fail_on & mask != 0),
            AssertQuery::AnyOn | AssertQuery::Pristine => unreachable!(),
        }
    }

    /// `assertCtl(control_type, types, directives)`; `false` for a control type outside
    /// Table 20-5.
    pub fn control(&mut self, ctl: u32, types: u32, directives: u32) -> bool {
        self.touched = true;
        if self.base.is_some() {
            // a control without a scope list reaches every assertion, after the scoped ones before it
            self.rules.push(ScopedRule {
                ctl,
                types,
                directives,
                levels: 0,
                targets: Vec::new(),
            });
        }
        self.control_global(ctl, types, directives)
    }

    /// `$assertcontrol(ctl, types, directives, levels, targets...)` with a scope list: only the
    /// assertions the targets select change.
    pub fn control_scoped(
        &mut self,
        ctl: u32,
        types: u32,
        directives: u32,
        levels: u32,
        targets: Vec<String>,
    ) -> bool {
        self.touched = true;
        if !(1..=11).contains(&ctl) {
            return false;
        }
        if self.base.is_none() {
            let mut base = self.clone();
            base.rules.clear();
            self.base = Some(Box::new(base));
        }
        self.rules.push(ScopedRule {
            ctl,
            types,
            directives,
            levels,
            targets,
        });
        true
    }

    /// The state the assertion labelled `label` in instance `inst` sees.
    fn effective(&self, inst: &str, label: &str) -> AssertState {
        let mut st = self.base.as_deref().cloned().unwrap_or_default();
        for r in &self.rules {
            if r.selects(inst, label) {
                st.control_global(r.ctl, r.types, r.directives);
            }
        }
        st
    }

    fn control_global(&mut self, ctl: u32, types: u32, directives: u32) -> bool {
        if self.locked {
            return true;
        }
        let mask = assert_mask(types, directives) & ALL;
        let free = mask & !self.lock;
        match ctl {
            1 => self.lock |= mask,
            2 => self.lock &= !mask,
            3 => self.on |= free,
            4 => self.on &= !free,
            5 => {
                self.on &= !free;
                for (slot, k) in self.kill.iter_mut().enumerate() {
                    if free >> slot & 1 == 1 {
                        *k = k.wrapping_add(1);
                    }
                }
            }
            6 => {
                self.pass_vacuous |= free;
                self.pass_nonvacuous |= free;
            }
            7 => {
                self.pass_vacuous &= !free;
                self.pass_nonvacuous &= !free;
            }
            8 => self.fail_on |= free,
            9 => self.fail_on &= !free,
            10 => self.pass_nonvacuous |= free,
            11 => self.pass_vacuous &= !free,
            _ => return false,
        }
        true
    }
}

impl Context {
    /// `VerilatedContext::assertCtl`, warning on a bad control type as Verilator does.
    pub fn assert_ctl(&mut self, ctl: u32, types: u32, directives: u32) {
        if !self.assert.control(ctl, types, directives) {
            let msg =
                format!("Bad $assertcontrol control_type '{ctl}' (IEEE 1800-2023 Table 20-5)");
            self.warn(FileLine::new("", 0), &msg);
        }
    }

    /// `VerilatedContext::assertCtlGet`.
    #[inline]
    pub fn assert_ctl_get(&self, query: AssertQuery, types: u32, directives: u32) -> u32 {
        self.assert.get(query, types, directives)
    }

    /// `$assertcontrol` with a scope list (IEEE 1800-2023 20.11).
    pub fn assert_ctl_scoped(
        &mut self,
        ctl: u32,
        types: u32,
        directives: u32,
        levels: u32,
        targets: Vec<String>,
    ) {
        if !self
            .assert
            .control_scoped(ctl, types, directives, levels, targets)
        {
            let msg =
                format!("Bad $assertcontrol control_type '{ctl}' (IEEE 1800-2023 Table 20-5)");
            self.warn(FileLine::new("", 0), &msg);
        }
    }

    /// The control query of the assertion labelled `label` ("" if unnamed) in instance `inst`, once a
    /// control with a scope list has run (`Design::assert_scoped`); the plain query before that.
    pub fn assert_ctl_get_at(
        &mut self,
        query: AssertQuery,
        types: u32,
        directives: u32,
        inst: &str,
        label: &str,
    ) -> u32 {
        if self.assert.base.is_none() || query == AssertQuery::Pristine {
            return self.assert.get(query, types, directives);
        }
        if self.assert_cache_n != self.assert.rules.len() {
            self.assert_cache.clear();
            self.assert_cache_n = self.assert.rules.len();
        }
        let key = (inst.to_owned(), label.to_owned());
        if !self.assert_cache.contains_key(&key) {
            // the flattened design (`carc-schedule` flatten) gives `<instance path below inst>\u{1}<label>`
            let st = match label.split_once('\u{1}') {
                Some((below, name)) => self.assert.effective(&format!("{inst}.{below}"), name),
                None => self.assert.effective(inst, label),
            };
            self.assert_cache.insert(key.clone(), st);
        }
        self.assert_cache[&key].get(query, types, directives)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_on_lock_kill() {
        let mut s = AssertState::default();
        // $assertoff: types 15, directives 7.
        s.control(4, 15, 7);
        assert_eq!(s.get(AssertQuery::On, 2, 1), 0);
        assert_eq!(
            s.get(AssertQuery::On, 16, 1),
            1,
            "expect is not in $assertoff's types"
        );
        assert_eq!(s.get(AssertQuery::AnyOn, 0, 0), 1);
        s.control(3, 15, 7);
        // Lock simple-immediate asserts, then $assertoff leaves them on.
        s.control(1, 2, 1);
        s.control(4, 15, 7);
        assert_eq!(s.get(AssertQuery::On, 2, 1), 1);
        assert_eq!(s.get(AssertQuery::On, 1, 1), 0);
        s.control(2, 2, 1);
        s.control(5, 15, 7);
        assert_eq!(s.get(AssertQuery::Kill, 1, 1), 1);
        assert_eq!(s.get(AssertQuery::Kill, 2, 1), 1);
        assert_eq!(s.get(AssertQuery::Kill, 32, 1), 0);
        assert!(!s.control(12, 15, 7));
    }
}
