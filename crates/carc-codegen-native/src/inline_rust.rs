// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The Rust text of `$c` / `$cpure` (`--inline-rust`, `docs/rust-api.md`).
//!
//! Every `Design::inline_c` entry with `rust` set becomes one `pub fn carc_inline_<n>` appended to
//! the model's `dpi_user` module, called by the import wrapper `dpiw<i>` exactly like a Rust DPI
//! function (`dpi.rs`). A `$c` takes the scoped handle `cx` first; a `$cpure` does not. Operands
//! are typed parameters `a<i>` (the DPI type mapping of `docs/dpi.md`).
//!
//! Departure from Verilator (`V3Width.cpp:2175`, `V3EmitC`): there the text is spliced into the
//! C++ of the generated class; here it is the body of a function, so rustc type-checks it with
//! the operands as values.

use carc_ir::{Design, DpiC, InlinePart};
use std::fmt::Write as _;

/// Where a generated function sits, to map a rustc diagnostic back to the SystemVerilog `$c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    /// First and last line (1-based, inclusive) of the function in the generated module text.
    pub lines: (u32, u32),
    /// SystemVerilog file of the `$c`.
    pub file: String,
    /// SystemVerilog line of the `$c`.
    pub line: u32,
}

/// The module text for every Rust `$c` of `d` and where each function is (relative to the text),
/// or `None` when the design has none.
///
/// # Errors
/// An operand of a type with no Rust mapping.
pub fn module(d: &Design) -> Result<Option<(String, Vec<InlineSpan>)>, String> {
    if !d.inline_c.iter().any(|c| c.rust) {
        return Ok(None);
    }
    let mut s = String::from(
        "// Generated: the Rust text of the design's `$c` / `$cpure` (--inline-rust).\n\
         #[allow(dead_code)]\ntype Inline<'a> = carcilator_rt::inline::InlineCx<'a, crate::World>;\n",
    );
    let mut spans = Vec::new();
    for ic in d.inline_c.iter().filter(|c| c.rust) {
        let Some(imp) = d.imports.iter().find(|i| i.name == ic.name) else {
            return Err(format!("no import for inline function {}", ic.name));
        };
        let mut params = Vec::new();
        if !ic.pure_fn {
            params.push("cx: &mut Inline<'_>".to_string());
        }
        for (k, ty) in imp.args.iter().enumerate() {
            let c =
                crate::dpi::class_of(&d.types, *ty, imp.arg_c.get(k).copied().unwrap_or_default());
            let t = match c {
                DpiC::Int { bits, unsigned } => crate::dpi::int_ty(bits, unsigned).to_string(),
                DpiC::Bit => "bool".into(),
                DpiC::Logic => "carcilator_rt::native::bitvec::Bit".into(),
                DpiC::BitVec | DpiC::LogicVec => "&carcilator_rt::native::bitvec::BitVec".into(),
                DpiC::Real => "f64".into(),
                DpiC::ShortReal => "f32".into(),
                DpiC::Str => "&str".into(),
                c => return Err(format!("$c operand {k} has no Rust type ({c:?})")),
            };
            params.push(format!("a{k}: {t}"));
        }
        let mut body = String::new();
        for p in &ic.parts {
            match p {
                InlinePart::Text(t) => body.push_str(t),
                InlinePart::Arg(i) => {
                    let _ = write!(body, "a{i}");
                }
            }
        }
        let stmt = ic.ret_bits == 0 || body.trim_end().ends_with(';');
        let ret_ty = match imp.ret_c {
            DpiC::Int { bits, unsigned } => crate::dpi::int_ty(bits, unsigned),
            _ => "u32",
        };
        let (ret, tail) = if ic.ret_bits == 0 {
            (String::new(), String::new())
        } else if stmt {
            (format!(" -> {ret_ty}"), "\n    0".to_string())
        } else {
            (format!(" -> {ret_ty}"), String::new())
        };
        let (open, close) = if !stmt && ic.ret_bits != 0 {
            ("({ ".to_string(), format!(" }}) as {ret_ty}"))
        } else {
            (String::new(), String::new())
        };
        s.push('\n');
        let _ = writeln!(
            s,
            "/// `${}` at {}:{}\n#[allow(unused_variables, unused_mut, unused_parens, unused_braces, clippy::all)]",
            if ic.pure_fn { "cpure" } else { "c" },
            ic.at.0,
            ic.at.1
        );
        let first = s.lines().count() as u32 + 1;
        let _ = writeln!(
            s,
            "pub fn {}({}){ret} {{\n    {open}{body}{close}{tail}\n}}",
            ic.name,
            params.join(", ")
        );
        let last = s.lines().count() as u32;
        spans.push(InlineSpan {
            lines: (first, last),
            file: ic.at.0.clone(),
            line: ic.at.1,
        });
    }
    Ok(Some((s, spans)))
}

/// Add to cargo's `error` text one `%Error: file:line: ...` line per generated `$c` function a
/// diagnostic points into (`dpi_user.rs:<line>`), where the function starts `offset` lines into
/// that file.
#[must_use]
pub fn map_diagnostics(err: &str, spans: &[InlineSpan], offset: u32) -> String {
    let mut out = String::new();
    let mut seen = Vec::new();
    for l in err.lines() {
        let Some(p) = l.find("dpi_user.rs:") else {
            continue;
        };
        let rest = &l[p + "dpi_user.rs:".len()..];
        let n: u32 = rest
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|x| x.parse().ok())
            .unwrap_or(0);
        if let Some(sp) = spans
            .iter()
            .find(|sp| n >= sp.lines.0 + offset && n <= sp.lines.1 + offset)
            && !seen.contains(&(sp.file.clone(), sp.line))
        {
            seen.push((sp.file.clone(), sp.line));
            let _ = writeln!(
                out,
                "%Error: {}:{}: the Rust text of this $c does not compile (generated dpi_user.rs:{n})",
                sp.file, sp.line
            );
        }
    }
    out.push_str(err);
    out
}
