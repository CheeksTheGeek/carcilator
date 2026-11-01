// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! FSM coverage meta-comments: `/*verilator fsm_state*/`, `fsm_state_auto`, `fsm_state_auto_expand`,
//! `fsm_state_full`, `fsm_arc_include_cond[_auto|_auto_expand|_full]` and the deprecated
//! `fsm_reset_arc` (an alias of `fsm_state`).
//!
//! Verilator: `verilog.l:863-872` (tokens), `V3LinkParse.cpp:665-703` (what each sets on the
//! variable). The comment belongs to the declaration name it follows, as for `public`.

use crate::public_spec::module_ranges;
use crate::src_text::mask_comments;
use carc_options::options::Options;

/// How a variable's FSM expansion was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Expand {
    #[default]
    Default,
    Auto,
    AutoExpand,
    Full,
}

/// One marked variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub module: String,
    pub var: String,
    /// `fsm_state*` (including the deprecated `fsm_reset_arc`).
    pub state: bool,
    /// `fsm_arc_include_cond*`.
    pub incl_cond: bool,
    pub expand: Expand,
    /// `(line, column)` of a deprecated `fsm_reset_arc` comment, 1-based.
    pub deprecated_at: Option<(usize, usize, String)>,
}

/// The entries of every source file of `opts`.
pub fn collect(opts: &Options) -> Vec<Entry> {
    let mut out = Vec::new();
    for f in crate::compile::resolved_files(opts) {
        if let Ok(src) = std::fs::read_to_string(&f) {
            let name = crate::compile::display_name(&f);
            scan_source(&src, &name, &mut out);
        }
    }
    out
}

fn word_attr(word: &str) -> Option<(bool, bool, Expand)> {
    Some(match word {
        "fsm_state" | "fsm_reset_arc" => (true, false, Expand::Default),
        "fsm_state_auto" => (true, false, Expand::Auto),
        "fsm_state_auto_expand" => (true, false, Expand::AutoExpand),
        "fsm_state_full" => (true, false, Expand::Full),
        "fsm_arc_include_cond" => (false, true, Expand::Default),
        "fsm_arc_include_cond_auto" => (false, true, Expand::Auto),
        "fsm_arc_include_cond_auto_expand" => (false, true, Expand::AutoExpand),
        "fsm_arc_include_cond_full" => (false, true, Expand::Full),
        _ => return None,
    })
}

/// The identifier a comment at `p` follows (see `public_spec`), in masked text `m`.
fn name_before(m: &str, p: usize) -> Option<String> {
    let b = m.as_bytes();
    let mut e = p;
    while e > 0 && b[e - 1].is_ascii_whitespace() {
        e -= 1;
    }
    let end = e;
    while e > 0 && crate::src_text::is_ident_byte(b[e - 1]) {
        e -= 1;
    }
    (e < end).then(|| m[e..end].to_owned())
}

fn scan_source(src: &str, file: &str, out: &mut Vec<Entry>) {
    if !src.contains("fsm_") {
        return;
    }
    let m = mask_comments(src);
    let mods = module_ranges(&m);
    let mut from = 0;
    while let Some(i) = src[from..].find("/*") {
        let p = from + i;
        from = p + 2;
        let rest = src[p + 2..].trim_start();
        let Some(rest) = rest.strip_prefix("verilator") else {
            continue;
        };
        let rest = rest.trim_start();
        let end = rest
            .bytes()
            .position(|c| !crate::src_text::is_ident_byte(c))
            .unwrap_or(rest.len());
        let word = &rest[..end];
        let Some((state, incl_cond, expand)) = word_attr(word) else {
            continue;
        };
        let Some((module, ..)) = mods.iter().find(|(_, s, e)| (*s..*e).contains(&p)) else {
            continue;
        };
        let Some(var) = name_before(&m, p) else {
            continue;
        };
        let deprecated_at = (word == "fsm_reset_arc").then(|| {
            let line = src[..p].matches('\n').count() + 1;
            let col = p - src[..p].rfind('\n').map_or(0, |n| n + 1) + 1;
            (line, col, file.to_string())
        });
        out.push(Entry {
            module: module.clone(),
            var,
            state,
            incl_cond,
            expand,
            deprecated_at,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_the_declaration_name() {
        let mut o = Vec::new();
        scan_source(
            "module m;\n  state_t state /*verilator fsm_state_full*/;\n  logic [1:0] a /*verilator fsm_arc_include_cond*/, b;\nendmodule\n",
            "m.v",
            &mut o,
        );
        assert_eq!(o.len(), 2);
        assert_eq!(
            (o[0].var.as_str(), o[0].state, o[0].expand),
            ("state", true, Expand::Full)
        );
        assert_eq!((o[1].var.as_str(), o[1].incl_cond), ("a", true));
    }
}

/// A `.vlt` `fsm_register_wrapper` descriptor (`V3Control::FsmRegisterWrapper`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wrapper {
    pub module: String,
    pub d: String,
    pub q: String,
    pub clock: String,
    pub reset: String,
    pub reset_value: String,
}

/// A problem found in a descriptor: the position of the command word and the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VltProblem {
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub msg: String,
    /// `BADVLTPRAGMA` (a duplicate) instead of a plain error.
    pub dup: bool,
}

/// `.vlt` words and quoted strings with their 1-based line and column.
fn vlt_tokens(src: &str) -> Vec<(String, u32, u32)> {
    let b = src.as_bytes();
    let (mut out, mut i, mut line, mut ls) = (Vec::new(), 0usize, 1u32, 0usize);
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
            ls = i;
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if src[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if src[i..].starts_with("/*") {
            let end = src[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
            line += src[i..end].matches('\n').count() as u32;
            if let Some(nl) = src[i..end].rfind('\n') {
                ls = i + nl + 1;
            }
            i = end;
        } else if c == b'"' {
            let st = i + 1;
            i = st;
            while i < b.len() && b[i] != b'"' {
                i += 1;
            }
            out.push((src[st..i].to_owned(), line, (st - 1 - ls) as u32 + 1));
            i += 1;
        } else {
            let st = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'"' {
                i += 1;
            }
            out.push((src[st..i].to_owned(), line, (st - ls) as u32 + 1));
        }
    }
    out
}

/// The `fsm_register_wrapper` commands of one `.vlt` text: the accepted descriptors (a later one
/// for the same module replaces the earlier) and the problems (`V3Control.cpp:908-922`).
pub fn scan_vlt_wrappers(src: &str) -> (Vec<Wrapper>, Vec<VltProblem>) {
    let t = vlt_tokens(src);
    let (mut descs, mut problems): (Vec<Wrapper>, Vec<VltProblem>) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < t.len() {
        if t[i].0 != "fsm_register_wrapper" {
            i += 1;
            continue;
        }
        let (line, col) = (t[i].1, t[i].2);
        i += 1;
        let mut w = Wrapper::default();
        while i < t.len() && t[i].0.starts_with('-') {
            let val = t.get(i + 1).map(|v| v.0.clone()).unwrap_or_default();
            match t[i].0.as_str() {
                "-module" => w.module = val,
                "-d" => w.d = val,
                "-q" => w.q = val,
                "-clock" => w.clock = val,
                "-reset" => w.reset = val,
                "-reset_value" => w.reset_value = val,
                _ => {}
            }
            i += 2;
        }
        let mut missing = Vec::new();
        for (v, n) in [
            (&w.module, "-module"),
            (&w.d, "-d"),
            (&w.q, "-q"),
            (&w.clock, "-clock"),
        ] {
            if v.is_empty() {
                missing.push(n);
            }
        }
        let len = "fsm_register_wrapper".len() as u32;
        if !missing.is_empty() {
            problems.push(VltProblem {
                line,
                col,
                len,
                msg: format!("fsm_register_wrapper missing {}", missing.join(", ")),
                dup: false,
            });
            continue;
        }
        if let Some(p) = descs.iter().position(|d| d.module == w.module) {
            problems.push(VltProblem {
                line,
                col,
                len,
                msg: format!(
                    "Duplicate fsm_register_wrapper descriptor for module '{}'; replacing previous descriptor",
                    w.module
                ),
                dup: true,
            });
            descs.remove(p);
        }
        descs.push(w);
    }
    (descs, problems)
}

/// The wrapper descriptors of every `.vlt` file of `opts`.
pub fn collect_wrappers(opts: &Options) -> Vec<Wrapper> {
    let mut out: Vec<Wrapper> = Vec::new();
    for f in &opts.vlt_files {
        if let Ok(src) = std::fs::read_to_string(f) {
            for d in scan_vlt_wrappers(&src).0 {
                out.retain(|o| o.module != d.module);
                out.push(d);
            }
        }
    }
    out
}

#[cfg(test)]
mod wrapper_tests {
    use super::*;

    #[test]
    fn descriptors_and_problems() {
        let (d, p) = scan_vlt_wrappers(
            "`verilator_config\nfsm_register_wrapper -module \"\" -d \"a\" -q \"b\" -clock \"c\"\nfsm_register_wrapper -module \"m\" -d \"a\" -q \"b\" -clock \"c\" -reset \"r\" -reset_value \"V\"\nfsm_register_wrapper -module \"m\" -d \"a\" -q \"b\" -clock \"c\"\n",
        );
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].reset, "");
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].line, p[0].col, p[0].msg.as_str()),
            (2, 1, "fsm_register_wrapper missing -module")
        );
        assert!(p[1].dup && p[1].line == 4);
    }
}
