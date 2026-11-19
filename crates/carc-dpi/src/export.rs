// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `export "DPI-C"` from C: the entry point the generated C stubs call.
//!
//! For each exported subroutine the driver writes a C function of the exported name (the
//! prototype of `V<prefix>__Dpi.h`) that gathers the address of every argument into an array and
//! calls [`carc_dpi_export`] with a signature string. The signature has one element per argument,
//! `<kind><width><dir>`, comma separated (the return value is passed by address separately):
//!
//! | kind | C type |
//! |------|--------|
//! | `n`/`u` | signed/unsigned `char`, `short`, `int`, `long long` (`width` 8..64) |
//! | `T`, `G` | `svBit`, `svLogic` |
//! | `V`, `L` | `svBitVecVal[]`, `svLogicVecVal[]` of `width` bits |
//! | `r`, `f` | `double`, `float` |
//! | `s`, `c` | `const char*`, `void*` |
//!
//! and `dir` is `i`, `o` or `x` (inout). While the C code runs, [`CHost::call`](crate::CHost)
//! has parked the interpreter's [`DpiExports`] in a thread-local, which this function uses.
#![allow(unsafe_code)]

use carc_interp::{DpiArg, DpiExports};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_void};

thread_local! {
    /// Scope handle of each instance number, made by [`ensure_scopes`].
    static HANDLES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static CURRENT: Cell<Option<*mut (dyn DpiExports + 'static)>> = const { Cell::new(None) };
    static ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Park `ex` as the target of exports called from C until the guard drops.
pub(crate) struct Parked(Option<*mut (dyn DpiExports + 'static)>);

impl Parked {
    pub(crate) fn new(ex: &mut dyn DpiExports) -> Parked {
        let p: *mut dyn DpiExports = ex;
        // SAFETY: the pointer is only dereferenced while the guard lives, i.e. inside the C call
        // that `ex` outlives; the lifetime is erased to fit the thread-local.
        let p: *mut (dyn DpiExports + 'static) = unsafe { std::mem::transmute(p) };
        Parked(CURRENT.with(|c| c.replace(Some(p))))
    }
}

impl Drop for Parked {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.0));
    }
}

/// A NUL-terminated copy of `s` that lives for the rest of the process (one per distinct text).
pub(crate) fn intern(s: &str) -> &'static CStr {
    thread_local! {
        static NAMES: RefCell<std::collections::HashMap<String, &'static CStr>> =
            RefCell::new(std::collections::HashMap::new());
    }
    NAMES.with(|n| {
        *n.borrow_mut().entry(s.to_owned()).or_insert_with(|| {
            Box::leak(
                CString::new(s.replace('\0', ""))
                    .unwrap_or_default()
                    .into_boxed_c_str(),
            )
        })
    })
}

/// Register the DPI scopes of the design once per thread; the scope handle of instance `i`.
pub(crate) fn scope_handle(ex: &dyn DpiExports, i: usize) -> Option<carcilator_dpi::svScope> {
    HANDLES.with(|h| {
        let mut h = h.borrow_mut();
        if h.is_empty() {
            for (name, unit) in ex.scopes() {
                h.push(carcilator_dpi::scope::register_scope(&name, unit) as usize);
            }
        }
        h.get(i).map(|&p| p as carcilator_dpi::svScope)
    })
}

/// The instance number of the current DPI scope, if it is one of ours.
fn current_instance() -> Option<usize> {
    let cur = carcilator_dpi::scope::current_scope() as usize;
    HANDLES.with(|h| h.borrow().iter().position(|&p| p == cur))
}

/// An error raised by an export called from C during the current import call, if any.
pub(crate) fn take_error() -> Option<String> {
    ERROR.with(|e| e.borrow_mut().take())
}

struct Elem {
    kind: u8,
    width: u32,
    dir: u8,
}

fn parse(list: &str) -> Vec<Elem> {
    list.split(',')
        .filter(|e| !e.is_empty())
        .map(|e| {
            let b = e.as_bytes();
            Elem {
                kind: b[0],
                width: e[1..e.len() - 1].parse().unwrap_or(0),
                dir: b[e.len() - 1],
            }
        })
        .collect()
}

/// Read one argument of `el` stored at `p`.
///
/// # Safety
/// `p` must point to a value of the C type the element describes.
unsafe fn read(el: &Elem, p: *const c_void) -> DpiArg {
    // SAFETY: per the function contract; unaligned reads for safety on packed callers.
    unsafe {
        match el.kind {
            b'n' | b'u' => {
                let signed = el.kind == b'n';
                let value = match (el.width, signed) {
                    (8, true) => i64::from(p.cast::<i8>().read_unaligned()),
                    (8, false) => i64::from(p.cast::<u8>().read_unaligned()),
                    (16, true) => i64::from(p.cast::<i16>().read_unaligned()),
                    (16, false) => i64::from(p.cast::<u16>().read_unaligned()),
                    (32, true) => i64::from(p.cast::<i32>().read_unaligned()),
                    (32, false) => i64::from(p.cast::<u32>().read_unaligned()),
                    _ => p.cast::<i64>().read_unaligned(),
                };
                DpiArg::Int {
                    width: el.width,
                    signed,
                    value,
                }
            }
            b'T' => DpiArg::Bit(p.cast::<u8>().read_unaligned() & 1),
            b'G' => DpiArg::Logic(p.cast::<u8>().read_unaligned() & 3),
            b'V' => DpiArg::BitVec {
                width: el.width,
                words: (0..el.width.div_ceil(32) as usize)
                    .map(|i| p.cast::<u32>().add(i).read_unaligned())
                    .collect(),
            },
            b'L' => DpiArg::LogicVec {
                width: el.width,
                words: (0..el.width.div_ceil(32) as usize)
                    .map(|i| {
                        let q = p.cast::<u32>().add(2 * i);
                        [q.read_unaligned(), q.add(1).read_unaligned()]
                    })
                    .collect(),
            },
            b'r' => DpiArg::Real(p.cast::<f64>().read_unaligned()),
            b'f' => DpiArg::ShortReal(p.cast::<f32>().read_unaligned()),
            b'c' => DpiArg::Chandle(p.cast::<u64>().read_unaligned()),
            _ => {
                let s = p.cast::<*const c_char>().read_unaligned();
                DpiArg::Str(if s.is_null() {
                    Vec::new()
                } else {
                    CStr::from_ptr(s).to_bytes().to_vec()
                })
            }
        }
    }
}

/// Store `a` at `p` in its C representation.
///
/// # Safety
/// `p` must point to writable storage of the C type `a` describes.
unsafe fn write(a: &DpiArg, p: *mut c_void) {
    // SAFETY: per the function contract.
    unsafe {
        match a {
            DpiArg::Int { width, value, .. } => match width {
                8 => p.cast::<i8>().write_unaligned(*value as i8),
                16 => p.cast::<i16>().write_unaligned(*value as i16),
                32 => p.cast::<i32>().write_unaligned(*value as i32),
                _ => p.cast::<i64>().write_unaligned(*value),
            },
            DpiArg::Bit(x) | DpiArg::Logic(x) => p.cast::<u8>().write_unaligned(*x),
            DpiArg::BitVec { words, .. } => {
                for (i, w) in words.iter().enumerate() {
                    p.cast::<u32>().add(i).write_unaligned(*w);
                }
            }
            DpiArg::LogicVec { words, .. } => {
                for (i, w) in words.iter().enumerate() {
                    let q = p.cast::<u32>().add(2 * i);
                    q.write_unaligned(w[0]);
                    q.add(1).write_unaligned(w[1]);
                }
            }
            DpiArg::Real(r) => p.cast::<f64>().write_unaligned(*r),
            DpiArg::ShortReal(r) => p.cast::<f32>().write_unaligned(*r),
            DpiArg::Chandle(c) => p.cast::<u64>().write_unaligned(*c),
            DpiArg::Open { .. } => {}
            DpiArg::Mem { bytes, .. } => {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast::<u8>(), bytes.len());
            }
            DpiArg::Str(s) => {
                // The C side owns no string storage; keep the text for the rest of the run.
                let c = CString::new(s.clone()).unwrap_or_default();
                p.cast::<*const c_char>().write_unaligned(c.into_raw());
            }
        }
    }
}

/// `a` in the representation the C signature kind `kind` expects (the interpreter may hold a
/// four-state SV vector as two-state, or the reverse).
fn coerce(kind: u8, a: &DpiArg) -> DpiArg {
    match (kind, a) {
        (b'L', DpiArg::BitVec { width, words }) => DpiArg::LogicVec {
            width: *width,
            words: words.iter().map(|&w| [w, 0]).collect(),
        },
        (b'V', DpiArg::LogicVec { width, words }) => DpiArg::BitVec {
            width: *width,
            words: words.iter().map(|w| w[0] & !w[1]).collect(),
        },
        _ => a.clone(),
    }
}

fn fail(msg: String) {
    ERROR.with(|e| {
        e.borrow_mut().get_or_insert(msg);
    });
}

/// Called by the generated export stubs: run exported subroutine `name`.
///
/// # Safety
/// `name` and `sig` are NUL-terminated; `args` holds one address per argument in `sig`; `ret`
/// is null for a `void` export or addresses storage for the return value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn carc_dpi_export(
    name: *const c_char,
    sig: *const c_char,
    args: *const *mut c_void,
    ret: *mut c_void,
) {
    // SAFETY: per the function contract.
    let (name, sig) = unsafe {
        (
            CStr::from_ptr(name).to_string_lossy().into_owned(),
            CStr::from_ptr(sig).to_string_lossy().into_owned(),
        )
    };
    let Some(cur) = CURRENT.with(Cell::get) else {
        fail(format!(
            "DPI export {name} called from C outside a DPI import call"
        ));
        return;
    };
    let elems = parse(&sig);
    let mut dargs: Vec<DpiArg> = elems
        .iter()
        .enumerate()
        .map(|(k, el)| {
            // SAFETY: `args[k]` addresses the k-th argument per the contract.
            let p = unsafe { *args.add(k) };
            if el.dir == b'o' && el.kind == b's' {
                // The C `const char*` is uninitialised: never dereference it.
                DpiArg::Str(Vec::new())
            } else if el.dir == b'o' {
                // Output: the C buffer is uninitialised; start from zero.
                match unsafe { read(el, p) } {
                    DpiArg::Int { width, signed, .. } => DpiArg::Int {
                        width,
                        signed,
                        value: 0,
                    },
                    other => other,
                }
            } else {
                // SAFETY: as above.
                unsafe { read(el, p) }
            }
        })
        .collect();
    // SAFETY: `Parked` keeps the pointer valid for the duration of the enclosing C call.
    let r = unsafe { (*cur).call_export_in(current_instance(), &name, &mut dargs) };
    match r {
        Ok(v) => {
            for (k, el) in elems.iter().enumerate() {
                if el.dir != b'i' {
                    // SAFETY: `args[k]` addresses writable output storage.
                    unsafe { write(&coerce(el.kind, &dargs[k]), *args.add(k)) };
                }
            }
            if let (Some(v), false) = (v, ret.is_null()) {
                // SAFETY: `ret` addresses storage of the return type.
                unsafe { write(&v, ret) };
            }
        }
        Err(e) => fail(e),
    }
}
