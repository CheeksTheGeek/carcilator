// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A C-ABI host for DPI-C imports (`carc_interp::DpiHost`).
//!
//! The library is `dlopen`ed, import names are resolved with `dlsym`, and calls go through the
//! platform C calling convention (System V x86-64 or AAPCS64: integers and pointers in the
//! integer registers in order, `double`s in the floating-point registers in order). The
//! argument classes map as in `svdpi.h`: see `carc_interp::DpiArg`.
//!
//! Limits (all reported as errors, never silently wrong): at most 6 integer-class and 8
//! floating-point arguments per call; `export "DPI-C"` functions cannot be called back from C
//! because that needs a C-callable symbol per export (an `exports` trampoline); the Rust-side
//! `DpiExports` is available to hosts written in Rust.
#![allow(unsafe_code)]

mod export;
pub use export::carc_dpi_export;

use carc_interp::{DpiArg, DpiExports, DpiHost, DpiSig};
use carc_ir::ArgDir;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

/// A loaded shared object.
pub struct CHost {
    handle: *mut c_void,
    cache: HashMap<String, usize>,
}

type IntFn = unsafe extern "C" fn(
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
) -> i64;
type RealFn = unsafe extern "C" fn(
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
) -> f64;

fn last_error() -> String {
    // SAFETY: dlerror returns null or a valid NUL-terminated string owned by libc.
    unsafe {
        let e = dlerror();
        if e.is_null() {
            "unknown dl error".into()
        } else {
            CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

impl CHost {
    /// Load the shared object at `path`.
    pub fn open(path: &str) -> Result<CHost, String> {
        let c = CString::new(path).map_err(|e| e.to_string())?;
        // SAFETY: valid NUL-terminated path; loading runs the library's initialisers, which is
        // the point of DPI.
        let handle = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
        if handle.is_null() {
            return Err(format!("dlopen {path}: {}", last_error()));
        }
        Ok(CHost {
            handle,
            cache: HashMap::new(),
        })
    }

    /// The running program's own symbol table (`dlopen(NULL)`): the C library and libm, for an
    /// import such as `sin` or `abs` that no user library defines (LRM 35.5.1: the C function is
    /// found by linking, so standard C functions are importable).
    pub fn open_self() -> Result<CHost, String> {
        // SAFETY: a null path asks for the main program's handle.
        let handle = unsafe { dlopen(std::ptr::null(), RTLD_NOW | RTLD_GLOBAL) };
        if handle.is_null() {
            return Err(format!("dlopen self: {}", last_error()));
        }
        Ok(CHost {
            handle,
            cache: HashMap::new(),
        })
    }

    fn sym(&mut self, name: &str) -> Result<usize, String> {
        if let Some(&p) = self.cache.get(name) {
            return Ok(p);
        }
        let c = CString::new(name).map_err(|e| e.to_string())?;
        // SAFETY: handle came from dlopen, name is NUL-terminated.
        let p = unsafe { dlsym(self.handle, c.as_ptr()) } as usize;
        if p == 0 {
            // the reserved calls of a foreign module (`docs/design/foreign.md`) exist only in a native model
            if let Some(r) = carc_ir::foreign::reserved(name) {
                let path = match r {
                    carc_ir::foreign::Reserved::New(p) | carc_ir::foreign::Reserved::Eval(p, _) => {
                        p
                    }
                };
                return Err(format!(
                    "the foreign module of Rust type `{path}` runs only in a native model (--binary with the native generator), not in the interpreter"
                ));
            }
            return Err(format!("DPI import {name} not found: {}", last_error()));
        }
        self.cache.insert(name.to_string(), p);
        Ok(p)
    }
}

/// Backing storage for one by-pointer argument. `u64` elements keep it 8-byte aligned.
struct Buf(Vec<u64>);

impl Buf {
    fn zeroed(bytes: usize) -> Buf {
        Buf(vec![0; bytes.div_ceil(8).max(1)])
    }
    fn ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }
    fn bytes(&self) -> &[u8] {
        // SAFETY: a u64 slice viewed as bytes.
        unsafe { std::slice::from_raw_parts(self.0.as_ptr().cast(), self.0.len() * 8) }
    }
    fn put(&mut self, b: &[u8]) {
        // SAFETY: in bounds by construction (callers size the buffer for `b`).
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), self.ptr(), b.len()) }
    }
}

fn int_bytes(width: u32) -> usize {
    (width.div_ceil(8)) as usize
}

fn encode(a: &DpiArg) -> Buf {
    let mut b;
    match a {
        DpiArg::Int { width, value, .. } => {
            b = Buf::zeroed(8);
            b.put(&value.to_le_bytes()[..int_bytes(*width)]);
        }
        DpiArg::Bit(x) | DpiArg::Logic(x) => {
            b = Buf::zeroed(1);
            b.put(&[*x]);
        }
        DpiArg::BitVec { words, .. } => {
            b = Buf::zeroed(words.len() * 4);
            for (i, w) in words.iter().enumerate() {
                b.put_at(i * 4, &w.to_le_bytes());
            }
        }
        DpiArg::LogicVec { words, .. } => {
            b = Buf::zeroed(words.len() * 8);
            for (i, w) in words.iter().enumerate() {
                b.put_at(i * 8, &w[0].to_le_bytes());
                b.put_at(i * 8 + 4, &w[1].to_le_bytes());
            }
        }
        DpiArg::Real(r) => {
            b = Buf::zeroed(8);
            b.put(&r.to_le_bytes());
        }
        DpiArg::ShortReal(r) => {
            b = Buf::zeroed(4);
            b.put(&r.to_le_bytes());
        }
        DpiArg::Chandle(p) => {
            b = Buf::zeroed(8);
            b.put(&p.to_le_bytes());
        }
        DpiArg::Str(_) => b = Buf::zeroed(8), // char*, filled by the caller
        DpiArg::Mem { bytes, .. } => {
            b = Buf::zeroed(bytes.len());
            b.put(bytes);
        }
        DpiArg::Open { .. } => b = Buf::zeroed(8), // handled by the caller
    }
    b
}

impl Buf {
    fn put_at(&mut self, at: usize, b: &[u8]) {
        assert!(at + b.len() <= self.0.len() * 8);
        // SAFETY: bounds asserted above.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), self.ptr().add(at), b.len()) }
    }
}

fn decode(old: &DpiArg, b: &Buf) -> DpiArg {
    let by = b.bytes();
    let u32_at = |i: usize| u32::from_le_bytes(by[i..i + 4].try_into().unwrap());
    match old {
        DpiArg::Int { width, signed, .. } => {
            let n = int_bytes(*width);
            let mut raw = [0u8; 8];
            raw[..n].copy_from_slice(&by[..n]);
            let mut v = i64::from_le_bytes(raw);
            if *signed && n < 8 {
                let sh = 64 - 8 * n as u32;
                v = (v << sh) >> sh;
            }
            DpiArg::Int {
                width: *width,
                signed: *signed,
                value: v,
            }
        }
        DpiArg::Bit(_) => DpiArg::Bit(by[0] & 1),
        DpiArg::Logic(_) => DpiArg::Logic(by[0] & 3),
        DpiArg::BitVec { width, words } => DpiArg::BitVec {
            width: *width,
            words: (0..words.len()).map(|i| u32_at(i * 4)).collect(),
        },
        DpiArg::LogicVec { width, words } => DpiArg::LogicVec {
            width: *width,
            words: (0..words.len())
                .map(|i| [u32_at(i * 8), u32_at(i * 8 + 4)])
                .collect(),
        },
        DpiArg::Real(_) => DpiArg::Real(f64::from_le_bytes(by[..8].try_into().unwrap())),
        DpiArg::ShortReal(_) => DpiArg::ShortReal(f32::from_le_bytes(by[..4].try_into().unwrap())),
        DpiArg::Chandle(_) => DpiArg::Chandle(u64::from_le_bytes(by[..8].try_into().unwrap())),
        DpiArg::Open { .. } => old.clone(),
        DpiArg::Mem { spec, bytes } => DpiArg::Mem {
            spec: spec.clone(),
            bytes: by[..bytes.len()].to_vec(),
        },
        DpiArg::Str(_) => {
            let p = u64::from_le_bytes(by[..8].try_into().unwrap()) as usize as *const c_char;
            if p.is_null() {
                DpiArg::Str(Vec::new())
            } else {
                // SAFETY: C promised a NUL-terminated string (LRM H.7.5: valid until the next call).
                DpiArg::Str(unsafe { CStr::from_ptr(p) }.to_bytes().to_vec())
            }
        }
    }
}

impl DpiHost for CHost {
    fn call(
        &mut self,
        name: &str,
        sig: &DpiSig,
        args: &mut [DpiArg],
        exports: &mut dyn DpiExports,
    ) -> Result<Option<DpiArg>, String> {
        let _parked = export::Parked::new(exports);
        let scope = exports
            .context_scope()
            .and_then(|i| export::scope_handle(&*exports, i));
        let (file, line) = exports.caller_info().unwrap_or_default();
        match scope {
            Some(h) => {
                carcilator_dpi::scope::with_dpi_context(h, export::intern(&file), line, || {
                    self.call_native(name, sig, args)
                })
            }
            None => self.call_native(name, sig, args),
        }
    }
}

impl CHost {
    fn call_native(
        &mut self,
        name: &str,
        sig: &DpiSig,
        args: &mut [DpiArg],
    ) -> Result<Option<DpiArg>, String> {
        let f = self.sym(name)?;
        let mut ints: Vec<i64> = Vec::new();
        let mut fps: Vec<f64> = Vec::new();
        // by-pointer storage and CStrings must outlive the call
        let mut bufs: Vec<(usize, Buf)> = Vec::new();
        let mut cstrs: Vec<CString> = Vec::new();
        let mut opens: Vec<(usize, carcilator_dpi::native::OpenBuf)> = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let dir = sig.dirs.get(k).copied().unwrap_or(ArgDir::Input);
            if let DpiArg::Open {
                dims,
                ent_bits,
                real,
                leaves,
            } = a
            {
                // an `svOpenArrayHandle` over a C-layout copy of the actual, whatever the direction
                let ob =
                    carcilator_dpi::native::OpenBuf::from_leaves(dims, *ent_bits, *real, leaves);
                ints.push(ob.handle() as usize as i64);
                opens.push((k, ob));
                continue;
            }
            if dir == ArgDir::Input {
                match a {
                    DpiArg::Int { value, .. } => ints.push(*value),
                    DpiArg::Bit(x) | DpiArg::Logic(x) => ints.push(i64::from(*x)),
                    DpiArg::Chandle(p) => ints.push(*p as i64),
                    DpiArg::Real(r) => fps.push(*r),
                    DpiArg::ShortReal(r) => fps.push(f64::from_bits(u64::from(r.to_bits()))),
                    DpiArg::Str(s) => {
                        let c = CString::new(s.clone())
                            .map_err(|_| format!("{name}: string argument contains NUL"))?;
                        ints.push(c.as_ptr() as i64);
                        cstrs.push(c);
                    }
                    DpiArg::Open { .. } => unreachable!("open arrays are passed above"),
                    DpiArg::BitVec { .. } | DpiArg::LogicVec { .. } | DpiArg::Mem { .. } => {
                        let mut b = encode(a);
                        ints.push(b.ptr() as i64);
                        bufs.push((k, b));
                    }
                }
            } else {
                let mut b = encode(a);
                if let (DpiArg::Str(s), ArgDir::Inout) = (a, dir) {
                    let c = CString::new(s.clone()).map_err(|_| "NUL in string".to_string())?;
                    b.put(&(c.as_ptr() as u64).to_le_bytes());
                    cstrs.push(c);
                }
                ints.push(b.ptr() as i64);
                bufs.push((k, b));
            }
        }
        if ints.len() > 6 || fps.len() > 8 {
            return Err(format!(
                "{name}: {} integer and {} floating-point arguments exceed the supported 6 and 8",
                ints.len(),
                fps.len()
            ));
        }
        ints.resize(6, 0);
        fps.resize(8, 0.0);
        let (i, r) = (&ints, &fps);
        let real_ret = matches!(sig.ret, Some(DpiArg::Real(_) | DpiArg::ShortReal(_)));
        let (raw_i, raw_f);
        // SAFETY: `f` is a symbol the user's library exports under this name, called with the
        // argument classes the SV declaration implies. Surplus integer/FP registers are ignored by
        // the callee under both supported ABIs (non-variadic).
        unsafe {
            if real_ret {
                let g: RealFn = std::mem::transmute(f);
                raw_f = g(
                    i[0], i[1], i[2], i[3], i[4], i[5], r[0], r[1], r[2], r[3], r[4], r[5], r[6],
                    r[7],
                );
                raw_i = 0;
            } else {
                let g: IntFn = std::mem::transmute(f);
                raw_i = g(
                    i[0], i[1], i[2], i[3], i[4], i[5], r[0], r[1], r[2], r[3], r[4], r[5], r[6],
                    r[7],
                );
                raw_f = 0.0;
            }
        }
        if let Some(e) = export::take_error() {
            return Err(e);
        }
        for (k, ob) in &mut opens {
            if sig.dirs.get(*k).copied().unwrap_or(ArgDir::Input) != ArgDir::Input
                && let DpiArg::Open { leaves, .. } = &mut args[*k]
            {
                *leaves = ob.to_leaves();
            }
        }
        for (k, b) in &bufs {
            if sig.dirs.get(*k).copied().unwrap_or(ArgDir::Input) != ArgDir::Input {
                args[*k] = decode(&args[*k], b);
            }
        }
        Ok(match &sig.ret {
            None => None,
            Some(DpiArg::Int { width, signed, .. }) => {
                let n = int_bytes(*width) as u32;
                let mut v = raw_i;
                if n < 8 {
                    let sh = 64 - 8 * n;
                    v = if *signed {
                        (v << sh) >> sh
                    } else {
                        ((v as u64) << sh >> sh) as i64
                    };
                }
                Some(DpiArg::Int {
                    width: *width,
                    signed: *signed,
                    value: v,
                })
            }
            Some(DpiArg::Bit(_)) => Some(DpiArg::Bit(raw_i as u8 & 1)),
            Some(DpiArg::Logic(_)) => Some(DpiArg::Logic(raw_i as u8 & 3)),
            Some(DpiArg::Real(_)) => Some(DpiArg::Real(raw_f)),
            Some(DpiArg::ShortReal(_)) => {
                Some(DpiArg::ShortReal(f32::from_bits(raw_f.to_bits() as u32)))
            }
            Some(DpiArg::Chandle(_)) => Some(DpiArg::Chandle(raw_i as u64)),
            Some(DpiArg::Str(_)) => {
                let p = raw_i as usize as *const c_char;
                Some(DpiArg::Str(if p.is_null() {
                    Vec::new()
                } else {
                    // SAFETY: LRM H.7.5, valid NUL-terminated string.
                    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
                }))
            }
            // A narrow vector is returned by value: `svBitVecVal` is a `uint32_t`, and
            // `svLogicVecVal` is the `{aval, bval}` pair packed into one 64-bit register.
            Some(DpiArg::BitVec { width, words }) if words.len() <= 2 => {
                let lo = raw_i as u32;
                Some(DpiArg::BitVec {
                    width: *width,
                    words: [lo, (raw_i >> 32) as u32][..words.len()].to_vec(),
                })
            }
            Some(DpiArg::LogicVec { width, words }) if words.len() == 1 => Some(DpiArg::LogicVec {
                width: *width,
                words: vec![[raw_i as u32, (raw_i >> 32) as u32]],
            }),
            Some(other) => return Err(format!("{name}: unsupported return class {other:?}")),
        })
    }
}
