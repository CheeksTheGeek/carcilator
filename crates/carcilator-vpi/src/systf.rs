// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! User-defined system tasks and functions (IEEE 1800-2023 clause 36.5 and 38.37).
//!
//! A PLI library registers a routine with `vpi_register_systf`. Each `$name(args)` call of the
//! design is a call site of the model's table ([`vpi::SystfSite`]): at the end of compilation
//! `compiletf` runs once per site (`vpi_handle(vpiSysTfCall, NULL)` is the site, its arguments are
//! `vpiArgument`), and the model reaches `calltf` through [`call`] each time the call executes,
//! passing the argument values. An argument that is a plain public variable of the calling scope
//! is that variable (`vpi_get_value`/`vpi_put_value` read and write it); any other argument is a
//! snapshot of its value at the call. A function's value is what `calltf` puts with
//! `vpi_put_value` on the call handle (32 bits: the elaborator gives every user function the
//! type `integer`, so `sizetf` is run but cannot widen the result).

use crate::core::*;
use crate::ffi::*;
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};

/// A registered routine.
#[derive(Clone)]
pub struct Reg {
    pub ty: i32,
    pub ftype: i32,
    pub name: String,
    pub calltf: Option<unsafe extern "C" fn(*mut c_char) -> i32>,
    pub compiletf: Option<unsafe extern "C" fn(*mut c_char) -> i32>,
    pub sizetf: Option<unsafe extern "C" fn(*mut c_char) -> i32>,
    pub user_data: *mut c_char,
}

/// The state of one call site.
#[derive(Default)]
pub struct Call {
    /// Table index of the calling scope; `None` before the first call.
    pub scope: Option<usize>,
    /// Argument values at the last call (empty at compile time).
    pub args: Vec<BitVec>,
    /// The value put on the call handle.
    pub ret: Option<BitVec>,
    /// `vpi_put_userdata`.
    pub user_data: usize,
}

thread_local! {
    static REGS: RefCell<Vec<Reg>> = const { RefCell::new(Vec::new()) };
    static CALLS: RefCell<HashMap<usize, Call>> = RefCell::new(HashMap::new());
    static CUR: Cell<Option<usize>> = const { Cell::new(None) };
}

/// `vpi_register_systf`: remember the routine; `None` for a bad name or type.
pub fn register(d: &SVpiSystfData) -> Option<usize> {
    if d.tfname.is_null() {
        vpi_error("vpi_register_systf: tfname is NULL".into());
        return None;
    }
    // SAFETY: NUL-terminated name from the user's structure.
    let name = unsafe { CStr::from_ptr(d.tfname) }
        .to_string_lossy()
        .into_owned();
    if !name.starts_with('$') {
        vpi_error(format!(
            "vpi_register_systf: system task/function name '{name}' does not start with '$'"
        ));
        return None;
    }
    if d.type_ != vpiSysTask && d.type_ != vpiSysFunc {
        vpi_error(format!(
            "vpi_register_systf: '{name}' has type {} (expected vpiSysTask or vpiSysFunc)",
            d.type_
        ));
        return None;
    }
    let reg = Reg {
        ty: d.type_,
        ftype: d.sysfunctype,
        name,
        calltf: d.calltf,
        compiletf: d.compiletf,
        sizetf: d.sizetf,
        user_data: d.user_data,
    };
    Some(REGS.with(|r| {
        let mut r = r.borrow_mut();
        // A second registration of a name replaces the first.
        if let Some(i) = r.iter().position(|x| x.name == reg.name) {
            r[i] = reg;
            i
        } else {
            r.push(reg);
            r.len() - 1
        }
    }))
}

/// The registration `r`.
pub fn reg(r: usize) -> Option<Reg> {
    REGS.with(|x| x.borrow().get(r).cloned())
}

/// The registration of the routine called `name`.
pub fn reg_of_name(name: &str) -> Option<usize> {
    REGS.with(|r| r.borrow().iter().position(|x| x.name == name))
}

/// The registration behind call site `site`.
pub fn reg_of_site(site: usize) -> Option<usize> {
    let t = vpi::table()?;
    reg_of_name(&t.systf.get(site)?.name)
}

/// The call site whose `calltf`/`compiletf` is running (`vpi_handle(vpiSysTfCall, NULL)`).
pub fn current() -> Option<usize> {
    CUR.with(Cell::get)
}

fn with_call<R>(site: usize, f: impl FnOnce(&mut Call) -> R) -> R {
    CALLS.with(|c| f(c.borrow_mut().entry(site).or_default()))
}

/// Run `f` with `site` as the current call.
fn running<R>(site: usize, f: impl FnOnce() -> R) -> R {
    let prev = CUR.with(|c| c.replace(Some(site)));
    let r = f();
    CUR.with(|c| c.set(prev));
    r
}

/// The model executes a call: run `calltf` and return the function value.
pub fn call(site: usize, scope: &str, args: &[BitVec]) -> BitVec {
    let zero = BitVec::zero(32);
    let Some(t) = vpi::table() else { return zero };
    let Some(info) = t.systf.get(site) else {
        return zero;
    };
    let Some(r) = reg_of_name(&info.name).and_then(reg) else {
        fatal(
            &info.file,
            info.line as i32,
            &format!(
                "system task or function {} is not registered by any PLI library (vpi_register_systf)",
                info.name
            ),
        );
        return zero;
    };
    with_call(site, |c| {
        c.scope = scope_find(scope);
        c.args = args.to_vec();
        c.ret = None;
    });
    if let Some(f) = r.calltf {
        // SAFETY: the user's routine, called as the standard defines.
        running(site, || unsafe { f(r.user_data) });
    }
    with_call(site, |c| c.ret.take()).unwrap_or(zero)
}

/// The end of compilation: every call site is checked and its `compiletf` run once
/// (clause 36.5.2: after the design is elaborated, before simulation starts).
pub fn compile_all() {
    let Some(t) = vpi::table() else { return };
    for (site, info) in t.systf.iter().enumerate() {
        let Some(r) = reg_of_name(&info.name).and_then(reg) else {
            fatal(
                &info.file,
                info.line as i32,
                &format!(
                    "system task or function {} is not registered by any PLI library (vpi_register_systf)",
                    info.name
                ),
            );
            continue;
        };
        if r.ty == vpiSysFunc
            && let Some(f) = r.sizetf
        {
            // SAFETY: the user's routine.
            running(site, || unsafe { f(r.user_data) });
        }
        if let Some(f) = r.compiletf {
            // SAFETY: the user's routine.
            running(site, || unsafe { f(r.user_data) });
        }
    }
}

/// Number of arguments of call site `site`.
pub fn nargs(site: usize) -> usize {
    vpi::table().map_or(0, |t| t.systf.get(site).map_or(0, |s| s.args.len()))
}

/// The variable argument `idx` of `site` stands for, if it is a plain public variable.
pub fn arg_var(site: usize, idx: usize) -> Option<VarH> {
    let t = vpi::table()?;
    let name = t.systf.get(site)?.args.get(idx)?.var.clone()?;
    match with_call(site, |c| c.scope) {
        Some(sc) => match lookup(&name, Within::Scope(sc)) {
            Some(Found::Var(v)) => Some(v),
            _ => None,
        },
        // At compile time the calling scope is not known: the first scope with such a variable.
        None => (0..t.scopes.len()).find_map(|sc| match lookup(&name, Within::Scope(sc)) {
            Some(Found::Var(v)) => Some(v),
            _ => None,
        }),
    }
}

/// Width of argument `idx` of `site`.
pub fn arg_width(site: usize, idx: usize) -> u32 {
    vpi::table().map_or(0, |t| {
        t.systf
            .get(site)
            .and_then(|s| s.args.get(idx))
            .map_or(0, |a| a.width)
    })
}

/// Is argument `idx` of `site` a `real` value?
pub fn arg_real(site: usize, idx: usize) -> bool {
    vpi::table().is_some_and(|t| {
        t.systf
            .get(site)
            .and_then(|s| s.args.get(idx))
            .is_some_and(|a| a.real)
    })
}

/// Is argument `idx` of `site` a constant?
pub fn arg_const(site: usize, idx: usize) -> bool {
    vpi::table().is_some_and(|t| {
        t.systf
            .get(site)
            .and_then(|s| s.args.get(idx))
            .is_some_and(|a| a.konst)
    })
}

/// The current value of argument `idx`: the variable's, else the value at the call, else x.
pub fn arg_bits(site: usize, idx: usize) -> BitVec {
    if let Some(v) = arg_var(site, idx)
        && let Some(b) = read_bits(&v)
    {
        return b;
    }
    if let Some(b) = with_call(site, |c| c.args.get(idx).cloned()) {
        return b;
    }
    let w = arg_width(site, idx).max(1);
    let mut x = BitVec::zero(w);
    for i in 0..w {
        x.set_bit(i, carcilator_rt::native::Bit::X);
    }
    x
}

/// `vpi_put_value` on a call argument that is not a variable: the snapshot changes (the
/// expression it came from is not assignable).
pub fn put_arg_snapshot(site: usize, idx: usize, v: BitVec) {
    with_call(site, |c| {
        if idx < c.args.len() {
            c.args[idx] = v;
        }
    });
}

/// The function value put on the call handle.
pub fn put_ret(site: usize, v: BitVec) {
    with_call(site, |c| c.ret = Some(v));
}

/// The value put so far (zero before any put).
pub fn ret_bits(site: usize) -> BitVec {
    with_call(site, |c| c.ret.clone()).unwrap_or_else(|| BitVec::zero(32))
}

/// `vpi_get_userdata` / `vpi_put_userdata` of a call.
pub fn user_data(site: usize) -> *mut c_void {
    with_call(site, |c| c.user_data) as *mut c_void
}

/// Store the user data of a call.
pub fn set_user_data(site: usize, p: *mut c_void) {
    with_call(site, |c| c.user_data = p as usize);
}

/// Is call site `site` a function call?
pub fn is_func(site: usize) -> bool {
    reg_of_site(site)
        .and_then(reg)
        .is_some_and(|r| r.ty == vpiSysFunc)
}

/// Name of call site `site`.
pub fn name(site: usize) -> String {
    vpi::table()
        .and_then(|t| t.systf.get(site).map(|s| s.name.clone()))
        .unwrap_or_default()
}

/// The calling scope of `site` (table index).
pub fn scope(site: usize) -> Option<usize> {
    with_call(site, |c| c.scope)
}
