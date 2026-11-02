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

/// The pragma words `forceable` entries come from (`/*verilator forceable*/`, `.vlt` `forceable`).
const FORCEABLE_WORDS: &[&str] = &["forceable"];

/// Collect the entries of every source file and `.vlt` file of `opts`.
pub fn collect(opts: &Options) -> Vec<Entry> {
    collect_words(opts, PUBLIC_WORDS, true)
}

/// The variables marked `forceable`: the `/*verilator forceable*/` meta-comment after a
/// declaration and the `.vlt` command `forceable -module "m" -var "v"` (V3Control
/// `addVarAttr(VAttrType::VAR_FORCEABLE)`). `rd` is false for every entry.
pub fn collect_forceable(opts: &Options) -> Vec<Entry> {
    collect_words(opts, FORCEABLE_WORDS, false)
}

fn collect_words(opts: &Options, words: &[&str], module_word: bool) -> Vec<Entry> {
    let mut out = Vec::new();
    for f in crate::compile::resolved_files(opts) {
        if let Ok(src) = std::fs::read_to_string(&f) {
            let defined: Vec<&str> = opts.defines.iter().map(|(n, _)| n.as_str()).collect();
            scan_source(&src, &defined, words, module_word, &mut out);
        }
    }
    for f in &opts.vlt_files {
        if let Ok(src) = std::fs::read_to_string(f) {
            scan_vlt(&src, words, &mut out);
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

/// Meta-comments a macro carries (`` `define PUBLIC_FLAT_RD /*verilator public_flat_rd*/ ``):
/// `(position of the use, pragma word)` of each active use. Conditional compilation
/// (`` `ifdef `` / `` `ifndef `` / `` `else `` / `` `elsif `` / `` `endif ``) is followed with
/// `defined` (the command-line defines) and the `` `define ``s seen so far, so a macro defined
/// to a comment only in a branch that is not taken is not applied.
fn macro_pragmas(src: &str, defined: &[&str]) -> Vec<(usize, String)> {
    // The macros Verilator predefines, and the command-line ones.
    let mut names: Vec<String> = ["VERILATOR", "verilator", "verilator3"]
        .iter()
        .chain(defined)
        .map(|s| (*s).to_owned())
        .collect();
    // The pragma word each macro carries (a macro defined to anything else carries none).
    let mut carry: Vec<(String, Option<String>)> = Vec::new();
    // Per open `ifdef`: (this branch active, a branch already taken, parent active).
    let mut stack: Vec<(bool, bool, bool)> = Vec::new();
    let mut uses = Vec::new();
    let mut at = 0;
    for line in src.split_inclusive('\n') {
        let t = line.trim_start();
        let active = stack.last().is_none_or(|s| s.0);
        let word_of = |t: &str| -> Option<String> {
            let name: String = t
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            (!name.is_empty()).then_some(name)
        };
        if let Some(r) = t.strip_prefix("`ifdef") {
            let d = word_of(r).is_some_and(|n| names.contains(&n));
            stack.push((active && d, d, active));
        } else if let Some(r) = t.strip_prefix("`ifndef") {
            let d = word_of(r).is_none_or(|n| !names.contains(&n));
            stack.push((active && d, d, active));
        } else if let Some(r) = t.strip_prefix("`elsif") {
            if let Some(top) = stack.last_mut() {
                let d = word_of(r).is_some_and(|n| names.contains(&n)) && !top.1;
                top.0 = top.2 && d;
                top.1 |= d;
            }
        } else if t.starts_with("`else") {
            if let Some(top) = stack.last_mut() {
                top.0 = top.2 && !top.1;
                top.1 = true;
            }
        } else if t.starts_with("`endif") {
            stack.pop();
        } else if active && let Some(r) = t.strip_prefix("`define") {
            if let Some(n) = word_of(r) {
                let body = r.trim_start()[n.len()..].trim();
                let word = body
                    .strip_prefix("/*")
                    .and_then(|b| pragma_word(b, 0))
                    .filter(|w| {
                        *w == "public_module" || PUBLIC_WORDS.contains(w) || *w == "forceable"
                    })
                    .map(str::to_owned);
                names.push(n.clone());
                carry.retain(|(c, _)| *c != n);
                carry.push((n, word));
            }
        } else if active && let Some(r) = t.strip_prefix("`undef") {
            if let Some(n) = word_of(r) {
                names.retain(|x| *x != n);
                carry.retain(|(c, _)| *c != n);
            }
        } else if active && !carry.is_empty() {
            // A use inside the line: `` `NAME `` followed by a non-identifier character.
            let b = line.as_bytes();
            let mut i = 0;
            while let Some(k) = line[i..].find('`') {
                let st = i + k + 1;
                let mut e = st;
                while e < b.len() && is_ident_byte(b[e]) {
                    e += 1;
                }
                if let Some((_, Some(w))) = carry.iter().find(|(c, _)| *c == line[st..e]) {
                    uses.push((at + st - 1, w.clone()));
                }
                i = e.max(st);
            }
        }
        at += line.len();
    }
    uses
}

fn scan_source(
    src: &str,
    defined: &[&str],
    words: &[&str],
    module_word: bool,
    out: &mut Vec<Entry>,
) {
    if !src.contains("verilator") {
        return;
    }
    let m = mask_comments(src);
    let mods = module_ranges(&m);
    // Every meta-comment: `(position, word)`; a macro use stands for the comment it expands to.
    let mut prags: Vec<(usize, String)> = Vec::new();
    let mut from = 0;
    while let Some(i) = src[from..].find("/*") {
        let p = from + i;
        from = p + 2;
        if let Some(word) = pragma_word(src, p + 2) {
            prags.push((p, word.to_owned()));
        }
    }
    prags.extend(macro_pragmas(src, defined));
    for (p, word) in &prags {
        let (p, word) = (*p, word.as_str());
        if !(module_word && word == "public_module") && !words.contains(&word) {
            continue;
        }
        let Some((module, ..)) = mods.iter().find(|(_, s, e)| (*s..*e).contains(&p)) else {
            continue;
        };
        if module_word && word == "public_module" {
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

fn scan_vlt(src: &str, words: &[&str], out: &mut Vec<Entry>) {
    let t = vlt_tokens(src);
    let mut i = 0;
    while i < t.len() {
        if !words.contains(&t[i].as_str()) {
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
            &[],
            PUBLIC_WORDS,
            true,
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
    fn macro_carried_pragmas() {
        let src = "`ifdef WITH\n `define RD /*verilator public_flat_rd*/\n`else\n `define RD\n`endif\n`define RW /*verilator public_flat_rw*/\nmodule m;\n  reg [7:0] a [0:3] `RD;\n  reg b `RW;\nendmodule\n";
        let mut o = Vec::new();
        scan_source(src, &["WITH"], PUBLIC_WORDS, true, &mut o);
        assert_eq!(o.len(), 2);
        assert!(o[0].rd && o[0].select == Select::Var("a".into()));
        assert!(!o[1].rd && o[1].select == Select::Var("b".into()));
        // Without the define the `else` branch makes `RD` empty.
        let mut o = Vec::new();
        scan_source(src, &[], PUBLIC_WORDS, true, &mut o);
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].select, Select::Var("b".into()));
    }

    #[test]
    fn vlt_entries() {
        let mut o = Vec::new();
        scan_vlt(
            "`verilator_config\npublic_flat_rw -module \"top\" -port \"*\"\npublic_flat -module \"mid\" -var \"t\"\npublic_flat_rd -module \"mid\" -param \"*\"\n",
            PUBLIC_WORDS,
            &mut o,
        );
        assert_eq!(o.len(), 2);
        assert!(o[0].matches("top", "p", true) && !o[0].matches("top", "p", false));
        assert!(o[1].matches("mid", "t", false));
    }

    #[test]
    fn forceable_entries() {
        let mut o = Vec::new();
        scan_source(
            "module m;\n  wire [7:0] n  /* verilator forceable */;\n  reg r /*verilator public*/;\nendmodule\n",
            &[],
            FORCEABLE_WORDS,
            false,
            &mut o,
        );
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].select, Select::Var("n".into()));
        let mut o = Vec::new();
        scan_vlt(
            "`verilator_config\nforceable -module \"*\" -var \"net_*\"\npublic_flat -module \"x\"\n",
            FORCEABLE_WORDS,
            &mut o,
        );
        assert_eq!(o.len(), 1);
        assert!(o[0].matches("t", "net_1", false) && !o[0].matches("t", "obs_1", false));
    }
}
