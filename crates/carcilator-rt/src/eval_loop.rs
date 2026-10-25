// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Scheduler evaluation loop.
//!
//! Ports `VerilatedEvalLoop::evalImpl` / `didNotConverge` / `checkConvergence`
//! (`include/verilated.cpp:4154-4245`, `include/verilated.h:411-453`) and the model entry
//! points of `VerilatedModel` (`include/verilated.h:378-406`). Profiling hooks are not
//! ported. The loop is generic over [`Model`], so every region call is statically
//! dispatched and nothing is allocated unless a loop fails to converge.

use crate::context::{Context, FileLine};

/// Scheduler regions that have a trigger dump (`dumpTriggers*` in `verilated.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Settle (`Stl`).
    Stl,
    /// Input combinational (`Ico`).
    Ico,
    /// Active.
    Act,
    /// NBA.
    Nba,
    /// Observed.
    Obs,
    /// Reactive.
    React,
}

/// A generated model. `eval_*` hooks return true when the region must iterate again.
pub trait Model {
    /// `m_didInit`.
    fn did_init(&self) -> bool;
    /// Set `m_didInit`.
    fn set_did_init(&mut self, v: bool);

    /// `evalBegin`.
    fn eval_begin(&mut self, _ctx: &mut Context) {}
    /// `evalEnd`.
    fn eval_end(&mut self, _ctx: &mut Context) {}
    /// `evalStatic`.
    fn eval_static(&mut self, _ctx: &mut Context) {}
    /// `evalInitial`.
    fn eval_initial(&mut self, _ctx: &mut Context) {}
    /// `evalSample`.
    fn eval_sample(&mut self, _ctx: &mut Context) {}
    /// `evalStl(first)`: Settle region.
    fn eval_stl(&mut self, _ctx: &mut Context, _first: bool) -> bool {
        false
    }
    /// `evalIco(first)`: Input combinational region.
    fn eval_ico(&mut self, _ctx: &mut Context, _first: bool) -> bool {
        false
    }
    /// `evalAct`.
    fn eval_act(&mut self, ctx: &mut Context) -> bool;
    /// `evalInact`.
    fn eval_inact(&mut self, _ctx: &mut Context) -> bool {
        false
    }
    /// `evalNba`.
    fn eval_nba(&mut self, ctx: &mut Context) -> bool;
    /// `evalObs`.
    fn eval_obs(&mut self, _ctx: &mut Context) -> bool {
        false
    }
    /// `evalReact`.
    fn eval_react(&mut self, _ctx: &mut Context) -> bool {
        false
    }
    /// `evalPostponed`.
    fn eval_postponed(&mut self, _ctx: &mut Context) {}
    /// `evalFinal` (`$final` blocks; invoked by the harness, not by [`eval_step`]).
    fn eval_final(&mut self, _ctx: &mut Context) {}
    /// `dumpTriggers*`: human readable list of the region's triggers.
    fn dump_triggers(&self, _region: Region) -> String {
        String::new()
    }
}

/// `VerilatedEvalLoop::didNotConverge`: dump triggers, report, abort.
#[cold]
#[inline(never)]
fn did_not_converge<M: Model>(m: &M, ctx: &mut Context, name: &str, dump: Option<Region>) -> ! {
    if let Some(region) = dump {
        let text = m.dump_triggers(region);
        ctx.print(text.as_bytes());
    }
    let msg = format!(
        "DIDNOTCONVERGE: {name} region did not converge after '--converge-limit' of {} tries",
        ctx.converge_limit
    );
    // VL_FATAL_MT("", 0, "", msg): does not return.
    ctx.fatal(FileLine::new("", 0), &msg);
    unreachable!("Context::fatal returned");
}

/// `checkConvergence`.
#[inline(always)]
fn check<M: Model>(m: &M, ctx: &mut Context, iter: u32, name: &str, dump: Option<Region>) {
    if iter > ctx.converge_limit {
        did_not_converge(m, ctx, name, dump);
    }
}

/// Evaluate one time step of the SV scheduling model (`VerilatedEvalLoop::eval`).
pub fn eval_step<M: Model>(m: &mut M, ctx: &mut Context) {
    m.eval_begin(ctx);

    // Initialization on first time step only
    if !m.did_init() {
        // Verilator: verilated.cpp:4175
        m.eval_static(ctx);
        m.eval_initial(ctx);
        let mut stl = 0u32;
        loop {
            stl += 1;
            check(m, ctx, stl, "Settle", Some(Region::Stl));
            if !m.eval_stl(ctx, stl == 1) {
                break;
            }
        }
        m.set_did_init(true);
    }

    m.eval_sample(ctx);

    // Input combinational
    let mut ico = 0u32;
    loop {
        ico += 1;
        check(m, ctx, ico, "Input combinational", Some(Region::Ico));
        if !m.eval_ico(ctx, ico == 1) {
            break;
        }
    }

    // Nested react { obs { nba { inact { act } } } }
    let mut react = 0u32;
    loop {
        react += 1;
        check(m, ctx, react, "Reactive", Some(Region::React));
        let mut obs = 0u32;
        loop {
            obs += 1;
            check(m, ctx, obs, "Observed", Some(Region::Obs));
            let mut nba = 0u32;
            loop {
                nba += 1;
                check(m, ctx, nba, "NBA", Some(Region::Nba));
                let mut inact = 0u32;
                loop {
                    inact += 1;
                    check(m, ctx, inact, "Inactive", None);
                    let mut act = 0u32;
                    loop {
                        act += 1;
                        check(m, ctx, act, "Active", Some(Region::Act));
                        if !m.eval_act(ctx) {
                            break;
                        }
                    }
                    if !m.eval_inact(ctx) {
                        break;
                    }
                }
                if !m.eval_nba(ctx) {
                    break;
                }
            }
            if !m.eval_obs(ctx) {
                break;
            }
        }
        if !m.eval_react(ctx) {
            break;
        }
    }

    m.eval_postponed(ctx);
    m.eval_end(ctx);
}
