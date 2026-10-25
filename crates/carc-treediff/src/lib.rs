// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Structural comparator for Verilator `--dump-tree` text.
//!
//! Mirrors the layout produced by `AstNode::dumpTree` (V3Ast.cpp:1465) and
//! `AstNode::dump` (V3AstNodes.cpp:488). A node line looks like
//!
//! ```text
//! <4 spaces><op path>␠KIND␠(ID)␠{loc}[ @dt=(ID)@(dtsum)]  name  attrs [<- KIND (ID) ...]
//! ```
//!
//! where `<op path>` is `1:1:2:` (the operand slot taken at each depth), `ID`
//! is a letter code (`--dump-tree-addrids`) or a raw `0x...` address, `loc` is
//! the file/line/column code, and `dtsum` is `AstNodeDType::dumpSmall`
//! (V3AstNodes.cpp:2771): `(G/swu32/1)` = generic, signed, width-unsized 32,
//! widthMin 1. Everything address-like and every compiler-temporary suffix
//! (`__V...`) is normalised away; `loc` is ignored. Names that are paths keep only
//! their basename (output directories differ between runs).

use std::collections::HashMap;
use std::fmt;
use std::process::ExitCode;

/// Index of a node inside a [`Tree`].
pub type NodeIx = usize;

#[derive(Debug, Clone, Default)]
struct Node {
    kind: String,
    /// dtype summary such as `(G/w8)`, prefixed `this:` when the node is its own dtype.
    dt: Option<String>,
    dt_id: Option<String>,
    name: String,
    attrs: String,
    /// `kind name` of the link target after `<-`, `=>` or `->`.
    link: Option<String>,
    children: Vec<(u8, NodeIx)>,
    line: usize,
}

/// A parsed tree dump.
#[derive(Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    by_id: HashMap<String, NodeIx>,
}

impl Tree {
    pub fn root(&self) -> NodeIx {
        0
    }
    pub fn kind(&self, n: NodeIx) -> &str {
        &self.nodes[n].kind
    }
    pub fn name(&self, n: NodeIx) -> &str {
        &self.nodes[n].name
    }
    pub fn children(&self, n: NodeIx) -> &[(u8, NodeIx)] {
        &self.nodes[n].children
    }
    pub fn dtype_summary(&self, n: NodeIx) -> Option<&str> {
        self.nodes[n].dt.as_deref()
    }
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    /// Kind of the node referenced by `n`'s `@dt=`, when it is in the dump.
    fn dtype_kind(&self, n: NodeIx) -> Option<&str> {
        let id = self.nodes[n].dt_id.as_deref()?;
        let t = self.by_id.get(id)?;
        Some(&self.nodes[*t].kind)
    }
    /// Full dump attributes of the dtype node referenced by `n`.
    fn dtype_detail(&self, n: NodeIx) -> Option<String> {
        let id = self.nodes[n].dt_id.as_deref()?;
        let t = &self.nodes[*self.by_id.get(id)?];
        Some(format!("{} {} {}", t.kind, t.name, t.attrs))
    }
}

/// Comparison options.
#[derive(Debug, Clone)]
pub struct Options {
    /// Stop recording after this many differences (all are still counted).
    pub max_diffs: usize,
    /// Also compare node attributes/flags (`[RV]`, `INPUT`, `[VSTATICI]` ...),
    /// link targets and the full dtype node description.
    pub strict: bool,
    /// Do not descend into the `TYPETABLE` subtree (dtype uniquing order is an
    /// implementation detail).
    pub skip_typetable: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_diffs: 20,
            strict: false,
            skip_typetable: false,
        }
    }
}

/// One difference between two trees.
#[derive(Debug, Clone)]
pub struct Diff {
    /// `NETLIST/1:MODULE counter/1:VAR clk[0]` style path (from the first tree).
    pub path: String,
    pub message: String,
    pub line_a: usize,
    pub line_b: usize,
}

impl fmt::Display for Diff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (a:{} b:{}): {}",
            self.path, self.line_a, self.line_b, self.message
        )
    }
}

/// Result of a comparison.
#[derive(Debug, Default)]
pub struct Report {
    pub total: usize,
    pub shown: Vec<Diff>,
}

// ---------------------------------------------------------------- parsing

/// Split `KIND (ID) {loc}rest` / `KIND 0xADDR {loc}rest` into its parts.
fn parse_head(s: &str) -> Option<(String, String, &str)> {
    let kend = s.find(' ')?;
    let kind = &s[..kend];
    if kind.is_empty()
        || !kind
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    {
        return None;
    }
    let mut rest = s[kend..].trim_start_matches(' ');
    let id;
    if let Some(r) = rest.strip_prefix('(') {
        let e = r.find(')')?;
        id = r[..e].to_string();
        rest = &r[e + 1..];
    } else if rest.starts_with("0x") {
        let e = rest.find(' ').unwrap_or(rest.len());
        id = rest[..e].to_string();
        rest = &rest[e..];
    } else {
        return None;
    }
    let rest = rest.trim_start_matches(' ');
    let rest = if rest.starts_with('{') {
        let e = rest.find('}')?;
        &rest[e + 1..]
    } else {
        rest
    };
    // Dumped user pointers (`u4=(FO)`) precede the name field; they carry no structure.
    let mut rest = rest;
    while let Some(r) = rest.strip_prefix(' ') {
        let b = r.as_bytes();
        if b.len() > 3 && b[0] == b'u' && (b'1'..=b'5').contains(&b[1]) && b[2] == b'=' {
            rest = &r[r.find(' ').unwrap_or(r.len())..];
        } else {
            break;
        }
    }
    Some((kind.to_string(), id, rest))
}

/// Replace compiler temporaries (`...__V<anything>`) by `...__V*`.
fn normalise_name(name: &str) -> String {
    // Output-directory paths (CFILE, SCOPE of files...) differ per run: keep the basename.
    let name = match name.rsplit_once('/') {
        Some((_, base)) if !name.starts_with('"') && !base.is_empty() => base,
        _ => name,
    };
    match name.find("__V") {
        Some(i) => format!("{}__V*", &name[..i]),
        None => name.to_string(),
    }
}

/// Collapse raw `0x...` addresses (long hex) and `<e123#>` edit counts.
fn normalise_attrs(s: &str) -> String {
    let mut out = Vec::new();
    for tok in s.split_whitespace() {
        let t = tok.trim_end_matches(',');
        if t.starts_with("0x") && t.len() > 6 {
            out.push("ADDR".to_string());
        } else if (t.starts_with("<e") && t.ends_with('>'))
            || (t.len() > 3 && matches!(&t[..3], "u1=" | "u2=" | "u3=" | "u4="))
        {
            continue;
        } else {
            out.push(tok.to_string());
        }
    }
    out.join(" ")
}

struct Rest {
    dt: Option<String>,
    dt_id: Option<String>,
    name: String,
    attrs: String,
    link: Option<String>,
}

fn parse_rest(rest: &str) -> Rest {
    if let Some(i) = rest.find(" @dt=") {
        let before = &rest[..i];
        let after = &rest[i + 5..];
        // `@dt=<ID>@<summary>`; <ID> is `this`, `(X)` or `0x...`.
        if let Some(at) = after.find('@') {
            let id = &after[..at];
            let r = &after[at + 1..];
            if r.starts_with('(')
                && let Some(e) = r.find(')')
            {
                let summary = &r[..=e];
                let tail = &r[e + 1..];
                let (dt, dt_id) = if id == "this" {
                    (format!("this:{summary}"), None)
                } else {
                    (
                        summary.to_string(),
                        Some(id.trim_matches(['(', ')']).to_string()),
                    )
                };
                // Stitch the tail back (dumpSmall may append e.g. `$[]`).
                let joined = format!("{before}{tail}");
                return finish(&joined, Some(dt), dt_id);
            }
        }
    }
    finish(rest.trim_end(), None, None)
}

fn finish(rest: &str, dt: Option<String>, dt_id: Option<String>) -> Rest {
    let (main, link) = split_link(rest);
    let mut name = String::new();
    let mut attrs = main.to_string();
    if let Some(r) = main.strip_prefix("  ") {
        let r = r.trim_start();
        let end = if r.starts_with('"') {
            // Quoted name: up to the closing unescaped quote.
            let b = r.as_bytes();
            let mut i = 1;
            while i < b.len() && !(b[i] == b'"' && b[i - 1] != b'\\') {
                i += 1;
            }
            (i + 1).min(r.len())
        } else {
            r.find(' ').unwrap_or(r.len())
        };
        name = normalise_name(&r[..end]);
        attrs = r[end..].to_string();
    }
    Rest {
        dt,
        dt_id,
        name,
        attrs: normalise_attrs(&attrs),
        link,
    }
}

fn split_link(s: &str) -> (&str, Option<String>) {
    for arrow in [" <- ", " => ", " -> "] {
        if let Some(i) = s.find(arrow) {
            let target = s[i + arrow.len()..].trim();
            let desc = match parse_head(target) {
                Some((k, _, rest)) => {
                    let r = parse_rest(rest);
                    format!("{}{} {}", arrow.trim(), k, r.name)
                }
                None => format!("{}?", arrow.trim()),
            };
            return (&s[..i], Some(desc));
        }
    }
    (s, None)
}

/// Parse the text of a `.tree` dump.
pub fn parse_tree(text: &str) -> Result<Tree, String> {
    let mut tree = Tree::default();
    let mut stack: Vec<NodeIx> = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        let lineno = lineno + 1;
        let Some(body) = line.strip_prefix("    ") else {
            continue; // header, blank, `\t` dtype tables, "No changes since last dump!"
        };
        // Operand path `1:1:2:` then a single space.
        let mut depth = 0;
        let mut ops = Vec::new();
        let b = body.as_bytes();
        let mut i = 0;
        while i + 1 < b.len() && b[i].is_ascii_digit() && b[i + 1] == b':' {
            ops.push(b[i] - b'0');
            depth += 1;
            i += 2;
        }
        let Some(after) = body[i..].strip_prefix(' ') else {
            continue;
        };
        let Some((kind, id, rest)) = parse_head(after) else {
            continue;
        };
        let r = parse_rest(rest);
        let ix = tree.nodes.len();
        tree.nodes.push(Node {
            kind,
            dt: r.dt,
            dt_id: r.dt_id,
            name: r.name,
            attrs: r.attrs,
            link: r.link,
            children: Vec::new(),
            line: lineno,
        });
        tree.by_id.entry(id).or_insert(ix);
        if depth > stack.len() {
            return Err(format!("line {lineno}: depth {depth} skips a level"));
        }
        stack.truncate(depth);
        if let Some(&p) = stack.last() {
            let op = ops[depth - 1];
            tree.nodes[p].children.push((op, ix));
        } else if ix != 0 {
            return Err(format!("line {lineno}: second root node"));
        }
        stack.push(ix);
    }
    if tree.nodes.is_empty() {
        return Err("no tree nodes found (is this a --dump-tree file?)".into());
    }
    Ok(tree)
}

// ------------------------------------------------------------- comparison

fn label(t: &Tree, n: NodeIx, op: Option<u8>, idx: usize) -> String {
    let node = &t.nodes[n];
    let mut s = String::new();
    if let Some(op) = op {
        s.push_str(&format!("{op}:"));
    }
    s.push_str(&node.kind);
    if !node.name.is_empty() {
        s.push(' ');
        s.push_str(&node.name);
    }
    if op.is_some() {
        s.push_str(&format!("[{idx}]"));
    }
    s
}

struct Cmp<'a> {
    a: &'a Tree,
    b: &'a Tree,
    opts: &'a Options,
    report: Report,
}

impl Cmp<'_> {
    fn push(&mut self, path: &[String], na: NodeIx, nb: NodeIx, message: String) {
        self.report.total += 1;
        if self.report.shown.len() < self.opts.max_diffs {
            self.report.shown.push(Diff {
                path: path.join("/"),
                message,
                line_a: self.a.nodes[na].line,
                line_b: self.b.nodes[nb].line,
            });
        }
    }

    fn node(&mut self, path: &mut Vec<String>, na: NodeIx, nb: NodeIx) {
        let (x, y) = (&self.a.nodes[na], &self.b.nodes[nb]);
        let mut msgs = Vec::new();
        if x.kind != y.kind {
            msgs.push(format!("kind {} vs {}", x.kind, y.kind));
        }
        if x.dt != y.dt {
            msgs.push(format!(
                "dtype {} vs {}",
                x.dt.as_deref().unwrap_or("-"),
                y.dt.as_deref().unwrap_or("-")
            ));
        }
        let (dka, dkb) = (self.a.dtype_kind(na), self.b.dtype_kind(nb));
        if dka != dkb {
            msgs.push(format!(
                "dtype node {} vs {}",
                dka.unwrap_or("-"),
                dkb.unwrap_or("-")
            ));
        }
        if x.name != y.name {
            msgs.push(format!("name {:?} vs {:?}", x.name, y.name));
        }
        if self.opts.strict {
            if x.attrs != y.attrs {
                msgs.push(format!("attrs {:?} vs {:?}", x.attrs, y.attrs));
            }
            if x.link != y.link {
                msgs.push(format!("link {:?} vs {:?}", x.link, y.link));
            }
            let (da, db) = (self.a.dtype_detail(na), self.b.dtype_detail(nb));
            if da != db {
                msgs.push(format!("dtype detail {da:?} vs {db:?}"));
            }
        }
        for m in msgs {
            self.push(path, na, nb, m);
        }
        if x.kind != y.kind {
            return; // children of different kinds are not comparable
        }
        if self.opts.skip_typetable && x.kind == "TYPETABLE" {
            return;
        }
        let ka: Vec<(u8, &str)> = x
            .children
            .iter()
            .map(|&(op, c)| (op, self.a.nodes[c].kind.as_str()))
            .collect();
        let kb: Vec<(u8, &str)> = y
            .children
            .iter()
            .map(|&(op, c)| (op, self.b.nodes[c].kind.as_str()))
            .collect();
        let ops_equal = ka.len() == kb.len() && ka.iter().zip(&kb).all(|(p, q)| p.0 == q.0);
        if !ops_equal {
            let fmt = |v: &[(u8, &str)]| {
                v.iter()
                    .map(|(o, k)| format!("{o}:{k}"))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            self.push(
                path,
                na,
                nb,
                format!("children differ: [{}] vs [{}]", fmt(&ka), fmt(&kb)),
            );
            return;
        }
        let (ca, cb) = (x.children.clone(), y.children.clone());
        for (i, (&(op, ia), &(_, ib))) in ca.iter().zip(cb.iter()).enumerate() {
            path.push(label(self.a, ia, Some(op), i));
            self.node(path, ia, ib);
            path.pop();
        }
    }
}

/// Compare two parsed trees.
pub fn diff_trees(a: &Tree, b: &Tree, opts: &Options) -> Report {
    let mut c = Cmp {
        a,
        b,
        opts,
        report: Report::default(),
    };
    let mut path = vec![label(a, a.root(), None, 0)];
    c.node(&mut path, a.root(), b.root());
    c.report
}

/// Parse and compare two dump texts.
pub fn diff_texts(a: &str, b: &str, opts: &Options) -> Result<Report, String> {
    let ta = parse_tree(a).map_err(|e| format!("first tree: {e}"))?;
    let tb = parse_tree(b).map_err(|e| format!("second tree: {e}"))?;
    Ok(diff_trees(&ta, &tb, opts))
}

// -------------------------------------------------------------------- CLI

const USAGE: &str = "usage: xtask tree-diff <verilator.tree> <carc.tree> [--max N] [--strict] [--skip-typetable]\n       xtask tree-diff <verilator-dump-dir> <carc-dump-dir> [--from-pass N] [options]";

/// Stage name and ordinal of `V<top>_NN_stage.tree`.
fn stage_of(file: &str) -> Option<(u32, String)> {
    let stem = file.strip_suffix(".tree")?;
    let bytes = stem.as_bytes();
    // Find `_<digits>_` after the prefix.
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'_' {
            let d = stem[i + 1..].bytes().take_while(u8::is_ascii_digit).count();
            if d > 0 && stem[i + 1 + d..].starts_with('_') {
                let n = stem[i + 1..i + 1 + d].parse().ok()?;
                return Some((n, stem[i + d + 2..].to_string()));
            }
        }
        i += 1;
    }
    None
}

fn list_stages(dir: &std::path::Path) -> Result<Vec<(u32, String, std::path::PathBuf)>, String> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().to_string();
        if let Some((n, s)) = stage_of(&name) {
            v.push((n, s, e.path()));
        }
    }
    v.sort();
    Ok(v)
}

fn print_report(r: &Report) {
    for d in &r.shown {
        println!("  {d}");
    }
    if r.total > r.shown.len() {
        println!(
            "  ... {} more difference(s) not shown",
            r.total - r.shown.len()
        );
    }
}

pub fn main(args: &[String]) -> ExitCode {
    let mut opts = Options::default();
    let mut from_pass = None;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--strict" => opts.strict = true,
            "--skip-typetable" => opts.skip_typetable = true,
            "--max" | "--from-pass" => {
                let Some(n) = it.next().and_then(|v| v.parse::<usize>().ok()) else {
                    eprintln!("{a} needs a number\n{USAGE}");
                    return ExitCode::from(2);
                };
                if a == "--max" {
                    opts.max_diffs = n;
                } else {
                    from_pass = Some(n as u32);
                }
            }
            s if s.starts_with("--") => {
                eprintln!("unknown option {s}\n{USAGE}");
                return ExitCode::from(2);
            }
            _ => files.push(a.clone()),
        }
    }
    let [fa, fb] = files.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (pa, pb) = (std::path::Path::new(fa), std::path::Path::new(fb));
    if pa.is_dir() && pb.is_dir() {
        return dir_mode(pa, pb, from_pass.unwrap_or(0), &opts);
    }
    if from_pass.is_some() {
        eprintln!("--from-pass needs two dump directories\n{USAGE}");
        return ExitCode::from(2);
    }
    let read = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
    let report = read(fa)
        .and_then(|a| read(fb).map(|b| (a, b)))
        .and_then(|(a, b)| diff_texts(&a, &b, &opts));
    match report {
        Err(e) => {
            eprintln!("tree-diff: {e}");
            ExitCode::from(2)
        }
        Ok(r) if r.total == 0 => {
            println!("trees equal");
            ExitCode::SUCCESS
        }
        Ok(r) => {
            println!("trees differ: {} difference(s)", r.total);
            print_report(&r);
            ExitCode::from(1)
        }
    }
}

fn dir_mode(da: &std::path::Path, db: &std::path::Path, from: u32, opts: &Options) -> ExitCode {
    let (la, lb) = match (list_stages(da), list_stages(db)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("tree-diff: {e}");
            return ExitCode::from(2);
        }
    };
    // Pair the k-th occurrence of each stage name.
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut bad = 0;
    for (n, stage, path) in &la {
        let k = seen.entry(stage.clone()).or_insert(0);
        *k += 1;
        if *n < from {
            continue;
        }
        let Some((_, _, other)) = lb.iter().filter(|(_, s, _)| s == stage).nth(*k - 1) else {
            println!("== {n:03} {stage}: missing in second dump");
            bad += 1;
            continue;
        };
        let text = |p: &std::path::Path| std::fs::read_to_string(p).map_err(|e| e.to_string());
        match text(path)
            .and_then(|a| text(other).map(|b| (a, b)))
            .and_then(|(a, b)| diff_texts(&a, &b, opts))
        {
            Ok(r) if r.total == 0 => println!("== {n:03} {stage}: equal"),
            Ok(r) => {
                println!("== {n:03} {stage}: {} difference(s)", r.total);
                print_report(&r);
                bad += 1;
            }
            Err(e) => {
                println!("== {n:03} {stage}: error {e}");
                bad += 1;
            }
        }
    }
    if bad == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
