// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI imports called from static (scheduled) units.
//!
//! A static unit works on native integers (`u8`..`u128`), so its calls do not go through the
//! `BitVec` wrappers of `dpi.rs`. Every import a static unit calls gets one small `#[inline]`
//! function `dpis<i>(args..) -> ret` in the top crate, taking and returning the unit's native
//! types (`output`/`inout` arguments as `&mut`), that converts to the callee's types and calls it
//! directly: `dpi_c::<name>` (an `extern "C"` declaration) or `crate::dpi_user::<name>` (a Rust
//! DPI module). The conversions are those of `dpi.rs::wrapper` (and so of `carc-interp`'s
//! `to_dpi_c`/`from_dpi`) specialised to two-state values of at most 128 bits; which imports
//! qualify is decided before scheduling by `carc_analyze::dpi_static_ok`.
//!
//! Verilator code read: `V3Task.cpp` `makeDpiImportWrapper` (a plain C call for a non-`context`
//! import: no scope, no model pointer; arguments are the C types of the declaration),
//! `V3EmitCFunc.h` for the inline shape.

use crate::dpi::class_of;
use crate::fast::{lit, tbits, ty};
use crate::ty::{Res, unsup};
use carc_ir::{ArgDir, Design, DpiC, Idx as _, ImportId, Type};
use std::fmt::Write as _;

fn mask_lit(w: u32) -> String {
    let m = if w >= 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    };
    lit(m, w)
}

/// `x & mask` of width `w` unless the container is exactly `w` bits.
fn fit(e: &str, w: u32) -> String {
    if w == tbits(w) {
        e.to_string()
    } else {
        format!("(({e}) & {})", mask_lit(w))
    }
}

/// The C integer type name.
fn it(bits: u8, unsigned: bool) -> &'static str {
    match (bits, unsigned) {
        (8, false) => "i8",
        (8, true) => "u8",
        (16, false) => "i16",
        (16, true) => "u16",
        (64, false) => "i64",
        (64, true) => "u64",
        (_, false) => "i32",
        (_, true) => "u32",
    }
}

/// `x` (container of width `w`) as the C integer type `t`, sign- or zero-extended like
/// `carcilator_dpi::native::to_int`.
fn to_c_int(x: &str, w: u32, bits: u8, unsigned: bool) -> String {
    let t = it(bits, unsigned);
    if unsigned {
        format!("(({x}) as u64 as {t})")
    } else if w >= 64 {
        format!("(({x}) as i64 as {t})")
    } else {
        format!("(((({x}) as u64) << {s}) as i64 >> {s}) as {t}", s = 64 - w)
    }
}

/// A C integer `x` as a `w`-bit container (`BitVec::from_i64`: the low `w` bits).
fn from_c_int(x: &str, w: u32) -> String {
    let e = format!("(({x}) as i64 as u64)");
    if w >= 64 {
        format!("({e} as {})", ty(w))
    } else {
        format!(
            "(({e} & {}) as {})",
            mask_lit(w).replace(&format!("u{}", tbits(w)), "u64"),
            ty(w)
        )
    }
}

/// The 32-bit words of `x` (`svBitVecVal`), lowest first.
fn words(x: &str, w: u32) -> String {
    let n = w.div_ceil(32).max(1);
    let v: Vec<String> = (0..n)
        .map(|i| format!("((({x}) as u128 >> {}) as u32)", 32 * i))
        .collect();
    format!("[{}]", v.join(", "))
}

/// Words (`c`, an array of `n` u32) back to a container, masked to `w`.
fn from_words(c: &str, w: u32) -> String {
    let n = w.div_ceil(32).max(1);
    let v: Vec<String> = (0..n)
        .map(|i| format!("(({c}[{i}] as u128) << {})", 32 * i))
        .collect();
    fit(&format!("(({}) as {})", v.join(" | "), ty(w)), w)
}

/// The function `dpis<id>` for a non-`context` import; `rust` selects the Rust DPI module.
pub(crate) fn fast_wrapper(d: &Design, id: usize, rust: bool, top: usize) -> Res<String> {
    let imp = &d.imports[ImportId::new(id)];
    let name = imp.name.as_str();
    let n = &d.types;
    let mut params = if imp.context {
        // The top state (the callee's exports run on it), and the call site for `dpiContext`.
        format!("s: &mut D{top}, file: &'static std::ffi::CStr, line: i32")
    } else {
        String::new()
    };
    let mut pre = String::new();
    let mut post = String::new();
    let mut call: Vec<String> = Vec::new();
    for (k, &t) in imp.args.iter().enumerate() {
        let dir = crate::dpi::norm_dir(imp.dirs.get(k).copied().unwrap_or(ArgDir::Input));
        let Some(bi) = n.bits_info(t) else {
            return unsup(format!("DPI import `{name}` argument {k}"));
        };
        let w = bi.width;
        let c = class_of(n, t, imp.arg_c.get(k).copied().unwrap_or_default());
        let input = matches!(dir, ArgDir::Input);
        let inout = matches!(dir, ArgDir::Inout);
        let cty = ty(w);
        if input {
            let _ = write!(params, ", a{k}: {cty}");
        } else {
            let _ = write!(params, ", a{k}: &mut {cty}");
        }
        let cur = format!("a{k}");
        let src = if input {
            cur.clone()
        } else {
            format!("(*a{k})")
        };
        match c {
            DpiC::Int { bits, unsigned } => {
                let ct = it(bits, unsigned);
                if input {
                    call.push(to_c_int(&src, w, bits, unsigned));
                } else {
                    let init = if inout {
                        to_c_int(&src, w, bits, unsigned)
                    } else {
                        "0".to_string()
                    };
                    let _ = write!(pre, "let mut c{k}: {ct} = {init}; ");
                    let _ = write!(post, "*a{k} = {}; ", from_c_int(&format!("c{k}"), w));
                    call.push(format!("&mut c{k}"));
                }
            }
            DpiC::Bit => {
                if input {
                    call.push(if rust {
                        format!("(({src} & 1) != 0)")
                    } else {
                        format!("(({src} & 1) as u8)")
                    });
                } else {
                    let (t0, init) = if rust { ("bool", "false") } else { ("u8", "0") };
                    let init = if inout {
                        if rust {
                            format!("(({src} & 1) != 0)")
                        } else {
                            format!("(({src} & 1) as u8)")
                        }
                    } else {
                        init.to_string()
                    };
                    let _ = write!(pre, "let mut c{k}: {t0} = {init}; ");
                    let _ = write!(post, "*a{k} = (c{k} & 1) as {cty}; ");
                    if rust {
                        post.clear();
                        // recompute: a bool back to the container
                        let _ = write!(post, "*a{k} = u8::from(c{k}) as {cty}; ");
                    }
                    call.push(format!("&mut c{k}"));
                }
            }
            DpiC::BitVec => {
                let nw = w.div_ceil(32).max(1);
                if rust {
                    if input {
                        call.push(format!("&bv({w}, {src} as u128)"));
                    } else {
                        let init = if inout {
                            format!("bv({w}, {src} as u128)")
                        } else {
                            format!("BitVec::zero({w})")
                        };
                        let _ = write!(pre, "let mut c{k}: BitVec = {init}; ");
                        let _ = write!(post, "*a{k} = ub(&c{k}) as {cty}; ");
                        call.push(format!("&mut c{k}"));
                    }
                } else if input {
                    let _ = write!(pre, "let c{k}: [u32; {nw}] = {}; ", words(&src, w));
                    call.push(format!("c{k}.as_ptr()"));
                } else {
                    let init = if inout {
                        words(&src, w)
                    } else {
                        format!("[0u32; {nw}]")
                    };
                    let _ = write!(pre, "let mut c{k}: [u32; {nw}] = {init}; ");
                    let _ = write!(post, "*a{k} = {}; ", from_words(&format!("c{k}"), w));
                    call.push(format!("c{k}.as_mut_ptr()"));
                }
            }
            other => return unsup(format!("DPI import `{name}` argument class {other:?}")),
        }
    }
    let void = matches!(n.get(imp.ret), Type::Void);
    let (retty, conv) = if void {
        ("()".to_string(), String::new())
    } else {
        let Some(bi) = n.bits_info(imp.ret) else {
            return unsup(format!("DPI import `{name}` result"));
        };
        let w = bi.width;
        let rc = class_of(n, imp.ret, imp.ret_c);
        let conv = match rc {
            DpiC::Int { .. } => from_c_int("r", w),
            DpiC::Bit => {
                if rust {
                    format!("(u8::from(r) as {})", ty(w))
                } else {
                    format!("((r & 1) as {})", ty(w))
                }
            }
            other => return unsup(format!("DPI import `{name}` result class {other:?}")),
        };
        (ty(w).to_string(), conv)
    };
    let mut cargs = call.clone();
    let callexpr = if rust {
        if imp.context {
            cargs.insert(0, "&mut cx".to_string());
            pre.push_str("let _ = (file, line); ");
            let _ = write!(
                pre,
                "let mut cx = DpiCx {{ w: std::ptr::null_mut(), k: std::ptr::null_mut(), sp: (&raw mut *s).cast::<u8>(), _p: std::marker::PhantomData }}; "
            );
        }
        format!("crate::dpi_user::{name}({})", cargs.join(", "))
    } else if imp.context {
        // The callee may call an export: leave the top state where the export entry points find
        // it (`export_c`), and publish the scope and call site (`Verilated::dpiContext`). Nothing
        // touches `s` until the callee returns.
        format!(
            "{{ let saved = DPI_SPTR.replace((&raw mut *s).cast::<u8>()); let r = carcilator_dpi::scope::with_dpi_context(DPI_SCOPE.get() as carcilator_dpi::svScope, file, line, || unsafe {{ dpi_c::{name}({}) }}); DPI_SPTR.set(saved); r }}",
            cargs.join(", ")
        )
    } else {
        format!("unsafe {{ dpi_c::{name}({}) }}", cargs.join(", "))
    };
    let mut s = String::new();
    let _ = writeln!(
        s,
        "/// Call of DPI import `{name}` from a static unit (native types, no model pointer).\n#[inline]\nfn dpis{id}({}) -> {retty} {{",
        params.trim_start_matches(", ")
    );
    let _ = write!(s, "    {pre}");
    if void {
        let _ = writeln!(s, "{callexpr};");
        let _ = writeln!(s, "    {post}");
    } else {
        let _ = writeln!(s, "let r = {callexpr};");
        let _ = writeln!(s, "    {post}");
        let _ = writeln!(s, "    {conv}");
    }
    s.push_str("}\n\n");
    Ok(s)
}

/// Thread-local the C export entry points read when a `context` import was called from static
/// code (`DPI_PTRS` is the same for the kernel's wrappers).
pub(crate) const SPTR_DECL: &str = "thread_local! {\n    /// The top state a static `context` import wrapper is running for.\n    static DPI_SPTR: std::cell::Cell<*mut u8> = const { std::cell::Cell::new(std::ptr::null_mut()) };\n}\n\n";

/// Native-typed pieces of one export argument/result for a static entry: shared by the C entry
/// point (`rust == false`, the `svdpi.h` types) and the `DpiCx` method (`rust == true`).
fn entry(d: &Design, j: usize, top: usize, rust: bool) -> Option<String> {
    let e = &d.exports[j];
    let n = &d.types;
    let def = &d.defs[d.insts[d.tops[0]].def];
    let func = &def.funcs[e.func];
    let fb = &def.bodies[func.body];
    let mut pre = String::new();
    let mut post = String::new();
    let mut call = vec!["s".to_string()];
    for (k, &p) in fb.params.iter().enumerate() {
        let local = &fb.locals[p];
        let dir = e
            .dirs
            .get(k)
            .copied()
            .or(local.dir)
            .unwrap_or(ArgDir::Input);
        let input = matches!(dir, ArgDir::Input);
        let inout = matches!(dir, ArgDir::Inout);
        let w = n.bits_info(local.ty)?.width;
        let c = class_of(n, local.ty, e.arg_c.get(k).copied().unwrap_or_default());
        let cty = ty(w);
        let nw = w.div_ceil(32).max(1);
        // The native value from the caller's argument (input and inout).
        let get = |deref: bool| -> Option<String> {
            Some(match c {
                DpiC::Int { .. } if rust => {
                    let x = if deref {
                        format!("(*a{k})")
                    } else {
                        format!("a{k}")
                    };
                    from_c_int(&x, w)
                }
                DpiC::Int { .. } => {
                    let x = if deref {
                        format!("(unsafe {{ *a{k} }})")
                    } else {
                        format!("a{k}")
                    };
                    from_c_int(&x, w)
                }
                DpiC::Bit if rust => {
                    let x = if deref {
                        format!("(*a{k})")
                    } else {
                        format!("a{k}")
                    };
                    format!("(u8::from({x}) as {cty})")
                }
                DpiC::Bit => {
                    let x = if deref {
                        format!("(unsafe {{ *a{k} }})")
                    } else {
                        format!("a{k}")
                    };
                    format!("(({x} & 1) as {cty})")
                }
                DpiC::BitVec if rust => {
                    let x = if deref {
                        format!("(&*a{k})")
                    } else {
                        format!("a{k}")
                    };
                    format!("(ub({x}) as {cty})")
                }
                DpiC::BitVec => {
                    format!(
                        "{{ let sl = unsafe {{ std::slice::from_raw_parts(a{k}, {nw}) }}; {} }}",
                        from_words("sl", w)
                    )
                }
                _ => return None,
            })
        };
        if input {
            call.push(get(false)?);
        } else {
            let init = if inout { get(true)? } else { format!("0{cty}") };
            let _ = write!(pre, "let mut t{k}: {cty} = {init}; ");
            call.push(format!("&mut t{k}"));
            let back = match c {
                DpiC::Int { bits, unsigned } if rust => {
                    format!("*a{k} = {};", to_c_int(&format!("t{k}"), w, bits, unsigned))
                }
                DpiC::Int { bits, unsigned } => format!(
                    "unsafe {{ *a{k} = {} }};",
                    to_c_int(&format!("t{k}"), w, bits, unsigned)
                ),
                DpiC::Bit if rust => format!("*a{k} = (t{k} & 1) != 0;"),
                DpiC::Bit => format!("unsafe {{ *a{k} = (t{k} & 1) as u8 }};"),
                DpiC::BitVec if rust => format!("*a{k} = bv({w}, t{k} as u128);"),
                DpiC::BitVec => format!(
                    "{{ let ws = {}; unsafe {{ std::ptr::copy_nonoverlapping(ws.as_ptr(), a{k}, {nw}) }}; }}",
                    words(&format!("t{k}"), w)
                ),
                _ => return None,
            };
            let _ = write!(post, "{back} ");
        }
    }
    let fi = e.func.index();
    let name = format!("f{top}_{fi}");
    let callx = format!("{name}({})", call.join(", "));
    let void = matches!(n.get(func.ret), Type::Void);
    let ret = if void {
        "return;".to_string()
    } else {
        let w = n.bits_info(func.ret)?.width;
        let rc = class_of(n, func.ret, e.ret_c);
        let conv = match rc {
            DpiC::Int { bits, unsigned } => to_c_int("r", w, bits, unsigned),
            DpiC::Bit if rust => "(r & 1) != 0".to_string(),
            DpiC::Bit => "((r & 1) as u8)".to_string(),
            _ => return None,
        };
        format!("return {conv};")
    };
    Some(format!("{pre}let r = {callx}; let _ = r; {post}{ret}"))
}

/// The statements a C export entry point runs when a static `context` import is in progress
/// (it returns from the entry). Empty if the export has no static form.
pub(crate) fn export_c(d: &Design, j: usize, top: usize) -> String {
    let body = entry(d, j, top, false).unwrap_or_else(|| {
        "eprintln!(\"%Error: DPI export has no static form\"); std::process::abort();".to_string()
    });
    {
        format!(
            "let sp = DPI_SPTR.get();\n    if !sp.is_null() {{\n        // SAFETY: `DPI_SPTR` was set by the static import wrapper that is running; it does not\n        // touch the state while the callee runs.\n        let s = unsafe {{ &mut *sp.cast::<D{top}>() }};\n        {body}\n    }}\n    "
        )
    }
}

/// As [`export_c`] for a `DpiCx` method.
pub(crate) fn export_rust(d: &Design, j: usize, top: usize) -> String {
    let body = entry(d, j, top, true)
        .unwrap_or_else(|| "panic!(\"DPI export has no static form\");".to_string());
    {
        format!(
            "if !self.sp.is_null() {{\n            // SAFETY: set by the static import wrapper that is running.\n            let s = unsafe {{ &mut *self.sp.cast::<D{top}>() }};\n            {body}\n        }}\n        "
        )
    }
}
