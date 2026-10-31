// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hierarchical type references (`if0.rq_t`, `io.types.a_t`, `ports[0].inner.req_t`).
//!
//! Verilator resolves a type named through an interface or module instance; slang rejects it
//! with `TypeHierarchical` (source/ast/Lookup.cpp:572, no option allows it, BR-elab-6) and the
//! referring declaration becomes the error type. Hierarchical *value* references are fine, so the
//! sources are rewritten for a second compile:
//!
//! * the type name is replaced by `type(<path>.__carc_tv_<T>)`, and
//! * after every `typedef ... T;` that sits directly in a module/interface/program body, the
//!   dummy variable `T __carc_tv_T;` is declared on the same line.
//!
//! `type(...)` of the dummy takes the type slang elaborated for that very instance, so
//! parameterised interfaces, nesting, arrays of instances and generate scopes come out right with
//! no evaluation of our own. The rewritten files are written to a shadow directory (searched first
//! for includes) and start with a `` `line`` directive so file names and line numbers do not
//! change. Everything that mentions a dummy is dropped from diagnostics ([`is_dummy_diag`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use carc_options::options::Options;
use sv_lang::Diagnostic;
use sv_lang::kinds::diag;

use crate::src_text::{is_ident_byte, mask_comments};

/// Prefix of the injected dummy variables.
pub const DUMMY_PREFIX: &str = "__carc_tv_";

/// The rewritten sources of one compile.
pub struct Shadow {
    dir: PathBuf,
    /// Command-line spelling of a rewritten source to its shadow copy.
    files: BTreeMap<String, PathBuf>,
}

impl Shadow {
    /// The directory searched first for includes.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The shadow copy of command-line file `f`, if it was rewritten.
    pub fn file(&self, f: &str) -> Option<&Path> {
        self.files.get(f).map(PathBuf::as_path)
    }
}

impl Drop for Shadow {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A diagnostic raised for (or about) the dummy variables.
pub fn is_dummy_diag(d: &Diagnostic) -> bool {
    d.message.contains(DUMMY_PREFIX)
}

fn line_directive_prefix() -> &'static str {
    "`line 1 \""
}

/// Remove the leading `` `line`` directive line that [`plan`] added from a diagnostic's source
/// text, so the printed source line matches the user's file.
pub fn strip_directive(d: &mut Diagnostic) {
    let Some(src) = d.source.as_deref() else {
        return;
    };
    if !src.starts_with(line_directive_prefix()) {
        return;
    }
    let Some(nl) = src.find('\n') else { return };
    let stripped: std::sync::Arc<str> = std::sync::Arc::from(&src[nl + 1..]);
    d.byte_offset = d.byte_offset.saturating_sub(nl + 1);
    d.source = Some(stripped);
}

#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    Body,
    Other,
}

/// Start of the dotted name that ends at identifier `[id_start, ..)`: back over `ident`,
/// `ident[...]` and the `.` between them.
fn path_start(m: &[u8], id_start: usize) -> usize {
    let mut i = id_start;
    loop {
        // `i` is at the start of an identifier; look for `.` before it.
        let mut j = i;
        while j > 0 && m[j - 1].is_ascii_whitespace() {
            j -= 1;
        }
        if j == 0 || m[j - 1] != b'.' {
            return i;
        }
        j -= 1;
        while j > 0 && m[j - 1].is_ascii_whitespace() {
            j -= 1;
        }
        // Skip trailing selects `[...]`.
        while j > 0 && m[j - 1] == b']' {
            let mut depth = 0i32;
            let mut k = j;
            while k > 0 {
                k -= 1;
                match m[k] {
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
            j = k;
            while j > 0 && m[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
        }
        let end = j;
        while j > 0 && is_ident_byte(m[j - 1]) {
            j -= 1;
        }
        if j == end {
            return i;
        }
        i = j;
    }
}

struct Word<'a> {
    text: &'a str,
    end: usize,
}

fn words(m: &str) -> Vec<Word<'_>> {
    let b = m.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if is_ident_byte(b[i]) && !b[i].is_ascii_digit() {
            let s = i;
            while i < b.len() && is_ident_byte(b[i]) {
                i += 1;
            }
            out.push(Word {
                text: &m[s..i],
                end: i,
            });
        } else if b[i].is_ascii_digit() {
            while i < b.len() && (is_ident_byte(b[i]) || b[i] == b'\'') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Byte offset one past the `;` that ends the statement starting at `from`, with `{}`/`()`
/// balanced. `None` when there is none.
fn statement_end(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in b.iter().enumerate().skip(from) {
        match c {
            b'{' | b'(' => depth += 1,
            b'}' | b')' => depth -= 1,
            b';' if depth <= 0 => return Some(k + 1),
            _ => {}
        }
    }
    None
}

/// `typedef` statements directly in a module/interface/program body: `(name, end offset)`.
fn body_typedefs(m: &str) -> Vec<(String, usize)> {
    let b = m.as_bytes();
    let ws = words(m);
    let mut stack: Vec<Ctx> = Vec::new();
    let mut out = Vec::new();
    let mut prev: &str = "";
    let mut idx = 0;
    while idx < ws.len() {
        let w = &ws[idx];
        let next = ws.get(idx + 1).map_or("", |n| n.text);
        match w.text {
            "class" if prev != "typedef" => stack.push(Ctx::Other),
            "endclass" | "endpackage" => {
                stack.pop();
            }
            "package" => stack.push(Ctx::Other),
            "module" | "macromodule" | "program" | "interface"
                if prev != "virtual" && prev != "typedef" && next != "class" =>
            {
                stack.push(Ctx::Body);
            }
            "endmodule" | "endinterface" | "endprogram" => {
                stack.pop();
            }
            "function" | "task" if !matches!(prev, "extern" | "import" | "export" | "pure") => {
                stack.push(Ctx::Other);
            }
            "endfunction" | "endtask" => {
                stack.pop();
            }
            "typedef" if stack.last() == Some(&Ctx::Body) => {
                if let Some(end) = statement_end(b, w.end) {
                    // Last identifier before the end, ignoring trailing dimensions.
                    let mut stmt = m[w.end..end - 1].trim_end();
                    while stmt.ends_with(']') {
                        match stmt.rfind('[') {
                            Some(i) => stmt = stmt[..i].trim_end(),
                            None => break,
                        }
                    }
                    let name_start = stmt
                        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
                        .map_or(0, |i| i + 1);
                    let name = &stmt[name_start..];
                    let head = stmt[..name_start].trim();
                    let forward = head.is_empty()
                        || matches!(head, "class" | "struct" | "union" | "enum" | "interface");
                    if !name.is_empty() && !forward {
                        out.push((name.to_string(), end));
                    }
                }
            }
            _ => {}
        }
        prev = w.text;
        idx += 1;
    }
    out
}

/// The `` `include "x"`` names in `src`.
fn include_names(src: &str) -> Vec<String> {
    let m = mask_comments_keep_strings(src);
    let mut out = Vec::new();
    for (i, _) in m.match_indices("`include") {
        let rest = m[i + 8..].trim_start();
        if let Some(r) = rest.strip_prefix('"')
            && let Some(e) = r.find('"')
        {
            out.push(r[..e].to_string());
        }
    }
    out
}

/// `src` with comments blanked but string bodies kept (include names are strings).
fn mask_comments_keep_strings(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        match (b[i], b.get(i + 1).copied()) {
            (b'/', Some(b'/')) => {
                while i < b.len() && b[i] != b'\n' {
                    out[i] = b' ';
                    i += 1;
                }
            }
            (b'/', Some(b'*')) => {
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    if b[i] != b'\n' {
                        out[i] = b' ';
                    }
                    i += 1;
                }
                i += 2;
            }
            (b'"', _) => {
                i += 1;
                while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

fn find_include(opts: &Options, name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<&str> = vec!["."];
    dirs.extend(opts.incdirs.iter().map(String::as_str));
    dirs.extend(opts.incdir_fallbacks.iter().map(String::as_str));
    dirs.into_iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

/// One source file to consider and the name it is reached by.
struct Cand {
    /// Spelling slang reports for it (and puts in the `` `line`` directive).
    spelling: String,
    path: PathBuf,
    /// `Some(name)` when reached through `` `include "name"``.
    include: Option<String>,
    /// `Some(arg)` when it is a command-line file.
    arg: Option<String>,
}

enum Edit {
    Replace(usize, usize, String),
    Insert(usize, String),
}

/// Plan and write the rewritten sources for the `TypeHierarchical` errors in `items`.
/// `None` when nothing can be rewritten.
pub fn plan(opts: &Options, items: &[Diagnostic]) -> Option<Shadow> {
    // Sites by file spelling: byte offsets of the final identifier.
    let mut sites: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    // Sites inside a macro argument have no buffer: file, line and identifier length only.
    let mut macro_sites: BTreeSet<(String, usize, usize)> = BTreeSet::new();
    for d in items.iter().filter(|d| d.code == diag::TypeHierarchical) {
        let Some(src) = d.source.clone() else {
            macro_sites.insert((d.file.clone(), d.line, d.byte_len));
            continue;
        };
        let b = src.as_bytes();
        let at = d.byte_offset;
        if at >= b.len() || !is_ident_byte(b[at]) {
            continue;
        }
        let end = at + b[at..].iter().take_while(|&&c| is_ident_byte(c)).count();
        names.insert(src[at..end].to_string());
        sites.entry(d.file.clone()).or_default().push(at);
    }
    if names.is_empty() && macro_sites.is_empty() {
        return None;
    }

    // Candidate files: command line, sites, and their include closure.
    let mut cands: Vec<Cand> = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut push = |c: Cand, cands: &mut Vec<Cand>| {
        let key = c.path.clone();
        if seen.insert(key) || c.include.is_some() || c.arg.is_some() {
            cands.push(c);
        }
    };
    for f in &opts.files {
        let p = PathBuf::from(crate::compile::resolve_file(opts, f).unwrap_or_else(|| f.clone()));
        if p.is_file() {
            push(
                Cand {
                    spelling: f.clone(),
                    path: p,
                    include: None,
                    arg: Some(f.clone()),
                },
                &mut cands,
            );
        }
    }
    for file in sites.keys().chain(macro_sites.iter().map(|(f, ..)| f)) {
        let p = PathBuf::from(file);
        if p.is_file() && !cands.iter().any(|c| c.path == p) {
            push(
                Cand {
                    spelling: file.clone(),
                    path: p,
                    include: None,
                    arg: None,
                },
                &mut cands,
            );
        }
    }
    let mut k = 0;
    while k < cands.len() {
        let text = std::fs::read_to_string(&cands[k].path).unwrap_or_default();
        for inc in include_names(&text) {
            if cands.iter().any(|c| c.include.as_deref() == Some(&inc)) {
                continue;
            }
            if let Some(p) = find_include(opts, &inc) {
                let spelling = p
                    .strip_prefix("./")
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .into_owned();
                push(
                    Cand {
                        spelling,
                        path: p,
                        include: Some(inc),
                        arg: None,
                    },
                    &mut cands,
                );
            }
        }
        k += 1;
    }

    if !macro_sites.is_empty() {
        let mut typedefs: BTreeSet<String> = BTreeSet::new();
        let mut masked: BTreeMap<&Path, String> = BTreeMap::new();
        for c in &cands {
            if let Ok(t) = std::fs::read_to_string(&c.path) {
                let m = mask_comments(&t);
                typedefs.extend(body_typedefs(&m).into_iter().map(|(n, _)| n));
                masked.insert(&c.path, m);
            }
        }
        for (file, line, len) in &macro_sites {
            let Some(m) = masked.get(Path::new(file)) else {
                continue;
            };
            let Some(line_start) = m
                .match_indices('\n')
                .map(|(i, _)| i + 1)
                .chain(std::iter::once(0))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .nth(line.saturating_sub(1))
            else {
                continue;
            };
            let line_end = m[line_start..].find('\n').map_or(m.len(), |i| line_start + i);
            let b = m.as_bytes();
            for (i, _) in m[line_start..line_end].match_indices('.') {
                let at = line_start + i + 1;
                let end = at + b[at..].iter().take_while(|&&c| is_ident_byte(c)).count();
                if end - at == *len && typedefs.contains(&m[at..end]) {
                    names.insert(m[at..end].to_string());
                    sites.entry(file.clone()).or_default().push(at);
                }
            }
        }
    }

    let dir = make_private_dir()?;
    let mut shadow = Shadow {
        dir: dir.clone(),
        files: BTreeMap::new(),
    };
    let mut wrote = 0usize;
    for (n, c) in cands.iter().enumerate() {
        let Ok(text) = std::fs::read_to_string(&c.path) else {
            continue;
        };
        let m = mask_comments(&text);
        let mut edits: Vec<Edit> = Vec::new();
        // Sites.
        let mut offs: Vec<usize> = Vec::new();
        for (file, v) in &sites {
            if *file == c.spelling || Path::new(file) == c.path {
                offs.extend(v);
            }
        }
        offs.sort_unstable();
        offs.dedup();
        for at in offs {
            let b = m.as_bytes();
            if at >= b.len() || !is_ident_byte(b[at]) {
                continue;
            }
            let end = at + b[at..].iter().take_while(|&&c| is_ident_byte(c)).count();
            let start = path_start(b, at);
            if start == at {
                continue;
            }
            // `T[1:0]` and `T'(x)` cannot follow `type(...)`.
            let after = m[end..].trim_start();
            if after.starts_with('[') || after.starts_with('\'') {
                continue;
            }
            let ident = &text[at..end];
            let prefix = text[start..at].trim_end();
            edits.push(Edit::Replace(
                start,
                end,
                format!("type({prefix}{DUMMY_PREFIX}{ident})"),
            ));
        }
        // Dummy declarations.
        for (name, end) in body_typedefs(&m) {
            if names.contains(&name) {
                edits.push(Edit::Insert(end, format!(" {name} {DUMMY_PREFIX}{name};")));
            }
        }
        if edits.is_empty() {
            continue;
        }
        edits.sort_by_key(|e| match e {
            Edit::Replace(s, ..) | Edit::Insert(s, _) => std::cmp::Reverse(*s),
        });
        let mut out = text.clone();
        for e in edits {
            match e {
                Edit::Replace(s, t, r) => out.replace_range(s..t, &r),
                Edit::Insert(s, r) => out.insert_str(s, &r),
            }
        }
        let body = format!("{}{}\" 0\n{out}", line_directive_prefix(), c.spelling);
        let mut targets: Vec<PathBuf> = Vec::new();
        if c.arg.is_some() {
            targets.push(dir.join(format!("f{n}")).join(file_name_of(&c.spelling)));
        }
        if let Some(inc) = &c.include {
            // Absolute and `..` include names cannot be shadowed (and must never be written).
            if let Some(rel) = safe_relative(inc) {
                targets.push(dir.join(rel));
            }
        }
        if targets.is_empty() {
            continue;
        }
        for t in &targets {
            if write_new(t, &body).is_none() && !t.exists() {
                return None;
            }
        }
        if let (Some(arg), Some(t)) = (&c.arg, targets.first()) {
            shadow.files.insert(arg.clone(), t.clone());
        }
        wrote += 1;
    }
    (wrote > 0).then_some(shadow)
}

/// A fresh, private (0700) directory under the temp dir; fails rather than reuse one.
fn make_private_dir() -> Option<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.as_nanos());
    for attempt in 0..16u32 {
        let dir = std::env::temp_dir().join(format!(
            "carc-hier-{}-{nanos}-{attempt}",
            std::process::id()
        ));
        if std::fs::DirBuilder::new().mode(0o700).create(&dir).is_ok() {
            return Some(dir);
        }
    }
    None
}

/// `name` as a relative path made only of normal components; `None` for absolute names, `..`,
/// or anything else that could leave the directory it is joined to.
pub(crate) fn safe_relative(name: &str) -> Option<PathBuf> {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in Path::new(name).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Create `path` (and its parents inside the private directory) and write `body`; never
/// overwrites or follows an existing file.
fn write_new(path: &Path, body: &str) -> Option<()> {
    use std::io::Write;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .ok()?;
    f.write_all(body.as_bytes()).ok()
}

fn file_name_of(spelling: &str) -> String {
    Path::new(spelling)
        .file_name()
        .map_or_else(|| "src.sv".to_string(), |f| f.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_start_covers_selects_and_nesting() {
        let s = "typedef ports[0].inner.req_t x;";
        let at = s.find("req_t").unwrap();
        assert_eq!(&s[path_start(s.as_bytes(), at)..at], "ports[0].inner.");
        let s = "p = a_if0.b[1][2] . t;";
        let at = s.rfind('t').unwrap();
        assert_eq!(&s[path_start(s.as_bytes(), at)..at], "a_if0.b[1][2] . ");
        let s = "localparam type t = req_t;";
        let at = s.find("req_t").unwrap();
        assert_eq!(path_start(s.as_bytes(), at), at);
    }

    #[test]
    fn safe_relative_rejects_escapes() {
        assert!(safe_relative("/abs/x.vh").is_none());
        assert!(safe_relative("../x.vh").is_none());
        assert!(safe_relative("a/../../x.vh").is_none());
        assert_eq!(safe_relative("./a/x.vh"), Some(PathBuf::from("a/x.vh")));
    }

    #[test]
    fn write_new_never_overwrites() {
        let dir = make_private_dir().unwrap();
        let victim = dir.join("victim.vh");
        std::fs::write(&victim, "ORIGINAL").unwrap();
        assert!(write_new(&victim, "REWRITTEN").is_none());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "ORIGINAL");
        // An absolute include name cannot be turned into a shadow path at all.
        assert!(safe_relative(victim.to_str().unwrap()).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn typedefs_only_directly_in_bodies() {
        let src = "package p; typedef int a_t; endpackage\n\
                   interface i; typedef struct packed {logic [1:0] x;} b_t; typedef c_t; \
                   typedef enum {A,B} e_t[2]; class k; typedef int in_class_t; endclass endinterface\n";
        let m = mask_comments(src);
        let got: Vec<String> = body_typedefs(&m).into_iter().map(|(n, _)| n).collect();
        assert_eq!(got, vec!["b_t", "e_t"]);
    }
}
