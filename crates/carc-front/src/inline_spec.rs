// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Which modules keep their own Verilator scope: `/*verilator no_inline_module*/` in the module
//! body (`verilog.l`, `V3Inline.cpp`). Verilator flattens every other module into its parent, and
//! the scope a variable lives in seeds its `--x-initial unique` value, so the elaborated design
//! needs to know where the boundaries are (`carc_elab::randinit`).
//!
//! Departure: Verilator also keeps a module out of the parent when it is large and instantiated
//! several times (`--inline-mult`) or is public; only the pragma is honoured here.

use crate::public_spec::module_ranges;
use crate::src_text::{is_ident_byte, mask_comments};
use carc_options::options::Options;

/// The modules marked `no_inline_module` in the sources of `opts`.
pub fn no_inline_modules(opts: &Options) -> Vec<String> {
    let mut out = Vec::new();
    for f in crate::compile::resolved_files(opts) {
        if let Ok(src) = std::fs::read_to_string(&f) {
            scan(&src, &mut out);
        }
    }
    out
}

fn scan(src: &str, out: &mut Vec<String>) {
    let m = mask_comments(src);
    let mods = module_ranges(&m);
    for (name, s, e) in &mods {
        if has_class(&m[*s..*e]) && !out.contains(name) {
            out.push(name.clone());
        }
    }
    if !src.contains("no_inline_module") {
        return;
    }
    let mut from = 0;
    while let Some(i) = src[from..].find("/*") {
        let p = from + i;
        from = p + 2;
        let rest = src[p + 2..].trim_start();
        let Some(rest) = rest.strip_prefix("verilator") else {
            continue;
        };
        if rest.trim_start().starts_with("no_inline_module")
            && let Some((module, ..)) = mods.iter().find(|(_, s, e)| (*s..*e).contains(&p))
            && !out.contains(module)
        {
            out.push(module.clone());
        }
    }
}

/// Does masked module text declare a class (`V3Inline`: "Contains class")? `typedef class C;` is
/// a forward declaration, not a class.
fn has_class(m: &str) -> bool {
    let b = m.as_bytes();
    let mut prev = "";
    let mut i = 0;
    while i < b.len() {
        if !is_ident_byte(b[i]) {
            i += 1;
            continue;
        }
        let st = i;
        while i < b.len() && is_ident_byte(b[i]) {
            i += 1;
        }
        let w = &m[st..i];
        if w == "class" && prev != "typedef" {
            return true;
        }
        prev = w;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::scan;

    #[test]
    fn finds_the_enclosing_module() {
        let mut v = Vec::new();
        scan(
            "module a;\nendmodule\nmodule sub;  /* verilator no_inline_module */\n  logic x;\nendmodule\nmodule c; /*verilator inline_module*/ endmodule\n",
            &mut v,
        );
        assert_eq!(v, vec!["sub".to_string()]);
    }

    #[test]
    fn module_with_a_class_keeps_its_scope() {
        let mut v = Vec::new();
        scan(
            "module a; typedef class C; endmodule\nmodule b; class K; endclass endmodule\n",
            &mut v,
        );
        assert_eq!(v, vec!["b".to_string()]);
    }
}
