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
    let m = if w >= 128 { u128::MAX } else { (1u128 << w) - 1 };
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
        format!("(({e} & {}) as {})", mask_lit(w).replace(&format!("u{}", tbits(w)), "u64"), ty(w))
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
pub(crate) fn fast_wrapper(d: &Design, id: usize, rust: bool) -> Res<String> {
    let imp = &d.imports[ImportId::new(id)];
    let name = imp.name.as_str();
    let n = &d.types;
    let mut params = String::new();
    let mut pre = String::new();
    let mut post = String::new();
    let mut call: Vec<String> = Vec::new();
    for (k, &t) in imp.args.iter().enumerate() {
        let dir = imp.dirs.get(k).copied().unwrap_or(ArgDir::Input);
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
        let src = if input { cur.clone() } else { format!("(*a{k})") };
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
    let args = call.join(", ");
    let callexpr = if rust {
        format!("crate::dpi_user::{name}({args})")
    } else {
        format!("unsafe {{ dpi_c::{name}({args}) }}")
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
