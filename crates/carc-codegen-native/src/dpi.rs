// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI-C imports in the native generator.
//!
//! Every import the design calls becomes one wrapper `fn dpiw<i>(w, k, file, line, args..)` in the
//! generated crate. The call site (`body.rs`, `Op::DpiCall`) passes the CIR values (`&BitVec`,
//! `f64`, `&[u8]` for inputs, `&mut` of the same for outputs and inouts) and the wrapper converts
//! them to the callee's representation and back. Two callee kinds exist:
//!
//! * a **C** function: the wrapper calls the `extern "C"` declaration of the import (in the
//!   generated `mod dpi_c`) with the `svdpi.h` types of `V<prefix>__Dpi.h`;
//! * a **Rust** function: the wrapper calls `crate::dpi_user::<name>` with the Rust types of
//!   `docs/dpi.md`. No C ABI is involved.
//!
//! The value conversions are those of `carc-interp/src/dpi.rs` (`to_dpi_c`, `from_dpi`) and live
//! in `carcilator_dpi::native`.
//!
//! Verilator code read: `V3Task.cpp` `makeDpiImportWrapper` (the wrapper that declares the C
//! function, converts arguments, calls it and converts the result back; `context` imports set
//! `Verilated::dpiContext(scope, file, line)` before the call) and `V3EmitCSyms.cpp` `emitDpiHdr`
//! (the C prototypes); `V3AstNodes.cpp` `dpiArgType` (argument C types).

use crate::body::Own;
use crate::ty::{Res, Rt, rt, unsup};
use carc_ir::Idx as _;
use carc_ir::{ArgDir, Design, DpiC, DpiImport, Type, TypeId, TypeTable};
use std::fmt::Write as _;

/// The C class of an argument or result of type `ty` declared as `c` (`carc-interp`'s
/// `to_dpi_c` falling back to `to_dpi`).
pub(crate) fn class_of(t: &TypeTable, ty: TypeId, c: DpiC) -> DpiC {
    if c == DpiC::Open {
        return c;
    }
    if matches!(t.get(ty), Type::Bits { .. })
        && matches!(
            c,
            DpiC::Int { .. }
                | DpiC::Bit
                | DpiC::Logic
                | DpiC::BitVec
                | DpiC::LogicVec
                | DpiC::Chandle
        )
    {
        return c;
    }
    match t.get(ty) {
        // The elaborator lowers `shortreal` to the `real` CIR type; the declared class says float.
        Type::Real(_) if c == DpiC::ShortReal => DpiC::ShortReal,
        Type::Real(carc_ir::RealKind::ShortReal) => DpiC::ShortReal,
        Type::Real(_) => DpiC::Real,
        Type::String => DpiC::Str,
        Type::Chandle => DpiC::Chandle,
        Type::Enum { base, .. } => class_of(t, *base, DpiC::Other),
        Type::Bits { .. } => {
            let i = t.bits_info(ty).expect("bits type");
            match (i.four_state, i.width) {
                (false, 1) => DpiC::Bit,
                (true, 1) => DpiC::Logic,
                (false, 8 | 16 | 32 | 64) if i.signed => DpiC::Int {
                    bits: i.width as u8,
                    unsigned: false,
                },
                (false, _) => DpiC::BitVec,
                (true, _) => DpiC::LogicVec,
            }
        }
        _ => DpiC::Other,
    }
}

/// The C layout text of an argument that is an unpacked structure or a fixed-size unpacked array
/// (LRM H.7.8), `None` for every other argument.
pub(crate) fn aggr_spec(t: &TypeTable, ty: TypeId, c: DpiC) -> Option<Res<String>> {
    if c != DpiC::Other || !matches!(t.get(ty), Type::Struct { .. } | Type::Unpacked { .. }) {
        return None;
    }
    Some(
        t.dpi_cspec(ty)
            .or_else(|e| unsup(format!("DPI aggregate argument: {e}"))),
    )
}

pub(crate) fn int_ty(bits: u8, unsigned: bool) -> &'static str {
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

/// The C type of an argument in the `extern "C"` declaration (`dpiArgType`).
fn c_decl_ty(c: DpiC, dir: ArgDir) -> String {
    if c == DpiC::Open {
        // `const svOpenArrayHandle`, whatever the direction.
        return "*const std::ffi::c_void".into();
    }
    let input = matches!(dir, ArgDir::Input);
    let (base, vec_ptr) = match c {
        DpiC::Int { bits, unsigned } => (int_ty(bits, unsigned).to_string(), false),
        DpiC::Bit | DpiC::Logic => ("u8".into(), false),
        DpiC::BitVec => ("u32".into(), true),
        DpiC::LogicVec => ("carcilator_dpi::svLogicVecVal".into(), true),
        DpiC::Real => ("f64".into(), false),
        DpiC::ShortReal => ("f32".into(), false),
        DpiC::Str => ("*const std::ffi::c_char".into(), false),
        DpiC::Chandle => ("*mut std::ffi::c_void".into(), false),
        DpiC::Void | DpiC::Other | DpiC::Open => ("()".into(), false),
    };
    if vec_ptr {
        format!("*{} {base}", if input { "const" } else { "mut" })
    } else if input {
        base
    } else {
        format!("*mut {base}")
    }
}

/// Is the import's result void (a function returning `void`, or a task)?
/// A DPI `ref` argument is passed like `inout` (a pointer the callee may read and write).
pub(crate) fn norm_dir(d: ArgDir) -> ArgDir {
    if d == ArgDir::Ref { ArgDir::Inout } else { d }
}

fn void_ret(d: &Design, imp: &DpiImport) -> bool {
    matches!(d.types.get(imp.ret), Type::Void)
}

/// The `extern "C"` declarations of the given imports (one per C name).
pub(crate) fn c_decls(d: &Design, ids: &std::collections::BTreeSet<usize>) -> Res<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut s =
        String::from("pub(crate) mod dpi_c {\n    use super::*;\n    unsafe extern \"C\" {\n");
    for &i in ids {
        let imp = &d.imports[carc_ir::ImportId::new(i)];
        if !seen.insert(imp.name.as_str().to_string()) {
            continue;
        }
        let mut params = Vec::new();
        for (k, ty) in imp.args.iter().enumerate() {
            let dir = crate::dpi::norm_dir(imp.dirs.get(k).copied().unwrap_or(ArgDir::Input));
            let c = class_of(&d.types, *ty, imp.arg_c.get(k).copied().unwrap_or_default());
            if let Some(spec) = aggr_spec(&d.types, *ty, c) {
                spec?;
                // a pointer to the C struct / array, whatever the direction
                params.push(format!("a{k}: *mut std::ffi::c_void"));
                continue;
            }
            if matches!(c, DpiC::Other | DpiC::Void) {
                return unsup(format!(
                    "DPI import `{}` argument {k} of type {:?}",
                    imp.name.as_str(),
                    d.types.get(*ty)
                ));
            }
            params.push(format!("a{k}: {}", c_decl_ty(c, dir)));
        }
        let ret = if void_ret(d, imp) {
            String::new()
        } else {
            let c = class_of(&d.types, imp.ret, imp.ret_c);
            format!(" -> {}", c_decl_ty(c, ArgDir::Input))
        };
        let _ = writeln!(
            s,
            "        pub fn {}({}){ret};",
            imp.name.as_str(),
            params.join(", ")
        );
    }
    s.push_str("    }\n}\n\n");
    Ok(s)
}

/// Rust types of the user-module function (`docs/dpi.md`, "Type mapping").
fn rust_ty(c: DpiC) -> String {
    match c {
        DpiC::Int { bits, unsigned } => int_ty(bits, unsigned).into(),
        DpiC::Bit => "bool".into(),
        DpiC::Logic => "Bit".into(),
        DpiC::BitVec | DpiC::LogicVec => "BitVec".into(),
        DpiC::Real => "f64".into(),
        DpiC::ShortReal => "f32".into(),
        DpiC::Str => "str".into(),
        DpiC::Chandle => "carcilator_dpi::native::Chandle".into(),
        DpiC::Void | DpiC::Other | DpiC::Open => "()".into(),
    }
}

/// The wrapper of import `id`; `rust` selects a Rust callee (`crate::dpi_user::<name>`) over the
/// C one (`dpi_c::<name>`). With `hier` (the hierarchical emitter) the wrapper takes the calling
/// instance after the line number: a `context` import runs in that instance's DPI scope
/// (LRM 35.5.3), and an export called from the callee finds the instance from it.
pub(crate) fn wrapper(d: &Design, id: usize, rust: bool, hier: bool) -> Res<String> {
    let imp = &d.imports[carc_ir::ImportId::new(id)];
    let name = imp.name.as_str();
    if let Some(r) = carc_ir::foreign::reserved(name) {
        return foreign_wrapper(d, id, &r, hier);
    }
    let n = &d.types;
    let mut params = String::new();
    let mut pre = String::new();
    let mut call: Vec<String> = Vec::new();
    let mut post = String::new();
    let mut sig_doc = Vec::new();
    for (k, ty) in imp.args.iter().enumerate() {
        let dir = crate::dpi::norm_dir(imp.dirs.get(k).copied().unwrap_or(ArgDir::Input));
        let c = class_of(n, *ty, imp.arg_c.get(k).copied().unwrap_or_default());
        if aggr_spec(n, *ty, c).is_some() {
            // An unpacked structure or fixed-size array: the call site passes the value and its C
            // layout; the callee gets a pointer to a C-layout copy that is copied back for
            // `output`/`inout` (LRM H.7.8).
            if rust {
                return unsup("aggregate argument of a Rust DPI function");
            }
            let _ = write!(params, ", a{k}: &mut Value, s{k}: &str");
            let _ = write!(
                pre,
                "let mut o{k} = carcilator_dpi::native::CompBuf::new(s{k}, a{k}); "
            );
            call.push(format!("o{k}.ptr()"));
            if !matches!(dir, ArgDir::Input) {
                let _ = write!(post, "o{k}.write_back(a{k}); ");
            }
            continue;
        }
        if c == DpiC::Open {
            // An open array (LRM H.12): the call site passes the array as a `Value` and its
            // bounds; the callee gets a handle on a C-layout copy that is copied back for
            // `output`/`inout` (V3Task.cpp builds a `VerilatedDpiOpenVar` over the model's data).
            if rust {
                return unsup("open array argument of a Rust DPI function");
            }
            let _ = write!(
                params,
                ", a{k}: &mut Value, s{k}: carcilator_dpi::native::OpenSpec<'_>"
            );
            let _ = write!(
                pre,
                "let mut o{k} = carcilator_dpi::native::OpenBuf::new(&s{k}, a{k}); "
            );
            call.push(format!("o{k}.handle()"));
            if !matches!(dir, ArgDir::Input) {
                let _ = write!(post, "o{k}.write_back(a{k}); ");
            }
            continue;
        }
        let r = rt(n, *ty)?;
        let input = matches!(dir, ArgDir::Input);
        let inout = matches!(dir, ArgDir::Inout);
        let (w, four) = match r {
            Rt::Bits { w, four, .. } => (w, four),
            _ => (0, false),
        };
        // wrapper parameter (the CIR value)
        let pty = match (r, input) {
            (Rt::Bits { .. }, true) => "&BitVec",
            (Rt::Bits { .. }, false) => "&mut BitVec",
            (Rt::Real, true) => "f64",
            (Rt::Real, false) => "&mut f64",
            (Rt::Str, true) => "&[u8]",
            (Rt::Str, false) => "&mut Vec<u8>",
            (Rt::Void, _) => return unsup("void DPI argument"),
            (Rt::Dyn, _) => return unsup("DPI argument of a dynamic type"),
        };
        let _ = write!(params, ", a{k}: {pty}");
        // the value read from the CIR side: `src` (input / inout), the place to write `dst`
        let deref = if input { "" } else { "*" };
        let src = if matches!(r, Rt::Bits { .. }) && !input {
            format!("&*a{k}")
        } else {
            format!("{deref}a{k}")
        };
        let fit = |e: String| format!("ops::fit({e}, {w}, {four})");
        let from_c = |e: String| match r {
            Rt::Bits { .. } => fit(e),
            _ => e,
        };
        if rust {
            // ---- Rust callee ----------------------------------------------------------
            let rty = rust_ty(c);
            sig_doc.push(match (c, input) {
                (DpiC::Str, true) => "&str".to_string(),
                (_, true) if matches!(c, DpiC::BitVec | DpiC::LogicVec) => "&BitVec".to_string(),
                (_, true) => rty.clone(),
                (DpiC::Str, false) => "&mut String".to_string(),
                (_, false) => format!("&mut {rty}"),
            });
            if input {
                call.push(match c {
                    DpiC::Int { bits, unsigned } => format!(
                        "carcilator_dpi::native::to_int(a{k}, {unsigned}) as {}",
                        int_ty(bits, unsigned)
                    ),
                    DpiC::Bit => format!("carcilator_dpi::native::to_bit(a{k}) != 0"),
                    DpiC::Logic => format!(
                        "carcilator_dpi::native::u8_to_logic(carcilator_dpi::native::to_logic(a{k}))"
                    ),
                    DpiC::BitVec | DpiC::LogicVec => format!("a{k}"),
                    DpiC::Real => format!("a{k}"),
                    DpiC::ShortReal => format!("a{k} as f32"),
                    DpiC::Str => format!("&*String::from_utf8_lossy(a{k})"),
                    DpiC::Chandle => format!(
                        "carcilator_dpi::native::Chandle(carcilator_dpi::native::to_int(a{k}, true) as u64)"
                    ),
                    _ => return unsup(format!("DPI argument class {c:?}")),
                });
            } else {
                let init = |cur: String, zero: String| {
                    if inout { cur } else { zero }
                };
                let (decl, back) = match c {
                    DpiC::Int { bits, unsigned } => {
                        let t = int_ty(bits, unsigned);
                        (
                            format!(
                                "let mut c{k}: {t} = {};",
                                init(
                                    format!(
                                        "carcilator_dpi::native::to_int({src}, {unsigned}) as {t}"
                                    ),
                                    "0".into()
                                )
                            ),
                            format!(
                                "*a{k} = {};",
                                from_c(format!(
                                    "carcilator_dpi::native::from_int({w}, c{k} as i64)"
                                ))
                            ),
                        )
                    }
                    DpiC::Bit => (
                        format!(
                            "let mut c{k}: bool = {};",
                            init(
                                format!("carcilator_dpi::native::to_bit({src}) != 0"),
                                "false".into()
                            )
                        ),
                        format!(
                            "*a{k} = {};",
                            from_c(format!(
                                "carcilator_dpi::native::from_bit({w}, u8::from(c{k}))"
                            ))
                        ),
                    ),
                    DpiC::Logic => (
                        format!(
                            "let mut c{k}: Bit = {};",
                            init(
                                format!(
                                    "carcilator_dpi::native::u8_to_logic(carcilator_dpi::native::to_logic({src}))"
                                ),
                                "Bit::Zero".into()
                            )
                        ),
                        format!(
                            "*a{k} = {};",
                            from_c(format!(
                                "carcilator_dpi::native::from_logic({w}, carcilator_dpi::native::logic_to_u8(c{k}))"
                            ))
                        ),
                    ),
                    DpiC::BitVec | DpiC::LogicVec => (
                        format!(
                            "let mut c{k}: BitVec = {};",
                            init(
                                format!("ops::fit(({src}).clone(), {w}, {four})"),
                                format!("BitVec::zero({w})")
                            )
                        ),
                        format!("*a{k} = ops::fit(c{k}, {w}, {four});"),
                    ),
                    DpiC::Real => (
                        format!("let mut c{k}: f64 = {};", init(src.clone(), "0.0".into())),
                        format!("*a{k} = c{k};"),
                    ),
                    DpiC::ShortReal => (
                        format!(
                            "let mut c{k}: f32 = {};",
                            init(format!("{src} as f32"), "0.0".into())
                        ),
                        format!("*a{k} = f64::from(c{k});"),
                    ),
                    DpiC::Chandle => (
                        format!(
                            "let mut c{k}: carcilator_dpi::native::Chandle = {};",
                            init(
                                format!(
                                    "carcilator_dpi::native::Chandle(carcilator_dpi::native::to_int({src}, true) as u64)"
                                ),
                                "carcilator_dpi::native::Chandle(0)".into()
                            )
                        ),
                        format!(
                            "*a{k} = {};",
                            from_c(format!(
                                "carcilator_dpi::native::from_int({w}, c{k}.0 as i64)"
                            ))
                        ),
                    ),
                    DpiC::Str => (
                        format!(
                            "let mut c{k}: String = {};",
                            init(
                                format!("String::from_utf8_lossy(&{src}).into_owned()"),
                                "String::new()".into()
                            )
                        ),
                        format!("*a{k} = c{k}.into_bytes();"),
                    ),
                    _ => return unsup(format!("DPI output argument class {c:?}")),
                };
                pre.push_str(&decl);
                pre.push(' ');
                post.push_str(&back);
                post.push(' ');
                call.push(format!("&mut c{k}"));
            }
        } else {
            // ---- C callee -------------------------------------------------------------
            if input {
                match c {
                    DpiC::Int { bits, unsigned } => {
                        call.push(format!(
                            "carcilator_dpi::native::to_int(a{k}, {unsigned}) as {}",
                            int_ty(bits, unsigned)
                        ));
                    }
                    DpiC::Bit => call.push(format!("carcilator_dpi::native::to_bit(a{k})")),
                    DpiC::Logic => call.push(format!("carcilator_dpi::native::to_logic(a{k})")),
                    DpiC::BitVec => {
                        let _ = write!(pre, "let c{k} = carcilator_dpi::native::to_words(a{k}); ");
                        call.push(format!("c{k}.as_ptr()"));
                    }
                    DpiC::LogicVec => {
                        let _ = write!(pre, "let c{k} = carcilator_dpi::native::to_lwords(a{k}); ");
                        call.push(format!("c{k}.as_ptr()"));
                    }
                    DpiC::Real => call.push(format!("a{k}")),
                    DpiC::ShortReal => call.push(format!("a{k} as f32")),
                    DpiC::Str => {
                        let _ = write!(pre, "let c{k} = carcilator_dpi::native::to_cstring(a{k}); ");
                        call.push(format!("c{k}.as_ptr()"));
                    }
                    DpiC::Chandle => call.push(format!(
                        "carcilator_dpi::native::to_int(a{k}, true) as usize as *mut std::ffi::c_void"
                    )),
                    _ => return unsup(format!("DPI argument class {c:?}")),
                }
            } else {
                let init = |cur: String, zero: String| {
                    if inout { cur } else { zero }
                };
                match c {
                    DpiC::Int { bits, unsigned } => {
                        let t = int_ty(bits, unsigned);
                        let _ = write!(
                            pre,
                            "let mut c{k}: {t} = {}; ",
                            init(
                                format!("carcilator_dpi::native::to_int({src}, {unsigned}) as {t}"),
                                "0".into()
                            )
                        );
                        let _ = write!(
                            post,
                            "*a{k} = {}; ",
                            from_c(format!(
                                "carcilator_dpi::native::from_int({w}, c{k} as i64)"
                            ))
                        );
                        call.push(format!("&mut c{k}"));
                    }
                    DpiC::Bit | DpiC::Logic => {
                        let (to, from) = if c == DpiC::Bit {
                            ("to_bit", "from_bit")
                        } else {
                            ("to_logic", "from_logic")
                        };
                        let _ = write!(
                            pre,
                            "let mut c{k}: u8 = {}; ",
                            init(format!("carcilator_dpi::native::{to}({src})"), "0".into())
                        );
                        let _ = write!(
                            post,
                            "*a{k} = {}; ",
                            from_c(format!("carcilator_dpi::native::{from}({w}, c{k})"))
                        );
                        call.push(format!("&mut c{k}"));
                    }
                    DpiC::BitVec => {
                        let nw = w.div_ceil(32).max(1);
                        let _ = write!(
                            pre,
                            "let mut c{k}: Vec<u32> = {}; ",
                            init(
                                format!("carcilator_dpi::native::to_words({src})"),
                                format!("vec![0u32; {nw}]")
                            )
                        );
                        let _ = write!(
                            post,
                            "*a{k} = {}; ",
                            from_c(format!("carcilator_dpi::native::from_words({w}, &c{k})"))
                        );
                        call.push(format!("c{k}.as_mut_ptr()"));
                    }
                    DpiC::LogicVec => {
                        let nw = w.div_ceil(32).max(1);
                        let _ = write!(
                            pre,
                            "let mut c{k}: Vec<carcilator_dpi::svLogicVecVal> = {}; ",
                            init(
                                format!("carcilator_dpi::native::to_lwords({src})"),
                                format!("vec![carcilator_dpi::svLogicVecVal::default(); {nw}]")
                            )
                        );
                        let _ = write!(
                            post,
                            "*a{k} = {}; ",
                            from_c(format!("carcilator_dpi::native::from_lwords({w}, &c{k})"))
                        );
                        call.push(format!("c{k}.as_mut_ptr()"));
                    }
                    DpiC::Real => {
                        let _ = write!(
                            pre,
                            "let mut c{k}: f64 = {}; ",
                            init(src.clone(), "0.0".into())
                        );
                        let _ = write!(post, "*a{k} = c{k}; ");
                        call.push(format!("&mut c{k}"));
                    }
                    DpiC::ShortReal => {
                        let _ = write!(
                            pre,
                            "let mut c{k}: f32 = {}; ",
                            init(format!("{src} as f32"), "0.0".into())
                        );
                        let _ = write!(post, "*a{k} = f64::from(c{k}); ");
                        call.push(format!("&mut c{k}"));
                    }
                    DpiC::Chandle => {
                        let _ = write!(
                            pre,
                            "let mut c{k}: *mut std::ffi::c_void = {}; ",
                            init(
                                format!(
                                    "carcilator_dpi::native::to_int({src}, true) as usize as *mut std::ffi::c_void"
                                ),
                                "std::ptr::null_mut()".into()
                            )
                        );
                        let _ = write!(
                            post,
                            "*a{k} = {}; ",
                            from_c(format!(
                                "carcilator_dpi::native::from_int({w}, c{k} as usize as i64)"
                            ))
                        );
                        call.push(format!("&mut c{k}"));
                    }
                    DpiC::Str => {
                        let _ = write!(
                            pre,
                            "let s{k} = carcilator_dpi::native::to_cstring(&{src}); let mut c{k}: *const std::ffi::c_char = {}; ",
                            init(format!("s{k}.as_ptr()"), "std::ptr::null()".into())
                        );
                        let _ = write!(
                            post,
                            "*a{k} = unsafe {{ carcilator_dpi::native::from_cstr(c{k}) }}; "
                        );
                        call.push(format!("&mut c{k}"));
                    }
                    _ => return unsup(format!("DPI output argument class {c:?}")),
                }
            }
        }
    }

    // result
    let void = void_ret(d, imp);
    let rr = rt(n, imp.ret)?;
    let rc = class_of(n, imp.ret, imp.ret_c);
    let (retty, conv) = match (rr, void) {
        (_, true) | (Rt::Void, _) => ("()".to_string(), String::new()),
        (Rt::Dyn, _) => return unsup("DPI result of a dynamic type"),
        (Rt::Bits { w, four, .. }, _) => {
            let e = if rust {
                match rc {
                    DpiC::Int { .. } => format!("carcilator_dpi::native::from_int({w}, r as i64)"),
                    DpiC::Bit => format!("carcilator_dpi::native::from_bit({w}, u8::from(r))"),
                    DpiC::Logic => format!(
                        "carcilator_dpi::native::from_logic({w}, carcilator_dpi::native::logic_to_u8(r))"
                    ),
                    DpiC::Chandle => format!("carcilator_dpi::native::from_int({w}, r.0 as i64)"),
                    _ => return unsup(format!("DPI result class {rc:?}")),
                }
            } else {
                match rc {
                    DpiC::Int { .. } => format!("carcilator_dpi::native::from_int({w}, r as i64)"),
                    DpiC::Bit => format!("carcilator_dpi::native::from_bit({w}, r)"),
                    DpiC::Logic => format!("carcilator_dpi::native::from_logic({w}, r)"),
                    DpiC::Chandle => {
                        format!("carcilator_dpi::native::from_int({w}, r as usize as i64)")
                    }
                    _ => return unsup(format!("DPI result class {rc:?}")),
                }
            };
            ("BitVec".to_string(), format!("ops::fit({e}, {w}, {four})"))
        }
        (Rt::Real, _) => (
            "f64".to_string(),
            if matches!(rc, DpiC::ShortReal) {
                "f64::from(r)".into()
            } else {
                "r".into()
            },
        ),
        (Rt::Str, _) => (
            "Vec<u8>".to_string(),
            if rust {
                "r.into_bytes()".into()
            } else {
                "unsafe { carcilator_dpi::native::from_cstr(r) }".into()
            },
        ),
    };
    let path = if rust {
        format!("crate::dpi_user::{name}")
    } else {
        format!("dpi_c::{name}")
    };
    let mut cargs = call.clone();
    // A `$c` with Rust text (`--inline-rust`) gets the scoped handle (`carcilator_rt::inline`);
    // `$cpure` is an ordinary pure import without it.
    let handle = rust && imp.inline_rust && !imp.pure_fn;
    if rust && (imp.context || handle) {
        cargs.insert(0, "&mut cx".to_string());
    }
    let args = cargs.join(", ");
    let callexpr = if rust {
        format!("{path}({args})")
    } else {
        format!("unsafe {{ {path}({args}) }}")
    };
    // `context` imports: the scope and call site are published for the callee (V3Task.cpp
    // `makeDpiImportWrapper`: `Verilated::dpiContext(scope, file, line)` around the call), and the
    // model is reachable from the export entry points for the duration of the call.
    let inst_field = if hier { "inst, " } else { "" };
    let (ctx_pre, callexpr, ctx_post) = if rust {
        if handle {
            let scope = if hier {
                "inline_scope(inst)"
            } else {
                "inline_scope(0)"
            };
            (
                format!(
                    "// SAFETY: the table registered by `make` is this model's.\n    let mut cx = unsafe {{ carcilator_rt::inline::InlineCx::new(&mut *w, &mut *k, {scope}, file.to_str().unwrap_or(\"\"), line) }}; "
                ),
                callexpr,
                String::new(),
            )
        } else if imp.context {
            (
                format!(
                    "let mut cx = DpiCx {{ w: &raw mut *w, k: &raw mut *k, sp: std::ptr::null_mut(), {inst_field}_p: std::marker::PhantomData }}; "
                ),
                callexpr,
                String::new(),
            )
        } else {
            (String::new(), callexpr, String::new())
        }
    } else {
        // The callee may call an export: leave the model where `DPI_PTRS` finds it (see
        // `exports`); the wrapper does not touch `w`/`k` until the callee returns. In a
        // hierarchy the calling instance is also left for exports called outside a scope.
        let scope = if hier {
            "dpi_handle(inst)"
        } else {
            "DPI_SCOPE.get() as carcilator_dpi::svScope"
        };
        let callexpr = if imp.context {
            format!("carcilator_dpi::scope::with_dpi_context({scope}, file, line, || {callexpr})")
        } else {
            callexpr
        };
        let (cpre, cpost) = if hier {
            (
                "let saved_caller = DPI_CALLER.replace(inst); ",
                "DPI_CALLER.set(saved_caller); ",
            )
        } else {
            ("", "")
        };
        (
            format!("let saved_ptrs = DPI_PTRS.replace((&raw mut *w, &raw mut *k)); {cpre}"),
            callexpr,
            format!("DPI_PTRS.set(saved_ptrs); {cpost}"),
        )
    };
    let inst_param = if hier { ", inst: usize" } else { "" };
    let mut s = String::new();
    if rust {
        let ret = if void {
            String::new()
        } else {
            format!(" -> {}", rust_ty(rc))
        };
        let _ = writeln!(
            s,
            "/// DPI import `{name}`: calls `pub fn {name}({}){ret}` of the Rust DPI module.",
            sig_doc.join(", ")
        );
    } else {
        let _ = writeln!(s, "/// DPI import `{name}`: calls the C function `{name}`.");
    }
    let _ = write!(
        s,
        "fn dpiw{id}(w: &mut World, k: &mut Kernel<World>, file: &'static std::ffi::CStr, line: i32{inst_param}{params}) -> {retty} {{\n    {ctx_pre}{pre}\n"
    );
    if void {
        let _ = writeln!(s, "    {callexpr};");
    } else {
        let _ = writeln!(s, "    let r = {callexpr};");
    }
    let _ = writeln!(s, "    {ctx_post}{post}");
    if !void {
        let _ = writeln!(s, "    {conv}");
    }
    s.push_str("}\n\n");
    Ok(s)
}

/// The wrapper of a reserved import of a foreign module (`docs/design/foreign.md`, `carc-front` `foreign.rs`): the creating call
/// builds the Rust value (`carcilator_rt::foreign::create`), the evaluating call runs it (`eval`). The parameter and port names are the
/// formal names of the generated imports (`p__<name>`, `i__<name>`, `o__<name>`).
fn foreign_wrapper(
    d: &Design,
    id: usize,
    r: &carc_ir::foreign::Reserved,
    hier: bool,
) -> Res<String> {
    use carc_ir::foreign::Reserved;
    let imp = &d.imports[carc_ir::ImportId::new(id)];
    let n = &d.types;
    let inst_param = if hier { ", inst: usize" } else { "" };
    let fr = "carcilator_rt::foreign";
    let formal = |k: usize| imp.arg_names.get(k).map(|s| s.as_str().to_string());
    let mut params = String::new();
    for (k, ty) in imp.args.iter().enumerate() {
        let dir = norm_dir(imp.dirs.get(k).copied().unwrap_or(ArgDir::Input));
        let pty = match (rt(n, *ty)?, dir) {
            (Rt::Bits { .. }, ArgDir::Input) => "&BitVec",
            (Rt::Bits { .. }, _) => "&mut BitVec",
            (Rt::Str, ArgDir::Input) => "&[u8]",
            _ => return unsup("foreign module port or parameter of this type"),
        };
        let _ = write!(params, ", a{k}: {pty}");
    }
    let names = |prefix: &str, imp: &carc_ir::DpiImport| -> Vec<String> {
        imp.arg_names
            .iter()
            .filter_map(|s| s.as_str().strip_prefix(prefix).map(|x| format!("{x:?}")))
            .collect()
    };
    let mut s = String::new();
    match r {
        Reserved::New(path) => {
            // the port names: the formal names of the evaluating import of the same type
            let eval_imp = d
                .imports
                .iter()
                .find(|i| matches!(carc_ir::foreign::reserved(i.name.as_str()), Some(Reserved::Eval(p, _)) if &p == path));
            let (ins, outs) = match eval_imp {
                Some(e) => (names("i__", e), names("o__", e)),
                None => (Vec::new(), Vec::new()),
            };
            let mut ps = Vec::new();
            for k in 1..imp.args.len() {
                let pname = formal(k)
                    .and_then(|f| f.strip_prefix("p__").map(str::to_string))
                    .unwrap_or_else(|| format!("p{k}"));
                let v = match rt(n, imp.args[k])? {
                    Rt::Str => {
                        format!("{fr}::Param::Str(String::from_utf8_lossy(a{k}).into_owned())")
                    }
                    _ => format!("{fr}::Param::Int({fr}::int_of(a{k}))"),
                };
                ps.push(format!("({pname:?}, {v})"));
            }
            let _ = write!(
                s,
                "/// Foreign module `{path}`: build an instance.\nfn dpiw{id}(w: &mut World, k: &mut Kernel<World>, file: &'static std::ffi::CStr, line: i32{inst_param}{params}) -> BitVec {{\n    let _ = (&w, file, line);\n    let params = [{}];\n    let h = {fr}::create::<{path}>(&mut k.ctx, &String::from_utf8_lossy(a0), &params, &[{}], &[{}]);\n    {fr}::int_bits(h)\n}}\n\n",
                ps.join(", "),
                ins.join(", "),
                outs.join(", ")
            );
        }
        Reserved::Eval(path, clocked) => {
            let mut ins = Vec::new();
            let mut outs = Vec::new();
            for k in 2..imp.args.len() {
                let dir = norm_dir(imp.dirs.get(k).copied().unwrap_or(ArgDir::Input));
                if dir == ArgDir::Input {
                    ins.push(format!("a{k}"));
                } else {
                    outs.push(format!("&mut *a{k}"));
                }
            }
            let _ = write!(
                s,
                "/// Foreign module `{path}`: one evaluation.\nfn dpiw{id}(w: &mut World, k: &mut Kernel<World>, file: &'static std::ffi::CStr, line: i32{inst_param}{params}) -> BitVec {{\n    const _: () = assert!(<{path} as {fr}::Foreign>::CLOCKED == {clocked}, \"the Rust type's CLOCKED does not match the module's carc_clock attribute\");\n    let _ = (&w, file, line);\n    let ctl = {fr}::eval::<{path}>(&mut k.ctx, {fr}::int_of(a0) as i32, {fr}::int_of(a1) != 0, &[{}], &mut [{}]);\n    {fr}::int_bits(ctl as i32)\n}}\n\n",
                ins.join(", "),
                outs.join(", ")
            );
        }
    }
    Ok(s)
}

// ---------------------------------------------------------------------------------------------
// Exports
// ---------------------------------------------------------------------------------------------

/// Does export `e` live in the top definition (the only scope the native generator has)?
fn export_in_top(d: &Design, e: &carc_ir::DpiExport) -> bool {
    let top = d.insts[d.tops[0]].def;
    e.pkg.is_none() && e.def.is_none_or(|x| x == top)
}

/// The generated code for the design's DPI exports. Each export `j` gets a core function
/// `dpix<j>(w, k, args..)` taking CIR values, which calls the SV function the way a call in SV
/// does; on top of it either
///
/// * (`rust == false`) a `#[no_mangle] extern "C"` function of the export's C name with the
///   `svdpi.h` types, which finds the model through the pointers an import wrapper left in
///   `DPI_PTRS` (V3Task.cpp `makeDpiExportWrapper` plus `Verilated::dpiScope` is how Verilator
///   finds the scope; with one scope the model pointer is all that is needed), or
/// * (`rust == true`) a method of `DpiCx` with the Rust types of `docs/dpi.md`.
///
/// Returns the text and requests the SV functions from `cx`. Exports in a package or in another
/// definition are not supported yet (the caller falls back).
pub(crate) fn exports(
    d: &Design,
    cx: &mut crate::body::Cx,
    rust: bool,
    st_exports: &std::collections::BTreeSet<usize>,
) -> Res<String> {
    let n = &d.types;
    let mut out = String::new();
    let mut methods = String::new();
    let top_def = d.insts[d.tops[0]].def.index();
    // Instances every export can run in (a hierarchy): the exports of one C name share one
    // entry point that picks the instance, hence the export, from the scope.
    let insts_of = |e: &carc_ir::DpiExport| -> Vec<usize> {
        if e.pkg.is_some() {
            return vec![d.tops[0].index()];
        }
        d.insts
            .iter_enumerated()
            .filter(|(_, i)| Some(i.def) == e.def)
            .map(|(i, _)| i.index())
            .collect()
    };
    let mut seen_names: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for (j, e) in d.exports.iter().enumerate() {
        // Entry for calls from a `context` import running in static code (`dpi_stat.rs`).
        let static_entry = if !st_exports.contains(&j) {
            String::new()
        } else if rust {
            crate::dpi_stat::export_rust(d, j, top_def)
        } else {
            crate::dpi_stat::export_c(d, j, top_def)
        };
        let hier = cx.hier.is_some();
        // The instances the export can run in (one `(instance, owner)` each) and, in a
        // hierarchy, the key every one of them generates its function under. A single-instance
        // design has the top only; a package function has no instance of its own.
        let mut tgts: Vec<(usize, Own)> = Vec::new();
        let (func, fb) = if hier {
            let owner = match (e.pkg, e.def) {
                (Some(p), _) => Own::Pkg(p.index()),
                (None, Some(_)) => Own::Def,
                _ => return unsup("DPI export without a home"),
            };
            match owner {
                Own::Pkg(_) => tgts.push((d.tops[0].index(), owner)),
                _ => {
                    for (iid, inst) in d.insts.iter_enumerated() {
                        if Some(inst.def) == e.def {
                            tgts.push((iid.index(), Own::Def));
                        }
                    }
                }
            }
            let Some(&(i0, _)) = tgts.first() else {
                return unsup(format!(
                    "DPI export `{}` of a definition that is never instantiated",
                    e.c_name.as_str()
                ));
            };
            let (funcs, bodies) = match owner {
                Own::Pkg(p) => {
                    let pk = &d.packages[carc_ir::PkgId::new(p)];
                    (&pk.funcs, &pk.bodies)
                }
                _ => {
                    let df = &d.defs[d.insts[carc_ir::InstId::new(i0)].def];
                    (&df.funcs, &df.bodies)
                }
            };
            let func = &funcs[e.func];
            (func, &bodies[func.body])
        } else {
            if !export_in_top(d, e) {
                return unsup(format!(
                    "DPI export `{}` outside the top definition",
                    e.c_name.as_str()
                ));
            }
            tgts.push((d.tops[0].index(), Own::Def));
            let def = cx.def();
            let func = &def.funcs[e.func];
            (func, &def.bodies[func.body])
        };
        let fi = e.func.index();
        let st = func.lifetime == carc_ir::Lifetime::Static;
        // Identifier infix of each target (`f<tag>`, `L<tag>`, `st<tag>`).
        let mut tags: Vec<(usize, String)> = Vec::new();
        for &(inst, own) in &tgts {
            let key = if hier {
                crate::body::fkey(inst, own, fi)
            } else {
                fi
            };
            if hier && cx.func_async(key) {
                return unsup(format!("DPI export `{}` that suspends", e.c_name.as_str()));
            }
            if cx.seen.insert(key) {
                cx.need.push(key);
            }
            if st {
                cx.statics.insert(key);
            }
            tags.push((
                inst,
                if hier {
                    crate::body::key_tag(key)
                } else {
                    fi.to_string()
                },
            ));
        }
        let fi_s = tags[0].1.clone();
        let name = e.c_name.as_str();
        let void = matches!(n.get(func.ret), Type::Void);
        // core
        let mut cparams = String::new();
        let mut pre = String::new();
        let mut post = String::new();
        let mut cargs = Vec::new();
        // adapters
        let mut c_params = Vec::new();
        let mut c_pre = String::new();
        let mut c_call = Vec::new();
        let mut c_post = String::new();
        let mut r_params = Vec::new();
        let mut r_pre = String::new();
        let mut r_call = Vec::new();
        let mut r_post = String::new();
        for (k, &p) in fb.params.iter().enumerate() {
            let local = &fb.locals[p];
            let ty = local.ty;
            let dir = e
                .dirs
                .get(k)
                .copied()
                .or(local.dir)
                .unwrap_or(ArgDir::Input);
            let input = matches!(dir, ArgDir::Input);
            let inout = matches!(dir, ArgDir::Inout);
            let r = rt(n, ty)?;
            let c = class_of(n, ty, e.arg_c.get(k).copied().unwrap_or_default());
            let (w, four) = match r {
                Rt::Bits { w, four, .. } => (w, four),
                _ => (0, false),
            };
            let li = p.index();
            let cty = match (r, input) {
                (Rt::Bits { .. }, true) => "BitVec",
                (Rt::Bits { .. }, false) => "&mut BitVec",
                (Rt::Real, true) => "f64",
                (Rt::Real, false) => "&mut f64",
                (Rt::Str, true) => "Vec<u8>",
                (Rt::Str, false) => "&mut Vec<u8>",
                _ => return unsup(format!("DPI export `{name}` argument {k} of type {c:?}")),
            };
            let _ = write!(cparams, ", a{k}: {cty}");
            if input || inout {
                let v = if input {
                    format!("a{k}")
                } else {
                    format!("(*a{k}).clone()")
                };
                let e2 = match r {
                    Rt::Bits { .. } => format!("ops::fit({v}, {w}, {four})"),
                    _ => v,
                };
                let _ = write!(pre, "clc.l{li} = {e2}; ");
            }
            if !input {
                let _ = write!(post, "*a{k} = clc.l{li}.clone(); ");
            }
            cargs.push(format!("a{k}"));
            // ---- C adapter: C value -> CIR value and back
            let ctyp = c_decl_ty(c, dir);
            if matches!(c, DpiC::Other | DpiC::Void) {
                return unsup(format!("DPI export `{name}` argument {k} of class {c:?}"));
            }
            c_params.push(format!("a{k}: {ctyp}"));
            let nw = w.div_ceil(32).max(1);
            let nt = "carcilator_dpi::native";
            // CIR value from the C one (input and inout)
            let cin = match c {
                DpiC::Int { bits, unsigned } if input => {
                    let _ = unsigned;
                    let _ = bits;
                    format!("{nt}::from_int({w}, a{k} as i64)")
                }
                DpiC::Int { .. } => format!("{nt}::from_int({w}, unsafe {{ *a{k} }} as i64)"),
                DpiC::Bit if input => format!("{nt}::from_bit({w}, a{k})"),
                DpiC::Bit => format!("{nt}::from_bit({w}, unsafe {{ *a{k} }})"),
                DpiC::Logic if input => format!("{nt}::from_logic({w}, a{k})"),
                DpiC::Logic => format!("{nt}::from_logic({w}, unsafe {{ *a{k} }})"),
                DpiC::BitVec => format!(
                    "{nt}::from_words({w}, unsafe {{ std::slice::from_raw_parts(a{k}, {nw}) }})"
                ),
                DpiC::LogicVec => format!(
                    "{nt}::from_lwords({w}, unsafe {{ std::slice::from_raw_parts(a{k}, {nw}) }})"
                ),
                DpiC::Chandle if input => format!("{nt}::from_int({w}, a{k} as usize as i64)"),
                DpiC::Chandle => {
                    format!("{nt}::from_int({w}, unsafe {{ *a{k} }} as usize as i64)")
                }
                DpiC::Real if input => format!("a{k}"),
                DpiC::Real => format!("unsafe {{ *a{k} }}"),
                DpiC::ShortReal if input => format!("f64::from(a{k})"),
                DpiC::ShortReal => format!("f64::from(unsafe {{ *a{k} }})"),
                DpiC::Str if input => format!("unsafe {{ {nt}::from_cstr(a{k}) }}"),
                DpiC::Str => format!("unsafe {{ {nt}::from_cstr(*a{k}) }}"),
                _ => unreachable!(),
            };
            let cin = match r {
                Rt::Bits { .. } => format!("ops::fit({cin}, {w}, {four})"),
                _ => cin,
            };
            if input {
                c_call.push(cin);
            } else {
                let _ = write!(
                    c_pre,
                    "let mut t{k} = {}; ",
                    if inout {
                        cin
                    } else if matches!(r, Rt::Bits { .. }) {
                        format!("BitVec::zero({w})")
                    } else if matches!(r, Rt::Str) {
                        "Vec::<u8>::new()".into()
                    } else {
                        "0.0".into()
                    }
                );
                c_call.push(format!("&mut t{k}"));
                let back = match c {
                    DpiC::Int { bits, unsigned } => format!(
                        "unsafe {{ *a{k} = {nt}::to_int(&t{k}, {unsigned}) as {} }};",
                        int_ty(bits, unsigned)
                    ),
                    DpiC::Bit => format!("unsafe {{ *a{k} = {nt}::to_bit(&t{k}) }};"),
                    DpiC::Logic => format!("unsafe {{ *a{k} = {nt}::to_logic(&t{k}) }};"),
                    DpiC::BitVec => format!(
                        "{{ let ws = {nt}::to_words(&t{k}); unsafe {{ std::ptr::copy_nonoverlapping(ws.as_ptr(), a{k}, ws.len().min({nw})) }}; }}"
                    ),
                    DpiC::LogicVec => format!(
                        "{{ let ws = {nt}::to_lwords(&t{k}); unsafe {{ std::ptr::copy_nonoverlapping(ws.as_ptr(), a{k}, ws.len().min({nw})) }}; }}"
                    ),
                    DpiC::Chandle => format!(
                        "unsafe {{ *a{k} = {nt}::to_int(&t{k}, false) as usize as *mut std::ffi::c_void }};"
                    ),
                    DpiC::Real => format!("unsafe {{ *a{k} = t{k} }};"),
                    DpiC::ShortReal => format!("unsafe {{ *a{k} = t{k} as f32 }};"),
                    DpiC::Str => format!(
                        "unsafe {{ *a{k} = {nt}::stash_cstr({}, &t{k}) }};",
                        (j << 16) | k
                    ),
                    _ => unreachable!(),
                };
                let _ = write!(c_post, "{back} ");
            }
            // ---- Rust adapter (a DpiCx method)
            let rty = rust_ty(c);
            let rin = match c {
                DpiC::Int { .. } => format!("{nt}::from_int({w}, X as i64)"),
                DpiC::Bit => format!("{nt}::from_bit({w}, u8::from(X))"),
                DpiC::Logic => format!("{nt}::from_logic({w}, {nt}::logic_to_u8(X))"),
                DpiC::BitVec | DpiC::LogicVec => "(X).clone()".to_string(),
                DpiC::Chandle => format!("{nt}::from_int({w}, (X).0 as i64)"),
                DpiC::Real => "X".to_string(),
                DpiC::ShortReal => "f64::from(X)".to_string(),
                DpiC::Str => "(X).as_bytes().to_vec()".to_string(),
                _ => unreachable!(),
            };
            let rin = |x: &str| {
                let e = rin.replace('X', x);
                match r {
                    Rt::Bits { .. } => format!("ops::fit({e}, {w}, {four})"),
                    _ => e,
                }
            };
            if input {
                r_params.push(format!(
                    "a{k}: {}",
                    if matches!(c, DpiC::BitVec | DpiC::LogicVec) {
                        "&BitVec".to_string()
                    } else {
                        rty.clone()
                    }
                ));
                r_call.push(rin(&format!("a{k}")));
            } else {
                r_params.push(if c == DpiC::Str {
                    format!("a{k}: &mut String")
                } else {
                    format!("a{k}: &mut {rty}")
                });
                let init = if inout {
                    rin(&format!("(*a{k})"))
                } else if matches!(r, Rt::Bits { .. }) {
                    format!("BitVec::zero({w})")
                } else if matches!(r, Rt::Str) {
                    "Vec::<u8>::new()".into()
                } else {
                    "0.0".into()
                };
                let _ = write!(r_pre, "let mut t{k} = {init}; ");
                r_call.push(format!("&mut t{k}"));
                let back = match c {
                    DpiC::Int { bits, unsigned } => format!(
                        "*a{k} = {nt}::to_int(&t{k}, {unsigned}) as {};",
                        int_ty(bits, unsigned)
                    ),
                    DpiC::Bit => format!("*a{k} = {nt}::to_bit(&t{k}) != 0;"),
                    DpiC::Logic => format!("*a{k} = {nt}::u8_to_logic({nt}::to_logic(&t{k}));"),
                    DpiC::BitVec | DpiC::LogicVec => format!("*a{k} = t{k};"),
                    DpiC::Chandle => {
                        format!("*a{k} = {nt}::Chandle({nt}::to_int(&t{k}, false) as u64);")
                    }
                    DpiC::Real => format!("*a{k} = t{k};"),
                    DpiC::ShortReal => format!("*a{k} = t{k} as f32;"),
                    DpiC::Str => format!("*a{k} = String::from_utf8_lossy(&t{k}).into_owned();"),
                    _ => unreachable!(),
                };
                let _ = write!(r_post, "{back} ");
            }
        }
        // result
        let rr = rt(n, func.ret)?;
        let (core_ret, rc) = match (rr, void) {
            (_, true) | (Rt::Void, _) => ("()".to_string(), DpiC::Void),
            (Rt::Bits { .. }, _) => ("BitVec".to_string(), class_of(n, func.ret, e.ret_c)),
            (Rt::Real, _) => ("f64".to_string(), class_of(n, func.ret, e.ret_c)),
            (Rt::Str, _) => return unsup(format!("DPI export `{name}` returning a string")),
            (Rt::Dyn, _) => return unsup(format!("DPI export `{name}` returning a dynamic type")),
        };
        // core text: one arm per target instance in a hierarchy
        let mut arms = String::new();
        for (inst, tg) in &tags {
            let get = if st {
                format!("let mut clc = std::mem::replace(&mut w.st{tg}, L{tg}::new()); ")
            } else {
                format!("let mut clc = L{tg}::new(); ")
            };
            let put = if st {
                format!("w.st{tg} = clc; ")
            } else {
                String::new()
            };
            let arm =
                format!("{get}{pre}\n    let r = f{tg}(w, k, &mut clc);\n    {post}{put}\n    r");
            if hier {
                let _ = writeln!(arms, "        {inst} => {{ {arm} }}");
            } else {
                arms = arm;
            }
        }
        let _ = fi_s;
        let (inst_param, body) = if hier {
            (
                ", inst: usize",
                format!(
                    "    match inst {{\n{arms}        _ => unreachable!(\"DPI export of an unknown instance\"),\n    }}"
                ),
            )
        } else {
            ("", format!("    {arms}"))
        };
        let _ = write!(
            out,
            "/// DPI export `{name}`: calls the SV function.\nfn dpix{j}(w: &mut World, k: &mut Kernel<World>{inst_param}{cparams}) -> {core_ret} {{\n{body}\n}}\n\n"
        );
        let nt = "carcilator_dpi::native";
        let (rw, rfour) = match rr {
            Rt::Bits { w, four, .. } => (w, four),
            _ => (0, false),
        };
        let _ = (rw, rfour);
        // In a hierarchy the instance the export runs in: the nearest enclosing instance of the
        // defining module of the scope the callee is in (`carc-interp` `call_export`).
        // The entry point's body is the call of the one export that owns the instance.
        let group: Vec<(usize, Vec<usize>)> = d
            .exports
            .iter()
            .enumerate()
            .filter(|(_, x)| x.c_name == e.c_name)
            .map(|(jj, x)| (jj, insts_of(x)))
            .collect();
        let all: Vec<String> = group
            .iter()
            .flat_map(|(_, v)| v.iter().map(usize::to_string))
            .collect();
        let call_core = |args: &[String], at: &str| -> String {
            let argl = |inst: &str| {
                let mut v = vec!["w".to_string(), "k".to_string()];
                if hier {
                    v.push(inst.to_string());
                }
                v.extend(args.iter().cloned());
                v.join(", ")
            };
            if !hier {
                return format!("dpix{j}({})", argl(""));
            }
            let sel = format!(
                "dpi_export_inst({at}, {name:?}, &[{}], {})",
                all.join(", "),
                group.len() > 1
            );
            if group.len() == 1 {
                return format!("dpix{j}({})", argl(&sel));
            }
            let mut t = format!("{{ let inst = {sel}; ");
            for (g, (jj, v)) in group.iter().enumerate() {
                let c = v
                    .iter()
                    .map(|i| format!("inst == {i}"))
                    .collect::<Vec<_>>()
                    .join(" || ");
                let kw = if g == 0 { "if" } else { " else if" };
                let _ = write!(t, "{kw} {c} {{ dpix{jj}({}) }}", argl("inst"));
            }
            t.push_str(" else { unreachable!() } }");
            t
        };
        // The later exports of a C name only add a core function.
        let first = seen_names.insert(e.c_name.as_str());
        if !first {
            continue;
        }
        if !rust {
            let (cret, cconv) = match rc {
                DpiC::Void => (String::new(), String::new()),
                DpiC::Int { bits, unsigned } => (
                    format!(" -> {}", int_ty(bits, unsigned)),
                    format!("{nt}::to_int(&r, {unsigned}) as {}", int_ty(bits, unsigned)),
                ),
                DpiC::Bit => (" -> u8".into(), format!("{nt}::to_bit(&r)")),
                DpiC::Logic => (" -> u8".into(), format!("{nt}::to_logic(&r)")),
                DpiC::Real => (" -> f64".into(), "r".into()),
                DpiC::ShortReal => (" -> f32".into(), "r as f32".into()),
                _ => return unsup(format!("DPI export `{name}` result class {rc:?}")),
            };
            let _ = write!(
                out,
                "#[unsafe(no_mangle)]\npub extern \"C\" fn {name}({}){cret} {{\n    {static_entry}let (mut pw, mut pk) = DPI_PTRS.get();\n    if pw.is_null() && let Some(a) = carcilator_rt::native::vpi::access() {{\n        // A C++ test `main` calling the export between `eval`s (`carcilator_vpi::shim`); like\n        // Verilator it must have selected a scope (`svSetScope`) first.\n        if carcilator_dpi::scope::current_scope().is_null() {{\n            println!(\"%Error: unknown:0: Testbench C called '{name}' but scope wasn't set, perhaps due to dpi import call without 'context', or missing svSetScope (IEEE 1800-2023 35.5.3)\\nAborting...\");\n            std::process::exit(1);\n        }}\n        (pw, pk) = (a.w.cast(), a.k.cast());\n    }}\n    if pw.is_null() {{\n        eprintln!(\"%Error: DPI export `{name}` called outside a DPI import\");\n        std::process::abort();\n    }}\n    // SAFETY: `DPI_PTRS` is set by the import wrapper that is running; it does not touch the\n    // model while the callee runs, so this is the only live reference.\n    let (w, k) = unsafe {{ (&mut *pw, &mut *pk) }};\n    {c_pre}let r = {};\n    {c_post}{}\n}}\n\n",
                c_params.join(", "),
                call_core(&c_call, "dpi_scope_inst()"),
                if void { String::new() } else { cconv }
            );
        } else {
            let (rret, rconv) = match rc {
                DpiC::Void => (String::new(), String::new()),
                DpiC::Int { bits, unsigned } => (
                    format!(" -> {}", int_ty(bits, unsigned)),
                    format!("{nt}::to_int(&r, {unsigned}) as {}", int_ty(bits, unsigned)),
                ),
                DpiC::Bit => (" -> bool".into(), format!("{nt}::to_bit(&r) != 0")),
                DpiC::Logic => (
                    " -> Bit".into(),
                    format!("{nt}::u8_to_logic({nt}::to_logic(&r))"),
                ),
                DpiC::Real => (" -> f64".into(), "r".into()),
                DpiC::ShortReal => (" -> f32".into(), "r as f32".into()),
                _ => return unsup(format!("DPI export `{name}` result class {rc:?}")),
            };
            let _ = write!(
                methods,
                "    /// Call the SV function exported as `{name}`.\n    pub fn {name}(&mut self{}{}){rret} {{\n        {static_entry}// SAFETY: `w` and `k` are the model the running import wrapper left to this call.\n        let (w, k) = unsafe {{ (&mut *self.w, &mut *self.k) }};\n        {r_pre}let r = {};\n        {r_post}{}\n    }}\n\n",
                if r_params.is_empty() { "" } else { ", " },
                r_params.join(", "),
                call_core(&r_call, "self.inst"),
                if void { String::new() } else { rconv }
            );
        }
    }
    if rust {
        let _ = write!(out, "impl DpiCx<'_> {{\n{methods}}}\n\n");
    }
    Ok(out)
}

/// Text shared by the wrappers and exports: how the model is found from a callee.
pub(crate) fn prelude(rust: bool, scope: &str) -> String {
    if rust {
        format!(
            "const DPI_SCOPE_NAME: &str = {scope:?};\n\n/// What a `context` DPI import can do: the model at the call site. Methods call the\n/// design's DPI exports.\npub struct DpiCx<'a> {{\n    pub(crate) w: *mut World,\n    pub(crate) k: *mut Kernel<World>,\n    /// The top state when called from static code (then `w` and `k` are null).\n    pub(crate) sp: *mut u8,\n    pub(crate) _p: std::marker::PhantomData<&'a mut World>,\n}}\n\nimpl DpiCx<'_> {{\n    /// Hierarchical name of the calling scope.\n    pub fn scope(&self) -> &'static str {{\n        DPI_SCOPE_NAME\n    }}\n}}\n\n"
        )
    } else {
        "thread_local! {\n    /// The model an import wrapper is running for (`exports`).\n    static DPI_PTRS: std::cell::Cell<(*mut World, *mut Kernel<World>)> = const { std::cell::Cell::new((std::ptr::null_mut(), std::ptr::null_mut())) };\n    /// The registered DPI scope of the top instance (`svScope`).\n    static DPI_SCOPE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };\n}\n\n".to_string()
    }
}

/// The scope tables and helpers of a hierarchical model (`hier.rs`): every instance is a DPI
/// scope (`carc-interp` `dpi_scopes`), registered by `dpi_register` when the model is made. A
/// `context` import runs in the scope of the instance containing its call; an export called from C
/// runs in the nearest enclosing instance of its defining module, starting from the scope the
/// callee selected (`svSetScope`, else the one the import set).
pub(crate) fn prelude_hier(d: &Design, rust: bool) -> String {
    let n = d.insts.len();
    let mut names = String::new();
    let mut paths = String::new();
    let mut units = String::new();
    let mut parents = String::new();
    for (iid, inst) in d.insts.iter_enumerated() {
        let mut parts = Vec::new();
        let mut c = Some(iid);
        while let Some(x) = c {
            parts.push(d.insts[x].name.as_str().to_string());
            c = d.insts[x].parent;
        }
        parts.reverse();
        let path = parts.join(".");
        let name = if d.insts[d.tops[0]].name.as_str().contains('.') {
            path.clone()
        } else {
            format!("top.{path}")
        };
        let _ = write!(names, "{name:?}, ");
        let _ = write!(paths, "{path:?}, ");
        let _ = write!(units, "{}, ", d.defs[inst.def].time_unit.0);
        match inst.parent {
            Some(p) => {
                let _ = write!(parents, "{}, ", p.index());
            }
            None => parents.push_str("usize::MAX, "),
        }
    }
    let mut s = format!(
        "const DPI_NAMES: [&str; {n}] = [{names}];\nconst DPI_PATHS: [&str; {n}] = [{paths}];\nconst DPI_UNITS: [i8; {n}] = [{units}];\nconst DPI_PARENT: [usize; {n}] = [{parents}];\n\n"
    );
    s.push_str(
        r#"/// The instance `export` runs in when the callee is in instance `at`: the nearest enclosing
/// instance among `cands`, else the only one when the name is exported once.
fn dpi_export_inst(at: usize, name: &str, cands: &[usize], dup: bool) -> usize {
    let mut up = at;
    while up != usize::MAX {
        if cands.contains(&up) {
            return up;
        }
        up = DPI_PARENT[up];
    }
    if cands.len() == 1 && !dup {
        return cands[0];
    }
    let scope = DPI_PATHS.get(at).copied().unwrap_or("");
    dpi_fatal(&format!("%Error: unknown:0: Testbench C called '{name}' but this DPI export function exists only in other scopes, not scope '{scope}'\nAborting..."))
}

"#,
    );
    if rust {
        s.push_str("fn dpi_fatal(msg: &str) -> ! {\n    eprintln!(\"{msg}\");\n    std::process::exit(1);\n}\n\n");
        s.push_str(
            "/// What a `context` DPI import can do: the model at the call site. Methods call the\n/// design's DPI exports.\npub struct DpiCx<'a> {\n    pub(crate) w: *mut World,\n    pub(crate) k: *mut Kernel<World>,\n    /// The top state when called from static code (then `w` and `k` are null).\n    pub(crate) sp: *mut u8,\n    /// The instance the import was called in.\n    pub(crate) inst: usize,\n    pub(crate) _p: std::marker::PhantomData<&'a mut World>,\n}\n\nimpl DpiCx<'_> {\n    /// Hierarchical name of the calling scope.\n    pub fn scope(&self) -> &'static str {\n        DPI_NAMES[self.inst]\n    }\n}\n\n",
        );
    } else {
        s.push_str(
            r#"thread_local! {
    /// The model an import wrapper is running for (`exports`).
    static DPI_PTRS: std::cell::Cell<(*mut World, *mut Kernel<World>)> = const { std::cell::Cell::new((std::ptr::null_mut(), std::ptr::null_mut())) };
    /// The registered DPI scope (`svScope`) of every instance.
    static DPI_HANDLES: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The instance the running import was called in.
    static DPI_CALLER: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// A fatal error raised from C: the output so far is flushed, the run ends with status 1.
fn dpi_fatal(msg: &str) -> ! {
    let (_, pk) = DPI_PTRS.get();
    if !pk.is_null() {
        // SAFETY: set by the running import wrapper, which does not touch the model meanwhile.
        unsafe { (*pk).ctx.flush() };
    }
    eprintln!("{msg}");
    std::process::exit(1);
}

fn dpi_register() {
    DPI_HANDLES.with(|h| {
        let mut h = h.borrow_mut();
        if h.is_empty() {
            for i in 0..DPI_NAMES.len() {
                h.push(carcilator_dpi::scope::register_scope(DPI_NAMES[i], DPI_UNITS[i]) as usize);
            }
        }
    });
}

fn dpi_handle(inst: usize) -> carcilator_dpi::svScope {
    DPI_HANDLES.with(|h| h.borrow()[inst] as carcilator_dpi::svScope)
}

/// The instance of the current DPI scope, else the one the running import was called in.
fn dpi_scope_inst() -> usize {
    let cur = carcilator_dpi::scope::current_scope() as usize;
    DPI_HANDLES
        .with(|h| h.borrow().iter().position(|&p| p == cur))
        .unwrap_or_else(|| DPI_CALLER.get())
}

"#,
        );
    }
    s
}
