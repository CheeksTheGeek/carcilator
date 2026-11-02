// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Handles, callback lists, the error record and the runtime hooks
//! (`verilated_vpi.cpp:92-780`, `1159-1437`, `1449-1500`).

#![allow(non_upper_case_globals)]

use crate::ffi::*;
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self, Hooks, ScopeKind};
use carcilator_rt::{Context, FileLine};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString, c_char};

/// `VerilatedVpio::activeMagic` (`verilated_vpi.cpp:95`).
pub const MAGIC: u32 = 0xfeed100f;

/// A variable handle (`VerilatedVpioVar`): a variable plus the indices applied so far.
#[derive(Clone)]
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
    Var(Box<VarH>),
    Const(i32),
    Cb {
        id: u64,
        time: u64,
        reason: i32,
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

struct CbEntry {
    id: u64,
    valid: bool,
    data: SCbData,
    /// `VerilatedVpiCbHolder::m_value`: the callback's own value struct (the user's may be a
    /// dead stack slot by the time the callback fires).
    _value: Box<SVpiValue>,
}

impl CbEntry {
    fn new(id: u64, mut data: SCbData) -> Self {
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
    Some(if vh.bit_off == 0 && vh.bit_w == full.width() {
        full
    } else {
        full.sel(i64::from(vh.bit_off), vh.bit_w)
    })
}

/// Write `value` (its low `bit_w` bits) into the handle and let the kernel see the change.
pub fn write_bits(vh: &VarH, value: &BitVec) -> bool {
    let (Some(t), Some(a)) = (vpi::table(), vpi::access()) else {
        return false;
    };
    let v = &t.vars[vh.var];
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
        let chunk: u32 = v.packed[pi + 1..].iter().map(dims_len).product();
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
pub fn cb_current_add(id: u64, data: SCbData) {
    st(|s| {
        s.cur[data.reason as usize].push(CbEntry::new(id, data));
    });
}

/// `cbFutureAdd`.
pub fn cb_future_add(id: u64, data: SCbData, time: u64) {
    st(|s| {
        s.future.insert((time, id), CbEntry::new(id, data));
    });
}

/// `cbNextAdd`.
pub fn cb_next_add(id: u64, data: SCbData, time: u64) {
    st(|s| {
        s.next.insert((time, id), CbEntry::new(id, data));
    });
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
        if let Some(e) = s.future.get_mut(&(time, id)) {
            e.valid = false;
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
                Some(Some(e.data))
            } else {
                Some(None)
            }
        });
        let Some(next) = next else { break };
        i += 1;
        if let Some(mut data) = next {
            if let Some(f) = data.cb_rtn {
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
    let mut i = 0;
    let mut end = n;
    while i < end {
        let ent = st(|s| {
            let list = &mut s.cur[cbValueChange as usize];
            if i < list.len() && !list[i].valid {
                list.remove(i);
                return None; // deleted earlier: cleanup (the list shifted down)
            }
            list.get(i).map(|e| Some(e.data))
        });
        let Some(ent) = ent else {
            end -= 1;
            continue;
        };
        i += 1;
        let Some(mut data) = ent else { continue };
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
    called
}

// ----- hooks -----

fn hook_start() {
    run_startup_routines();
    call_cbs(cbStartOfSimulation);
}

fn hook_before_eval() {
    call_cbs(cbAfterDelay);
    call_cbs(cbNextSimTime);
    call_cbs(cbAtStartOfSimTime);
}

fn hook_after_eval() {
    call_value_cbs();
    call_cbs(cbAtEndOfSimTime);
    call_cbs(cbReadWriteSynch);
    call_cbs(cbReadOnlySynch);
}

fn hook_end() {
    call_cbs(cbEndOfSimulation);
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
        deadline: cb_next_deadline,
        end: hook_end,
    });
}
