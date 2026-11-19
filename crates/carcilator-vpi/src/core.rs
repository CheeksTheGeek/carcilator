// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Handles, callback lists, the error record and the runtime hooks
//! (`verilated_vpi.cpp:92-780`, `1159-1437`, `1449-1500`).

#![allow(non_upper_case_globals)]

use crate::ffi::*;
use crate::sim::{CbEvent, Vpi};
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self, Hooks, ScopeKind, VarKind};
use carcilator_rt::{Context, FileLine};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString, c_char};

/// `VerilatedVpio::activeMagic` (`verilated_vpi.cpp:95`).
pub const MAGIC: u32 = 0xfeed100f;

/// A variable handle (`VerilatedVpioVar`): a variable plus the indices applied so far.
#[derive(Clone, Debug)]
pub struct VarH {
    /// Index into the table's variables.
    pub var: usize,
    /// Unpacked element (row-major over each dimension's distance from its left bound).
    pub elem: usize,
    /// Dimensions consumed (unpacked first, then packed).
    pub n_idx: usize,
    /// Indices applied, in order.
    pub idx: Vec<i32>,
    /// First bit of the handle within the element.
    pub bit_off: u32,
    /// Bits the handle covers.
    pub bit_w: u32,
    /// Part select applied.
    pub part: bool,
    /// Value at registration / last reported change (`prevDatap`).
    pub prev: Option<BitVec>,
}

/// What a handle is.
pub enum Kind {
    /// Released: the magic word is cleared, so a second release is detected.
    Dead,
    Scope(usize),
    /// A module port (`vpiPort`, clause 37.14): the table variable `var` seen as a port.
    Port(usize),
    Var(Box<VarH>),
    Const(i32),
    Cb {
        id: u64,
        time: u64,
        reason: i32,
    },
    /// An assertion callback (`vpi_register_assertion_cb`, or an assertion system reason).
    ACb(u64),
    /// A time queue object (`vpiTimeQueue`, 37.81): a time with queued events.
    TimeQ(u64),
    /// The iterator over the time queue.
    TimeIter {
        items: Vec<u64>,
        pos: usize,
    },
    Range {
        left: i32,
        right: i32,
    },
    /// `vpiRange` iterator.
    RangeIter {
        dims: Vec<(i32, i32)>,
        pos: usize,
    },
    /// The elements of an array variable (`VerilatedVpioRegIter`): every remaining unpacked
    /// index tuple, last dimension fastest.
    RegIter {
        base: Box<VarH>,
        tuples: Vec<Vec<i32>>,
        pos: usize,
    },
    /// Variables of a scope.
    VarIter {
        items: Vec<usize>,
        pos: usize,
    },
    /// Child scopes: `(parent scope or None for top, filter, pos)`.
    ScopeIter {
        items: Vec<usize>,
        pos: usize,
    },
    /// A generate scope array (`vpiGenScopeArray`, clause 37.85): the indexed generate scopes
    /// `<parent>.<base>[i]`.
    GenArr {
        parent: usize,
        base: String,
    },
    /// An `io decl` (`vpiIODecl`, clause 37.13): the port variable `var` seen as its declaration.
    IoDecl(usize),
    /// The io decls of a module.
    IoIter {
        items: Vec<usize>,
        pos: usize,
    },
    /// Ports of a scope.
    PortIter {
        scope: usize,
        items: Vec<PortRef>,
        pos: usize,
    },
    /// Scopes and generate scope arrays (`vpiInternalScope`).
    MixIter {
        items: Vec<MixItem>,
        pos: usize,
    },
    /// A static clause-37 object (`Table::objs`); `scope` is the table scope it was reached from.
    Obj {
        obj: u32,
        scope: usize,
    },
    /// An iteration over static objects.
    ObjIter {
        items: Vec<(u32, usize)>,
        pos: usize,
    },
    /// A call of a user system task or function (`vpiSysFuncCall`/`vpiSysTaskCall`): the call
    /// site's index in the table (clause 38.37).
    SysTf(usize),
    /// The arguments of a call (`vpiArgument` iteration).
    ArgIter {
        site: usize,
        pos: usize,
    },
    /// Argument `idx` of call site `site`.
    Arg {
        site: usize,
        idx: usize,
    },
    /// A registered user system task/function (`vpiUserSystf`): index of the registration.
    UserSystf(usize),
    /// An intermodule path (`vpiInterModPath`, 37.37) from `vpi_handle_multi`: the table variables
    /// of its ports, the driving output port first.
    InterPath(Vec<usize>),
}

/// A port of a scope: a table variable, or a static port object (`ref`, interface and modport
/// ports, which have no variable of their own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortRef {
    Var(usize),
    Obj(u32),
}

/// One result of a `vpiInternalScope` iteration.
#[derive(Clone, Debug)]
pub enum MixItem {
    Scope(usize),
    Arr(usize, String),
}

/// `base[index]` of a generate scope's last name component.
pub fn gen_index(last: &str) -> Option<(&str, i64)> {
    let (base, rest) = last.strip_suffix(']')?.split_once('[')?;
    Some((base, rest.parse().ok()?))
}

/// Child scopes of `parent`, in table order, that are not members of a generate scope array.
pub fn plain_children(parent: usize) -> Vec<usize> {
    scope_children(Some(parent))
        .into_iter()
        .filter(|&c| {
            vpi::table().is_some_and(|t| gen_index(last_component(&t.scopes[c].name)).is_none())
        })
        .collect()
}

/// The generate scope arrays directly under `parent`: `(parent, base)`, in table order.
pub fn gen_arrays(parent: usize) -> Vec<MixItem> {
    let mut out: Vec<MixItem> = Vec::new();
    let Some(t) = vpi::table() else { return out };
    for c in scope_children(Some(parent)) {
        if t.scopes[c].kind != ScopeKind::Other {
            continue;
        }
        if let Some((b, _)) = gen_index(last_component(&t.scopes[c].name))
            && !out
                .iter()
                .any(|m| matches!(m, MixItem::Arr(_, x) if x == b))
        {
            out.push(MixItem::Arr(parent, b.to_owned()));
        }
    }
    out
}

/// The instance arrays (`vpiModuleArray`/`vpiInterfaceArray`, clause 37.11) directly under `parent`.
pub fn inst_arrays(parent: usize) -> Vec<MixItem> {
    let mut out: Vec<MixItem> = Vec::new();
    let Some(t) = vpi::table() else { return out };
    for c in scope_children(Some(parent)) {
        if !matches!(t.scopes[c].kind, ScopeKind::Module | ScopeKind::Interface) {
            continue;
        }
        if let Some((b, _)) = gen_index(last_component(&t.scopes[c].name))
            && !out
                .iter()
                .any(|m| matches!(m, MixItem::Arr(_, x) if x == b))
        {
            out.push(MixItem::Arr(parent, b.to_owned()));
        }
    }
    out
}

/// The declared range of the instance array `parent.base`, left bound first (37.11); the indices
/// of its elements when the design did not record it.
pub fn array_range(parent: usize, base: &str) -> Option<(i32, i32)> {
    let t = vpi::table()?;
    if arr_type(parent, base) != vpiGenScopeArray {
        let full = format!("{}.{base}", t.scopes[parent].name);
        if let Some(&(l, r)) = t
            .items
            .iter()
            .find(|(n, i, _)| *i == -6 && *n == full)
            .and_then(|(_, _, o)| t.objs[*o as usize].ranges.first())
        {
            return Some((l, r));
        }
    }
    let ix = gen_array_indices(parent, base);
    Some((*ix.first()? as i32, *ix.last()? as i32))
}

/// `vpiType` of the array `parent.base`: an instance array or a generate scope array.
pub fn arr_type(parent: usize, base: &str) -> i32 {
    let Some(t) = vpi::table() else {
        return vpiGenScopeArray;
    };
    match gen_array_scopes(parent, base)
        .first()
        .map(|&c| t.scopes[c].kind)
    {
        Some(ScopeKind::Module) => vpiModuleArray,
        Some(ScopeKind::Interface) => vpiInterfaceArray,
        _ => vpiGenScopeArray,
    }
}

/// The scopes of the generate scope array `parent.base`, by ascending index.
pub fn gen_array_scopes(parent: usize, base: &str) -> Vec<usize> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let mut v: Vec<(i64, usize)> = scope_children(Some(parent))
        .into_iter()
        .filter_map(|c| {
            let (b, i) = gen_index(last_component(&t.scopes[c].name))?;
            (b == base).then_some((i, c))
        })
        .collect();
    v.sort();
    v.into_iter().map(|(_, c)| c).collect()
}

/// The ports of scope `s` (`vpiPort`), in declaration order.
pub fn scope_ports(s: usize) -> Vec<usize> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    (0..t.vars.len())
        .filter(|&i| {
            let v = &t.vars[i];
            v.scope == s && v.dir != vpi::Dir::None && !v.param && !v.name.contains('.')
        })
        .collect()
}

/// Every port of scope `s` in port order (`vpiPortIndex`): the port variables and the static
/// ports (`ref`, interface, modport) at the positions the declaration gave them.
pub fn scope_port_list(s: usize) -> Vec<PortRef> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let sname = &t.scopes[s].name;
    let mut extra: Vec<(i32, u32)> = t
        .items
        .iter()
        .filter(|(n, i, _)| *i == vpiPort && n == sname)
        .map(|(_, _, o)| {
            let idx = t.objs[*o as usize]
                .ints
                .iter()
                .find(|p| p.0 == vpiPortIndex)
                .map_or(0, |p| p.1);
            (idx, *o)
        })
        .collect();
    extra.sort_unstable();
    let mut vars = scope_ports(s)
        .into_iter()
        .filter(|&v| {
            !extra
                .iter()
                .any(|&(_, o)| t.objs[o as usize].name.as_deref() == Some(t.vars[v].name.as_str()))
        })
        .collect::<Vec<_>>()
        .into_iter();
    let mut out = Vec::new();
    let mut ex = extra.into_iter().peekable();
    loop {
        if let Some(&(idx, o)) = ex.peek()
            && (idx as usize) <= out.len()
        {
            out.push(PortRef::Obj(o));
            ex.next();
        } else if let Some(v) = vars.next() {
            out.push(PortRef::Var(v));
        } else if let Some((_, o)) = ex.next() {
            out.push(PortRef::Obj(o));
        } else {
            break;
        }
    }
    out
}

/// The indices of the generate scope array `parent.base`, ascending.
pub fn gen_array_indices(parent: usize, base: &str) -> Vec<i64> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    gen_array_scopes(parent, base)
        .into_iter()
        .filter_map(|c| gen_index(last_component(&t.scopes[c].name)).map(|(_, i)| i))
        .collect()
}

/// The scope that encloses scope `s` (`None` for a top-level scope).
pub fn scope_parent(s: usize) -> Option<usize> {
    let t = vpi::table()?;
    let name = &t.scopes[s].name;
    let (pre, _) = name.rsplit_once('.')?;
    scope_find(pre)
}

/// The nearest enclosing scope of kind module (the scope itself if it is one).
pub fn enclosing_module(mut s: usize) -> Option<usize> {
    let t = vpi::table()?;
    loop {
        if t.scopes[s].kind == ScopeKind::Module {
            return Some(s);
        }
        s = scope_parent(s)?;
    }
}

/// The object behind a `vpiHandle`.
#[repr(C)]
pub struct Handle {
    pub magic: u32,
    pub kind: Kind,
}

/// Allocate a handle.
pub fn new_handle(kind: Kind) -> vpiHandle {
    Box::into_raw(Box::new(Handle { magic: MAGIC, kind })).cast()
}

/// The live handle behind `h`, if it is one of ours.
///
/// # Safety
/// `h` is null or points to at least 4 readable bytes (as in Verilator, which reads the magic
/// word of whatever it is given).
pub unsafe fn cast<'a>(h: vpiHandle) -> Option<&'a mut Handle> {
    if h.is_null() {
        return None;
    }
    // SAFETY: by the contract above.
    unsafe {
        if *h != MAGIC {
            return None;
        }
        Some(&mut *h.cast::<Handle>())
    }
}

/// A callback registered from Rust: the closure runs with a [`Vpi`] and the event.
pub type RustCb = Box<dyn FnMut(&mut Vpi<'_>, &CbEvent)>;

struct CbEntry {
    id: u64,
    valid: bool,
    data: SCbData,
    /// `VerilatedVpiCbHolder::m_value`: the callback's own value struct (the user's may be a
    /// dead stack slot by the time the callback fires).
    _value: Box<SVpiValue>,
    /// The Rust closure; `data.cb_rtn` is unused for such an entry.
    rust: Option<RustCb>,
    /// A Rust value-change callback's variable, with its previous value (`prevDatap`); the C
    /// entries keep theirs in the handle `data.obj`.
    var: Option<VarH>,
}

impl CbEntry {
    fn new(id: u64, mut data: SCbData, rust: Option<RustCb>, var: Option<VarH>) -> Self {
        let format = if data.value.is_null() {
            vpiSuppressVal
        } else {
            // SAFETY: the user's value struct, live during `vpi_register_cb`.
            unsafe { (*data.value).format }
        };
        let mut value = Box::new(SVpiValue {
            format,
            value: VpiValueU { integer: 0 },
        });
        data.value = &mut *value;
        CbEntry {
            id,
            valid: true,
            data,
            _value: value,
            rust,
            var,
        }
    }
}

#[derive(Default)]
struct ErrRec {
    flag: bool,
    level: i32,
    message: CString,
    file: CString,
    line: i32,
}

#[derive(Default)]
struct State {
    cur: Vec<Vec<CbEntry>>,
    call: Vec<CbEntry>,
    future: BTreeMap<(u64, u64), CbEntry>,
    next: BTreeMap<(u64, u64), CbEntry>,
    next_id: u64,
    err: ErrRec,
    /// `Verilated::fatalOnVpiError` was switched off (the default is on).
    nonfatal: bool,
    interned: HashMap<String, CString>,
}

const NREASONS: usize = (cbAtEndOfSimTime + 1) as usize;

thread_local! {
    static ST: RefCell<State> = RefCell::new(State {
        cur: (0..NREASONS).map(|_| Vec::new()).collect(),
        next_id: 1,
        ..State::default()
    });
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

/// Run `f` on the simulation context: the kernel's while the model runs, else the one DPI
/// code uses (`Verilated::threadContextp()`).
pub fn with_ctx<R>(f: impl FnOnce(&mut Context) -> R) -> Option<R> {
    if let Some(a) = vpi::access() {
        // SAFETY: `Access::ctx` points into the running kernel for as long as it is set.
        return Some(f(unsafe { &mut *a.ctx }));
    }
    carcilator_dpi::thread_context().map(|c| c.with(f))
}

/// Simulation time (`VL_TIME_Q`).
pub fn time_q() -> u64 {
    with_ctx(|c| c.time).unwrap_or(0)
}

/// Print through the context (`VL_PRINTF_MT`).
pub fn print(s: &str) {
    if with_ctx(|c| c.print(s.as_bytes())).is_none() {
        print!("{s}");
    }
}

/// `VL_FATAL_MT(file, line, "", msg)`.
pub fn fatal(file: &str, line: i32, msg: &str) {
    if with_ctx(|c| c.fatal(FileLine::new(file, line), msg)).is_none() {
        eprintln!("%Error: {msg}\nAborting...");
        std::process::exit(1);
    }
}

/// `VerilatedVpiError::setMessage`: record the error; at `vpiError` and above it is fatal
/// (`Verilated::fatalOnVpiError`, default on).
pub fn set_error(level: i32, file: &str, line: i32, msg: String) {
    let message = CString::new(msg.replace('\0', "")).unwrap_or_default();
    st(|s| {
        s.err = ErrRec {
            flag: true,
            level,
            message: message.clone(),
            file: CString::new(file).unwrap_or_default(),
            line,
        }
    });
    if level >= vpiError && !st(|s| s.nonfatal) {
        fatal(file, line, &message.to_string_lossy());
    }
    call_cbs(cbPLIError);
    if lrm() {
        call_cbs(cbError);
    }
}

/// `Verilated::fatalOnVpiError(flag)`.
pub fn set_fatal_on_error(flag: bool) {
    st(|s| s.nonfatal = !flag);
}

/// `VL_VPI_ERROR_` from the VPI sources: the file name is Verilator's.
pub fn vpi_error(msg: String) {
    set_error(vpiError, "verilated_vpi.cpp", 0, msg);
}

/// `VL_VPI_ERROR_("", 0, ...)`: an error with no source location.
pub fn vpi_error_at_nowhere(msg: String) {
    set_error(vpiError, "", 0, msg);
}

/// `VL_VPI_WARNING_`.
pub fn vpi_warning(msg: String) {
    set_error(vpiWarning, "verilated_vpi.cpp", 0, msg);
}

/// `VL_VPI_ERROR_RESET_`.
pub fn reset_error() {
    st(|s| s.err.flag = false);
}

/// The last error, if any (`getError`).
pub fn get_error() -> Option<SVpiErrorInfo> {
    st(|s| {
        if !s.err.flag {
            return None;
        }
        Some(SVpiErrorInfo {
            state: 0,
            level: s.err.level,
            message: s.err.message.as_ptr() as *mut c_char,
            product: c"Verilator".as_ptr() as *mut c_char,
            code: std::ptr::null_mut(),
            file: s.err.file.as_ptr() as *mut c_char,
            line: s.err.line,
        })
    })
}

/// A NUL-terminated copy of `s` that lives for the rest of the process.
pub fn intern(s: &str) -> *const c_char {
    st(|st| {
        st.interned
            .entry(s.to_owned())
            .or_insert_with(|| CString::new(s.replace('\0', "")).unwrap_or_default())
            .as_ptr()
    })
}

/// A Rust string from a C one (empty for null).
///
/// # Safety
/// `p` is null or a valid NUL-terminated string.
pub unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        // SAFETY: by the contract above.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

// ----- scopes and names -----

/// The scope's fullname: its name without a leading `TOP.` (`VerilatedVpioScope`).
pub fn scope_fullname(name: &str) -> &str {
    name.strip_prefix("TOP.").unwrap_or(name)
}

/// The last component of a hierarchical name.
pub fn last_component(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// `vpiType` of a scope.
pub fn scope_vpi_type(k: ScopeKind) -> i32 {
    match k {
        ScopeKind::Module => vpiModule,
        ScopeKind::Interface => vpiInterface,
        _ => vpiGenScope,
    }
}

/// The `vpiType` of table scope `s`: a module, an interface, a named block, task, function or
/// clocking block (37.12, from the scope markers), or a generate scope.
pub fn scope_type(t: &vpi::Table, s: usize) -> i32 {
    let sc = &t.scopes[s];
    if sc.kind == ScopeKind::Module
        && t.scope_ty
            .iter()
            .any(|(n, ty)| *n == sc.name && *ty == vpiProgram)
    {
        return vpiProgram;
    }
    if sc.kind == ScopeKind::Block {
        return t
            .scope_ty
            .iter()
            .find(|(n, _)| *n == sc.name)
            .map_or(vpiGenScope, |(_, ty)| *ty);
    }
    scope_vpi_type(sc.kind)
}

/// `VerilatedImp::scopeFind`.
pub fn scope_find(name: &str) -> Option<usize> {
    let t = vpi::table()?;
    t.scopes.iter().position(|s| s.name == name)
}

/// Is the scope a top-level module (no unescaped `.` in its fullname)?
pub fn scope_is_top(name: &str) -> bool {
    !scope_fullname(name).contains('.')
}

// ----- variables -----

/// Layout helpers over [`vpi::VarInfo`].
pub fn dims_len(d: &(i32, i32)) -> u32 {
    (d.0 - d.1).unsigned_abs() + 1
}

/// A fresh handle for a whole variable.
pub fn var_handle(var: usize) -> Option<vpiHandle> {
    let t = vpi::table()?;
    let v = t.vars.get(var)?;
    let vh = VarH {
        var,
        elem: 0,
        n_idx: 0,
        idx: Vec::new(),
        bit_off: 0,
        bit_w: v.width,
        part: false,
        prev: None,
    };
    Some(new_handle(Kind::Var(Box::new(vh))))
}

/// The handle's current bits, two-state (`vl_vpi_get_word` reads).
pub fn read_bits(vh: &VarH) -> Option<BitVec> {
    let t = vpi::table()?;
    let a = vpi::access()?;
    let v = &t.vars[vh.var];
    // SAFETY: the accessor was generated for this world type; `a.w` is the running world.
    let full = unsafe { (v.get)(a.w.cast_const(), vh.elem) };
    Some(
        if v.kind == VarKind::Str || (vh.bit_off == 0 && vh.bit_w == full.width()) {
            full
        } else {
            full.sel(i64::from(vh.bit_off), vh.bit_w)
        },
    )
}

/// Write `value` (its low `bit_w` bits) into the handle and let the kernel see the change.
pub fn write_bits(vh: &VarH, value: &BitVec) -> bool {
    let (Some(t), Some(a)) = (vpi::table(), vpi::access()) else {
        return false;
    };
    let v = &t.vars[vh.var];
    if v.kind == VarKind::Str {
        // SAFETY: as below; a string takes the whole value (its length is the value's).
        unsafe { (v.put)(a.w, a.k, vh.elem, value) };
        return true;
    }
    // SAFETY: as in `read_bits`; `a.k` is the running kernel.
    unsafe {
        let mut full = (v.get)(a.w.cast_const(), vh.elem);
        let part = value.resize(vh.bit_w);
        if vh.bit_off == 0 && vh.bit_w == full.width() {
            full = part;
        } else {
            full.set_slice(i64::from(vh.bit_off), &part);
        }
        (v.put)(a.w, a.k, vh.elem, &full);
    }
    true
}

/// `vpi_put_value` with `vpiForceFlag` (`value` is `Some`) or `vpiReleaseFlag` (`None`) on the
/// bits this handle selects. `false` when the variable cannot be forced.
pub fn force_bits(vh: &VarH, value: Option<&BitVec>) -> bool {
    let (Some(t), Some(a)) = (vpi::table(), vpi::access()) else {
        return false;
    };
    let v = &t.vars[vh.var];
    let Some(force) = v.force else {
        return false;
    };
    // SAFETY: as in `write_bits`.
    unsafe {
        let mut full = (v.get)(a.w.cast_const(), vh.elem);
        let whole = vh.bit_off == 0 && vh.bit_w == full.width();
        let mask = if whole {
            None
        } else {
            let mut m = BitVec::zero(full.width());
            m.set_slice(i64::from(vh.bit_off), &BitVec::ones(vh.bit_w));
            Some(m)
        };
        let val = value.map(|x| {
            if whole {
                x.resize(vh.bit_w)
            } else {
                full.set_slice(i64::from(vh.bit_off), &x.resize(vh.bit_w));
                full.clone()
            }
        });
        force(a.w, a.k, vh.elem, val.as_ref(), mask.as_ref());
    }
    true
}

/// `VerilatedVpioVar::withIndex`: apply one index to the handle (`verilated_vpi.cpp:740-780`).
pub fn with_index(src: &VarH, index: i32) -> Option<vpiHandle> {
    with_index_h(src, index).map(|vh| new_handle(Kind::Var(Box::new(vh))))
}

/// `VerilatedVpioVar::withIndex` on a handle value.
pub fn with_index_h(src: &VarH, index: i32) -> Option<VarH> {
    let t = vpi::table()?;
    let v = &t.vars[src.var];
    let nun = v.unpacked.len();
    let mut vh = VarH {
        var: src.var,
        elem: src.elem,
        n_idx: src.n_idx + 1,
        idx: src.idx.clone(),
        bit_off: src.bit_off,
        bit_w: src.bit_w,
        part: src.part,
        prev: None,
    };
    vh.idx.push(index);
    if src.n_idx < nun {
        let (l, r) = v.unpacked[src.n_idx];
        let (lo, hi) = (l.min(r), l.max(r));
        if index < lo || index > hi {
            return None;
        }
        let stride: usize = v.unpacked[src.n_idx + 1..]
            .iter()
            .map(|d| dims_len(d) as usize)
            .product();
        vh.elem = src.elem + stride * ((index - l).unsigned_abs() as usize);
    } else {
        let pi = src.n_idx - nun;
        let (l, r) = *v.packed.get(pi)?;
        let (lo, hi) = (l.min(r), l.max(r));
        if index < lo || index > hi {
            return None;
        }
        // Bits of a struct or union element under the last packed dimension (1 for a vector).
        let all: u32 = v.packed.iter().map(dims_len).product::<u32>().max(1);
        let leaf = if v.width % all == 0 { v.width / all } else { 1 };
        let chunk: u32 = v.packed[pi + 1..].iter().map(dims_len).product::<u32>() * leaf;
        vh.bit_off = src.bit_off + chunk * (index - r).unsigned_abs();
        vh.bit_w = chunk;
    }
    Some(vh)
}

// ----- callbacks -----

/// `VerilatedVpiImp::nextCallbackId`.
pub fn next_id() -> u64 {
    st(|s| {
        s.next_id += 1;
        s.next_id
    })
}

/// `cbCurrentAdd`.
pub fn cb_current_add(id: u64, data: SCbData, rust: Option<RustCb>, var: Option<VarH>) {
    st(|s| {
        s.cur[data.reason as usize].push(CbEntry::new(id, data, rust, var));
    });
}

/// `cbFutureAdd`.
pub fn cb_future_add(id: u64, data: SCbData, time: u64, rust: Option<RustCb>) {
    st(|s| {
        s.future
            .insert((time, id), CbEntry::new(id, data, rust, None));
    });
}

/// `cbNextAdd`.
pub fn cb_next_add(id: u64, data: SCbData, time: u64, rust: Option<RustCb>) {
    st(|s| {
        s.next
            .insert((time, id), CbEntry::new(id, data, rust, None));
    });
}

/// A registered callback: its id and the key time `cb_reason_remove` needs.
#[derive(Clone, Copy, Debug)]
pub struct Registered {
    /// `VerilatedVpiImp::nextCallbackId`.
    pub id: u64,
    /// The time the callback is keyed by in the future / next queues (0 otherwise).
    pub time: u64,
}

/// `vpi_register_cb` after the argument checks (`verilated_vpi.cpp:3989-4100`): queue the callback
/// for `data.reason`. `delay` is the `cb_data.time` value (`None`: not given); `rust` replaces
/// `data.cb_rtn`; `var` is a value-change callback's variable (Rust entries only). `None`:
/// unsupported reason.
pub fn register_cb(
    data: SCbData,
    delay: Option<u64>,
    rust: Option<RustCb>,
    mut var: Option<VarH>,
) -> Option<Registered> {
    let reason = data.reason;
    // Reasons Verilator does not have (clause 38.36): `cbEndOfCompile`, `cbError`, `cbNBASynch`.
    if lrm() && matches!(reason, cbEndOfCompile | cbError) {
        let id = next_id();
        cb_current_add(id, data, rust, None);
        return Some(Registered { id, time: 0 });
    }
    match reason {
        cbNBASynch if lrm() => {
            let id = next_id();
            cb_current_add(id, data, rust, None);
            Some(Registered { id, time: 0 })
        }
        cbAfterDelay | cbAtEndOfSimTime | cbAtStartOfSimTime | cbReadOnlySynch
        | cbReadWriteSynch => {
            let abs = reason == cbAtStartOfSimTime || reason == cbAtEndOfSimTime;
            let now = time_q();
            let mut abstime = 0;
            if let Some(q) = delay {
                abstime = if abs { q } else { now + q };
            }
            let id = next_id();
            if abstime <= now {
                cb_current_add(id, data, rust, None);
            } else {
                cb_future_add(id, data, abstime, rust);
            }
            Some(Registered { id, time: abstime })
        }
        cbNextSimTime => {
            let id = next_id();
            let now = time_q();
            cb_next_add(id, data, now, rust);
            Some(Registered { id, time: now })
        }
        cbEndOfSimulation
        | cbEnterInteractive
        | cbExitInteractive
        | cbInteractiveScopeChange
        | cbPLIError
        | cbStartOfSimulation
        | cbValueChange => {
            let id = next_id();
            if let Some(v) = var.as_mut() {
                v.prev = read_bits(v);
            }
            cb_current_add(id, data, rust, var);
            Some(Registered { id, time: 0 })
        }
        _ => None,
    }
}

/// `cbReasonRemove`: invalidate the callback wherever it is queued.
pub fn cb_reason_remove(id: u64, reason: i32, time: u64) {
    st(|s| {
        if let Some(e) = s.cur[reason as usize].iter_mut().find(|e| e.id == id) {
            e.valid = false;
            return;
        }
        if let Some(e) = s.call.iter_mut().find(|e| e.id == id) {
            e.valid = false;
            return;
        }
        // A removed future callback no longer holds the simulation at its time.
        if s.future.remove(&(time, id)).is_some() {
            return;
        }
        if let Some(e) = s.next.get_mut(&(time, id)) {
            e.valid = false;
        }
    });
}

fn move_future_cbs() {
    let now = time_q();
    st(|s| {
        if s.future.is_empty() && s.next.is_empty() {
            return;
        }
        while let Some(e) = s.future.first_entry() {
            if e.key().0 > now {
                break;
            }
            let ent = e.remove();
            if ent.valid {
                s.cur[ent.data.reason as usize].push(ent);
            }
        }
        while let Some(e) = s.next.first_entry() {
            if e.key().0 >= now {
                break;
            }
            let ent = e.remove();
            if ent.valid {
                s.cur[ent.data.reason as usize].push(ent);
            }
        }
    });
}

/// The `s_cb_data` a still-registered callback `id` was registered with (`vpi_get_cb_info`).
pub fn cb_info(id: u64) -> Option<SCbData> {
    st(|s| {
        let mut all = s.cur.iter().flatten().chain(s.call.iter());
        all.find(|e| e.id == id && e.valid)
            .map(|e| e.data)
            .or_else(|| {
                s.future
                    .values()
                    .chain(s.next.values())
                    .find(|e| e.id == id && e.valid)
                    .map(|e| e.data)
            })
    })
}

/// `VerilatedVpiImp::cbNextDeadline`.
pub fn cb_next_deadline() -> u64 {
    st(|s| s.future.keys().next().map_or(u64::MAX, |k| k.0))
}

/// `VerilatedVpiImp::callCbs` (`verilated_vpi.cpp:1331-1357`): call the callbacks queued for
/// `reason`, each at most once.
pub fn call_cbs(reason: i32) -> bool {
    move_future_cbs();
    let r = reason as usize;
    if st(|s| s.cur[r].is_empty()) {
        return false;
    }
    st(|s| {
        let cur = std::mem::take(&mut s.cur[r]);
        s.call = cur;
    });
    let mut called = false;
    let mut i = 0;
    loop {
        let next = st(|s| {
            let e = s.call.get_mut(i)?;
            if e.valid {
                e.valid = false; // one-shot
                Some(Some((e.data, e.rust.take())))
            } else {
                Some(None)
            }
        });
        let Some(next) = next else { break };
        i += 1;
        if let Some((mut data, rust)) = next {
            // The entry is not borrowed while the callback runs: it may register or remove.
            if let Some(mut f) = rust {
                f(&mut Vpi::enter(), &CbEvent::new(reason, None));
            } else if let Some(f) = data.cb_rtn {
                // SAFETY: the user's callback, with the `s_cb_data` copy it registered.
                unsafe { f(&mut data) };
            }
            called = true;
        }
    }
    st(|s| s.call.clear());
    called
}

/// `VerilatedVpi::callTimedCbs`: the `cbAfterDelay` callbacks that are due.
pub fn call_timed_cbs() -> bool {
    call_cbs(cbAfterDelay)
}

/// `VerilatedVpiImp::hasCbs`.
pub fn has_cbs(reason: i32) -> bool {
    st(|s| !s.cur[reason as usize].is_empty())
}

/// `VerilatedVpiImp::callValueCbs` (`verilated_vpi.cpp:1396-1437`).
pub fn call_value_cbs() -> bool {
    let n = st(|s| s.cur[cbValueChange as usize].len());
    if n == 0 {
        return false;
    }
    let mut called = false;
    let mut updated: Vec<vpiHandle> = Vec::new();
    let mut updated_rust: Vec<(u64, Option<BitVec>)> = Vec::new();
    let mut i = 0;
    let mut end = n;
    while i < end {
        let ent = st(|s| {
            let list = &mut s.cur[cbValueChange as usize];
            if i < list.len() && !list[i].valid {
                list.remove(i);
                return None; // deleted earlier: cleanup (the list shifted down)
            }
            list.get(i).map(|e| Some((e.id, e.data, e.var.clone())))
        });
        let Some(ent) = ent else {
            end -= 1;
            continue;
        };
        i += 1;
        let Some((id, mut data, rvar)) = ent else {
            continue;
        };
        if let Some(var) = rvar {
            // A Rust callback: the previous value is kept in the entry's variable.
            let cur = read_bits(&var);
            let Some(prev) = var.prev.clone() else {
                updated_rust.push((id, cur));
                continue;
            };
            if cur.as_ref() == Some(&prev) {
                continue;
            }
            updated_rust.push((id, cur));
            let f = st(|s| {
                s.cur[cbValueChange as usize]
                    .iter_mut()
                    .find(|e| e.id == id)
                    .and_then(|e| e.rust.take())
            });
            if let Some(mut f) = f {
                f(
                    &mut Vpi::enter(),
                    &CbEvent::new(cbValueChange, Some(var.clone())),
                );
                // Persistent: put it back unless it removed itself meanwhile.
                st(|s| {
                    if let Some(e) = s.cur[cbValueChange as usize]
                        .iter_mut()
                        .find(|e| e.id == id && e.valid)
                    {
                        e.rust = Some(f);
                    }
                });
            }
            called = true;
            continue;
        }
        // SAFETY: `obj` was registered by the user as a live handle.
        let Some(Handle {
            kind: Kind::Var(vh),
            ..
        }) = (unsafe { cast(data.obj) })
        else {
            continue;
        };
        let cur = read_bits(vh);
        if vh.prev.is_none() {
            vh.prev = cur;
            continue;
        }
        if cur != vh.prev {
            if !updated.contains(&data.obj) {
                updated.push(data.obj);
            }
            // SAFETY: the user's value pointer, as `vpi_get_value` requires.
            crate::api::vpi_get_value(data.obj, data.value);
            if let Some(f) = data.cb_rtn {
                // SAFETY: the user's callback.
                unsafe { f(&mut data) };
            }
            called = true;
        }
    }
    for h in updated {
        // SAFETY: handles collected above; the callback may have released one.
        if let Some(Handle {
            kind: Kind::Var(vh),
            ..
        }) = unsafe { cast(h) }
        {
            vh.prev = read_bits(vh);
        }
    }
    if !updated_rust.is_empty() {
        st(|s| {
            for (id, cur) in updated_rust {
                if let Some(v) = s.cur[cbValueChange as usize]
                    .iter_mut()
                    .find(|e| e.id == id)
                    .and_then(|e| e.var.as_mut())
                {
                    v.prev = cur;
                }
            }
        });
    }
    called
}

// ----- hooks -----

fn hook_start() {
    run_startup_routines();
    crate::systf::compile_all();
    call_cbs(cbEndOfCompile);
    crate::assertion::start();
    call_cbs(cbStartOfSimulation);
}

fn hook_before_eval() {
    call_cbs(cbAfterDelay);
    call_cbs(cbNextSimTime);
    call_cbs(cbAtStartOfSimTime);
    // `vpiInertialDelay` puts made by those callbacks take effect before the evaluation.
    crate::value::do_inertial_puts();
    crate::value::clear_eval_needed();
}

fn hook_after_eval() {
    call_value_cbs();
    call_cbs(cbAtEndOfSimTime);
    // The model's non-blocking assignments of the step are done once `eval` returns.
    call_cbs(cbNBASynch);
    call_cbs(cbReadWriteSynch);
}

fn hook_reeval() -> bool {
    crate::value::do_inertial_puts();
    let again = crate::value::eval_needed();
    crate::value::clear_eval_needed();
    again
}

fn hook_read_only() {
    call_cbs(cbReadOnlySynch);
}

fn hook_end() {
    call_cbs(cbEndOfSimulation);
    crate::assertion::end();
}

/// The executable's own `vlog_startup_routines` (`extern "C" void (*vlog_startup_routines[])()`
/// weak symbol of `V3EmitCMain.cpp:~66`).
fn run_startup_routines() {
    // SAFETY: `dlsym` on the main program; the symbol, when present, is the NULL-terminated
    // array of `void (*)()` the VPI standard defines.
    unsafe {
        let p = libc::dlsym(libc::RTLD_DEFAULT, c"vlog_startup_routines".as_ptr());
        if p.is_null() {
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

/// Install the runtime hooks.
pub fn install() {
    vpi::install_hooks(Hooks {
        start: hook_start,
        before_eval: hook_before_eval,
        after_eval: hook_after_eval,
        reeval: hook_reeval,
        read_only: hook_read_only,
        deadline: cb_next_deadline,
        end: hook_end,
        systf: crate::systf::call,
        assert_event: crate::assertion::event,
        assert_query: crate::assertion::query,
    });
}

// ----- properties and name parsing (moved from api.rs) -----

/// `VerilatedVpioVar::type()` (`verilated_vpi.cpp:548-562`).
/// Marker class of the item that names a generic interconnect net (see `carc-elab`).
pub(crate) const K_ICN: i32 = 0x7003;

/// Is table variable `var` a generic interconnect net (`interconnect n;`, 37.24)?
pub(crate) fn is_interconnect(t: &vpi::Table, var: usize) -> bool {
    let v = &t.vars[var];
    let full = format!("{}.{}", t.scopes[v.scope].name, v.name);
    t.items.iter().any(|(sc, i, o)| {
        *i == K_ICN
            && t.objs[*o as usize]
                .name
                .as_ref()
                .is_some_and(|n| format!("{sc}.{n}") == full)
    })
}

pub(crate) fn var_type(vh: &VarH) -> i32 {
    let Some(t) = vpi::table() else {
        return vpiUndefined;
    };
    let v = &t.vars[vh.var];
    if v.param {
        return vpiParameter;
    }
    if vh.n_idx < v.unpacked.len() {
        return if v.vkind == 9 && lrm() {
            vpiNetArray
        } else {
            vpiRegArray
        };
    }
    // A selection inside the element (clause 37.19): `v[3]` is a bit select, `v[7:4]` a part select.
    if vh.part {
        return vpiPartSelect;
    }
    if matches!(v.vkind, 12 | 13) && lrm() && vh.n_idx >= v.unpacked.len() + v.packed.len() {
        // The leaf element of a packed array of structs or unions (37.18 detail 3).
        return if v.vkind == 12 {
            vpiStructVar
        } else {
            vpiUnionVar
        };
    }
    if vh.n_idx > v.unpacked.len() && vh.bit_w == 1 && !matches!(v.vkind, 12 | 13) {
        return vpiBitSelect;
    }
    if v.vkind == 9 && lrm() && is_interconnect(&t, vh.var) {
        return vpiInterconnectNet;
    }
    class_of(v)
}

/// Does VPI follow clauses 37-38 (`--lrm-vpi`, the default), not Verilator (`--verilator-compat`)?
pub(crate) fn lrm() -> bool {
    vpi::table().is_none_or(|t| t.lrm)
}

/// The VPI object class of a whole variable's elements (clauses 37.16 and 37.17); Verilator
/// reports `vpiReg` for every integral variable but a `bit` (`V3EmitCSyms.cpp:327`).
pub(crate) fn class_of(v: &vpi::VarInfo) -> i32 {
    if !lrm() && v.kind == VarKind::Bits {
        return if v.vkind == 1 { vpiBitVar } else { vpiReg };
    }
    match v.kind {
        VarKind::Real => vpiRealVar,
        VarKind::Str => vpiStringVar,
        VarKind::Struct => vpiStructVar,
        VarKind::Bits => match v.vkind {
            1 => vpiBitVar,
            2 => vpiIntVar,
            3 => vpiIntegerVar,
            4 => vpiByteVar,
            5 => vpiShortIntVar,
            6 => vpiLongIntVar,
            7 => vpiTimeVar,
            8 => vpiEnumVar,
            9 => vpiNet,
            10 => vpiStructVar,
            11 => vpiUnionVar,
            12 | 13 => vpiPackedArrayVar,
            _ => vpiReg,
        },
    }
}

/// Does `vpi_iterate(ty, scope)` list variable `v`? `vpiVariables` is every variable, a class
/// name (`vpiReg`, `vpiIntVar`, ...) only that class, `vpiNet`/`vpiNetArray` the nets and
/// `vpiRegArray` the arrays of variables.
pub(crate) fn iterates_as(ty: i32, v: &vpi::VarInfo) -> bool {
    if v.param {
        return false;
    }
    let array = !v.unpacked.is_empty();
    match ty {
        vpiVariables => v.vkind != 9,
        vpiNet => v.vkind == 9 && !array,
        vpiNetArray => v.vkind == 9 && array,
        vpiRegArray => v.vkind != 9 && array,
        _ => !array && class_of(v) == ty,
    }
}

/// `VerilatedVpioParam::constType` (`verilated_vpi.cpp:305`); undefined for a non-parameter.
pub(crate) fn param_const_type(v: &vpi::VarInfo) -> i32 {
    if !v.param {
        return vpiUndefined;
    }
    match v.kind {
        VarKind::Bits => vpiDecConst,
        VarKind::Str => vpiStringConst,
        VarKind::Real => vpiRealConst,
        VarKind::Struct => vpiUndefined,
    }
}

/// The range of the dimension this handle indexes next.
pub(crate) fn var_range(vh: &VarH) -> Option<(i32, i32)> {
    let t = vpi::table()?;
    let v = &t.vars[vh.var];
    let nun = v.unpacked.len();
    if vh.n_idx < nun {
        Some(v.unpacked[vh.n_idx])
    } else {
        v.packed.get(vh.n_idx - nun).copied()
    }
}

pub(crate) fn var_size(vh: &VarH) -> i32 {
    let Some(t) = vpi::table() else { return 0 };
    let v = &t.vars[vh.var];
    let nun = v.unpacked.len();
    if vh.n_idx < nun {
        v.unpacked[vh.n_idx..]
            .iter()
            .map(|d| dims_len(d) as i32)
            .product()
    } else if v.kind == VarKind::Str && !v.param {
        // The present length of the string (`vpiSize` of a `vpiStringVar`).
        read_bits(vh).map_or(0, |b| (b.width() / 8) as i32)
    } else if v.kind == VarKind::Real {
        // Verilator registers a `real` with one bit (`vpiSize` is 1, not 64).
        1
    } else {
        vh.bit_w as i32
    }
}

pub(crate) fn var_fullname(vh: &VarH) -> String {
    let Some(t) = vpi::table() else {
        return String::new();
    };
    let v = &t.vars[vh.var];
    let mut s = format!("{}.{}", t.scopes[v.scope].name, v.name);
    for i in &vh.idx {
        s.push_str(&format!("[{i}]"));
    }
    s
}

/// `vl_vpi_parse_indices` (`verilated_vpi.cpp:2638-2701`).
pub(crate) type Indices = (Vec<i32>, Option<(i32, i32)>);

pub(crate) fn parse_indices(name: &mut String) -> Option<Indices> {
    if !name.ends_with(']') {
        return None;
    }
    let esc_space = name
        .rfind('\\')
        .and_then(|b| name[b..].find(' ').map(|p| p + b));
    let mut indices = Vec::new();
    let mut range = None;
    let mut end = name.len();
    let mut first = true;
    while end > 0 && name.as_bytes()[end - 1] == b']' {
        let close = end - 1;
        let open = name[..close].rfind('[')?;
        if let Some(e) = esc_space
            && open < e
        {
            break;
        }
        let content = &name[open + 1..close];
        if content.is_empty() {
            return None;
        }
        if first && let Some((hi, lo)) = content.split_once(':') {
            range = Some((hi.trim().parse().ok()?, lo.trim().parse().ok()?));
            end = open;
            first = false;
            continue;
        }
        first = false;
        indices.push(content.trim().parse().ok()?);
        end = open;
    }
    if indices.is_empty() && range.is_none() {
        return None;
    }
    indices.reverse();
    name.truncate(end);
    Some((indices, range))
}

// ----- the shared lookup layer (C ABI and Rust API) -----

/// `VerilatedVpioVar::withPartSelect` (`verilated_vpi.cpp:464-490`).
pub fn part_select_h(src: &VarH, hi: i32, lo: i32) -> Option<VarH> {
    let t = vpi::table()?;
    let v = &t.vars[src.var];
    if src.n_idx < v.unpacked.len() {
        return None;
    }
    let (l, r) = var_range(src)?;
    let (sl, sh) = (hi.min(lo), hi.max(lo));
    let (dl, dh) = (l.min(r), l.max(r));
    if sl < dl || sh > dh {
        return None;
    }
    let norm = if l > r { sl - dl } else { r - sh };
    Some(VarH {
        var: src.var,
        elem: src.elem,
        n_idx: src.n_idx,
        idx: src.idx.clone(),
        bit_off: src.bit_off + norm as u32,
        bit_w: (sh - sl + 1) as u32,
        part: true,
        prev: None,
    })
}

/// A whole-variable handle value.
pub fn var_h(var: usize) -> Option<VarH> {
    let t = vpi::table()?;
    let v = t.vars.get(var)?;
    Some(VarH {
        var,
        elem: 0,
        n_idx: 0,
        idx: Vec::new(),
        bit_off: 0,
        bit_w: v.width,
        part: false,
        prev: None,
    })
}

/// Apply `idx` in order (`vpi_handle_by_multi_index`).
pub fn apply_indices_h(base: &VarH, idx: &[i32]) -> Option<VarH> {
    let mut cur = base.clone();
    for &i in idx {
        cur = with_index_h(&cur, i)?;
    }
    Some(cur)
}

/// What a name refers to.
pub enum Found {
    /// A scope (index into the table).
    Scope(usize),
    /// A generate scope array `(parent scope, base name)`.
    GenArr(usize, String),
    Obj(u32, usize),
    /// A variable, possibly indexed or part-selected.
    Var(VarH),
}

/// The context a name is looked up in.
pub enum Within<'a> {
    /// `$root`, absolute.
    Root,
    /// Relative to a scope.
    Scope(usize),
    /// A member of a struct variable.
    Struct(&'a VarH),
}

/// `vpi_handle_by_name` (`verilated_vpi.cpp:2873-3036`).
pub fn lookup(name: &str, within: Within<'_>) -> Option<Found> {
    let mut name = name.to_owned();
    while name.contains("  ") {
        name = name.replace("  ", " ");
    }
    let t = vpi::table()?;
    // A struct variable as the scope: `vpi_handle_by_name("member", struct_handle)`
    // (`VerilatedVpioVar::withMember`).
    if let Within::Struct(sv) = within {
        let var = &t.vars[sv.var];
        if var.kind != VarKind::Struct && !is_packed_agg(var) {
            return None;
        }
        let full = format!("{}.{}", var.name, name);
        return t
            .vars
            .iter()
            .position(|v| v.scope == var.scope && v.name == full)
            .and_then(var_h)
            .map(Found::Var);
    }
    if let Some(r) = name.strip_prefix("$root.") {
        name = r.to_owned();
    } else if let Within::Scope(si) = within {
        name = format!("{}.{}", t.scopes[si].name, name);
    }
    if let Some(si) = scope_find(&name) {
        return Some(Found::Scope(si));
    }
    if lrm()
        && let Some((pre, last)) = name.rsplit_once('.')
        && let Some(p) = scope_find(pre)
        && !gen_array_scopes(p, last).is_empty()
    {
        return Some(Found::GenArr(p, last.to_owned()));
    }
    // The variable name may itself contain dots (a struct member, `s.a.b`): take the longest
    // prefix that is a scope.
    let mut split = name.rfind('.');
    let mut found = None;
    while let Some(p) = split {
        if let Some(si) = scope_find(&name[..p]) {
            found = Some((si, name[p + 1..].to_owned()));
            break;
        }
        split = name[..p].rfind('.');
    }
    let (si, mut basename) = found?;
    let parsed = parse_indices(&mut basename);
    let Some(vi) = t
        .vars
        .iter()
        .position(|v| v.scope == si && v.name == basename)
    else {
        // A class or virtual interface variable, a named event, ...: a static object.
        return crate::meta::by_name(&t, si, &basename).map(|o| Found::Obj(o, si));
    };
    let mut h = var_h(vi)?;
    if let Some((idx, range)) = parsed {
        if !idx.is_empty() {
            h = apply_indices_h(&h, &idx)?;
        }
        if let Some((hi, lo)) = range {
            h = part_select_h(&h, hi, lo)?;
        }
    }
    Some(Found::Var(h))
}

/// Indices of the variables of scope `s` that `vpi_iterate(vpiReg, scope)` lists (parameters
/// included, as Verilator's `VerilatedVpioVarIter` walks every `VerilatedVar` of the scope; no
/// struct members), by name.
pub fn scope_vars(s: usize) -> Vec<usize> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let mut items: Vec<usize> = (0..t.vars.len())
        .filter(|&i| t.vars[i].scope == s && !t.vars[i].name.contains('.') && !internal(&t, i))
        .collect();
    items.sort_by(|&a, &b| t.vars[a].name.cmp(&t.vars[b].name));
    items
}

/// Compiler-generated variables (`__Vassert1_kill`, `__Vsampled3`) are not objects of the design (`--lrm-vpi`).
fn internal(t: &vpi::Table, i: usize) -> bool {
    t.lrm && t.vars[i].name.starts_with("__V")
}

/// Indices of the variables of scope `s` that `vpi_iterate(ty, scope)` lists, by name.
pub fn scope_vars_of(s: usize, ty: i32) -> Vec<usize> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let mut items: Vec<usize> = (0..t.vars.len())
        .filter(|&i| {
            t.vars[i].scope == s
                && !t.vars[i].name.contains('.')
                && !internal(&t, i)
                && iterates_as(ty, &t.vars[i])
        })
        .collect();
    items.sort_by(|&a, &b| t.vars[a].name.cmp(&t.vars[b].name));
    items
}

/// Indices of the parameters of scope `s`, by name.
pub fn scope_params(s: usize) -> Vec<usize> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let mut items: Vec<usize> = (0..t.vars.len())
        .filter(|&i| t.vars[i].scope == s && t.vars[i].param)
        .collect();
    items.sort_by(|&a, &b| t.vars[a].name.cmp(&t.vars[b].name));
    items
}

/// Direct child scopes of `s` (`None`: the top-level scopes), in table order.
pub fn scope_children(s: Option<usize>) -> Vec<usize> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    match s {
        None => (0..t.scopes.len())
            .filter(|&i| scope_is_top(&t.scopes[i].name))
            .collect(),
        Some(s) => {
            let pre = format!("{}.", t.scopes[s].name);
            (0..t.scopes.len())
                .filter(|&i| {
                    t.scopes[i]
                        .name
                        .strip_prefix(&pre)
                        .is_some_and(|r| !r.contains('.'))
                })
                .collect()
        }
    }
}

/// A packed struct or union variable (kind 10 or 11): a bit vector whose members are table
/// variables named `var.member`.
pub(crate) fn is_packed_agg(v: &vpi::VarInfo) -> bool {
    v.kind == VarKind::Bits && matches!(v.vkind, 10 | 11)
}

/// Members of the struct variable `var` (`vpiMember`).
pub fn struct_members(var: usize) -> Vec<usize> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let v = &t.vars[var];
    if v.kind != VarKind::Struct && !is_packed_agg(v) {
        return Vec::new();
    }
    let pre = format!("{}.", v.name);
    (0..t.vars.len())
        .filter(|&i| {
            t.vars[i].scope == v.scope
                && t.vars[i]
                    .name
                    .strip_prefix(&pre)
                    .is_some_and(|r| !r.contains('.'))
        })
        .collect()
}

/// The dimensions a `vpiRange` iteration lists for the handle (`[(0, 0)]` for a scalar).
pub fn range_dims(v: &VarH) -> Vec<(i32, i32)> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let var = &t.vars[v.var];
    let nun = var.unpacked.len();
    let mut dims: Vec<(i32, i32)> = if v.n_idx < nun {
        var.unpacked[v.n_idx..].to_vec()
    } else {
        var.packed.get(v.n_idx - nun..).unwrap_or(&[]).to_vec()
    };
    if dims.is_empty() {
        dims.push((0, 0));
    }
    dims
}

/// The index tuples of `VerilatedVpioRegIter`: the remaining unpacked dimensions, each from its
/// right bound toward its left, the last dimension fastest.
pub fn element_tuples(v: &VarH) -> Vec<Vec<i32>> {
    let Some(t) = vpi::table() else {
        return Vec::new();
    };
    let var = &t.vars[v.var];
    let ranges: Vec<(i32, i32)> = var.unpacked.get(v.n_idx..).unwrap_or(&[]).to_vec();
    let mut tuples: Vec<Vec<i32>> = Vec::new();
    if !ranges.is_empty() {
        let mut cur: Vec<i32> = ranges.iter().map(|&(_, r)| r).collect();
        let inside = |i: i32, (l, r): (i32, i32)| i >= l.min(r) && i <= l.max(r);
        'outer: loop {
            tuples.push(cur.clone());
            for k in (0..ranges.len()).rev() {
                let (l, r) = ranges[k];
                cur[k] += if l > r { 1 } else { -1 };
                if inside(cur[k], ranges[k]) {
                    continue 'outer;
                }
                if k == 0 {
                    break 'outer;
                }
                cur[k] = r;
            }
        }
    }
    tuples
}

/// The element handle for one index tuple of [`element_tuples`].
pub fn element_at(base: &VarH, tuple: &[i32]) -> Option<VarH> {
    apply_indices_h(base, tuple)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_indices_splits_selects_from_the_name() {
        let mut n = String::from("mem[2][1]");
        assert_eq!(parse_indices(&mut n), Some((vec![2, 1], None)));
        assert_eq!(n, "mem");
        let mut n = String::from("v[7:4]");
        assert_eq!(parse_indices(&mut n), Some((vec![], Some((7, 4)))));
        assert_eq!(n, "v");
        let mut n = String::from("plain");
        assert_eq!(parse_indices(&mut n), None);
        let mut n = String::from("bad[]");
        assert_eq!(parse_indices(&mut n), None);
    }

    #[test]
    fn scope_names_drop_the_top_prefix() {
        assert_eq!(scope_fullname("TOP.t.sub"), "t.sub");
        assert_eq!(last_component("t.sub"), "sub");
        assert!(scope_is_top("TOP.t"));
        assert!(!scope_is_top("t.sub"));
    }
}
