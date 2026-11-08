// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Cut one generated `main.rs` into a graph of library crates plus a small binary crate.
//!
//! rustc holds a whole crate in memory (about 190 bytes per source byte, measured on VeeR-EL2)
//! and its type-checking and MIR phases are serial, so a design whose generated source is
//! hundreds of megabytes (Caliptra 420 MB, OpenTitan, XuanTie-C910, NVDLA) is OOM-killed at 20 GB
//! whatever `codegen-units` says. Cargo builds the crates of a graph in parallel and each rustc
//! only holds its own part, so the unit of splitting is a set of top-level items and the graph is
//! the items' own reference graph.
//!
//! The pass lexes the text into top-level items (`modsplit::items`), names them, glues every
//! `impl` to the type it implements (an inherent or trait impl must be in the type's crate),
//! links an item to every top-level name its text mentions, condenses cycles (Tarjan: the
//! strongly connected components come out dependencies first) and packs the components in that
//! order into crates of at most `budget` bytes. `use` items, macros and inner attributes are
//! copied into every crate; each crate imports its dependencies with `use dep::*;`, and every
//! item becomes `pub`. Functions are spread over `pub mod m<k>` blocks like `modsplit` does, so
//! the crate's own LLVM work still runs on all codegen units.
//!
//! Nothing here understands Rust. A reference that is not a plain mention of the item's name
//! (a macro that builds identifiers) would be missed and fail the crate build, and the generator
//! emits none. Items that must stay in the binary (`main`, `#[no_mangle]`, `extern`, `#[used]`)
//! are pinned there; if a library item mentions a pinned one the split is refused and the caller
//! keeps the single crate.
//!
//! Cross-crate calls are not inlined (only `#[inline]` functions are), which costs run time; the
//! caller uses the split only for designs that do not build as one crate.

use crate::modsplit::{items, strip_prefix_attrs};
use std::collections::HashMap;

/// A function this big (an 8 MB `static_eval`, a 2.4 MB ROM `case`) takes tens of minutes and
/// gigabytes at -O1.
pub(crate) const HUGE_FN_BYTES: usize = 1 << 20;

/// Upper bound of the huge functions that still build at the ordinary split opt-level (see
/// [`Lib::mid`]); measured: 4.2 MB at -O1 in 5 minutes and 1.8 GB.
pub(crate) const MID_FN_BYTES: usize = 6 << 20;

/// Huge generated functions that are not hot (error report, scan of the dirty list, the
/// kernel entry): they stay at opt-level 0 whatever their size.
fn is_cold_huge_name(n: &str) -> bool {
    n == "dirty_scan" || n == "dirty_fail" || n == "static_eval" || n == "static_comb"
}

/// One library crate.
pub(crate) struct Lib {
    pub src: String,
    /// Holds a function of at least [`HUGE_FN_BYTES`]: LLVM time and memory grow faster than its
    /// size, so the crate is built with a lower optimisation level.
    pub huge: bool,
    /// `huge`, but every huge function is run-time code (a unit, a cluster) under
    /// [`MID_FN_BYTES`]: LLVM takes minutes, not tens of minutes, at -O1 (XiangShan default: a
    /// 4.2 MB unit, 5 min and 1.8 GB), and the code runs about 3x faster than at opt-level 0.
    /// `CARC_NO_MID_OPT=1` clears it.
    pub mid: bool,
    /// Only start-up code and the model class: built without optimisation. A crate that holds the
    /// model class instantiates the drop glue of the whole `World` (OpenTitan: 39 000 instance
    /// structs), which LLVM's inliner at -O1 blows up to more than 20 GB.
    pub cold: bool,
    /// Indices of the libraries this one imports (all lower than its own index).
    pub deps: Vec<usize>,
}

/// The crate is built at the huge-function opt-level (0): start-up code, or a function over
/// [`HUGE_FN_BYTES`] that is not a run-time function of moderate size.
pub(crate) fn lib_opt_is_huge(l: &Lib) -> bool {
    l.cold || (l.huge && !l.mid)
}

/// Result of [`split`].
pub(crate) struct Split {
    pub libs: Vec<Lib>,
    /// The binary crate's `main.rs`.
    pub main_rs: String,
    /// Libraries the binary imports.
    pub main_deps: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Copied into every crate (`use`, `macro_rules!`, inner attributes, comments).
    Global,
    Fn,
    Type,
    Impl,
    /// `const`, `static`, `mod`, `trait`: moved like a type, referenced by name.
    Other,
}

struct Node<'a> {
    text: &'a str,
    kind: Kind,
    name: Option<String>,
    /// For an `impl`: the implemented type's name.
    target: Option<String>,
    /// More names the item defines (`thread_local!` statics).
    extra: Vec<String>,
    pinned: bool,
    /// Runs once at start-up (`start*`, `real_main`, initialisers) or is the model class: built
    /// without optimisation (see `split`).
    cold: bool,
}

fn ident_len(s: &str) -> usize {
    s.bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
        .count()
}

/// `rest` without `pub`, `pub(crate)`, `pub(super)`.
fn strip_vis(rest: &str) -> &str {
    if let Some(r) = rest.strip_prefix("pub(")
        && let Some((_, r)) = r.split_once(')')
    {
        return r.trim_start();
    }
    rest.strip_prefix("pub ").map_or(rest, str::trim_start)
}

fn name_after<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let r = s.strip_prefix(kw)?.trim_start();
    let n = ident_len(r);
    (n > 0).then(|| &r[..n])
}

/// The implemented type of `impl<..> Trait for Ty<..> {` / `impl Ty {`.
fn impl_target(rest: &str) -> Option<String> {
    let mut t = rest.trim_start();
    t = t.strip_prefix("unsafe ").unwrap_or(t).trim_start();
    t = t.strip_prefix("impl")?.trim_start();
    if t.starts_with('<') {
        let mut d = 0;
        for (i, c) in t.char_indices() {
            match c {
                '<' => d += 1,
                '>' => {
                    d -= 1;
                    if d == 0 {
                        t = t[i + 1..].trim_start();
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    let head = t.split('{').next().unwrap_or(t);
    let ty = match head.split_once(" for ") {
        Some((_, ty)) => ty,
        None => head,
    };
    let ty = ty.trim_start().trim_start_matches(['&', ' ']);
    let ty = ty.strip_prefix("mut ").unwrap_or(ty);
    let n = ident_len(ty);
    (n > 0).then(|| ty[..n].to_string())
}

/// Functions that run once, at start-up or exit.
fn is_cold_fn(n: &str) -> bool {
    n == "real_main"
        || n == "make"
        || n == "start"
        || n.starts_with("start_")
        || n.starts_with("winit_")
        || n.starts_with("consts_")
        || n.starts_with("initi")
        || (n.starts_with("wi") && n.contains("_init_"))
}

fn classify(chunk: &str) -> Node<'_> {
    let (rest, pinned_attr) = strip_prefix_attrs(chunk);
    let mut node = Node {
        text: chunk,
        kind: Kind::Global,
        name: None,
        target: None,
        extra: Vec::new(),
        pinned: pinned_attr,
        cold: false,
    };
    if rest.starts_with("#![") || rest.is_empty() || rest.starts_with(';') {
        return node;
    }
    if chunk.contains("#[used]") || chunk.contains("global_allocator") {
        node.pinned = true;
    }
    let r = strip_vis(rest);
    if r.starts_with("use ") || r.starts_with("macro_rules!") {
        return node;
    }
    let r = r.strip_prefix("unsafe ").unwrap_or(r);
    let mut r = r;
    if let Some(e) = r.strip_prefix("extern") {
        node.pinned = true;
        // `extern "C" fn f`: keep the function's name so references to it are seen
        let e = e.trim_start();
        r = match e.strip_prefix('"').and_then(|x| x.split_once('"')) {
            Some((_, after)) => after.trim_start(),
            None => e,
        };
    }
    let r2 = r
        .strip_prefix("async ")
        .or_else(|| r.strip_prefix("const fn ").map(|_| &r[6..]))
        .unwrap_or(r);
    if let Some(n) = name_after(r2, "fn ") {
        node.kind = Kind::Fn;
        node.cold = is_cold_fn(n);
        node.name = Some(n.to_string());
        if n == "main" {
            node.pinned = true;
        }
        return node;
    }
    for kw in ["struct ", "enum ", "union ", "type "] {
        if let Some(n) = name_after(r, kw) {
            node.kind = Kind::Type;
            node.name = Some(n.to_string());
            return node;
        }
    }
    if r.starts_with("impl") && r[4..].starts_with([' ', '<']) {
        node.kind = Kind::Impl;
        node.target = impl_target(r);
        node.cold = chunk.contains("impl VerilatedModel for ");
        return node;
    }
    for kw in ["const ", "static mut ", "static ", "mod ", "trait "] {
        if let Some(n) = name_after(r, kw) {
            node.kind = Kind::Other;
            node.name = Some(n.to_string());
            return node;
        }
    }
    // `thread_local! { static A: T = ..; }`: the statics are the item's names
    if let Some(m) = r.strip_prefix("thread_local!") {
        let mut names: Vec<String> = Vec::new();
        let mut rest = m;
        while let Some(i) = rest.find("static ") {
            // `&'static str` in a type is a lifetime, not a declaration
            let lifetime = rest[..i].ends_with('\'');
            rest = &rest[i + 7..];
            let n = ident_len(rest);
            if n > 0 && !lifetime {
                names.push(rest[..n].to_string());
            }
        }
        if let Some(first) = names.first().cloned() {
            node.kind = Kind::Other;
            node.name = Some(first);
            node.extra = names;
            return node;
        }
    }
    // unknown: keep it with the binary rather than guessing
    node.kind = Kind::Other;
    node.pinned = true;
    node
}

/// Peel the `mod m<k> { use super::*; .. }` blocks `modsplit` made back into top-level items.
fn flatten_mods(src: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for c in items(src) {
        let (rest, _) = strip_prefix_attrs(c);
        let is_split_mod = strip_vis(rest)
            .strip_prefix("mod m")
            .is_some_and(|r| r.starts_with(|ch: char| ch.is_ascii_digit()))
            && rest.contains("{\nuse super::*;\n");
        if is_split_mod {
            let open = rest.find("{\nuse super::*;\n").unwrap_or(0) + "{\nuse super::*;\n".len();
            let close = rest.rfind('}').unwrap_or(rest.len());
            out.extend(items(&rest[open..close]));
        } else if rest.starts_with("use m") && rest.trim_end().ends_with("::*;") && {
            let n = ident_len(&rest[4..]);
            rest[4..4 + n].len() > 1 && rest[4 + n..].starts_with("::*;")
        } {
            // `use m<k>::*;` of a peeled module
        } else {
            out.push(c);
        }
    }
    out
}

/// `WI<digits>` of a per-instance storage struct or its impl: the instance number.
fn wi_number(chunk: &str) -> Option<(usize, bool)> {
    let (rest, _) = strip_prefix_attrs(chunk);
    let r = strip_vis(rest);
    let (r, is_struct) = match r.strip_prefix("struct ") {
        Some(x) => (x, true),
        None => (r.strip_prefix("impl ")?, false),
    };
    let r = r.trim_start().strip_prefix("WI")?;
    let n = r.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0 && !r[n..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        .then(|| r[..n].parse().ok().map(|v| (v, is_struct)))?
}

/// Instances whose storage struct and impls are identical up to the struct's name (the same
/// Definition with the same parameters; OpenTitan: 39 379 instances, 569 distinct structs) share
/// one type: the later ones become `pub type WI<n> = WI<first>;` and lose their impls
/// (51 MB -> 8 MB on OpenTitan).
fn alias_instance_types(chunks: &[&str]) -> String {
    let mut by_inst: HashMap<usize, (Option<usize>, Vec<usize>)> = HashMap::new();
    for (i, c) in chunks.iter().enumerate() {
        if let Some((n, is_struct)) = wi_number(c) {
            let e = by_inst.entry(n).or_default();
            if is_struct {
                e.0 = Some(i);
            } else {
                e.1.push(i);
            }
        }
    }
    let mut order: Vec<usize> = by_inst.keys().copied().collect();
    order.sort_unstable();
    let mut canon: HashMap<String, usize> = HashMap::new();
    let mut alias_of: HashMap<usize, usize> = HashMap::new(); // chunk index of the struct -> canonical number
    let mut dropped: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for n in order {
        let (Some(si), impls) = &by_inst[&n] else {
            continue;
        };
        let tag = format!("WI{n}");
        let mut key = chunks[*si].trim().replace(&tag, "WI#");
        for &ii in impls {
            key.push('\u{0}');
            key.push_str(&chunks[ii].trim().replace(&tag, "WI#"));
        }
        match canon.get(&key) {
            Some(&c) => {
                alias_of.insert(*si, c);
                dropped.extend(impls.iter().copied());
            }
            None => {
                canon.insert(key, n);
            }
        }
    }
    if alias_of.is_empty() {
        return chunks.concat();
    }
    let mut out = String::with_capacity(chunks.iter().map(|c| c.len()).sum());
    for (i, c) in chunks.iter().enumerate() {
        if dropped.contains(&i) {
            continue;
        }
        if let Some(&canon_n) = alias_of.get(&i) {
            let n = wi_number(c).map_or(0, |x| x.0);
            out.push_str(&format!("\npub type WI{n} = WI{canon_n};\n"));
        } else {
            out.push_str(c);
        }
    }
    out
}

/// Tarjan's strongly connected components, iteratively; components come out dependencies first.
fn sccs(adj: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let n = adj.len();
    let mut index = vec![u32::MAX; n];
    let mut low = vec![0u32; n];
    let mut on = vec![false; n];
    let mut stack: Vec<u32> = Vec::new();
    let mut out: Vec<Vec<u32>> = Vec::new();
    let mut next = 0u32;
    let mut call: Vec<(u32, usize)> = Vec::new();
    for root in 0..n as u32 {
        if index[root as usize] != u32::MAX {
            continue;
        }
        call.push((root, 0));
        while let Some(top) = call.len().checked_sub(1) {
            let (v, ei) = call[top];
            let vu = v as usize;
            if ei == 0 && index[vu] == u32::MAX {
                index[vu] = next;
                low[vu] = next;
                next += 1;
                stack.push(v);
                on[vu] = true;
            }
            if ei < adj[vu].len() {
                call[top].1 += 1;
                let w = adj[vu][ei];
                let wu = w as usize;
                if index[wu] == u32::MAX {
                    call.push((w, 0));
                } else if on[wu] {
                    low[vu] = low[vu].min(index[wu]);
                }
            } else {
                if low[vu] == index[vu] {
                    let mut comp = Vec::new();
                    while let Some(w) = stack.pop() {
                        on[w as usize] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    out.push(comp);
                }
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p as usize] = low[p as usize].min(low[vu]);
                }
            }
        }
    }
    out
}

/// Item text made visible to other crates: `pub(crate)` becomes `pub`, an item without
/// visibility gets `pub`.
fn publish(text: &str, kind: Kind) -> String {
    let t = text.replace("pub(crate)", "pub");
    if kind == Kind::Impl {
        // the methods of an inherent impl are called from other crates; a trait impl's cannot
        // carry a visibility
        let head = t.split('{').next().unwrap_or("");
        if !head.contains(" for ") {
            return t
                .replace("\n    fn ", "\n    pub fn ")
                .replace("\n    unsafe fn ", "\n    pub unsafe fn ");
        }
        return t;
    }
    if kind == Kind::Global {
        return t;
    }
    if strip_prefix_attrs(&t).0.starts_with("thread_local!") {
        // a declaration starts a line (`&'static str` inside a type must stay)
        return t
            .replace("\n    static ", "\n    pub static ")
            .replace("{ static ", "{ pub static ");
    }
    let (rest, _) = strip_prefix_attrs(&t);
    if rest.starts_with("pub ") || rest.starts_with("pub(") {
        return t;
    }
    let at = t.len() - rest.len();
    let mut o = String::with_capacity(t.len() + 4);
    o.push_str(&t[..at]);
    o.push_str("pub ");
    o.push_str(rest);
    o
}

/// Distinct function callees from which a function counts as a caller chunk (`split`).
const CALLER_MIN_CALLEES: usize = 64;

/// Bytes of generated source a call-dense function counts for when crates are packed. rustc's
/// memory follows the number of calls and paths to resolve, not the bytes: the NVDLA chunks of
/// `u123(s);` lines (a call every 14 bytes, 3.5 times the density of unit functions) took 7 GB per
/// 8 MB crate against 2 GB for unit functions. `CARC_FLAT_BUDGET=1` counts plain bytes.
fn weight(nd: &Node) -> usize {
    let n = nd.text.len();
    if nd.kind == Kind::Fn
        && n > 4096
        && std::env::var_os("CARC_FLAT_BUDGET").is_none()
        && nd.text.bytes().filter(|&b| b == b'(').count() * 20 > n
    {
        return n * 3;
    }
    n
}

/// `src` as library crates of at most about `budget` bytes plus a binary crate, or `None` when
/// it is not worth it (fewer than two libraries) or cannot be done (a library item needs
/// something pinned to the binary).
pub(crate) fn split(src: &str, prefix: &str, budget: usize, fn_lines: usize) -> Option<Split> {
    let flat = alias_instance_types(&flatten_mods(src));
    let src = flat.as_str();
    let chunks = items(src);
    let mut nodes: Vec<Node> = chunks.iter().map(|c| classify(c)).collect();
    // a lone `;` (the tail of `static X: T = T { .. };` or `use a::{b};`) joins the item before it:
    // the lexer returns contiguous slices, so the pair is one slice of `src`
    let base = src.as_ptr() as usize;
    let mut merged: Vec<Node> = Vec::with_capacity(nodes.len());
    for nd in nodes.drain(..) {
        if nd.kind == Kind::Global
            && nd.text.trim() == ";"
            && let Some(prev) = merged.last_mut()
        {
            let (po, pl) = (prev.text.as_ptr() as usize - base, prev.text.len());
            let so = nd.text.as_ptr() as usize - base;
            let end = so + nd.text.len();
            if po + pl == so && end <= src.len() && src.is_char_boundary(end) {
                prev.text = &src[po..end];
                continue;
            }
            // not contiguous (a peeled module boundary): the semicolon is lost; refuse
            return None;
        }
        merged.push(nd);
    }
    let nodes = merged;
    // group ids: an impl joins its type's group
    let mut type_group: HashMap<&str, usize> = HashMap::new();
    let mut group_of: Vec<usize> = vec![usize::MAX; nodes.len()];
    let mut n_groups = 0usize;
    for (i, nd) in nodes.iter().enumerate() {
        if nd.kind == Kind::Type
            && let Some(n) = &nd.name
        {
            type_group.entry(n.as_str()).or_insert(n_groups);
            group_of[i] = type_group[n.as_str()];
            if group_of[i] == n_groups {
                n_groups += 1;
            }
        } else if nd.kind != Kind::Global && nd.kind != Kind::Impl {
            group_of[i] = n_groups;
            n_groups += 1;
        }
    }
    for (i, nd) in nodes.iter().enumerate() {
        if nd.kind == Kind::Impl {
            group_of[i] = match nd.target.as_deref().and_then(|t| type_group.get(t)) {
                Some(g) => *g,
                None => {
                    n_groups += 1;
                    n_groups - 1
                }
            };
        }
    }
    let mut gsize = vec![0usize; n_groups];
    let mut gpinned = vec![false; n_groups];
    let mut gnodes: Vec<Vec<usize>> = vec![Vec::new(); n_groups];
    for (i, nd) in nodes.iter().enumerate() {
        let g = group_of[i];
        if g == usize::MAX {
            continue;
        }
        gsize[g] += weight(nd);
        gpinned[g] |= nd.pinned;
        gnodes[g].push(i);
    }
    // name -> groups
    let mut names: HashMap<&str, Vec<u32>> = HashMap::new();
    for (i, nd) in nodes.iter().enumerate() {
        for n in nd.name.iter().chain(nd.extra.iter()) {
            let v = names.entry(n.as_str()).or_default();
            let g = group_of[i] as u32;
            if !v.contains(&g) {
                v.push(g);
            }
        }
    }
    // edges: every identifier of a group's text that names another group
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n_groups];
    for g in 0..n_groups {
        let mut seen: Vec<u32> = Vec::new();
        for &i in &gnodes[g] {
            let b = nodes[i].text.as_bytes();
            let mut p = 0;
            while p < b.len() {
                let c = b[p];
                if c.is_ascii_alphabetic() || c == b'_' {
                    let s = p;
                    while p < b.len() && (b[p].is_ascii_alphanumeric() || b[p] == b'_') {
                        p += 1;
                    }
                    if s > 0 && b[s - 1] == b'.' {
                        continue;
                    }
                    // SAFETY-free: ASCII slice of a valid str
                    if let Some(t) = names.get(&nodes[i].text[s..p]) {
                        for &h in t {
                            if h as usize != g && !seen.contains(&h) {
                                seen.push(h);
                            }
                        }
                    }
                } else if c.is_ascii_digit() {
                    while p < b.len() && (b[p].is_ascii_alphanumeric() || b[p] == b'_') {
                        p += 1;
                    }
                } else if c == b'"' {
                    // a word inside a string literal (`$display("start")`) is not a reference
                    p += 1;
                    while p < b.len() && b[p] != b'"' {
                        p += if b[p] == b'\\' { 2 } else { 1 };
                    }
                    p += 1;
                } else if c == b'/' && b.get(p + 1) == Some(&b'/') {
                    while p < b.len() && b[p] != b'\n' {
                        p += 1;
                    }
                } else {
                    p += 1;
                }
            }
        }
        adj[g] = seen;
    }
    // a library item that needs something pinned to the binary cannot be split
    for g in 0..n_groups {
        if !gpinned[g] && adj[g].iter().any(|&h| gpinned[h as usize]) {
            return None;
        }
    }
    let comps = sccs(&adj);
    let globals: String = nodes
        .iter()
        .filter(|n| n.kind == Kind::Global)
        .map(|n| n.text)
        .collect();
    let mut crate_of = vec![usize::MAX; n_groups];
    let mut crates: Vec<Vec<u32>> = vec![Vec::new()];
    // Types and constants first, functions after: packing in plain dependency order interleaves
    // each function with the frame types it needs, which chains every crate to the one before it
    // and serialises the build (OpenTitan: one rustc at a time). A component is "late" when it
    // holds a function or depends on a late one.
    let mut comp_of = vec![usize::MAX; n_groups];
    for (ci, comp) in comps.iter().enumerate() {
        for &g in comp {
            comp_of[g as usize] = ci;
        }
    }
    // pass 0: types and constants; 1: functions; 2: start-up code and the model class (cold). A
    // component's pass is at least its dependencies'. A cold group is one with a cold member
    // (`start*`, `real_main`, an `impl VerilatedModel`); a component is cold when every group in
    // it is, so the `World` cycle (its impl and `winit_*`) stays with the hot code.
    let gcold: Vec<bool> = gnodes
        .iter()
        .map(|ns| ns.iter().any(|&i| nodes[i].cold))
        .collect();
    // A cold component stays cold unless hot code needs it (`World::new` calls `winit_*`, which
    // call the `wi*_init_*` functions): what hot code depends on is hot, closed over dependencies.
    let pure_cold: Vec<bool> = comps
        .iter()
        .map(|comp| comp.iter().all(|&g| gcold[g as usize]))
        .collect();
    let mut hot_needed = vec![false; comps.len()];
    for ci in (0..comps.len()).rev() {
        // the binary crate (`main`) calls into everything and says nothing about hotness
        if comps[ci].iter().any(|&g| gpinned[g as usize]) {
            continue;
        }
        if !pure_cold[ci] || hot_needed[ci] {
            for &g in &comps[ci] {
                for &h in &adj[g as usize] {
                    let hc = comp_of[h as usize];
                    if hc != ci {
                        hot_needed[hc] = true;
                    }
                }
            }
        }
    }
    let mut pass = vec![0u8; comps.len()];
    for (ci, comp) in comps.iter().enumerate() {
        if pure_cold[ci] && !hot_needed[ci] {
            pass[ci] = 2;
            continue;
        }
        let has_fn = comp.iter().any(|&g| {
            gnodes[g as usize]
                .iter()
                .any(|&i| nodes[i].kind == Kind::Fn)
        });
        let mut p = u8::from(has_fn);
        for &g in comp {
            for &h in &adj[g as usize] {
                let hc = comp_of[h as usize];
                if hc != ci {
                    p = p.max(pass[hc]);
                }
            }
        }
        pass[ci] = p;
    }
    let mut cold_crate: Vec<bool> = vec![false];
    let isolate_huge = std::env::var_os("CARC_NO_ISOLATE_HUGE").is_none();
    for pass_no in 0u8..=2 {
        let mut cur = 0usize;
        if !crates.last().is_some_and(Vec::is_empty) {
            crates.push(Vec::new());
            cold_crate.push(false);
        }
        let mut prev_huge = false;
        for (ci, comp) in comps.iter().enumerate() {
            if pass[ci] != pass_no || comp.iter().any(|&g| gpinned[g as usize]) {
                continue;
            }
            let sz: usize = comp.iter().map(|&g| gsize[g as usize]).sum();
            // A component with a huge function gets a crate of its own (and so does what follows
            // it): the crate is built at opt-level 0 for LLVM's time, and its neighbours (XiangShan
            // mini: 27 000 unit functions beside one 3.5 MB unit) must not be. `CARC_NO_ISOLATE_HUGE=1`
            // keeps the packing by size alone.
            let huge = isolate_huge
                && comp.iter().any(|&g| {
                    gnodes[g as usize]
                        .iter()
                        .any(|&i| nodes[i].kind == Kind::Fn && nodes[i].text.len() >= HUGE_FN_BYTES)
                });
            if cur > 0 && (cur + sz > budget || huge || prev_huge) {
                crates.push(Vec::new());
                cold_crate.push(false);
                cur = 0;
            }
            prev_huge = huge;
            let k = crates.len() - 1;
            for &g in comp {
                crate_of[g as usize] = k;
                crates[k].push(g);
            }
            cold_crate[k] = pass_no == 2;
            cur += sz;
        }
    }
    // A function that only calls hundreds of other functions (the settle / ico chunks: `u1(s);
    // u2(s); ..`) goes into the crate of its latest callee instead of a crate after all of them:
    // the calls are then mostly local. Each distinct cross-crate callee costs rustc about 15 KB
    // (glob import, metadata, extern declaration): 180 000 calls were 6 GB in one crate (NVDLA).
    // Dependents of the group sit in crates at or after its old one, so they still import it.
    // `CARC_NO_CALLER_MOVE=1` keeps the packed placement.
    if std::env::var_os("CARC_NO_CALLER_MOVE").is_none() {
        let is_fn: Vec<bool> = gnodes
            .iter()
            .map(|ns| !ns.is_empty() && ns.iter().all(|&i| nodes[i].kind == Kind::Fn))
            .collect();
        for comp in &comps {
            if comp.len() != 1 {
                continue;
            }
            let g = comp[0] as usize;
            let old = crate_of[g];
            if old == usize::MAX
                || gpinned[g]
                || gcold[g]
                || !is_fn[g]
                || adj[g].iter().filter(|&&h| is_fn[h as usize]).count() < CALLER_MIN_CALLEES
            {
                continue;
            }
            let Some(to) = adj[g]
                .iter()
                .map(|&h| crate_of[h as usize])
                .filter(|&c| c != usize::MAX)
                .max()
            else {
                continue;
            };
            if to < old && cold_crate[to] == cold_crate[old] {
                crates[old].retain(|&x| x as usize != g);
                crates[to].push(g as u32);
                crate_of[g] = to;
            }
        }
    }
    // crates the move emptied are dropped (the others keep their order, so dependencies still
    // come first)
    if crates.iter().any(Vec::is_empty) {
        let mut new_of = vec![usize::MAX; crates.len()];
        let (mut kept, mut kept_cold) = (Vec::new(), Vec::new());
        for (k, c) in std::mem::take(&mut crates).into_iter().enumerate() {
            if !c.is_empty() {
                new_of[k] = kept.len();
                kept.push(c);
                kept_cold.push(cold_crate[k]);
            }
        }
        crates = kept;
        cold_crate = kept_cold;
        for c in crate_of.iter_mut() {
            if *c != usize::MAX {
                *c = new_of[*c];
            }
        }
    }
    while crates.last().is_some_and(Vec::is_empty) {
        crates.pop();
        cold_crate.pop();
    }
    if crates.len() < 2 {
        return None;
    }
    let mut libs = Vec::new();
    let semi: HashMap<usize, &str> = HashMap::new();
    let crate_name = |k: usize| format!("{prefix}_c{k}");
    let build = |gs: &[u32], k_self: Option<usize>| -> (String, Vec<usize>) {
        let mut deps: Vec<usize> = Vec::new();
        for &g in gs {
            for &h in &adj[g as usize] {
                let c = crate_of[h as usize];
                if c != usize::MAX && Some(c) != k_self && !deps.contains(&c) {
                    deps.push(c);
                }
            }
        }
        deps.sort_unstable();
        let mut s = String::with_capacity(globals.len() + 64);
        s.push_str(&globals);
        for d in &deps {
            s.push_str(&format!("\nuse {}::*;", crate_name(*d)));
        }
        s.push('\n');
        (s, deps)
    };
    for (k, gs) in crates.iter().enumerate() {
        let (mut s, deps) = build(gs, Some(k));
        let mut mods: Vec<String> = Vec::new();
        let mut cur_mod = String::new();
        let mut cur_lines = 0usize;
        let mut idxs: Vec<usize> = gs
            .iter()
            .flat_map(|&g| gnodes[g as usize].iter().copied())
            .collect();
        idxs.sort_unstable();
        for i in idxs {
            let nd = &nodes[i];
            let mut t = publish(nd.text, nd.kind);
            if let Some(sm) = semi.get(&i) {
                t.push_str(sm);
            }
            if nd.kind == Kind::Fn && !nd.pinned {
                let lines = t.bytes().filter(|&b| b == b'\n').count() + 1;
                if cur_lines > 0 && cur_lines + lines > fn_lines {
                    mods.push(std::mem::take(&mut cur_mod));
                    cur_lines = 0;
                }
                cur_mod.push_str(&t);
                cur_mod.push('\n');
                cur_lines += lines;
            } else {
                s.push_str(&t);
                s.push('\n');
            }
        }
        if !cur_mod.is_empty() {
            mods.push(cur_mod);
        }
        for m in 0..mods.len() {
            s.push_str(&format!("\npub use m{m}::*;"));
        }
        for (m, body) in mods.iter().enumerate() {
            s.push_str(&format!(
                "\n#[allow(unused_imports)]\npub mod m{m} {{\nuse super::*;\n{body}\n}}\n"
            ));
        }
        let huge = gs.iter().any(|&g| {
            gnodes[g as usize]
                .iter()
                .any(|&i| nodes[i].kind == Kind::Fn && nodes[i].text.len() >= HUGE_FN_BYTES)
        });
        let mid = huge && std::env::var_os("CARC_NO_MID_OPT").is_none() && {
            let mut all_mid = true;
            for &g in gs {
                for &i in &gnodes[g as usize] {
                    let n = &nodes[i];
                    if n.kind == Kind::Fn && n.text.len() >= HUGE_FN_BYTES {
                        all_mid &= n.text.len() < MID_FN_BYTES
                            && !n.name.as_deref().is_some_and(is_cold_huge_name);
                    }
                }
            }
            all_mid
        };
        libs.push(Lib {
            src: s,
            huge,
            mid,
            cold: cold_crate[k],
            deps,
        });
    }
    let pinned: Vec<u32> = (0..n_groups as u32)
        .filter(|&g| gpinned[g as usize])
        .collect();
    let (mut main_rs, main_deps) = build(&pinned, None);
    let mut idxs: Vec<usize> = pinned
        .iter()
        .flat_map(|&g| gnodes[g as usize].iter().copied())
        .collect();
    idxs.sort_unstable();
    for i in idxs {
        main_rs.push_str(nodes[i].text);
        if let Some(sm) = semi.get(&i) {
            main_rs.push_str(sm);
        }
        main_rs.push('\n');
    }
    Some(Split {
        libs,
        main_rs,
        main_deps,
    })
}

#[cfg(test)]
mod tests {
    /// Tests that set generation-time environment variables run one at a time.
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    use super::*;

    fn sample() -> String {
        let mut s = String::from(
            "#![allow(unused)]\nuse std::{fmt, io};\npub struct W { pub a: u8 }\nimpl W {\n    fn new() -> W { W { a: 0 } }\n}\n",
        );
        for i in 0..6 {
            s.push_str(&format!(
                "fn f{i}(w: &mut W) {{\n  w.a = {i};\n  let _ = \"}}\";\n}}\n"
            ));
        }
        s.push_str("fn g(w: &mut W) { f0(w); f5(w); }\nstatic X: W = W { a: 1 };\nfn main() { let mut w = W::new(); g(&mut w); }\n");
        s
    }

    #[test]
    fn splits_by_reference_graph() {
        let sp = split(&sample(), "t", 60, 100).expect("split");
        assert!(sp.libs.len() >= 2, "{}", sp.libs.len());
        // the type and its impl are in one crate, ahead of every function using it
        let w = sp
            .libs
            .iter()
            .position(|l| l.src.contains("pub struct W"))
            .unwrap();
        assert!(sp.libs[w].src.contains("impl W"));
        assert!(!sp.libs.iter().any(|l| l.src.contains("fn main")));
        assert!(sp.main_rs.contains("fn main"));
        for (k, l) in sp.libs.iter().enumerate() {
            assert!(l.deps.iter().all(|&d| d < k), "dependencies come first");
            if k != w && l.src.contains("pub fn f") {
                assert!(l.deps.contains(&w), "a user of W imports its crate");
            }
        }
        assert!(sp.main_deps.contains(&w) || !sp.main_deps.is_empty());
        // every function is pub and every library item is present exactly once
        let all: String = sp.libs.iter().map(|l| l.src.as_str()).collect();
        for i in 0..6 {
            assert_eq!(all.matches(&format!("pub fn f{i}(")).count(), 1, "f{i}");
        }
        assert!(all.contains("pub static X"));
        assert!(all.contains("pub fn new"), "inherent impl methods are pub");
        // `use` with a brace group keeps its semicolon in every crate
        assert!(
            sp.libs
                .iter()
                .all(|l| l.src.contains("use std::{fmt, io};"))
        );
    }

    #[test]
    fn call_dense_functions_count_triple() {
        // 600 functions of 500 calls each (a call every 9 bytes) against the same bytes of plain code
        let dense = |n: usize| {
            let mut s = String::from("pub struct W { pub a: u8 }\n");
            for i in 0..n {
                s.push_str(&format!("pub fn c{i}(w: &mut W) {{\n"));
                for j in 0..800 {
                    s.push_str(&format!("f{}(w);\n", j % 400));
                }
                s.push_str("}\n");
            }
            for j in 0..400 {
                s.push_str(&format!(
                    "pub fn f{j}(w: &mut W) {{ w.a = {}; }}\n",
                    j % 200
                ));
            }
            s.push_str("fn main() {}\n");
            s
        };
        let src = dense(40);
        let budget = 40_000;
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let crates = |flat: bool| {
            unsafe { std::env::set_var("CARC_NO_CALLER_MOVE", "1") };
            if flat {
                unsafe { std::env::set_var("CARC_FLAT_BUDGET", "1") };
            }
            let sp = split(&src, "t", budget, 100_000).expect("split");
            unsafe { std::env::remove_var("CARC_FLAT_BUDGET") };
            unsafe { std::env::remove_var("CARC_NO_CALLER_MOVE") };
            sp.libs.len()
        };
        let (weighted, flat) = (crates(false), crates(true));
        assert!(weighted > flat, "weighted {weighted} crates, flat {flat}");
    }

    #[test]
    fn a_chunk_of_calls_moves_next_to_its_callees() {
        let mut src = String::from("pub struct W { pub a: u8 }\n");
        for j in 0..300 {
            src.push_str(&format!(
                "pub fn f{j}(w: &mut W) {{ w.a = {}; }}\n",
                j % 200
            ));
        }
        for i in 0..6 {
            src.push_str(&format!("pub fn c{i}(w: &mut W) {{\n"));
            for j in 0..300 {
                src.push_str(&format!("f{}(w);\n", (j + i * 7) % 300));
            }
            src.push_str("}\n");
        }
        src.push_str("fn main() {}\n");
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let pure_callers = |off: bool| {
            if off {
                unsafe { std::env::set_var("CARC_NO_CALLER_MOVE", "1") };
            }
            let sp = split(&src, "t", 6_000, 100_000).expect("split");
            unsafe { std::env::remove_var("CARC_NO_CALLER_MOVE") };
            assert!(sp.libs.len() >= 3);
            sp.libs
                .iter()
                .filter(|l| l.src.contains("pub fn c") && !l.src.contains("pub fn f"))
                .count()
        };
        assert!(
            pure_callers(true) > 0,
            "the callers get crates of their own without the move"
        );
        assert_eq!(
            pure_callers(false),
            0,
            "a caller shares a crate with callees"
        );
    }

    #[test]
    fn refuses_when_a_library_item_needs_the_binary() {
        let s = "struct W { a: u8 }\n#[no_mangle]\npub extern \"C\" fn ex() {}\nfn f(w: W) { ex(); }\nfn main() {}\n";
        assert!(split(s, "t", 1, 100).is_none());
    }

    #[test]
    fn identical_instance_structs_share_one_type() {
        let mk = |n: usize, init: u8| {
            format!(
                "\npub struct WI{n} {{\n    pub s0: u8,\n}}\nimpl WI{n} {{\n    pub fn new() -> Self {{\n        WI{n} {{ s0: {init} }}\n    }}\n}}\n"
            )
        };
        let src = format!("{}{}{}{}", mk(1, 0), mk(2, 0), mk(3, 7), mk(4, 0));
        let ch = items(&src);
        let out = alias_instance_types(&ch);
        assert!(
            out.contains("pub type WI2 = WI1;") && out.contains("pub type WI4 = WI1;"),
            "{out}"
        );
        assert!(
            out.contains("pub struct WI3"),
            "a different initialiser keeps its own type"
        );
        assert_eq!(out.matches("impl WI").count(), 2, "{out}");
    }

    #[test]
    fn thread_local_statics_are_named_items() {
        let s = "struct W;\nthread_local! {\n    static WARNS: std::cell::RefCell<&'static str> = const { std::cell::RefCell::new(\"\") };\n}\nfn f() { WARNS.with(|w| {}); }\nfn g() { f(); }\nfn main() {}\n";
        let sp = split(s, "t", 10, 100).expect("split");
        let all: String = sp.libs.iter().map(|l| l.src.as_str()).collect();
        assert!(
            all.contains("pub static WARNS") && all.contains("&'static str"),
            "{all}"
        );
        assert!(!sp.main_rs.contains("thread_local"));
    }

    #[test]
    fn a_crate_with_a_huge_function_is_marked() {
        let mut s = String::from(
            "pub struct W { pub a: u8 }\nfn small(w: &mut W) { w.a = 1; }\nfn big(w: &mut W) {\n",
        );
        for _ in 0..(HUGE_FN_BYTES / 10 + 10) {
            s.push_str("  w.a = 7;\n");
        }
        s.push_str("}\nfn main() {}\n");
        let sp = split(&s, "t", 1 << 20, 100_000)
            .unwrap_or_else(|| panic!("no split of {} bytes", s.len()));
        let flagged: Vec<bool> = sp.libs.iter().map(|l| l.huge).collect();
        assert!(
            flagged.contains(&true) && flagged.contains(&false),
            "{flagged:?}"
        );
        assert!(
            sp.libs
                .iter()
                .filter(|l| l.huge)
                .all(|l| l.src.contains("pub fn big"))
        );
    }

    /// A huge function gets a crate of its own, so the small functions beside it are not built at
    /// the huge-function opt-level (XiangShan mini: 27 000 unit functions next to one 3.5 MB unit).
    /// Red first: with `CARC_NO_ISOLATE_HUGE=1` they share the crate.
    #[test]
    fn a_huge_function_does_not_drag_its_neighbours() {
        let mut s = String::from("pub struct W { pub a: u8 }\n");
        for i in 0..8 {
            s.push_str(&format!("pub fn small{i}(w: &mut W) {{ w.a = {i}; }}\n"));
        }
        s.push_str("pub fn big(w: &mut W) {\n");
        for _ in 0..(HUGE_FN_BYTES / 10 + 10) {
            s.push_str("  w.a = 7;\n");
        }
        s.push_str("}\npub fn tail(w: &mut W) { w.a = 9; }\nfn main() {}\n");
        let sp = split(&s, "t", 1 << 30, 100_000).expect("split");
        let huge: Vec<&Lib> = sp.libs.iter().filter(|l| l.huge).collect();
        assert_eq!(huge.len(), 1);
        assert!(
            huge[0].src.contains("pub fn big") && !huge[0].src.contains("pub fn small0"),
            "the huge crate also holds small functions"
        );
    }

    fn big_fn(name: &str, mib: f64) -> String {
        let mut s = format!("pub fn {name}(w: &mut W) {{\n");
        for _ in 0..((mib * (1 << 20) as f64) as usize / 10 + 10) {
            s.push_str("  w.a = 7;\n");
        }
        s.push_str("}\n");
        s
    }

    /// A unit between 1 MiB and `MID_FN_BYTES` is built at the ordinary opt-level (v8-o0: the hot
    /// units of XiangShan default sat at opt-level 0, 3x slower); a bigger one, and the cold
    /// scans, stay at 0. Red first: `CARC_NO_MID_OPT=1` (not set here) / before this change every
    /// huge crate was at 0.
    #[test]
    fn a_moderately_huge_unit_is_not_built_at_opt_level_0() {
        for (name, mib, at0) in [
            ("u0_5", 1.5, false),
            ("u0_6", 4.2, false),
            ("u0_7", 7.0, true),
            ("dirty_scan", 1.5, true),
        ] {
            let mut s = String::from("pub struct W { pub a: u8 }\n");
            s.push_str(&big_fn(name, mib));
            s.push_str("fn main() {}\n");
            let sp = split(&s, "t", 1 << 30, 100_000).expect("split");
            let l = sp
                .libs
                .iter()
                .find(|l| l.src.contains(&format!("pub fn {name}")))
                .expect("crate");
            assert!(l.huge, "{name}");
            assert_eq!(lib_opt_is_huge(l), at0, "{name} at opt-level 0");
        }
    }

    #[test]
    fn start_up_code_and_the_model_class_are_cold() {
        let mut s = String::from(
            "pub struct W { pub a: u8 }\nstruct Vtop { w: W }\nimpl VerilatedModel for Vtop { fn name(&self) -> u8 { start(&mut W { a: 0 }); 1 } }\n",
        );
        for i in 0..4 {
            s.push_str(&format!("fn p{i}(w: &mut W) {{ w.a = {i}; }}\n"));
        }
        s.push_str("fn start(w: &mut W) { p0(w); p1(w); p2(w); p3(w); }\nfn real_main() { start(&mut W { a: 0 }); }\nfn main() { real_main(); }\n");
        let sp = split(&s, "t", 40, 100).expect("split");
        let cold: Vec<&Lib> = sp.libs.iter().filter(|l| l.cold).collect();
        assert!(!cold.is_empty());
        assert!(
            cold.iter().all(|l| !l.src.contains("pub fn p0")),
            "hot code stays out of the cold crate"
        );
        assert!(
            cold.iter().any(|l| l.src.contains("pub fn start")),
            "start-up is cold"
        );
        assert!(
            cold.iter()
                .any(|l| l.src.contains("impl VerilatedModel for Vtop"))
        );
        assert!(
            sp.libs
                .iter()
                .filter(|l| !l.cold)
                .any(|l| l.src.contains("pub fn p0"))
        );
        for (k, l) in sp.libs.iter().enumerate() {
            assert!(l.deps.iter().all(|&d| d < k), "dependencies come first");
        }
    }

    #[test]
    fn words_in_strings_are_not_references() {
        let s = "struct W { a: u8 }\nfn start(w: &mut W) { p0(w); }\nfn p0(w: &mut W) { println!(\"start {}\", w.a); }\nfn main() { start(&mut W { a: 0 }); }\n";
        let sp = split(s, "t", 10, 100).expect("split");
        let hot = sp
            .libs
            .iter()
            .find(|l| l.src.contains("pub fn p0"))
            .expect("p0");
        let st = sp
            .libs
            .iter()
            .find(|l| l.src.contains("pub fn start"))
            .expect("start");
        assert!(
            !std::ptr::eq(hot, st),
            "p0 mentions \"start\" only in a string: no cycle"
        );
    }

    #[test]
    fn peels_modsplit_modules() {
        let s = "use a::b;\nstruct S;\nuse m0::*;\n#[allow(unused_imports)]\nmod m0 {\nuse super::*;\npub(crate) fn p(s: &S) {}\n}\nfn main() {}\n";
        let c = flatten_mods(s);
        assert!(c.iter().any(|x| x.contains("fn p(")));
        assert!(!c.iter().any(|x| x.trim_start().starts_with("use m0")));
        assert!(!c.iter().any(|x| x.contains("mod m0")));
    }
}
