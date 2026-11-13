// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The VPI seam of natively generated models (`docs/vpi.md`).
//!
//! A model built with `--vpi` registers a [`Table`] (its scopes and public signals, with typed
//! accessor functions the generator emitted) and the `carcilator-vpi` crate installs [`Hooks`]
//! (the callback dispatchers). [`Kernel::run_vpi`](super::kernel::Kernel::run_vpi) follows the
//! `--vpi` main loop of `V3EmitCMain.cpp:106-157` and calls the hooks at the same places.
//!
//! This module holds no VPI semantics: it is the registry, the per-thread access pointers the
//! hooks use to reach the running world, and the runtime library loader
//! (`Verilated::loadVpiLib`, `verilated.cpp:310-354`).
//!
//! Departure: Verilator keeps scopes and variables in `VerilatedScope` objects built from
//! generated static tables; here the generator emits one [`Table`] value and the accessors are
//! plain function pointers over the generated `World`, so no model layout is shared with C.

use crate::context::{Context, FileLine};
use crate::native::bitvec::BitVec;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_void};
use std::rc::Rc;

/// `VerilatedScope::Type`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScopeKind {
    /// `SCOPE_MODULE`.
    Module,
    /// `SCOPE_INTERFACE`.
    Interface,
    /// `SCOPE_PACKAGE`.
    Package,
    /// `SCOPE_OTHER` (generate block, named block).
    Other,
    /// A scope that is not a generate block: a named block, task, function or clocking block
    /// (clause 37.12). Its `vpiType` is in [`Table::scope_ty`].
    Block,
}

/// One scope (`VerilatedScope`).
#[derive(Clone, Debug)]
pub struct ScopeInfo {
    /// Full name as found by `scopeFind` (`t.sub`, or `top.t` under a driver main).
    pub name: String,
    /// Definition name (`vpiDefName`).
    pub defname: String,
    /// Time unit as a power of ten.
    pub timeunit: i8,
    /// Kind.
    pub kind: ScopeKind,
}

/// What a variable holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VarKind {
    /// Packed bits (two- or four-state), at most 64 bits per element in the first cut.
    Bits,
    /// `real`.
    Real,
    /// `string`.
    Str,
    /// An unpacked struct: no value of its own; its members are variables named
    /// `<struct>.<member>` in the same scope.
    Struct,
}

/// Direction as `VerilatedVarProps` stores it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    /// Not a port.
    None,
    /// Input.
    In,
    /// Output.
    Out,
    /// Inout.
    InOut,
}

/// Reads element `elem` of a variable from the world pointer.
pub type GetFn = unsafe fn(*const (), usize) -> BitVec;
/// Writes element `elem` of a variable: `(world, kernel, elem, value)`.
pub type PutFn = unsafe fn(*mut (), *mut (), usize, &BitVec);
/// `vpiForceFlag` / `vpiReleaseFlag` on a variable: `(world, kernel, elem, value, mask)`.
/// `Some(value)` forces the cell to the full-width `value` (only the `mask` bits when given);
/// `None` releases (the `mask` bits, or the whole cell).
pub type ForceFn = unsafe fn(*mut (), *mut (), usize, Option<&BitVec>, Option<&BitVec>);

/// One public variable (`VerilatedVar`).
#[derive(Clone)]
pub struct VarInfo {
    /// Index into [`Table::scopes`].
    pub scope: usize,
    /// Name within the scope.
    pub name: String,
    /// Storage kind.
    pub kind: VarKind,
    /// Bits per element.
    pub width: u32,
    /// Signed.
    pub signed: bool,
    /// Four-state (`logic`, `reg`).
    pub four: bool,
    /// The VPI object class: 0 `reg`/`logic`, 1 `bit` (`vpiBitVar`), 2 `int`, 3 `integer`,
    /// 4 `byte`, 5 `shortint`, 6 `longint`, 7 `time`, 8 enum, 9 net (clause 37.16-37.17).
    pub vkind: u8,
    /// A `parameter`/`localparam`: a constant (`vpiParameter`).
    pub param: bool,
    /// `public_flat_rd`: `vpi_put_value` is an error.
    pub readonly: bool,
    /// Direction.
    pub dir: Dir,
    /// Packed dimensions as `(left, right)`, outermost first (empty: a scalar bit).
    pub packed: Vec<(i32, i32)>,
    /// Unpacked dimensions as `(left, right)`, outermost first.
    pub unpacked: Vec<(i32, i32)>,
    /// Element reader.
    pub get: GetFn,
    /// Element writer.
    pub put: PutFn,
    /// Force/release; `None` when the variable cannot be forced from VPI.
    pub force: Option<ForceFn>,
}

/// The scopes and public variables of the model.
#[derive(Clone, Default)]
pub struct Table {
    /// VPI follows clauses 37-38 (`--lrm-vpi`); false: Verilator's classes, iteration and routines.
    pub lrm: bool,
    /// Scopes.
    pub scopes: Vec<ScopeInfo>,
    /// Variables.
    pub vars: Vec<VarInfo>,
    /// Call sites of user system tasks and functions (IEEE 1800-2023 36.5).
    pub systf: Vec<SystfSite>,
    /// Static objects of clause 37 the variables and scopes do not cover (typespecs, typedefs, ...).
    pub objs: Vec<ObjInfo>,
    /// `(scope name, vpi_iterate type, object)`: which scope returns which object.
    pub items: Vec<(String, i32, u32)>,
    /// `(variable index, typespec object)`: the `vpiTypespec` of a variable or parameter.
    pub var_ts: Vec<(usize, u32)>,
    /// `(full scope name, vpiType)` of the scopes that are named blocks, tasks, functions and
    /// clocking blocks (clause 37.12); [`register_table`] makes them [`ScopeKind::Block`] scopes.
    pub scope_ty: Vec<(String, i32)>,
    /// `(full variable name, continuous assignment object)`: what drives a variable (`vpiDriver`).
    pub drivers: Vec<(String, u32)>,
    /// `(child scope name, port, parent variable)`: ports connected to a whole variable (`vpiHighConn`).
    pub conns: Vec<(String, String, String)>,
    /// Parameters that are `localparam` (`vpiLocalParam`), by variable index.
    pub local_params: Vec<usize>,
}

/// One static object of clause 37 (see `carc_ir::VpiObj`).
#[derive(Clone, Default, Debug)]
pub struct ObjInfo {
    /// `vpiType`.
    pub ty: i32,
    /// `vpiName` (`None`: NULL).
    pub name: Option<String>,
    /// Integer properties.
    pub ints: Vec<(i32, i32)>,
    /// String properties.
    pub strs: Vec<(i32, String)>,
    /// One-to-one relations.
    pub rels: Vec<(i32, u32)>,
    /// One-to-many relations.
    pub iters: Vec<(i32, Vec<u32>)>,
    /// Declared ranges; `(i32::MIN, i32::MIN)` is an empty range.
    pub ranges: Vec<(i32, i32)>,
}

/// One call of a user system task or function in the source.
#[derive(Clone, Default)]
pub struct SystfSite {
    /// Name with its `$`.
    pub name: String,
    /// Source file.
    pub file: String,
    /// Source line.
    pub line: u32,
    /// The arguments.
    pub args: Vec<SystfArg>,
}

/// An argument of a [`SystfSite`].
#[derive(Clone, Default)]
pub struct SystfArg {
    /// Width in bits.
    pub width: u32,
    /// A constant expression.
    pub konst: bool,
    /// A `real` value (its IEEE bits).
    pub real: bool,
    /// The name, within the calling scope, of the variable this argument is.
    pub var: Option<String>,
}

/// Dispatchers the VPI crate installs; each runs with [`access`] set.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// Startup routines are done and the model is built: `cbStartOfSimulation`.
    pub start: fn(),
    /// Before `eval`: timed, `cbNextSimTime`, `cbAtStartOfSimTime`.
    pub before_eval: fn(),
    /// After `eval`: value changes, `cbAtEndOfSimTime`, `cbReadWriteSynch`.
    pub after_eval: fn(),
    /// Did a callback change the model (a `vpi_put_value`)? Held inertial puts are applied first.
    /// The time step then evaluates again (clause 38.36: the read-write region re-enters the
    /// active region); the flag is cleared.
    pub reeval: fn() -> bool,
    /// Once per time step, after the last evaluation: `cbReadOnlySynch`.
    pub read_only: fn(),
    /// `VerilatedVpi::cbNextDeadline` (`u64::MAX`: none).
    pub deadline: fn() -> u64,
    /// After `final()`: `cbEndOfSimulation`.
    pub end: fn(),
    /// A call of a user system task or function: `(site, calling scope, argument values)`; the
    /// result is the function value (32 bits).
    pub systf: fn(usize, &str, &[BitVec]) -> BitVec,
    /// An assertion event of the generated code: `(instance scope, assertion object, event)`
    /// (start, success, vacuous success, failure; 39.4.2).
    pub assert_event: fn(&str, u32, u32),
    /// A control query of an assertion: `(instance scope, assertion object, query)`; start allowed,
    /// pass / vacuous / fail action enabled (1 or 0), or the kill counter (39.5).
    pub assert_query: fn(&str, u32, u32) -> u32,
}

/// Tell the VPI layer assertion `obj` of `scope` had `ev`.
#[inline(never)]
pub fn assert_event(scope: &str, obj: u32, ev: u32) {
    if let Some(h) = hooks() {
        (h.assert_event)(scope, obj, ev);
    }
}

/// Ask the VPI layer a control question of assertion `obj` of `scope` (1 when there is no layer;
/// the kill counter, query 4, is 0).
#[inline(never)]
pub fn assert_query(scope: &str, obj: u32, q: u32) -> u32 {
    match hooks() {
        Some(h) => (h.assert_query)(scope, obj, q),
        None => u32::from(q != 4),
    }
}

/// Run the user system task or function of call site `site` (`calltf`); zero without a VPI layer.
#[inline(never)]
pub fn systf_call(site: usize, scope: &str, args: &[BitVec]) -> BitVec {
    match hooks() {
        Some(h) => (h.systf)(site, scope, args),
        None => BitVec::zero(32),
    }
}

/// Raw pointers to the running model, valid while a hook or a callback it calls runs.
#[derive(Clone, Copy)]
pub struct Access {
    /// The generated `World`.
    pub w: *mut (),
    /// The `Kernel<World>`.
    pub k: *mut (),
    /// The kernel's context.
    pub ctx: *mut Context,
}

/// Lists the times of a kernel's delayed events.
pub type TimesFn = fn(*const ()) -> Vec<u64>;

/// Tell the VPI layer how to list the times of the delayed events of the kernel in
/// [`Access::k`] (ascending, without repeats): the VPI time queue (37.81).
pub fn set_times(f: TimesFn) {
    TIMES.with(|c| c.set(Some(f)));
}

/// The times of the delayed events still queued, ascending (empty without a running kernel).
pub fn queued_times() -> Vec<u64> {
    match (access(), TIMES.with(Cell::get)) {
        (Some(a), Some(f)) => f(a.k),
        _ => Vec::new(),
    }
}

thread_local! {
    static TABLE: RefCell<Option<Rc<Table>>> = const { RefCell::new(None) };
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static ACCESS: Cell<Option<Access>> = const { Cell::new(None) };
    static TIMES: Cell<Option<TimesFn>> = const { Cell::new(None) };
}

/// Register the model's scopes and variables (generated `make`).
pub fn register_table(mut t: Table) {
    split_generate_scopes(&mut t);
    apply_scope_markers(&mut t);
    TABLE.with(|c| *c.borrow_mut() = Some(Rc::new(t)));
}

/// The elaborated design names the variables of a generate block `gen[0].v` inside their
/// instance. The VPI object model (clause 37.85) makes each generate block a scope: give every
/// dotted prefix that is not a struct variable its own [`ScopeKind::Other`] scope and register
/// the variable under it by its simple name. Struct members (`s.a`, `gen[0].s.a`) stay dotted.
fn split_generate_scopes(t: &mut Table) {
    use std::collections::HashMap;
    let structs: std::collections::HashSet<(usize, String)> = t
        .vars
        .iter()
        .filter(|v| {
            v.kind == VarKind::Struct || (v.kind == VarKind::Bits && matches!(v.vkind, 10 | 11))
        })
        .map(|v| (v.scope, v.name.clone()))
        .collect();
    let mut made: HashMap<(usize, String), usize> = HashMap::new();
    for vi in 0..t.vars.len() {
        let (sc, name) = (t.vars[vi].scope, t.vars[vi].name.clone());
        let mut cur = sc;
        let mut end = None;
        for (p, _) in name.match_indices('.') {
            let prefix = &name[..p];
            if structs.contains(&(sc, prefix.to_string())) {
                break;
            }
            let idx = *made.entry((sc, prefix.to_string())).or_insert_with(|| {
                let parent = t.scopes[cur].clone();
                let leaf = prefix.rsplit('.').next().unwrap_or(prefix);
                t.scopes.push(ScopeInfo {
                    name: format!("{}.{}", parent.name, leaf),
                    defname: String::new(),
                    timeunit: parent.timeunit,
                    kind: ScopeKind::Other,
                });
                t.scopes.len() - 1
            });
            cur = idx;
            end = Some(p);
        }
        if let Some(p) = end {
            t.vars[vi].scope = cur;
            t.vars[vi].name = name[p + 1..].to_string();
        }
    }
}

/// Named blocks, tasks, functions and clocking blocks are scopes (clause 37.12) even when they
/// hold no public variable: make the marked scopes exist and keep them out of the generate scopes.
fn apply_scope_markers(t: &mut Table) {
    let mut marks = t.scope_ty.clone();
    marks.sort_by_key(|(n, _)| n.matches('.').count());
    for (full, ty) in marks {
        // A program stays an instance scope (`vpiProgram` is only its class).
        if ty == 602 {
            continue;
        }
        if let Some(i) = t.scopes.iter().position(|s| s.name == full) {
            t.scopes[i].kind = ScopeKind::Block;
            continue;
        }
        let Some((pre, _)) = full.rsplit_once('.') else {
            continue;
        };
        let Some(p) = t.scopes.iter().position(|s| s.name == pre) else {
            continue;
        };
        let timeunit = t.scopes[p].timeunit;
        t.scopes.push(ScopeInfo {
            name: full,
            defname: String::new(),
            timeunit,
            kind: ScopeKind::Block,
        });
    }
}

/// The registered table, if any.
pub fn table() -> Option<Rc<Table>> {
    TABLE.with(|c| c.borrow().clone())
}

/// `VerilatedContext::scopesDump()` as text (`verilated.cpp:3820`, `VerilatedScope::scopeDump`):
/// every scope in name order (a C-string compare), each with its variables in name order,
/// then an empty line. The `0x...` is the address of the scope or variable record, which is
/// all a pointer is to a test (they strip it). DPI exports are not tracked, so no
/// `DPI-EXPORT` lines.
pub fn scopes_dump_text() -> String {
    use std::fmt::Write as _;
    let mut s = String::from("  scopesDump:\n");
    if let Some(t) = table() {
        let mut order: Vec<usize> = (0..t.scopes.len()).collect();
        order.sort_by(|&a, &b| t.scopes[a].name.as_bytes().cmp(t.scopes[b].name.as_bytes()));
        for si in order {
            let sc = &t.scopes[si];
            let _ = writeln!(s, "    SCOPE {:p}: {}", sc, sc.name);
            let mut vars: Vec<&VarInfo> = t.vars.iter().filter(|v| v.scope == si).collect();
            vars.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
            for v in vars {
                let _ = writeln!(s, "       VAR {:p}: {}", v, v.name);
            }
        }
    }
    s.push('\n');
    s
}

/// Install the VPI hooks: the model was built with `--vpi`.
pub fn install_hooks(h: Hooks) {
    HOOKS.with(|c| c.set(Some(h)));
}

/// The installed hooks.
pub fn hooks() -> Option<Hooks> {
    HOOKS.with(Cell::get)
}

/// Was the model built with `--vpi` (`VM_VPI`)?
pub fn enabled() -> bool {
    hooks().is_some()
}

/// The running model, while a hook runs.
pub fn access() -> Option<Access> {
    ACCESS.with(Cell::get)
}

/// Set [`access`] around `f`, restoring the previous value.
pub fn with_access<R>(a: Access, f: impl FnOnce() -> R) -> R {
    let saved = ACCESS.with(|c| c.replace(Some(a)));
    let r = f();
    ACCESS.with(|c| c.set(saved));
    r
}

/// `Verilated::loadVpiLib` (`verilated.cpp:310-354`): load `<lib>[:<entry>]` and run its startup
/// routines, or the named bootstrap. Errors are fatal with an empty file name, as there.
pub fn load_lib(ctx: &mut Context, arg: &str) {
    if arg.is_empty() {
        return;
    }
    // Split <lib>:<bootstrap> on the last ':'.
    let (libpath, entry) = match arg.rfind(':') {
        Some(p) => (&arg[..p], Some(&arg[p + 1..])),
        None => (arg, None),
    };
    let fl = FileLine::new("", 0);
    let Ok(clib) = CString::new(libpath) else {
        ctx.fatal(fl, &format!("Cannot load VPI library: {libpath}"));
        return;
    };
    // SAFETY: plain `dlopen`/`dlsym`; the entry points are the C functions the VPI standard
    // defines (`void (*)(void)`), called from the one simulation thread.
    unsafe {
        let handle = libc::dlopen(clib.as_ptr(), libc::RTLD_LAZY);
        if handle.is_null() {
            let e = libc::dlerror();
            let why = if e.is_null() {
                String::new()
            } else {
                CStr::from_ptr(e).to_string_lossy().into_owned()
            };
            ctx.fatal(
                fl,
                &format!("Cannot load VPI library: {libpath}\n- dlerror: {why}"),
            );
            return;
        }
        let sym = |h: *mut c_void, n: &str| {
            let cn = CString::new(n).unwrap_or_default();
            libc::dlsym(h, cn.as_ptr())
        };
        if let Some(entry) = entry {
            let p = sym(handle, entry);
            if p.is_null() {
                ctx.fatal(
                    fl,
                    &format!("Cannot find VPI bootstrap '{entry}' in: {libpath}"),
                );
                return;
            }
            let f: extern "C" fn() = std::mem::transmute::<*mut c_void, extern "C" fn()>(p);
            f();
        } else {
            let p = sym(handle, "vlog_startup_routines");
            if p.is_null() {
                ctx.fatal(
                    fl,
                    &format!("Cannot find 'vlog_startup_routines' in: {libpath}"),
                );
                return;
            }
            let arr = p as *const Option<extern "C" fn()>;
            let mut j = 0;
            while let Some(f) = *arr.add(j) {
                f();
                j += 1;
            }
        }
    }
}

/// `+verilator+vpi+<arg>` on the command line (`verilated.cpp:3703-3713`).
pub fn command_arg(ctx: &mut Context, full_arg: &str, payload: &str) {
    if enabled() {
        load_lib(ctx, payload);
    } else {
        ctx.warn(
            FileLine::new("COMMAND_LINE", 0),
            &format!(
                "+verilator+vpi+ ignored: simulation was not compiled with --vpi '{full_arg}'"
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn get(_w: *const (), _e: usize) -> BitVec {
        BitVec::zero(1)
    }
    unsafe fn put(_w: *mut (), _k: *mut (), _e: usize, _v: &BitVec) {}

    fn var(scope: usize, name: &str) -> VarInfo {
        VarInfo {
            scope,
            name: name.into(),
            kind: VarKind::Bits,
            width: 1,
            signed: false,
            four: false,
            vkind: 0,
            param: false,
            readonly: false,
            dir: Dir::None,
            packed: vec![],
            unpacked: vec![],
            get,
            put,
            force: None,
        }
    }

    /// Verilator's `scopesDump`: scopes and variables in C-string order, upper case first.
    #[test]
    fn scopes_dump_is_sorted_like_the_name_maps() {
        let scope = |n: &str| ScopeInfo {
            name: n.into(),
            defname: n.into(),
            timeunit: -12,
            kind: ScopeKind::Module,
        };
        register_table(Table {
            lrm: true,
            scopes: vec![scope("top.sub"), scope("top"), scope("TOP")],
            vars: vec![var(1, "port_o"), var(1, "PARAM"), var(0, "x"), var(2, "p")],
            systf: Vec::new(),
            ..Table::default()
        });
        let text = scopes_dump_text();
        let norm: String = text
            .lines()
            .map(|l| {
                let (a, b) = l.split_once(": ").map_or((l, ""), |(a, b)| (a, b));
                let a = a.split(" 0x").next().unwrap_or(a);
                format!("{a}|{b}\n")
            })
            .collect();
        assert_eq!(
            norm,
            "  scopesDump:|\n    SCOPE|TOP\n       VAR|p\n    SCOPE|top\n       VAR|PARAM\n       VAR|port_o\n    SCOPE|top.sub\n       VAR|x\n|\n"
        );
    }
}
