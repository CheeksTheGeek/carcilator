// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Assertion callbacks and control (IEEE 1800-2023 39.4 and 39.5), `--vpi` only.
//!
//! The generated code of a concurrent assertion calls [`event`] (an attempt started, succeeded,
//! succeeded vacuously or failed) and asks [`query`] (may a new attempt start, may the pass, vacuous
//! or fail action run, has the assertion been reset or killed since it last looked). The state lives
//! here, per assertion (an assertion object of one instance scope), next to the assertion system
//! state `vpi_control(vpiAssertionSys...)` changes.
//!
//! Not provided: step callbacks (`cbAssertionStepSuccess`/`StepFailure`,
//! `vpiAssertionEnableStep`/`DisableStep`), `cbAssertionDisabledEvaluation`, per-attempt kill (the
//! whole assertion is killed), the failing expression of `cbAssertionFailure`, the start time of an
//! attempt that began before the tick it ended in, and the scope argument of the system controls.

#![allow(non_upper_case_globals)]

use crate::core::*;
use crate::ffi::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_char;

/// Generated-code events (`carc-elab/src/assertion.rs`).
const EV_START: u32 = 0;
const EV_SUCCESS: u32 = 1;
const EV_VACUOUS: u32 = 2;
const EV_FAIL: u32 = 3;
/// Generated-code queries.
const Q_START_ON: u32 = 0;
const Q_PASS_ACT: u32 = 1;
const Q_VAC_ACT: u32 = 2;
const Q_FAIL_ACT: u32 = 3;
const Q_KILL: u32 = 4;

/// The state of one assertion (39.5.2); by default everything is enabled.
#[derive(Clone, Copy)]
struct St {
    enabled: bool,
    locked: bool,
    pass_en: bool,
    fail_en: bool,
    /// Pass action on vacuous success.
    vac_en: bool,
    /// Pass action on nonvacuous success.
    nonvac_en: bool,
    /// Counts `vpiAssertionReset`/`vpiAssertionKill`: generated code drops its live attempts when
    /// the count moved.
    kill: u32,
}

impl Default for St {
    fn default() -> Self {
        St {
            enabled: true,
            locked: false,
            pass_en: true,
            fail_en: true,
            vac_en: true,
            nonvac_en: true,
            kill: 0,
        }
    }
}

/// The assertion system state (39.5.1).
#[derive(Clone, Copy)]
struct Sys {
    on: bool,
    locked: bool,
    pass_en: bool,
    fail_en: bool,
    vac_en: bool,
    nonvac_en: bool,
    kill: u32,
    ended: bool,
}

type AssertCbFn =
    unsafe extern "C" fn(i32, *mut SVpiTime, vpiHandle, *mut SAttemptInfo, *mut c_char) -> i32;

/// `s_vpi_attempt_info`.
#[repr(C)]
pub struct SAttemptInfo {
    /// The union `detail` (`failExpr` / `step`): a pointer.
    pub detail: *mut std::ffi::c_void,
    pub attempt_start: SVpiTime,
}

struct ACb {
    id: u64,
    reason: i32,
    /// The assertion: `(instance scope, object)`; `None` for an assertion system callback.
    key: Option<(usize, u32)>,
    scope: usize,
    obj: u32,
    cb: Option<AssertCbFn>,
    sys_cb: Option<unsafe extern "C" fn(*mut SCbData) -> i32>,
    user: *mut c_char,
    valid: bool,
}

struct Asrt {
    per: HashMap<(usize, u32), St>,
    sys: Sys,
    cbs: Vec<ACb>,
    next_id: u64,
}

thread_local! {
    static A: RefCell<Asrt> = RefCell::new(Asrt {
        per: HashMap::new(),
        sys: Sys { on: true, locked: false, pass_en: true, fail_en: true, vac_en: true, nonvac_en: true, kill: 0, ended: false },
        cbs: Vec::new(),
        next_id: 1,
    });
}

fn a<R>(f: impl FnOnce(&mut Asrt) -> R) -> R {
    A.with(|s| f(&mut s.borrow_mut()))
}

/// The instance scope that holds scope `s` (generate scopes belong to the enclosing instance).
fn instance_of(mut s: usize) -> usize {
    let Some(t) = carcilator_rt::native::vpi::table() else {
        return s;
    };
    while matches!(
        t.scopes[s].kind,
        carcilator_rt::native::vpi::ScopeKind::Other
    ) {
        match scope_parent(s) {
            Some(p) => s = p,
            None => break,
        }
    }
    s
}

/// Is `reason` a `cbAssertionSys*` callback reason (39.4.1)?
pub fn is_sys_reason(reason: i32) -> bool {
    matches!(
        reason,
        cbAssertionSysInitialized
            | cbAssertionSysOn
            | cbAssertionSysOff
            | cbAssertionSysKill
            | cbAssertionSysLock
            | cbAssertionSysUnlock
            | cbAssertionSysEnd
            | cbAssertionSysReset
            | cbAssertionSysEnablePassAction
            | cbAssertionSysEnableFailAction
            | cbAssertionSysDisablePassAction
            | cbAssertionSysDisableFailAction
            | cbAssertionSysEnableNonvacuousAction
            | cbAssertionSysDisableVacuousAction
    )
}

/// `vpi_register_cb` of an assertion system reason: the handle's callback id.
pub fn register_sys(d: &SCbData) -> Option<u64> {
    let cb = d.cb_rtn?;
    Some(a(|s| {
        let id = s.next_id;
        s.next_id += 1;
        s.cbs.push(ACb {
            id,
            reason: d.reason,
            key: None,
            scope: 0,
            obj: 0,
            cb: None,
            sys_cb: Some(cb),
            user: d.user_data,
            valid: true,
        });
        id
    }))
}

/// `vpi_register_assertion_cb(assertion, reason, cb_rtn, user_data)` (39.4.2).
pub fn register_assertion(
    h: vpiHandle,
    reason: i32,
    cb: Option<AssertCbFn>,
    user: *mut c_char,
) -> Option<u64> {
    // SAFETY: user handle.
    let Some(Kind::Obj { obj, scope }) = (unsafe { cast(h) }).map(|x| &x.kind) else {
        vpi_warning("vpi_register_assertion_cb: object is not an assertion".into());
        return None;
    };
    let (obj, scope) = (*obj, *scope);
    let t = carcilator_rt::native::vpi::table()?;
    if !matches!(
        t.objs[obj as usize].ty,
        vpiAssert | vpiAssume | vpiCover | vpiRestrict | 665 | 694 | 695
    ) {
        vpi_warning("vpi_register_assertion_cb: object is not an assertion".into());
        return None;
    }
    let valid_reason = matches!(
        reason,
        cbAssertionStart
            | cbAssertionSuccess
            | cbAssertionFailure
            | cbAssertionVacuousSuccess
            | cbAssertionDisabledEvaluation
            | cbAssertionStepSuccess
            | cbAssertionStepFailure
            | cbAssertionLock
            | cbAssertionUnlock
            | cbAssertionDisable
            | cbAssertionEnable
            | cbAssertionReset
            | cbAssertionKill
            | cbAssertionEnablePassAction
            | cbAssertionEnableFailAction
            | cbAssertionDisablePassAction
            | cbAssertionDisableFailAction
            | cbAssertionEnableNonvacuousAction
            | cbAssertionDisableVacuousAction
    );
    if !valid_reason || cb.is_none() {
        vpi_warning(format!(
            "vpi_register_assertion_cb: unsupported reason {reason}"
        ));
        return None;
    }
    Some(a(|s| {
        let id = s.next_id;
        s.next_id += 1;
        s.cbs.push(ACb {
            id,
            reason,
            key: Some((instance_of(scope), obj)),
            scope,
            obj,
            cb,
            sys_cb: None,
            user,
            valid: true,
        });
        id
    }))
}

/// `vpi_remove_cb` of an assertion callback.
pub fn remove(id: u64) -> bool {
    a(|s| {
        s.cbs
            .iter_mut()
            .find(|c| c.id == id && c.valid)
            .map(|c| c.valid = false)
            .is_some()
    })
}

fn time_now() -> SVpiTime {
    let t = time_q();
    SVpiTime {
        type_: vpiSimTime,
        high: (t >> 32) as u32,
        low: t as u32,
        real: 0.0,
    }
}

/// Call the callbacks of `reason` on assertion `key` (all assertions' system callbacks for `None`).
fn fire(key: Option<(usize, u32)>, reason: i32, info: bool) {
    let list: Vec<(AssertCbFn, usize, u32, *mut c_char)> = a(|s| {
        s.cbs
            .iter()
            .filter(|c| c.valid && c.reason == reason && c.key == key && c.cb.is_some())
            .map(|c| {
                (
                    c.cb.unwrap_or_else(|| unreachable!()),
                    c.scope,
                    c.obj,
                    c.user,
                )
            })
            .collect()
    });
    for (cb, scope, obj, user) in list {
        let h = new_handle(Kind::Obj { obj, scope });
        let mut time = time_now();
        let mut inf = SAttemptInfo {
            detail: std::ptr::null_mut(),
            attempt_start: time_now(),
        };
        let ip = if info {
            &mut inf as *mut SAttemptInfo
        } else {
            std::ptr::null_mut()
        };
        // SAFETY: the user's callback with the documented arguments.
        unsafe { cb(reason, &mut time, h, ip, user) };
        crate::api::vpi_release_handle(h);
    }
}

/// Call every callback of assertion system reason `reason`.
pub fn fire_sys(reason: i32) {
    let list: Vec<(u64, unsafe extern "C" fn(*mut SCbData) -> i32, *mut c_char)> = a(|s| {
        s.cbs
            .iter()
            .filter(|c| c.valid && c.reason == reason && c.key.is_none() && c.sys_cb.is_some())
            .map(|c| (c.id, c.sys_cb.unwrap_or_else(|| unreachable!()), c.user))
            .collect()
    });
    for (_, cb, user) in list {
        let mut time = time_now();
        let mut d = SCbData {
            reason,
            cb_rtn: Some(cb),
            obj: std::ptr::null_mut(),
            time: &mut time,
            value: std::ptr::null_mut(),
            index: 0,
            user_data: user,
        };
        // SAFETY: the user's callback with the documented argument.
        unsafe { cb(&mut d) };
    }
}

/// The assertion system comes up: `cbAssertionSysInitialized`, then `cbAssertionSysOn`.
pub fn start() {
    fire_sys(cbAssertionSysInitialized);
    fire_sys(cbAssertionSysOn);
}

/// The simulation ends: `cbAssertionSysEnd`.
pub fn end() {
    let first = a(|s| !std::mem::replace(&mut s.sys.ended, true));
    if first {
        fire_sys(cbAssertionSysEnd);
    }
}

fn key_of(scope: &str, obj: u32) -> Option<(usize, u32)> {
    Some((scope_find(scope)?, obj))
}

/// A generated-code event of assertion `obj` of instance `scope`.
pub fn event(scope: &str, obj: u32, ev: u32) {
    let Some(key) = key_of(scope, obj) else {
        return;
    };
    if a(|s| s.sys.ended) {
        return;
    }
    let reason = match ev {
        EV_START => cbAssertionStart,
        EV_SUCCESS => cbAssertionSuccess,
        EV_VACUOUS => cbAssertionVacuousSuccess,
        EV_FAIL => cbAssertionFailure,
        _ => return,
    };
    fire(Some(key), reason, true);
}

/// A generated-code control query.
pub fn query(scope: &str, obj: u32, q: u32) -> u32 {
    let Some(key) = key_of(scope, obj) else {
        return u32::from(q != Q_KILL);
    };
    a(|s| {
        let st = s.per.get(&key).copied().unwrap_or_default();
        let sys = s.sys;
        let r = match q {
            Q_START_ON => st.enabled && sys.on,
            Q_PASS_ACT => st.pass_en && st.nonvac_en && sys.pass_en && sys.nonvac_en,
            Q_VAC_ACT => st.pass_en && st.vac_en && sys.pass_en && sys.vac_en,
            Q_FAIL_ACT => st.fail_en && sys.fail_en,
            _ => return st.kill.wrapping_add(sys.kill),
        };
        u32::from(r)
    })
}

/// `vpi_control(op, ...)` for the assertion controls (39.5); `None`: not one of ours.
pub fn control(op: i32, h: vpiHandle, _time: *mut std::ffi::c_void, _step: i32) -> Option<i32> {
    let sys_cb = |reason: i32| fire_sys(reason);
    match op {
        vpiAssertionSysOn
        | vpiAssertionSysOff
        | vpiAssertionSysKill
        | vpiAssertionSysReset
        | vpiAssertionSysEnd
        | vpiAssertionSysLock
        | vpiAssertionSysUnlock
        | vpiAssertionSysEnablePassAction
        | vpiAssertionSysDisablePassAction
        | vpiAssertionSysEnableFailAction
        | vpiAssertionSysDisableFailAction
        | vpiAssertionSysEnableNonvacuousAction
        | vpiAssertionSysDisableVacuousAction => {}
        vpiAssertionDisable
        | vpiAssertionEnable
        | vpiAssertionReset
        | vpiAssertionKill
        | vpiAssertionLock
        | vpiAssertionUnlock
        | vpiAssertionDisablePassAction
        | vpiAssertionEnablePassAction
        | vpiAssertionDisableFailAction
        | vpiAssertionEnableFailAction
        | vpiAssertionDisableVacuousAction
        | vpiAssertionEnableNonvacuousAction => {
            return Some(control_one(op, h));
        }
        vpiAssertionEnableStep | vpiAssertionDisableStep => {
            vpi_warning("vpi_control: assertion step callbacks are not supported".into());
            return Some(0);
        }
        _ => return None,
    }
    // The assertion system (a scope argument is ignored: control is global).
    let locked = a(|s| s.sys.locked);
    if locked && op != vpiAssertionSysUnlock {
        return Some(0);
    }
    match op {
        vpiAssertionSysOn => {
            a(|s| s.sys.on = true);
            sys_cb(cbAssertionSysOn);
        }
        vpiAssertionSysOff => {
            a(|s| s.sys.on = false);
            sys_cb(cbAssertionSysOff);
        }
        vpiAssertionSysKill => {
            a(|s| {
                s.sys.on = false;
                s.sys.kill = s.sys.kill.wrapping_add(1);
            });
            sys_cb(cbAssertionSysKill);
        }
        vpiAssertionSysReset => {
            a(|s| {
                s.per.clear();
                s.sys.on = true;
                s.sys.pass_en = true;
                s.sys.fail_en = true;
                s.sys.vac_en = true;
                s.sys.nonvac_en = true;
                s.sys.kill = s.sys.kill.wrapping_add(1);
                // Step callbacks are removed, every other callback stays.
                for c in &mut s.cbs {
                    if matches!(c.reason, cbAssertionStepSuccess | cbAssertionStepFailure) {
                        c.valid = false;
                    }
                }
            });
            sys_cb(cbAssertionSysReset);
        }
        vpiAssertionSysEnd => {
            a(|s| {
                s.sys.on = false;
                s.sys.kill = s.sys.kill.wrapping_add(1);
            });
            end();
            // All assertion callbacks are removed.
            a(|s| s.cbs.iter_mut().for_each(|c| c.valid = false));
        }
        vpiAssertionSysLock => {
            a(|s| s.sys.locked = true);
            sys_cb(cbAssertionSysLock);
        }
        vpiAssertionSysUnlock => {
            a(|s| s.sys.locked = false);
            sys_cb(cbAssertionSysUnlock);
        }
        vpiAssertionSysEnablePassAction => {
            a(|s| s.sys.pass_en = true);
            sys_cb(cbAssertionSysEnablePassAction);
        }
        vpiAssertionSysDisablePassAction => {
            a(|s| s.sys.pass_en = false);
            sys_cb(cbAssertionSysDisablePassAction);
        }
        vpiAssertionSysEnableFailAction => {
            a(|s| s.sys.fail_en = true);
            sys_cb(cbAssertionSysEnableFailAction);
        }
        vpiAssertionSysDisableFailAction => {
            a(|s| s.sys.fail_en = false);
            sys_cb(cbAssertionSysDisableFailAction);
        }
        vpiAssertionSysEnableNonvacuousAction => {
            a(|s| s.sys.nonvac_en = true);
            sys_cb(cbAssertionSysEnableNonvacuousAction);
        }
        _ => {
            a(|s| s.sys.vac_en = false);
            sys_cb(cbAssertionSysDisableVacuousAction);
        }
    }
    Some(1)
}

/// A control of one assertion (39.5.2): 1 when it applied, 0 on a bad handle or a locked assertion.
fn control_one(op: i32, h: vpiHandle) -> i32 {
    // SAFETY: user handle.
    let Some(Kind::Obj { obj, scope }) = (unsafe { cast(h) }).map(|x| &x.kind) else {
        vpi_warning("vpi_control: the object is not an assertion".into());
        return 0;
    };
    let (obj, scope) = (*obj, *scope);
    let Some(t) = carcilator_rt::native::vpi::table() else {
        return 0;
    };
    if !matches!(
        t.objs[obj as usize].ty,
        vpiAssert | vpiAssume | vpiCover | vpiRestrict
    ) {
        vpi_warning("vpi_control: the object is not an assertion statement".into());
        return 0;
    }
    let key = (instance_of(scope), obj);
    let locked = a(|s| s.per.get(&key).is_some_and(|x| x.locked));
    if locked && op != vpiAssertionUnlock {
        return 0;
    }
    let reason = match op {
        vpiAssertionDisable => cbAssertionDisable,
        vpiAssertionEnable => cbAssertionEnable,
        vpiAssertionReset => cbAssertionReset,
        vpiAssertionKill => cbAssertionKill,
        vpiAssertionLock => cbAssertionLock,
        vpiAssertionUnlock => cbAssertionUnlock,
        vpiAssertionDisablePassAction => cbAssertionDisablePassAction,
        vpiAssertionEnablePassAction => cbAssertionEnablePassAction,
        vpiAssertionDisableFailAction => cbAssertionDisableFailAction,
        vpiAssertionEnableFailAction => cbAssertionEnableFailAction,
        vpiAssertionDisableVacuousAction => cbAssertionDisableVacuousAction,
        _ => cbAssertionEnableNonvacuousAction,
    };
    a(|s| {
        let st = s.per.entry(key).or_default();
        match op {
            vpiAssertionDisable => st.enabled = false,
            vpiAssertionEnable => st.enabled = true,
            vpiAssertionReset => {
                let kill = st.kill.wrapping_add(1);
                *st = St::default();
                st.kill = kill;
            }
            vpiAssertionKill => st.kill = st.kill.wrapping_add(1),
            vpiAssertionLock => st.locked = true,
            vpiAssertionUnlock => st.locked = false,
            vpiAssertionDisablePassAction => st.pass_en = false,
            vpiAssertionEnablePassAction => st.pass_en = true,
            vpiAssertionDisableFailAction => st.fail_en = false,
            vpiAssertionEnableFailAction => st.fail_en = true,
            vpiAssertionDisableVacuousAction => st.vac_en = false,
            _ => st.nonvac_en = true,
        }
    });
    fire(Some(key), reason, false);
    1
}
