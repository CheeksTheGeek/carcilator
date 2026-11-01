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
