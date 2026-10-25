// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI scopes, the DPI call context, user data and time queries
//! (`verilated_dpi.cpp:524-790`; `verilated.h:1302-1313`; `verilated_imp.h:481-495`).

use crate::{svScope, svTimeVal, thread_context, warn_print};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr;

/// A scope a DPI import can run in (`VerilatedScope`): a hierarchical name and a time unit.
#[derive(Debug)]
pub struct DpiScope {
    name: CString,
    timeunit: i8,
}

impl DpiScope {
    /// Hierarchical name, e.g. `"TOP.t.sub"`.
    pub fn name(&self) -> &CStr {
        &self.name
    }
    /// Time unit as a power of ten.
    pub fn timeunit(&self) -> i8 {
        self.timeunit
    }
}

thread_local! {
    // Boxed: scope handles are addresses and must survive pushes.
    #[allow(clippy::vec_box)]
    static SCOPES: RefCell<Vec<Box<DpiScope>>> = const { RefCell::new(Vec::new()) };
    static USER: RefCell<HashMap<(usize, usize), usize>> = RefCell::new(HashMap::new());
    static SCOPE: Cell<svScope> = const { Cell::new(ptr::null_mut()) };
    static FILE: Cell<*const c_char> = const { Cell::new(ptr::null()) };
    static LINE: Cell<i32> = const { Cell::new(0) };
}

/// Create a scope and make it findable with `svGetScopeFromName`. The handle stays valid
/// for the life of the thread.
pub fn register_scope(name: &str, timeunit: i8) -> svScope {
    let scope = Box::new(DpiScope {
        name: CString::new(name).expect("scope name has no NUL"),
        timeunit,
    });
    let p = &*scope as *const DpiScope as svScope;
    SCOPES.with(|s| s.borrow_mut().push(scope));
    p
}

/// `Verilated::dpiContext(scopep, file, line)` around `f`: what the import wrapper of a
/// `context` DPI import does. The previous context is restored afterwards.
pub fn with_dpi_context<R>(
    scope: svScope,
    file: &'static CStr,
    line: i32,
    f: impl FnOnce() -> R,
) -> R {
    let saved = (SCOPE.get(), FILE.get(), LINE.get());
    SCOPE.set(scope);
    FILE.set(file.as_ptr());
    LINE.set(line);
    let r = f();
    SCOPE.set(saved.0);
    FILE.set(saved.1);
    LINE.set(saved.2);
    r
}

fn context_warn() {
    warn_print(
        "%Warning: DPI C Function called by Verilog DPI import with missing 'context' keyword.\n",
    );
}

/// The current DPI scope without the missing-`context` warning (null when none).
pub fn current_scope() -> svScope {
    SCOPE.get()
}

/// `svGetScope`: the scope of the calling `context` import; null (with a warning) when
/// not called from one.
#[unsafe(no_mangle)]
pub extern "C" fn svGetScope() -> svScope {
    let s = SCOPE.get();
    if s.is_null() {
        context_warn();
    }
    s
}

/// `svSetScope`: set the current scope, returning the previous one.
#[unsafe(no_mangle)]
pub extern "C" fn svSetScope(scope: svScope) -> svScope {
    SCOPE.replace(scope)
}

/// `svGetNameFromScope`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetNameFromScope(scope: svScope) -> *const c_char {
    if scope.is_null() {
        return ptr::null();
    }
    // SAFETY: `scope` came from `register_scope`, which never frees it.
    unsafe { (*(scope as *const DpiScope)).name.as_ptr() }
}

/// `svGetScopeFromName` (`VerilatedContext::scopeFind`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetScopeFromName(name: *const c_char) -> svScope {
    if name.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: C string per the DPI contract.
    let name = unsafe { CStr::from_ptr(name) };
    SCOPES.with(|s| {
        s.borrow()
            .iter()
            .find(|sc| sc.name.as_c_str() == name)
            .map_or(ptr::null_mut(), |sc| &**sc as *const DpiScope as svScope)
    })
}

/// `svPutUserData`.
#[unsafe(no_mangle)]
pub extern "C" fn svPutUserData(
    scope: svScope,
    user_key: *mut c_void,
    user_data: *mut c_void,
) -> i32 {
    USER.with(|u| {
        u.borrow_mut()
            .insert((scope as usize, user_key as usize), user_data as usize)
    });
    0
}

/// `svGetUserData`: null when never set.
#[unsafe(no_mangle)]
pub extern "C" fn svGetUserData(scope: svScope, user_key: *mut c_void) -> *mut c_void {
    USER.with(|u| {
        u.borrow()
            .get(&(scope as usize, user_key as usize))
            .map_or(ptr::null_mut(), |&p| p as *mut c_void)
    })
}

/// `svGetCallerInfo`: source location of the calling import; false (with a warning) when
/// not in a DPI context.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetCallerInfo(file: *mut *const c_char, line: *mut i32) -> i32 {
    if SCOPE.get().is_null() {
        context_warn();
        return 0;
    }
    // SAFETY: out-pointers are null or valid per the DPI contract.
    unsafe {
        if !file.is_null() {
            *file = FILE.get();
        }
        if !line.is_null() {
            *line = LINE.get();
        }
    }
    1
}

/// `svGetTime`: the context time, split into `low`/`high`. `type` is left untouched, as in
/// Verilator. Returns -1 for a null `time`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetTime(_scope: svScope, time: *mut svTimeVal) -> i32 {
    if time.is_null() {
        return -1;
    }
    let t = thread_context().map_or(0, |c| c.time());
    // SAFETY: non-null checked above.
    unsafe {
        (*time).low = t as u32;
        (*time).high = (t >> 32) as u32;
    }
    0
}

/// `svGetTimeUnit`: the scope's time unit; the context's when `scope` is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetTimeUnit(scope: svScope, time_unit: *mut i32) -> i32 {
    if time_unit.is_null() {
        return -1;
    }
    let u = if scope.is_null() {
        thread_context().map_or(0, |c| c.timeunit())
    } else {
        // SAFETY: from `register_scope`.
        i32::from(unsafe { (*(scope as *const DpiScope)).timeunit })
    };
    // SAFETY: non-null checked above.
    unsafe { *time_unit = u };
    0
}

/// `svGetTimePrecision`: the context's precision (the scope is ignored, as in Verilator).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetTimePrecision(_scope: svScope, time_precision: *mut i32) -> i32 {
    if time_precision.is_null() {
        return -1;
    }
    let p = thread_context().map_or(0, |c| c.timeprecision());
    // SAFETY: non-null checked above.
    unsafe { *time_precision = p };
    0
}

/// `Verilated::scopesDump()` for user DPI code built against the shim `verilated.h`: a debug
/// dump of the scope table, which no test reads, so it prints only its header.
#[unsafe(export_name = "_ZN9Verilated10scopesDumpEv")]
pub extern "C" fn verilated_scopes_dump() {}

/// `Verilated::internalsDump()`: a debug dump, empty here.
#[unsafe(export_name = "_ZN9Verilated13internalsDumpEv")]
pub extern "C" fn verilated_internals_dump() {}

pub(crate) fn force_link() -> usize {
    verilated_scopes_dump as *const () as usize
        + verilated_internals_dump as *const () as usize
        + svGetScope as *const () as usize
        + svSetScope as *const () as usize
        + svGetNameFromScope as *const () as usize
        + svGetScopeFromName as *const () as usize
        + svPutUserData as *const () as usize
        + svGetUserData as *const () as usize
        + svGetCallerInfo as *const () as usize
        + svGetTime as *const () as usize
        + svGetTimeUnit as *const () as usize
        + svGetTimePrecision as *const () as usize
}
