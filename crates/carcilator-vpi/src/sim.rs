// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#![allow(non_upper_case_globals)]
//! A safe Rust interface to the VPI layer of a native model: what a C++ testbench gets from
//! `vpi_user.h` and `VerilatedVpi`, without raw handles or `extern "C"` callbacks.
//!
//! ```ignore
//! use carcilator_vpi::sim::{CbReason, Format, Value, WithVpi};
//! top.vpi(|vpi| {
//!     let cnt = vpi.var("t.cnt").unwrap();
//!     vpi.on_value_change(&cnt, |vpi, ev| {
//!         println!("cnt = {:?}", vpi.get(ev.var.as_ref().unwrap(), Format::Int));
//!     });
//! });
//! ```
//!
//! # Model
//!
//! * [`WithVpi::vpi`] opens a scope on a model that was generated with `--vpi`; the closure gets
//!   a [`Vpi`], the only value through which variables can be read or written. The scope borrows
//!   the model mutably, so nothing can evaluate or drop it while a value is being read.
//! * [`Scope`] and [`Var`] are plain values (a table index and the indices applied so far).
//!   They never dangle and need no release: C's `vpi_release_handle` has no counterpart.
//! * Callbacks are closures. They run from [`Vpi::call_cbs`] and friends, or from the generated
//!   `--vpi` main loop, and get a [`Vpi`] of their own, so they can read, write, register and
//!   remove callbacks. Value-change callbacks stay registered; every other reason is one-shot
//!   (`verilated_vpi.cpp:1313`).
//! * Errors are values ([`VpiError`]); the process never aborts for a misuse (the C ABI's
//!   `vpi_error` does unless `fatalOnVpiError(false)`).
//!
//! * Do not call [`Vpi`] methods inside [`carcilator_rt::ContextRef::with`]: the session reads
//!   the time and prints through the same context storage and would alias the borrow. Evaluate
//!   what you need first (`format!` the line, then print it), as the ports in
//!   `test_regress_rs/t/rsvpi_*.rs` do.
//!
//! The C ABI (`api.rs`) and this module are two thin layers over `value.rs` (formats and
//! writes) and `core.rs` (name lookup, iteration, callback queues), so both behave alike.

pub use crate::array::{ArrayFormat, ArrayValue};
use crate::core::{self, RustCb, VarH};
use crate::ffi::*;
use crate::value::{self, Delay};
use carcilator_rt::VerilatedModel;
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self as rtvpi, Dir, ScopeKind, VarKind};
use std::marker::PhantomData;

pub use crate::value::{Format, Value, Vecval, VpiError};

/// A `cbXxx` callback reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CbReason {
    /// `cbValueChange`: a variable's value changed (checked by [`Vpi::call_value_cbs`]).
    ValueChange,
    /// `cbAtStartOfSimTime`.
    AtStartOfSimTime,
    /// `cbReadWriteSynch`.
    ReadWriteSynch,
    /// `cbReadOnlySynch`.
    ReadOnlySynch,
    /// `cbNextSimTime`.
    NextSimTime,
    /// `cbAfterDelay`.
    AfterDelay,
    /// `cbStartOfSimulation`.
    StartOfSimulation,
    /// `cbEndOfSimulation`.
    EndOfSimulation,
    /// `cbPLIError`.
    PliError,
    /// `cbAtEndOfSimTime`.
    AtEndOfSimTime,
    /// Another `cb*` number (registering it is a warning).
    Other(i32),
}

impl CbReason {
    /// The `cb*` number.
    pub fn to_vpi(self) -> i32 {
        match self {
            CbReason::ValueChange => cbValueChange,
            CbReason::AtStartOfSimTime => cbAtStartOfSimTime,
            CbReason::ReadWriteSynch => cbReadWriteSynch,
            CbReason::ReadOnlySynch => cbReadOnlySynch,
            CbReason::NextSimTime => cbNextSimTime,
            CbReason::AfterDelay => cbAfterDelay,
            CbReason::StartOfSimulation => cbStartOfSimulation,
            CbReason::EndOfSimulation => cbEndOfSimulation,
            CbReason::PliError => cbPLIError,
            CbReason::AtEndOfSimTime => cbAtEndOfSimTime,
            CbReason::Other(n) => n,
        }
    }

    /// The reason for a `cb*` number.
    pub fn from_vpi(n: i32) -> CbReason {
        match n {
            cbValueChange => CbReason::ValueChange,
            cbAtStartOfSimTime => CbReason::AtStartOfSimTime,
            cbReadWriteSynch => CbReason::ReadWriteSynch,
            cbReadOnlySynch => CbReason::ReadOnlySynch,
            cbNextSimTime => CbReason::NextSimTime,
            cbAfterDelay => CbReason::AfterDelay,
            cbStartOfSimulation => CbReason::StartOfSimulation,
            cbEndOfSimulation => CbReason::EndOfSimulation,
            cbPLIError => CbReason::PliError,
            cbAtEndOfSimTime => CbReason::AtEndOfSimTime,
            n => CbReason::Other(n),
        }
    }
}

/// What a callback is told (`s_cb_data` minus the C plumbing).
#[derive(Clone, Debug)]
pub struct CbEvent {
    /// Why it was called.
    pub reason: CbReason,
    /// Simulation time when it was called (`VL_TIME_Q`).
    pub time: u64,
    /// The variable a [`CbReason::ValueChange`] callback watches.
    pub var: Option<Var>,
}

impl CbEvent {
    pub(crate) fn new(reason: i32, var: Option<VarH>) -> CbEvent {
        CbEvent {
            reason: CbReason::from_vpi(reason),
            time: core::time_q(),
            var: var.map(Var),
        }
    }
}

/// A registered callback, for [`Vpi::remove_cb`] (`vpiHandle` of `vpi_register_cb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CbId {
    id: u64,
    time: u64,
    reason: i32,
}

/// The `vpiType` of a variable (`VerilatedVpioVar::type()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarType {
    /// `vpiReg`: a `logic`/`reg`/packed vector or scalar.
    Reg,
    /// `vpiBitVar`: declared with the `bit` keyword.
    BitVar,
    /// `vpiRegArray`: an unpacked array (index it or iterate [`Vpi::elements`]).
    RegArray,
    /// `vpiRealVar`.
    RealVar,
    /// `vpiStringVar`.
    StringVar,
    /// `vpiStructVar`: an unpacked struct (see [`Vpi::members`]).
    StructVar,
    /// `vpiParameter`.
    Parameter,
    /// Anything else.
    Undefined,
}

/// A port direction (`vpiDirection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// `vpiNoDirection`: not a port.
    None,
    /// `vpiInput`.
    Input,
    /// `vpiOutput`.
    Output,
    /// `vpiInout`.
    Inout,
}

/// A scope (module, interface, package or generate/named block).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    idx: usize,
    /// Name as registered (`t.sub`, or `top.t` under a driver main).
    pub name: String,
    /// `vpiFullName`: the name without a leading `TOP.`.
    pub full_name: String,
    /// `vpiDefName`.
    pub def_name: String,
    /// The `vpiType` is derived from this.
    pub kind: ScopeKind,
    /// `vpiTimeUnit` as a power of ten.
    pub time_unit: i32,
}

impl Scope {
    fn from_index(idx: usize) -> Option<Scope> {
        let t = rtvpi::table()?;
        let s = t.scopes.get(idx)?;
        Some(Scope {
            idx,
            name: s.name.clone(),
            full_name: core::scope_fullname(&s.name).to_owned(),
            def_name: s.defname.clone(),
            kind: s.kind,
            time_unit: i32::from(s.timeunit),
        })
    }

    /// `vpiName`: the last component of the name.
    pub fn base_name(&self) -> &str {
        core::last_component(&self.name)
    }
}

/// A variable, parameter, array element, struct member or bit/part select.
#[derive(Clone, Debug)]
pub struct Var(VarH);

impl PartialEq for Var {
    fn eq(&self, o: &Var) -> bool {
        (self.0.var, self.0.elem, self.0.bit_off, self.0.bit_w)
            == (o.0.var, o.0.elem, o.0.bit_off, o.0.bit_w)
    }
}

impl Var {
    fn info<R>(&self, f: impl FnOnce(&rtvpi::VarInfo) -> R) -> Option<R> {
        let t = rtvpi::table()?;
        t.vars.get(self.0.var).map(f)
    }

    /// `vpiFullName`: `scope.name[index]...`.
    pub fn full_name(&self) -> String {
        core::var_fullname(&self.0)
    }

    /// `vpiName`: the name within the scope (the member name for a struct member).
    pub fn name(&self) -> String {
        self.info(|v| {
            v.name
                .rsplit_once('.')
                .map_or(v.name.clone(), |(_, m)| m.to_owned())
        })
        .unwrap_or_default()
    }

    /// `vpiSize`: elements left to index for an array, else the bits covered.
    pub fn size(&self) -> i32 {
        core::var_size(&self.0)
    }

    /// `vpiType`.
    pub fn var_type(&self) -> VarType {
        match core::var_type(&self.0) {
            vpiParameter => VarType::Parameter,
            vpiRegArray => VarType::RegArray,
            vpiRealVar => VarType::RealVar,
            vpiStringVar => VarType::StringVar,
            vpiStructVar => VarType::StructVar,
            vpiBitVar => VarType::BitVar,
            vpiReg => VarType::Reg,
            _ => VarType::Undefined,
        }
    }

    /// `vpi_get_str(vpiType)`: `"vpiReg"`, `"vpiRegArray"`, `"vpiParameter"`, ...
    pub fn type_name(&self) -> &'static str {
        crate::names::obj_type_name(core::var_type(&self.0))
    }

    /// `vpiDirection`.
    pub fn direction(&self) -> Direction {
        match self.info(|v| v.dir) {
            Some(Dir::In) => Direction::Input,
            Some(Dir::Out) => Direction::Output,
            Some(Dir::InOut) => Direction::Inout,
            _ => Direction::None,
        }
    }

    /// `vpiSigned`.
    pub fn is_signed(&self) -> bool {
        self.info(|v| v.signed).unwrap_or(false)
    }

    /// A `parameter` / `localparam`.
    pub fn is_param(&self) -> bool {
        self.info(|v| v.param).unwrap_or(false)
    }

    /// `vpiScalar`: a one-bit value with no vector range.
    pub fn is_scalar(&self) -> bool {
        self.info(|v| v.packed.is_empty() || core::var_range(&self.0).is_none())
            .unwrap_or(true)
    }

    /// `vpiLeftRange` / `vpiRightRange` of the next dimension to index.
    pub fn range(&self) -> Option<(i32, i32)> {
        core::var_range(&self.0)
    }

    /// The scope the variable is declared in.
    pub fn scope(&self) -> Option<Scope> {
        Scope::from_index(self.info(|v| v.scope)?)
    }

    /// Bits the handle covers (one element of an array, or the select).
    pub fn bits(&self) -> u32 {
        self.0.bit_w
    }

    /// `VarKind::Real` (a `real`)?
    pub fn is_real(&self) -> bool {
        self.info(|v| v.kind == VarKind::Real).unwrap_or(false)
    }
}

/// A scoped VPI session on one model; see the [module docs](self).
pub struct Vpi<'a> {
    _scope: PhantomData<&'a mut ()>,
}

/// Open a [`Vpi`] on a model.
pub trait WithVpi: VerilatedModel {
    /// Run `f` with the VPI layer attached to this model. `None` if the model has no VPI
    /// (an interpreter model, or one generated without `--vpi`).
    fn vpi<R>(&mut self, f: impl FnOnce(&mut Vpi<'_>) -> R) -> Option<R>;
}

impl<M: VerilatedModel> WithVpi for M {
    fn vpi<R>(&mut self, f: impl FnOnce(&mut Vpi<'_>) -> R) -> Option<R> {
        let access = self.vpi_access()?;
        rtvpi::table()?;
        crate::init();
        Some(rtvpi::with_access(access, || f(&mut Vpi::enter())))
    }
}

impl<'a> Vpi<'a> {
    /// A session inside an existing `with_access` scope (callbacks and generated mains).
    pub(crate) fn enter() -> Vpi<'a> {
        Vpi {
            _scope: PhantomData,
        }
    }

    // ----- names and iteration -----

    /// `vpi_handle_by_name` for a scope (`t.sub`).
    pub fn scope(&self, name: &str) -> Option<Scope> {
        match core::lookup(name, core::Within::Root)? {
            core::Found::Scope(i) => Scope::from_index(i),
            core::Found::Var(_) | core::Found::GenArr(..) | core::Found::Obj(..) => None,
        }
    }

    /// `vpi_handle_by_name` for a variable: `t.sub.sig`, `t.mem[3]`, `t.vec[7:4]`, `$root.t.x`.
    pub fn var(&self, name: &str) -> Option<Var> {
        match core::lookup(name, core::Within::Root)? {
            core::Found::Var(v) => Some(Var(v)),
            core::Found::Scope(_) | core::Found::GenArr(..) | core::Found::Obj(..) => None,
        }
    }

    /// `vpi_handle_by_name(name, scope)`.
    pub fn var_in(&self, scope: &Scope, name: &str) -> Option<Var> {
        match core::lookup(name, core::Within::Scope(scope.idx))? {
            core::Found::Var(v) => Some(Var(v)),
            core::Found::Scope(_) | core::Found::GenArr(..) | core::Found::Obj(..) => None,
        }
    }

    /// `vpi_handle_by_name(member, struct_var)`.
    pub fn member(&self, st: &Var, name: &str) -> Option<Var> {
        match core::lookup(name, core::Within::Struct(&st.0))? {
            core::Found::Var(v) => Some(Var(v)),
            core::Found::Scope(_) | core::Found::GenArr(..) | core::Found::Obj(..) => None,
        }
    }

    /// `vpi_iterate(vpiModule/vpiInterface/vpiInstance, NULL)`: the top-level scopes.
    pub fn top_scopes(&self) -> Vec<Scope> {
        core::scope_children(None)
            .into_iter()
            .filter_map(Scope::from_index)
            .collect()
    }

    /// `vpi_iterate(vpiInternalScope, scope)`: the direct child scopes.
    pub fn child_scopes(&self, scope: &Scope) -> Vec<Scope> {
        core::scope_children(Some(scope.idx))
            .into_iter()
            .filter_map(Scope::from_index)
            .collect()
    }

    /// `vpi_iterate(vpiReg, scope)`: the variables of a scope, by name.
    pub fn vars(&self, scope: &Scope) -> Vec<Var> {
        core::scope_vars(scope.idx)
            .into_iter()
            .filter_map(|i| core::var_h(i).map(Var))
            .collect()
    }

    /// `vpi_iterate(vpiParameter, scope)`.
    pub fn params(&self, scope: &Scope) -> Vec<Var> {
        core::scope_params(scope.idx)
            .into_iter()
            .filter_map(|i| core::var_h(i).map(Var))
            .collect()
    }

    /// `vpi_iterate(vpiMember, struct_var)`.
    pub fn members(&self, st: &Var) -> Vec<Var> {
        core::struct_members(st.0.var)
            .into_iter()
            .filter_map(|i| core::var_h(i).map(Var))
            .collect()
    }

    /// `vpi_iterate(vpiReg, array_var)`: the elements of an unpacked array.
    pub fn elements(&self, arr: &Var) -> Vec<Var> {
        core::element_tuples(&arr.0)
            .iter()
            .filter_map(|t| core::element_at(&arr.0, t).map(Var))
            .collect()
    }

    /// `vpi_iterate(vpiRange, var)`: `(left, right)` of each remaining dimension.
    pub fn ranges(&self, v: &Var) -> Vec<(i32, i32)> {
        core::range_dims(&v.0)
    }

    /// `vpi_handle_by_index`.
    pub fn index(&self, v: &Var, i: i32) -> Option<Var> {
        core::with_index_h(&v.0, i).map(Var)
    }

    /// `vpi_handle_by_multi_index`.
    pub fn index_multi(&self, v: &Var, idx: &[i32]) -> Option<Var> {
        core::apply_indices_h(&v.0, idx).map(Var)
    }

    /// `vpi_handle_by_name("v[hi:lo]")`: a part select.
    pub fn part_select(&self, v: &Var, hi: i32, lo: i32) -> Option<Var> {
        core::part_select_h(&v.0, hi, lo).map(Var)
    }

    // ----- values -----

    /// `vpi_get_value` in `format`.
    pub fn get(&self, v: &Var, format: Format) -> Result<Value, VpiError> {
        value::get(&v.0, format)
    }

    /// `vpi_get_value_array`: `num` elements of the unpacked array `v` starting at index
    /// `index` (a declared index, not a position), stepping toward the right bound and
    /// wrapping at the end. Errors carry Verilator's messages.
    pub fn get_array(
        &self,
        v: &Var,
        format: ArrayFormat,
        index: i32,
        num: u32,
    ) -> Result<ArrayValue, VpiError> {
        crate::array::get(&v.0, format.to_vpi(), 0, index, num)
    }

    /// `vpi_put_value_array`: store every element `val` holds into the unpacked array `v`
    /// starting at index `index`. The model needs no `eval` for plain storage, as in Verilator.
    pub fn put_array(&mut self, v: &Var, index: i32, val: &ArrayValue) -> Result<(), VpiError> {
        let num = val.elements(v.0.bit_w) as u32;
        crate::array::put(&v.0, 0, index, val, num)
    }

    /// The low 64 bits of the value (`vpiIntVal` widened; X/Z read as 0).
    pub fn get_u64(&self, v: &Var) -> Option<u64> {
        core::read_bits(&v.0).map(|b| b.low_u64())
    }

    /// The whole value as limbs, least significant first.
    pub fn get_bits(&self, v: &Var) -> Option<BitVec> {
        core::read_bits(&v.0)
    }

    /// `vpi_put_value(.., vpiNoDelay)`. The model needs an `eval` afterwards
    /// ([`Vpi::eval_needed`]).
    pub fn put(&mut self, v: &Var, val: &Value) -> Result<(), VpiError> {
        value::put(&v.0, val, Delay::NoDelay)
    }

    /// `vpi_put_value(.., vpiInertialDelay)`: applied by [`Vpi::do_inertial_puts`].
    pub fn put_inertial(&mut self, v: &Var, val: &Value) -> Result<(), VpiError> {
        value::put(&v.0, val, Delay::Inertial)
    }

    /// Write an integer (`vpiIntVal` for up to 32 bits, else a vector).
    pub fn put_u64(&mut self, v: &Var, n: u64) -> Result<(), VpiError> {
        let val = if v.bits() <= 32 {
            Value::Int(n as i32)
        } else {
            Value::Vector(vec![
                Vecval {
                    aval: n as u32,
                    bval: 0,
                },
                Vecval {
                    aval: (n >> 32) as u32,
                    bval: 0,
                },
            ])
        };
        self.put(v, &val)
    }

    /// `vpi_put_value(.., vpiForceFlag)`.
    pub fn force(&mut self, v: &Var, val: &Value) -> Result<(), VpiError> {
        value::force(&v.0, Some(val))
    }

    /// `vpi_put_value(.., vpiReleaseFlag)`.
    pub fn release(&mut self, v: &Var) -> Result<(), VpiError> {
        value::force(&v.0, None)
    }

    // ----- time, errors -----

    /// `vpi_get_time(vpiSimTime)`: the simulation time in `timeprecision` units.
    pub fn time(&self) -> u64 {
        core::time_q()
    }

    /// `vpi_get(vpiTimePrecision, NULL)`: a power of ten.
    pub fn time_precision(&self) -> i32 {
        core::with_ctx(|c| c.time_precision).unwrap_or(0)
    }

    /// `Verilated::fatalOnVpiError(flag)`: whether the C ABI's `vpi_error` aborts.
    pub fn set_fatal_on_error(&mut self, flag: bool) {
        core::set_fatal_on_error(flag);
    }

    /// `vpi_chk_error`: the level and message of the last error or warning the C ABI or a
    /// warning recorded, if any.
    pub fn last_error(&self) -> Option<(i32, String)> {
        core::get_error().map(|e| {
            // SAFETY: `message` points into the thread's error record, valid until the next error.
            let m = unsafe { core::cstr(e.message) };
            (e.level, m)
        })
    }

    // ----- callbacks -----

    fn register(
        &mut self,
        reason: CbReason,
        delay: Option<u64>,
        var: Option<&Var>,
        f: impl FnMut(&mut Vpi<'_>, &CbEvent) + 'static,
    ) -> Option<CbId> {
        let r = reason.to_vpi();
        let data = SCbData {
            reason: r,
            cb_rtn: None,
            obj: std::ptr::null_mut(),
            time: std::ptr::null_mut(),
            value: std::ptr::null_mut(),
            index: 0,
            user_data: std::ptr::null_mut(),
        };
        let cb: RustCb = Box::new(f);
        core::register_cb(data, delay, Some(cb), var.map(|v| v.0.clone())).map(|g| CbId {
            id: g.id,
            time: g.time,
            reason: r,
        })
    }

    /// `vpi_register_cb(cbValueChange)`: call `f` whenever `v` changes, as seen by
    /// [`Vpi::call_value_cbs`]. Stays registered until [`Vpi::remove_cb`].
    pub fn on_value_change(
        &mut self,
        v: &Var,
        f: impl FnMut(&mut Vpi<'_>, &CbEvent) + 'static,
    ) -> Option<CbId> {
        self.register(CbReason::ValueChange, None, Some(v), f)
    }

    /// `vpi_register_cb` for a reason without a delay: `StartOfSimulation`, `EndOfSimulation`,
    /// `NextSimTime`, `ReadWriteSynch`, `ReadOnlySynch`, `AtStartOfSimTime`, `AtEndOfSimTime`.
    /// One-shot. `None` for an unsupported reason.
    pub fn on(
        &mut self,
        reason: CbReason,
        f: impl FnMut(&mut Vpi<'_>, &CbEvent) + 'static,
    ) -> Option<CbId> {
        self.register(reason, None, None, f)
    }

    /// `vpi_register_cb(cbAfterDelay)` with a relative `delay` in `timeprecision` units
    /// (a zero delay runs at the next [`Vpi::call_cbs`] / [`Vpi::call_timed_cbs`]).
    pub fn after_delay(
        &mut self,
        delay: u64,
        f: impl FnMut(&mut Vpi<'_>, &CbEvent) + 'static,
    ) -> Option<CbId> {
        self.register(CbReason::AfterDelay, Some(delay), None, f)
    }

    /// `vpi_register_cb(reason)` at the absolute time `at` (`AtStartOfSimTime`,
    /// `AtEndOfSimTime`), or relative for the other timed reasons.
    pub fn at_time(
        &mut self,
        reason: CbReason,
        at: u64,
        f: impl FnMut(&mut Vpi<'_>, &CbEvent) + 'static,
    ) -> Option<CbId> {
        self.register(reason, Some(at), None, f)
    }

    /// `vpi_remove_cb`.
    pub fn remove_cb(&mut self, cb: CbId) -> bool {
        core::cb_reason_remove(cb.id, cb.reason, cb.time);
        true
    }

    // ----- dispatch (VerilatedVpi::*) -----

    /// `VerilatedVpi::callCbs(reason)`: run the callbacks queued for `reason`; true if any ran.
    pub fn call_cbs(&mut self, reason: CbReason) -> bool {
        core::call_cbs(reason.to_vpi())
    }

    /// `VerilatedVpi::callValueCbs()`: run the value-change callbacks whose variable changed
    /// since the last call.
    pub fn call_value_cbs(&mut self) -> bool {
        core::call_value_cbs()
    }

    /// `VerilatedVpi::callTimedCbs()`: the `cbAfterDelay` callbacks that are due.
    pub fn call_timed_cbs(&mut self) -> bool {
        core::call_timed_cbs()
    }

    /// `VerilatedVpi::cbNextDeadline()`: the time of the next `cbAfterDelay`, if any.
    pub fn next_deadline(&self) -> Option<u64> {
        match core::cb_next_deadline() {
            u64::MAX => None,
            t => Some(t),
        }
    }

    /// `VerilatedVpi::hasCbs(reason)`.
    pub fn has_cbs(&self, reason: CbReason) -> bool {
        core::has_cbs(reason.to_vpi())
    }

    /// `VerilatedVpi::doInertialPuts()`.
    pub fn do_inertial_puts(&mut self) {
        value::do_inertial_puts();
    }

    /// `VerilatedVpi::evalNeeded()`: a put changed the model since the last
    /// [`Vpi::clear_eval_needed`].
    pub fn eval_needed(&self) -> bool {
        value::eval_needed()
    }

    /// `VerilatedVpi::clearEvalNeeded()`.
    pub fn clear_eval_needed(&mut self) {
        value::clear_eval_needed();
    }

    /// `vpi_control(vpiStop)`: `$stop` as if from `file`:`line`.
    pub fn stop(&mut self, file: &str, line: i32) {
        core::with_ctx(|c| c.stop(carcilator_rt::FileLine::new(file, line)));
    }

    /// `vpi_control(vpiFinish)`: `$finish` as if from `file`:`line`.
    pub fn finish(&mut self, file: &str, line: i32) {
        core::with_ctx(|c| c.finish(carcilator_rt::FileLine::new(file, line)));
    }

    /// `contextp->scopesDump()` as text, in Verilator's format
    /// ([`carcilator_rt::native::vpi::scopes_dump_text`]).
    pub fn scopes_dump(&self) -> String {
        rtvpi::scopes_dump_text()
    }
}
