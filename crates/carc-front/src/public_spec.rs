// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Which variables the user marked public: `/*verilator public*/`, `public_flat`,
//! `public_flat_rd`, `public_flat_rw`, `public_module` meta-comments in the source, and the
//! `.vlt` commands `public`, `public_flat`, `public_flat_rd`, `public_flat_rw`.
//!
//! Verilator: `verilog.l:820-885` (the meta-comment tokens), `verilog.y` `sigAttrs`/`vltItem`,
//! `V3Control.cpp` `addVarAttr` / `applyVarAttr`. This crate has no IR dependency, so the result
//! is a list of name patterns the driver applies to `VarAttrs.public`.
//!
//! Departures: `public_on`/`public_off` regions and per-function/task `public` are not applied
//! (functions are not VPI-visible); a var-level pragma matches the module's variable of that
//! name in every specialisation of the module.

use crate::src_text::{is_ident_byte, mask_comments};
use carc_options::options::Options;

/// What a spec entry selects within a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Select {
    /// Every variable of the module (`public_module`, or a `.vlt` entry with no `-var`).
    All,
    /// Variables whose name matches the glob.
    Var(String),
    /// Port variables whose name matches the glob (`.vlt` `-port`).
    Port(String),
}

/// One public marking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Module name glob.
    pub module: String,
    /// What it selects.
    pub select: Select,
    /// Read-only (`public_flat_rd`): `vpi_put_value` is an error.
    pub rd: bool,
}

/// `*`/`?` glob match (the `.vlt` wildcards).
pub fn glob(pat: &str, s: &str) -> bool {
    fn go(p: &[u8], s: &[u8]) -> bool {
        match p.split_first() {
            None => s.is_empty(),
            Some((b'*', rest)) => (0..=s.len()).any(|i| go(rest, &s[i..])),
            Some((b'?', rest)) => !s.is_empty() && go(rest, &s[1..]),
            Some((c, rest)) => s.first() == Some(c) && go(rest, &s[1..]),
        }
    }
    go(pat.as_bytes(), s.as_bytes())
}

impl Entry {
    /// Does this entry mark a variable `var` (a port iff `is_port`) of module `module`?
    pub fn matches(&self, module: &str, var: &str, is_port: bool) -> bool {
        if !glob(&self.module, module) {
            return false;
        }
        match &self.select {
            Select::All => true,
            Select::Var(g) => glob(g, var),
            Select::Port(g) => is_port && glob(g, var),
        }
    }
}

const PUBLIC_WORDS: &[&str] = &["public", "public_flat", "public_flat_rd", "public_flat_rw"];

/// Collect the entries of every source file and `.vlt` file of `opts`.
pub fn collect(opts: &Options) -> Vec<Entry> {
    let mut out = Vec::new();
    for f in crate::compile::resolved_files(opts) {
        if let Ok(src) = std::fs::read_to_string(&f) {
            scan_source(&src, &mut out);
        }
    }
    for f in &opts.vlt_files {
        if let Ok(src) = std::fs::read_to_string(f) {
            scan_vlt(&src, &mut out);
        }
    }
    out
}

/// The word after `/*verilator` at `at` (just past the `/*`).
fn pragma_word(src: &str, at: usize) -> Option<&str> {
    let rest = src[at..].trim_start();
    let rest = rest.strip_prefix("verilator")?;
    if !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
        return None;
    }
    let rest = rest.trim_start();
    let end = rest
        .bytes()
        .position(|c| !is_ident_byte(c))
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// `(module name, start, end)` of every module/interface/program body of masked text `m`.
pub(crate) fn module_ranges(m: &str) -> Vec<(String, usize, usize)> {
    let b = m.as_bytes();
    let mut out = Vec::new();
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
        if matches!(w, "module" | "macromodule" | "interface" | "program") {
            let mut j = i;
            loop {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                let s = j;
                while j < b.len() && is_ident_byte(b[j]) {
                    j += 1;
                }
                if s == j {
                    break;
                }
                let name = &m[s..j];
                if matches!(name, "automatic" | "static") {
                    continue;
                }
                let end_kw = match w {
                    "interface" => "endinterface",
                    "program" => "endprogram",
                    _ => "endmodule",
                };
                let end = m[j..].find(end_kw).map_or(m.len(), |p| j + p);
                out.push((name.to_owned(), s, end));
                break;
            }
        }
    }
    out
}

/// The identifier a meta-comment at `p` follows, skipping unpacked-dimension brackets, in masked
/// text `m`. `None` when it follows something that is not a declaration name.
fn name_before(m: &str, p: usize) -> Option<String> {
    let b = m.as_bytes();
    let mut e = p;
    loop {
        while e > 0 && b[e - 1].is_ascii_whitespace() {
            e -= 1;
        }
        if e > 0 && b[e - 1] == b']' {
            let mut depth = 0;
            while e > 0 {
                e -= 1;
                match b[e] {
                    b']' => depth += 1,
                    b'[' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        break;
    }
    let end = e;
    while e > 0 && is_ident_byte(b[e - 1]) {
        e -= 1;
    }
    (e < end).then(|| m[e..end].to_owned())
}

fn scan_source(src: &str, out: &mut Vec<Entry>) {
    if !src.contains("verilator") {
        return;
    }
    let m = mask_comments(src);
    let mods = module_ranges(&m);
    let mut from = 0;
    while let Some(i) = src[from..].find("/*") {
        let p = from + i;
        from = p + 2;
        let Some(word) = pragma_word(src, p + 2) else {
            continue;
        };
        if word != "public_module" && !PUBLIC_WORDS.contains(&word) {
            continue;
        }
        let Some((module, ..)) = mods.iter().find(|(_, s, e)| (*s..*e).contains(&p)) else {
            continue;
        };
        if word == "public_module" {
            out.push(Entry {
                module: module.clone(),
                select: Select::All,
                rd: false,
            });
        } else if let Some(v) = name_before(&m, p) {
            out.push(Entry {
                module: module.clone(),
                select: Select::Var(v),
                rd: word == "public_flat_rd",
            });
        }
    }
}

/// `.vlt` text tokens: words and quoted strings, comments dropped.
fn vlt_tokens(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
        } else if src[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if src[i..].starts_with("/*") {
            i = src[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
        } else if b[i] == b'"' {
            let st = i + 1;
            i = st;
            while i < b.len() && b[i] != b'"' {
                i += 1;
            }
            out.push(src[st..i].to_owned());
            i += 1;
        } else {
            let st = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'"' {
                i += 1;
            }
            out.push(src[st..i].to_owned());
        }
    }
    out
}

fn scan_vlt(src: &str, out: &mut Vec<Entry>) {
    let t = vlt_tokens(src);
    let mut i = 0;
    while i < t.len() {
        if !PUBLIC_WORDS.contains(&t[i].as_str()) {
            i += 1;
            continue;
        }
        let rd = t[i] == "public_flat_rd";
        i += 1;
        let (mut module, mut var, mut port, mut other) = ("*".to_owned(), None, None, false);
        while i < t.len() && t[i].starts_with('-') {
            let val = t.get(i + 1).cloned().unwrap_or_default();
            match t[i].as_str() {
                "-module" => module = val,
                "-var" => var = Some(val),
                "-port" => port = Some(val),
                // Functions, tasks and parameters are not variables the VPI registers here.
                "-function" | "-task" | "-param" => other = true,
                _ => {}
            }
            i += 2;
        }
        if let Some(v) = var {
            out.push(Entry {
                module: module.clone(),
                select: Select::Var(v),
                rd,
            });
        }
        if let Some(p) = port {
            out.push(Entry {
                module: module.clone(),
                select: Select::Port(p),
                rd,
            });
        }
        if !other && out.last().is_none_or(|e| e.module != module) {
            out.push(Entry {
                module,
                select: Select::All,
                rd,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_pragmas() {
        let mut o = Vec::new();
        scan_source(
            "module m(input logic a /*verilator public_flat_rw*/, output b);\n  logic [3:0] x [2] /*verilator public*/;\n  logic y; // plain\nendmodule\nmodule n; /*verilator public_module*/ endmodule\n",
            &mut o,
        );
        let v = |m: &str, s: Select| Entry {
            module: m.into(),
            select: s,
            rd: false,
        };
        assert_eq!(
            o,
            [
                v("m", Select::Var("a".into())),
                v("m", Select::Var("x".into())),
                v("n", Select::All)
            ]
        );
    }

    #[test]
    fn vlt_entries() {
        let mut o = Vec::new();
        scan_vlt(
            "`verilator_config\npublic_flat_rw -module \"top\" -port \"*\"\npublic_flat -module \"mid\" -var \"t\"\npublic_flat_rd -module \"mid\" -param \"*\"\n",
            &mut o,
        );
        assert_eq!(o.len(), 2);
        assert!(o[0].matches("top", "p", true) && !o[0].matches("top", "p", false));
        assert!(o[1].matches("mid", "t", false));
    }
}
