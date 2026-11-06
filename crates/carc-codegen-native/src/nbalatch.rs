// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Non-blocking data latches as clocked processes (lane v8-cycle).
//!
//! `always_latch if (en) q <= d;` (BlackParrot's `bsg_dlatch`) writes in the NBA region, one delta
//! after the change that woke it, so it is not combinational logic: placed in the static
//! combinational network it would update `q` ahead of the clocked sampling of the same time step.
//! The scheduler already treats `always @(a or b) q <= f(a, b)` as a clocked process triggered by
//! value changes (sample, run, NBA commit, settle). This pass writes the latch in that form: the
//! process becomes an `always` with an explicit event expression holding a change term for every
//! variable the body reads.
//!
//! LRM 9.2.2.3: an `always_latch` also runs once at time zero, after the `initial` blocks have
//! started. The static plan fires a group holding such a process once on the evaluation that
//! follows the `initial` blocks (the one `Kernel::late_static` makes), whatever the triggers did.
//!
//! Only bodies with plain reads of this Definition's variables, no calls and no suspension, and
//! whose every write to storage is non-blocking, are rewritten. `CARC_NO_NBA_LATCH=1` keeps them.

use carc_ir::{Design, Edge, EventExpr, EventTerm, Op, Place, ProcKind, Sensitivity, WriteKind};
use std::cell::RefCell;
use std::collections::BTreeSet;

thread_local! {
    /// `(Definition, process)` of the latches rewritten on this thread: they also fire once at
    /// time 0 (LRM 9.2.2.3), after the `initial` blocks have started.
    static TIME0: RefCell<BTreeSet<(usize, usize)>> = const { RefCell::new(BTreeSet::new()) };
}

/// Was this process an `always_latch` that [`fold_nba_latches`] rewrote?
pub fn is_time0_latch(def: usize, proc: usize) -> bool {
    TIME0.with(|t| t.borrow().contains(&(def, proc)))
}

/// Rewrite the qualifying latches of `d`; returns how many.
pub fn fold_nba_latches(d: &mut Design) -> usize {
    let latches = std::env::var_os("CARC_NO_NBA_LATCH").is_none();
    // `assert final` reports mature in the Postponed region and a report of an earlier execution
    // of the same time step is flushed when the process runs again (LRM 16.4); a clocked process
    // reports at its sample point instead, so the rewrite is opt-in (`CARC_FINAL_ASSERT=1`).
    let asserts = std::env::var_os("CARC_FINAL_ASSERT").is_some();
    TIME0.with(|t| t.borrow_mut().clear());
    let mut n = 0;
    for (di, def) in d.defs.iter_mut().enumerate() {
        for (pi, p) in def.procs.iter_mut().enumerate() {
            if !matches!(p.sens, Sensitivity::Implicit) {
                continue;
            }
            // an `always_comb` that only reports (`assert final .. else $warning`): an observer
            let observer = match p.kind {
                ProcKind::AlwaysLatch if latches => false,
                ProcKind::AlwaysComb | ProcKind::AlwaysLatch if asserts => true,
                _ => continue,
            };
            let body = &def.bodies[p.body];
            if body.may_suspend() {
                continue;
            }
            let mut vars = BTreeSet::new();
            let mut writes_nba = false;
            let mut reports = false;
            let mut ok = true;
            for b in body.blocks.iter() {
                for &v in &b.ops {
                    match &body.values[v].op {
                        Op::Read(pl) => match pl.root() {
                            Some(Place::Var(x)) => {
                                vars.insert(*x);
                            }
                            Some(Place::Local(_)) => {}
                            _ => ok = false,
                        },
                        Op::Write { place, kind, .. } => match (place.root(), kind) {
                            (Some(Place::Var(_)), WriteKind::NonBlocking { delay: None })
                                if !observer =>
                            {
                                writes_nba = true;
                            }
                            (Some(Place::Local(_)), _) => {}
                            _ => ok = false,
                        },
                        Op::SysCall(f, _) if observer && report_only(f) => {
                            reports |= matches!(
                                f,
                                carc_ir::SysFn::Display { .. } | carc_ir::SysFn::Severity { .. }
                            );
                        }
                        Op::Call { .. }
                        | Op::SysCall(..)
                        | Op::DpiCall { .. }
                        | Op::Dpi(..)
                        | Op::Trigger(_)
                        | Op::NbTrigger(_)
                        | Op::Triggered(_)
                        | Op::New { .. }
                        | Op::Disable(_) => ok = false,
                        _ => {}
                    }
                }
            }
            if !ok
                || vars.is_empty()
                || (observer && (writes_nba || !reports))
                || (!observer && !writes_nba)
            {
                continue;
            }
            // a variable the body also writes is not a trigger (the process would wake itself)
            for b in body.blocks.iter() {
                for &v in &b.ops {
                    if let Op::Write { place, .. } = &body.values[v].op
                        && let Some(Place::Var(x)) = place.root()
                    {
                        vars.remove(x);
                    }
                }
            }
            if vars.is_empty() {
                continue;
            }
            let terms = vars
                .into_iter()
                .map(|x| EventTerm {
                    edge: Edge::Change,
                    place: Place::Var(x),
                    iff: None,
                })
                .collect();
            p.kind = if observer {
                ProcKind::AlwaysFF
            } else {
                ProcKind::Always
            };
            p.sens = Sensitivity::Explicit(EventExpr { terms });
            if !observer {
                TIME0.with(|t| t.borrow_mut().insert((di, pi)));
            }
            n += 1;
        }
    }
    n
}

/// The system functions of an assertion's failure report.
fn report_only(f: &carc_ir::SysFn) -> bool {
    use carc_ir::SysFn;
    matches!(
        f,
        SysFn::Display { .. }
            | SysFn::Time
            | SysFn::AssertCtlGet { .. }
            | SysFn::StopIgnored
            | SysFn::Severity { .. }
    )
}
