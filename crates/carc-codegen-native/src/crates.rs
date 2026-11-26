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

/// A function this big makes its crate a [`Lib::big`] one.
pub(crate) const BIG_FN_BYTES: usize = 384 << 10;

/// Upper bound of the huge functions that still build at the ordinary split opt-level (see
/// [`Lib::mid`]); measured: 4.2 MB at -O1 in 5 minutes and 1.8 GB.
pub(crate) const MID_FN_BYTES: usize = 6 << 20;

/// A function, or an `impl` (the constructor of the state struct: XiangShan four-state, `D0::new` is a 17 MB struct
/// literal, 354 s at -O1 and 5 s at -O0), of at least [`HUGE_FN_BYTES`]. `CARC_NO_HUGE_IMPL=1` counts functions only.
fn is_huge_item(n: &Node) -> bool {
    n.text.len() >= HUGE_FN_BYTES
        && (n.kind == Kind::Fn
            || (n.kind == Kind::Impl && std::env::var_os("CARC_NO_HUGE_IMPL").is_none()))
}

/// Huge generated functions that are not hot (the error report, the scan of the dirty
/// list: 0.1 % of the run time): they stay at opt-level 0 whatever their size.
fn is_cold_huge_name(n: &str) -> bool {
    n == "dirty_scan" || n == "dirty_scan_go" || n == "dirty_fail"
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
    /// Holds only the four-state bodies of units (`split_xs`): built at a lower opt-level, beside the hot code.
    pub low: bool,
    /// Holds a function or impl of at least [`BIG_FN_BYTES`] (384 KB) (and no [`HUGE_FN_BYTES`] one): LLVM's -O2 pipeline is
    /// super-linear in function size (XiangShan four-state, one 544 KB dynamic process: 840 s at -O2, 49 s at -O1, same
    /// crate), so the crate is built at opt-level 1 when the design's default is higher. `CARC_NO_BIG_OPT=1` clears it.
    pub big: bool,
    /// Indices of the libraries this one imports (all lower than its own index).
    pub deps: Vec<usize>,
}

/// A design of at least this much generated source (NVDLA at the LRM default: 1.98 GB; two-state: 462 MB) is built with the lower
/// [`BIG_FN_BYTES_GIANT`]: its build time is the rustc time of the slowest crates, not the speed of its hot code.
pub(crate) const GIANT_DESIGN_BYTES: usize = 256 << 20;

/// [`BIG_FN_BYTES`] for a [`GIANT_DESIGN_BYTES`] design. NVDLA four-state, instrumented step at -O2: the crate of a 300 KB function
/// (`n_c96`) took more than 25 minutes and 6 GB, its neighbour with a 284 KB one more than 14 minutes, at -O1 the same crate
/// 35 s (docs/spikes/v10-big.md); 222 KB crates took 8 minutes and more.
pub(crate) const BIG_FN_BYTES_GIANT: usize = 128 << 10;

/// Is a design of `total` bytes of generated items a [`GIANT_DESIGN_BYTES`] one (`CARC_GIANT_DESIGN_BYTES` overrides the limit)?
/// Lane v11: the last crate split was of a [`GIANT_DESIGN_BYTES`] design (the self-profile step builds its instrumented model with
/// the large code model then: NVDLA's instrumented code is more than 2 GB).
static GIANT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Was the last generated design a giant one?
pub fn last_design_giant() -> bool {
    GIANT.load(std::sync::atomic::Ordering::Relaxed)
}

fn is_giant(total: usize) -> bool {
    total
        >= std::env::var("CARC_GIANT_DESIGN_BYTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(GIANT_DESIGN_BYTES)
}

/// A dynamic process (`p<N>`) of a giant design that is this big is built at opt-level 0 like the huge functions above
/// [`MID_FN_BYTES`]: XiangShan mini, `p3762` of 2.9 MB (crate `n_c58`, 23 MB): over 30 minutes at -O1 in LLVM's live-interval
/// analysis, one thread, in each of the two build steps (a 4.2 MB static unit took 5 minutes at -O1).
pub(crate) const PROC_O0_BYTES_GIANT: usize = 2 << 20;

/// `p<N>`: the name of the function of a dynamic (event-driven) process.
fn is_proc_name(n: &str) -> bool {
    n.strip_prefix('p')
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()))
}

/// [`BIG_FN_BYTES`] (or [`BIG_FN_BYTES_GIANT`] for a design of `total` bytes of generated items), or `CARC_BIG_FN_BYTES`.
fn big_fn_bytes(total: usize) -> usize {
    std::env::var("CARC_BIG_FN_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if is_giant(total) {
            BIG_FN_BYTES_GIANT
        } else {
            BIG_FN_BYTES
        })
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
    // `static_settle` runs once, from `start`, and so do its `setchunk_<n>` / `setcchunk_<n>` chunks
    // (OpenTitan: 218 + 138 chunks of 17 KB that LLVM at -O2 spent 30 s on, inlining the units
    // under them). `wi<n>_new` builds the storage struct of an instance once.
    // `CARC_NO_COLD_SETTLE=1` leaves them hot.
    let settle = n == "static_settle" || n.starts_with("setchunk_") || n.starts_with("setcchunk_");
    let ctor = n
        .strip_prefix("wi")
        .and_then(|r| r.strip_suffix("_new"))
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    ((settle || ctor) && std::env::var_os("CARC_NO_COLD_SETTLE").is_none())
        || n == "real_main"
        || n == "make"
        || n == "start"
        || n.starts_with("start_")
        || n.starts_with("winit_")
        || n.starts_with("consts_")
        || n.starts_with("initi")
        || (n.starts_with("wi") && n.contains("_init_"))
}

/// The `use` lines importing `names` from crate `krate`. A name whose item carries `#[cfg(carc_xres)]` (the X-residency recorder's
/// tables, `stat.rs`) is imported by a line of its own with the same attribute: a plain import of it fails in the normal build,
/// where the item is configured out (BlackParrot 1x1: `no XR_VARS in the root`).
fn use_lines<'a>(
    krate: &str,
    names: impl Iterator<Item = &'a str>,
    gated: &std::collections::HashSet<&str>,
) -> String {
    let (mut plain, mut cfg) = (Vec::new(), Vec::new());
    for n in names {
        if gated.contains(n) {
            cfg.push(n);
        } else {
            plain.push(n);
        }
    }
    let mut s = String::new();
    if !plain.is_empty() {
        s.push_str(&format!("\nuse {krate}::{{\n{}\n}};", plain.join(",\n")));
    }
    for n in cfg {
        s.push_str(&format!("\n#[cfg(carc_xres)]\nuse {krate}::{n};"));
    }
    s
}

/// The names of the items that only exist under `--cfg carc_xres`.
fn xres_gated<'a>(nodes: &'a [Node<'a>]) -> std::collections::HashSet<&'a str> {
    nodes
        .iter()
        .filter(|n| n.text.trim_start().starts_with("#[cfg(carc_xres)]"))
        .flat_map(|n| {
            n.name
                .as_deref()
                .into_iter()
                .chain(n.extra.iter().map(String::as_str))
        })
        .collect()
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

/// Item text made visible to other crates when `public`: `pub(crate)` becomes `pub`, an item without
/// visibility gets `pub`. Otherwise the item as it is: the crate-local visibility it had in the single
/// crate, so rustc neither exports it (metadata) nor keeps it as an external symbol.
fn publish_as(text: &str, kind: Kind, public: bool) -> String {
    if !public {
        // a function is moved into a `pub mod m<k>` of its crate: the other modules and the root
        // reach it only when it is at least `pub(crate)` (`make`, called by the model class)
        let (rest, _) = strip_prefix_attrs(text);
        if kind == Kind::Fn && !rest.starts_with("pub") {
            let at = text.len() - rest.len();
            return format!("{}pub(crate) {}", &text[..at], rest);
        }
        return text.to_string();
    }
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

/// A group of components that is packed into one crate as a whole, with the component that roots it.
struct Piece {
    root: usize,
    members: Vec<usize>,
}

/// Cut the eligible components (`dep_comps[c]` = the components `c` needs) into trees of at most
/// about `budget` bytes. A component that exactly one other component needs (and neither is huge)
/// hangs under that caller; the others are roots. Bottom-up, a subtree that outgrows the budget
/// closes its largest children as pieces of their own. Edges between pieces only run from a piece
/// to the root of another one, and the root of the callee is a strictly lower level than the root
/// of the caller, so pieces packed in level order give crates that depend on earlier crates only,
/// and a chunk's crate holds its units: the crate graph is shallow and wide, not a chain.
fn tree_pieces(
    dep_comps: &[Vec<u32>],
    eligible: &[bool],
    huge: &[bool],
    cold: &[bool],
    size: &[usize],
    budget: usize,
) -> Vec<Piece> {
    const NONE: u32 = u32::MAX;
    const MANY: u32 = u32::MAX - 1;
    let n = dep_comps.len();
    // unique caller of every component (any caller counts, eligible or not)
    let mut caller = vec![NONE; n];
    for (c, deps) in dep_comps.iter().enumerate() {
        for &d in deps {
            let slot = &mut caller[d as usize];
            *slot = if *slot == NONE { c as u32 } else { MANY };
        }
    }
    let parent = |c: usize| -> Option<usize> {
        let p = caller[c];
        (p != NONE
            && p != MANY
            && eligible[c]
            && eligible[p as usize]
            && !huge[c]
            && !huge[p as usize]
            && cold[c] == cold[p as usize])
            .then_some(p as usize)
    };
    let mut attached: Vec<Vec<u32>> = vec![Vec::new(); n];
    for c in 0..n {
        if let Some(p) = parent(c) {
            attached[p].push(c as u32);
        }
    }
    let mut unplaced = vec![0usize; n];
    let mut pieces: Vec<Piece> = Vec::new();
    let close = |root: usize, attached: &mut Vec<Vec<u32>>| -> Piece {
        let mut members = Vec::new();
        let mut stack = vec![root];
        while let Some(x) = stack.pop() {
            members.push(x);
            stack.extend(
                std::mem::take(&mut attached[x])
                    .into_iter()
                    .map(|y| y as usize),
            );
        }
        Piece { root, members }
    };
    // components come dependencies first, so a component's children are done before it
    for c in 0..n {
        if !eligible[c] {
            continue;
        }
        let mut total = size[c]
            + attached[c]
                .iter()
                .map(|&d| unplaced[d as usize])
                .sum::<usize>();
        if total > budget {
            let mut kids = std::mem::take(&mut attached[c]);
            kids.sort_by_key(|&d| std::cmp::Reverse(unplaced[d as usize]));
            let mut keep = Vec::new();
            for d in kids {
                if total > budget {
                    total -= unplaced[d as usize];
                    let piece = close(d as usize, &mut attached);
                    pieces.push(piece);
                } else {
                    keep.push(d);
                }
            }
            attached[c] = keep;
        }
        unplaced[c] = total;
        if parent(c).is_none() {
            let piece = close(c, &mut attached);
            pieces.push(piece);
        }
    }
    pieces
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
    // Level of a component: the longest chain of components below it (`comps` has dependencies
    // first). Components of one level are independent of each other, so crates packed in level order
    // are too and cargo builds them side by side. Packed in plain dependency order the crates form a
    // chain (each one imports the one before) and rustc's serial front end runs one crate at a time
    // (OpenTitan: 175 s of the 194 s cargo build; XiangShan mini: 225 s against 100 s of CPU/6).
    // `CARC_NO_LEVEL_PACK=1` keeps the dependency order.
    let level_pack = std::env::var_os("CARC_NO_LEVEL_PACK").is_none();
    let mut level = vec![0u32; comps.len()];
    for (ci, comp) in comps.iter().enumerate() {
        let mut l = 0u32;
        for &g in comp {
            for &h in &adj[g as usize] {
                let hc = comp_of[h as usize];
                if hc != ci {
                    l = l.max(level[hc] + 1);
                }
            }
        }
        level[ci] = l;
    }
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        let maxl = level.iter().copied().max().unwrap_or(0) as usize;
        let mut hist = vec![(0usize, 0usize); maxl + 1];
        for (ci, comp) in comps.iter().enumerate() {
            if pass[ci] == 1 {
                let b: usize = comp.iter().map(|&g| gsize[g as usize]).sum();
                hist[level[ci] as usize].0 += 1;
                hist[level[ci] as usize].1 += b;
            }
        }
        let shown: Vec<String> = hist
            .iter()
            .enumerate()
            .filter(|(_, h)| h.0 > 0)
            .map(|(l, h)| format!("L{l}:{}x/{}K", h.0, h.1 >> 10))
            .collect();
        eprintln!("carc-native: split levels (functions): {}", shown.join(" "));
    }
    let mut order: Vec<usize> = (0..comps.len()).collect();
    if level_pack {
        order.sort_by_key(|&ci| (level[ci], ci));
    }
    let comp_huge: Vec<bool> = comps
        .iter()
        .map(|comp| {
            isolate_huge
                && comp
                    .iter()
                    .any(|&g| gnodes[g as usize].iter().any(|&i| is_huge_item(&nodes[i])))
        })
        .collect();
    let comp_size: Vec<usize> = comps
        .iter()
        .map(|comp| comp.iter().map(|&g| gsize[g as usize]).sum())
        .collect();
    let comp_pinned: Vec<bool> = comps
        .iter()
        .map(|comp| comp.iter().any(|&g| gpinned[g as usize]))
        .collect();
    // Function components that only one other component calls travel with their caller: the unit
    // functions of a chunk are cut into the chunk's crate, so the crates are independent trees and
    // rustc builds them side by side (see `tree_pieces`). `CARC_NO_TREE_PACK=1` packs components one by
    // one in level order.
    let tree_pack = level_pack && std::env::var_os("CARC_NO_TREE_PACK").is_none();
    let level_cut_on = std::env::var_os("CARC_NO_LEVEL_CUT").is_none();
    for pass_no in 0u8..=2 {
        let mut cur = 0usize;
        if !crates.last().is_some_and(Vec::is_empty) {
            crates.push(Vec::new());
            cold_crate.push(false);
        }
        let mut prev_huge = false;
        let units: Vec<(Vec<usize>, u32, bool)> = if pass_no == 1 && tree_pack {
            let dep_comps: Vec<Vec<u32>> = comps
                .iter()
                .enumerate()
                .map(|(ci, comp)| {
                    let mut v: Vec<u32> = Vec::new();
                    for &g in comp {
                        for &h in &adj[g as usize] {
                            let hc = comp_of[h as usize];
                            if hc != ci {
                                v.push(hc as u32);
                            }
                        }
                    }
                    v.sort_unstable();
                    v.dedup();
                    v
                })
                .collect();
            let eligible: Vec<bool> = (0..comps.len())
                .map(|ci| pass[ci] == 1 && !comp_pinned[ci])
                .collect();
            let mut pieces = tree_pieces(
                &dep_comps, &eligible, &comp_huge, &pure_cold, &comp_size, budget,
            );
            pieces.sort_by_key(|p| (level[p.root], pure_cold[p.root], p.root));
            pieces
                .into_iter()
                .map(|p| (p.members, level[p.root], pure_cold[p.root]))
                .collect()
        } else {
            order
                .iter()
                .filter(|&&ci| pass[ci] == pass_no && !comp_pinned[ci])
                .map(|&ci| (vec![ci], level[ci], pass_no == 2))
                .collect()
        };
        let mut cur_level = 0u32;
        let mut level_bytes: HashMap<u32, usize> = HashMap::new();
        for (unit, ulevel, _) in &units {
            *level_bytes.entry(*ulevel).or_default() +=
                unit.iter().map(|&ci| comp_size[ci]).sum::<usize>();
        }
        let mut cur_cold = pass_no == 2;
        for (unit, ulevel, ucold) in units {
            let sz: usize = unit.iter().map(|&ci| comp_size[ci]).sum();
            // A component with a huge function gets a crate of its own (and so does what follows
            // it): the crate is built at opt-level 0 for LLVM's time, and its neighbours (XiangShan
            // mini: 27 000 unit functions beside one 3.5 MB unit) must not be. `CARC_NO_ISOLATE_HUGE=1`
            // keeps the packing by size alone.
            let huge = unit.iter().any(|&ci| comp_huge[ci]);
            // A crate that mixes two levels imports the crates of the lower one and so waits for
            // all of them; closing it at the level boundary keeps the crates of one level
            // independent of each other (`CARC_NO_LEVEL_CUT=1` fills crates by size alone).
            let level_cut = level_pack
                && level_cut_on
                && ulevel != cur_level
                && cur + level_bytes.get(&ulevel).copied().unwrap_or(0) > budget;
            if cur > 0 && (cur + sz > budget || huge || prev_huge || level_cut || ucold != cur_cold)
            {
                crates.push(Vec::new());
                cold_crate.push(false);
                cur = 0;
            }
            cur_level = ulevel;
            cur_cold = ucold;
            prev_huge = huge;
            let k = crates.len() - 1;
            for &ci in &unit {
                for &g in &comps[ci] {
                    crate_of[g as usize] = k;
                    crates[k].push(g);
                }
            }
            cold_crate[k] = ucold;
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
        // A move makes the target crate import every crate its callees sit in. Chunks call the units in
        // numbering order, so the unit crates fill up in that order and each moved chunk made crate k import
        // crate k-1: the crates formed a chain and cargo built them one after the other (XiangShan mini: a
        // critical chain of 88 of 139 MB two-state, 235 of 537 MB four-state; 47 MB two-state without the move).
        // A move is therefore taken only while the critical chain (bytes) stays what the packed placement
        // had. `CARC_CALLER_MOVE_ALL=1` takes every move (the old rule).
        let chain_guard = std::env::var_os("CARC_CALLER_MOVE_ALL").is_none();
        let nc = crates.len();
        let mut cbytes: Vec<usize> = crates
            .iter()
            .map(|gs| gs.iter().map(|&g| gsize[g as usize]).sum())
            .collect();
        let mut cdeps: Vec<Vec<usize>> = vec![Vec::new(); nc];
        if chain_guard {
            for (k, gs) in crates.iter().enumerate() {
                for &g in gs {
                    for &h in &adj[g as usize] {
                        let c = crate_of[h as usize];
                        if c != usize::MAX && c != k && !cdeps[k].contains(&c) {
                            cdeps[k].push(c);
                        }
                    }
                }
            }
        }
        // longest chain of bytes through crates `from..` (dependencies have lower indices)
        let chain_of =
            |cdeps: &[Vec<usize>], cbytes: &[usize], path: &mut Vec<usize>, from: usize| {
                for k in from..cdeps.len() {
                    let m = cdeps[k]
                        .iter()
                        .filter(|&&d| d < k)
                        .map(|&d| path[d])
                        .max()
                        .unwrap_or(0);
                    path[k] = m + cbytes[k];
                }
            };
        let mut path = vec![0usize; nc];
        chain_of(&cdeps, &cbytes, &mut path, 0);
        let limit = path.iter().copied().max().unwrap_or(0);
        let mut kept_back = 0usize;
        let mut kept_kinds: std::collections::BTreeMap<String, usize> = Default::default();
        let mut moved_kinds: std::collections::BTreeMap<String, usize> = Default::default();
        let kind_of = |g: usize| -> String {
            gnodes[g]
                .first()
                .and_then(|&i| nodes[i].name.as_deref())
                .unwrap_or("?")
                .trim_end_matches(|c: char| c.is_ascii_digit() || c == '_')
                .to_string()
        };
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
                if chain_guard {
                    let mut add: Vec<usize> = adj[g]
                        .iter()
                        .map(|&h| crate_of[h as usize])
                        .filter(|&c| c != usize::MAX && c != to && !cdeps[to].contains(&c))
                        .collect();
                    add.sort_unstable();
                    add.dedup();
                    let old_deps = cdeps[to].clone();
                    cdeps[to].extend(add);
                    cbytes[to] += gsize[g];
                    cbytes[old] -= gsize[g];
                    let mut np = path.clone();
                    chain_of(&cdeps, &cbytes, &mut np, to);
                    if np.iter().copied().max().unwrap_or(0) > limit {
                        cdeps[to] = old_deps;
                        cbytes[to] -= gsize[g];
                        cbytes[old] += gsize[g];
                        kept_back += 1;
                        *kept_kinds.entry(kind_of(g)).or_default() += 1;
                        continue;
                    }
                    path = np;
                }
                *moved_kinds.entry(kind_of(g)).or_default() += 1;
                crates[old].retain(|&x| x as usize != g);
                crates[to].push(g as u32);
                crate_of[g] = to;
            }
        }
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: caller move: {kept_back} chunks stay {kept_kinds:?} (they would lengthen the crate chain past {} MB); moved {moved_kinds:?}",
                limit >> 20
            );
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
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        let mut deps_of: Vec<Vec<usize>> = vec![Vec::new(); crates.len()];
        for (k, gs) in crates.iter().enumerate() {
            for &g in gs {
                for &h in &adj[g as usize] {
                    let c = crate_of[h as usize];
                    if c != usize::MAX && c != k && !deps_of[k].contains(&c) {
                        deps_of[k].push(c);
                    }
                }
            }
        }
        if std::env::var_os("CARC_SPLIT_DEBUG").is_some() {
            for (k, gs) in crates.iter().enumerate() {
                for &d in deps_of[k].iter().filter(|&&d| d + 1 == k || d + 2 == k) {
                    let mut ex: Vec<String> = Vec::new();
                    for &g in gs {
                        for &h in &adj[g as usize] {
                            if crate_of[h as usize] == d && ex.len() < 4 {
                                let nm = |x: u32| {
                                    gnodes[x as usize]
                                        .first()
                                        .and_then(|&i| nodes[i].name.clone())
                                        .unwrap_or_default()
                                };
                                ex.push(format!(
                                    "{}(L{},{}B)<-{}",
                                    nm(h),
                                    level[comp_of[h as usize]],
                                    gsize[h as usize],
                                    nm(g)
                                ));
                            }
                        }
                    }
                    eprintln!("carc-split: c{k} -> c{d}: {}", ex.join(", "));
                }
            }
        }
        // critical path in bytes (a crate waits for the whole chain of its dependencies)
        let bytes: Vec<usize> = crates
            .iter()
            .map(|gs| gs.iter().map(|&g| gsize[g as usize]).sum())
            .collect();
        let mut path = vec![0usize; crates.len()];
        for k in 0..crates.len() {
            let m = deps_of[k]
                .iter()
                .filter(|&&d| d < k)
                .map(|&d| path[d])
                .max()
                .unwrap_or(0);
            path[k] = m + bytes[k];
        }
        let total: usize = bytes.iter().sum();
        eprintln!(
            "carc-native: crate split: {} crates, {} MB, critical chain {} MB, level-pack {}",
            crates.len(),
            total >> 20,
            path.iter().max().copied().unwrap_or(0) >> 20,
            level_pack
        );
    }
    let mut libs = Vec::new();
    let total_bytes: usize = nodes.iter().map(|n| n.text.len()).sum();
    let big_min = big_fn_bytes(total_bytes);
    let giant = is_giant(total_bytes);
    GIANT.store(giant, std::sync::atomic::Ordering::Relaxed);
    let semi: HashMap<usize, &str> = HashMap::new();
    let crate_name = |k: usize| format!("{prefix}_c{k}");
    // `CARC_GLOB_USE=1`: import every dependency crate with a glob (the old form). Otherwise a crate
    // imports by name the items it mentions: a glob over a crate of 100 000 public items is
    // resolved item by item in every importing crate (OpenTitan: `macro_expand_crate` 20 s and
    // `resolve_crate` 20 s over 20 crates).
    let glob_use = std::env::var_os("CARC_GLOB_USE").is_some();
    // `CARC_ALL_PUB=1`: every item of a library crate is `pub` (the old form). Otherwise only what
    // another crate (or the binary) mentions is.
    let all_pub = std::env::var_os("CARC_ALL_PUB").is_some();
    let mut cross = vec![false; n_groups];
    for g in 0..n_groups {
        for &h in &adj[g] {
            if crate_of[h as usize] != crate_of[g] {
                cross[h as usize] = true;
            }
        }
    }
    let gated = xres_gated(&nodes);
    let build = |gs: &[u32], k_self: Option<usize>| -> (String, Vec<usize>) {
        let mut deps: Vec<usize> = Vec::new();
        let mut used: std::collections::BTreeMap<usize, std::collections::BTreeSet<&str>> =
            Default::default();
        for &g in gs {
            for &h in &adj[g as usize] {
                let c = crate_of[h as usize];
                if c != usize::MAX && Some(c) != k_self {
                    if !deps.contains(&c) {
                        deps.push(c);
                    }
                    let set = used.entry(c).or_default();
                    for &i in &gnodes[h as usize] {
                        set.extend(
                            nodes[i]
                                .name
                                .iter()
                                .chain(nodes[i].extra.iter())
                                .map(String::as_str),
                        );
                    }
                }
            }
        }
        deps.sort_unstable();
        let mut s = String::with_capacity(globals.len() + 64);
        s.push_str(&globals);
        for d in &deps {
            if glob_use {
                s.push_str(&format!("\nuse {}::*;", crate_name(*d)));
            } else {
                s.push_str(&use_lines(&crate_name(*d), used[d].iter().copied(), &gated));
            }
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
            let mut t = publish_as(nd.text, nd.kind, all_pub || cross[group_of[i]]);
            if let Some(sm) = semi.get(&i) {
                t.push_str(sm);
            }
            if nd.kind == Kind::Fn && !nd.pinned {
                let lines = crate::modsplit::split_lines(&t);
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
        let huge = gs
            .iter()
            .any(|&g| gnodes[g as usize].iter().any(|&i| is_huge_item(&nodes[i])));
        let mid = huge && std::env::var_os("CARC_NO_MID_OPT").is_none() && {
            let mut all_mid = true;
            for &g in gs {
                for &i in &gnodes[g as usize] {
                    let n = &nodes[i];
                    if is_huge_item(n) {
                        // an `impl` this big is a constructor (`D0::new`: a 17 MB struct literal): run-once code
                        all_mid &= n.kind == Kind::Fn
                            && n.text.len() < MID_FN_BYTES
                            && !n.name.as_deref().is_some_and(is_cold_huge_name)
                            && !(giant
                                && n.text.len() >= PROC_O0_BYTES_GIANT
                                && n.name.as_deref().is_some_and(is_proc_name));
                    }
                }
            }
            all_mid
        };
        let big = !huge
            && std::env::var_os("CARC_NO_BIG_OPT").is_none()
            && gs.iter().any(|&g| {
                gnodes[g as usize].iter().any(|&i| {
                    matches!(nodes[i].kind, Kind::Fn | Kind::Impl) && nodes[i].text.len() >= big_min
                })
            });
        libs.push(Lib {
            src: s,
            huge,
            mid,
            cold: cold_crate[k],
            low: false,
            big,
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

/// Is the item a four-state body of a unit (`u<def>_<unit>_s`, `stat.rs`)?
fn is_xs_body(nd: &Node) -> bool {
    nd.kind == Kind::Fn
        && !nd.pinned
        && nd.name.as_deref().is_some_and(|n| {
            n.strip_suffix("_s")
                .and_then(|r| r.strip_prefix('u'))
                .is_some_and(|r| {
                    r.split('_').count() == 2
                        && r.split('_')
                            .all(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
                })
        })
}

/// Bytes of the four-state bodies of units in `src` (the gain of [`split_xs`] is proportional).
pub(crate) fn xs_bytes(src: &str) -> usize {
    let flat = flatten_mods(src);
    flat.iter()
        .map(|c| classify(c))
        .filter(is_xs_body)
        .map(|n| n.text.len())
        .sum()
}

/// Cut the four-state bodies of units (`_s`: 40 to 60 % of the bytes of a four-state design, run only when an
/// input has an unknown bit) into library crates of their own, built at a lower optimisation level and beside
/// the hot code, which stays one crate (the binary: every hot call inlines as before). The libraries are the
/// bodies and everything they name (the state types, the helpers), dependencies first: the helpers and types in
/// crate 0, the bodies in crates of at most `budget` bytes. `None` when a body needs something pinned to the
/// binary or something that names a body (no clean cut).
pub(crate) fn split_xs(src: &str, prefix: &str, budget: usize, fn_lines: usize) -> Option<Split> {
    let flat = alias_instance_types(&flatten_mods(src));
    let src = flat.as_str();
    let chunks = items(src);
    let mut nodes: Vec<Node> = chunks.iter().map(|c| classify(c)).collect();
    // a lone `;` (the tail of `static X: T = T { .. };`) joins the item before it (see `split`)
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
            return None;
        }
        merged.push(nd);
    }
    let nodes = merged;
    // groups: an impl joins its type's group, every other item is its own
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
    let mut gnodes: Vec<Vec<usize>> = vec![Vec::new(); n_groups];
    let mut gpinned = vec![false; n_groups];
    let mut gsize = vec![0usize; n_groups];
    for (i, nd) in nodes.iter().enumerate() {
        let g = group_of[i];
        if g == usize::MAX {
            continue;
        }
        gnodes[g].push(i);
        gpinned[g] |= nd.pinned;
        gsize[g] += nd.text.len();
    }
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
    let low: Vec<bool> = (0..n_groups)
        .map(|g| !gnodes[g].is_empty() && gnodes[g].iter().all(|&i| is_xs_body(&nodes[i])))
        .collect();
    // edges of the low groups and of what they reach (the other groups' edges are not needed)
    let refs = |g: usize| -> Vec<u32> {
        let mut seen: Vec<u32> = Vec::new();
        for &i in &gnodes[g] {
            let b = nodes[i].text.as_bytes();
            let mut p = 0;
            while p < b.len() {
                let c = b[p];
                if c.is_ascii_alphabetic() || c == b'_' {
                    let st = p;
                    while p < b.len() && (b[p].is_ascii_alphanumeric() || b[p] == b'_') {
                        p += 1;
                    }
                    if st > 0 && b[st - 1] == b'.' {
                        continue;
                    }
                    if let Some(t) = names.get(&nodes[i].text[st..p]) {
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
        seen
    };
    // D: everything a body reaches that is not a body
    let mut adj: Vec<Option<Vec<u32>>> = vec![None; n_groups];
    let mut in_d = vec![false; n_groups];
    let mut stack: Vec<u32> = Vec::new();
    for g in 0..n_groups {
        if low[g] {
            let e = refs(g);
            for &h in &e {
                if !low[h as usize] && !in_d[h as usize] {
                    in_d[h as usize] = true;
                    stack.push(h);
                }
            }
            adj[g] = Some(e);
        }
    }
    while let Some(g) = stack.pop() {
        let e = refs(g as usize);
        for &h in &e {
            if !in_d[h as usize] {
                in_d[h as usize] = true;
                stack.push(h);
            }
        }
        adj[g as usize] = Some(e);
    }
    let lows: Vec<usize> = (0..n_groups).filter(|&g| low[g]).collect();
    if lows.is_empty() {
        return None;
    }
    for g in 0..n_groups {
        // a library group needs nothing pinned to the binary, nor another body, nor (D) a body
        if (low[g] || in_d[g]) && gpinned[g] {
            return None;
        }
        if let Some(e) = &adj[g]
            && e.iter().any(|&h| low[h as usize])
        {
            return None;
        }
    }
    let globals: String = nodes
        .iter()
        .filter(|n| n.kind == Kind::Global)
        .map(|n| n.text)
        .collect();
    // crate 0: D; crates 1..: the bodies
    let mut crates: Vec<Vec<u32>> =
        vec![(0..n_groups as u32).filter(|&g| in_d[g as usize]).collect()];
    let mut cur = 0usize;
    crates.push(Vec::new());
    for &g in &lows {
        if cur > 0 && cur + gsize[g] > budget {
            crates.push(Vec::new());
            cur = 0;
        }
        crates.last_mut()?.push(g as u32);
        cur += gsize[g];
    }
    let mut crate_of = vec![usize::MAX; n_groups];
    for (k, gs) in crates.iter().enumerate() {
        for &g in gs {
            crate_of[g as usize] = k;
        }
    }
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        let bytes = |k: usize| crates[k].iter().map(|&g| gsize[g as usize]).sum::<usize>();
        let fns: Vec<String> = crates[0]
            .iter()
            .flat_map(|&g| gnodes[g as usize].iter())
            .filter(|&&i| nodes[i].kind == Kind::Fn)
            .filter_map(|&i| nodes[i].name.clone())
            .take(12)
            .collect();
        eprintln!(
            "carc-native: xs split: base crate {} KB ({} groups; functions: {}), {} body crates {} KB, binary {} KB",
            bytes(0) >> 10,
            crates[0].len(),
            fns.join(" "),
            crates.len() - 1,
            (1..crates.len()).map(bytes).sum::<usize>() >> 10,
            (0..n_groups)
                .filter(|&g| crate_of[g] == usize::MAX)
                .map(|g| gsize[g])
                .sum::<usize>()
                >> 10
        );
    }
    let crate_name = |k: usize| format!("{prefix}_c{k}");
    // what the binary names of the libraries
    let main_groups: Vec<u32> = (0..n_groups as u32)
        .filter(|&g| crate_of[g as usize] == usize::MAX)
        .collect();
    let mut cross = vec![false; n_groups];
    let mut main_adj: Vec<(u32, Vec<u32>)> = Vec::new();
    for &g in &main_groups {
        let e = refs(g as usize);
        for &h in &e {
            if crate_of[h as usize] != usize::MAX {
                cross[h as usize] = true;
            }
        }
        main_adj.push((g, e));
    }
    let gated = xres_gated(&nodes);
    let imports =
        |edges: &mut dyn Iterator<Item = u32>, k_self: Option<usize>| -> (String, Vec<usize>) {
            let mut used: std::collections::BTreeMap<usize, std::collections::BTreeSet<&str>> =
                Default::default();
            for h in edges {
                let c = crate_of[h as usize];
                if c != usize::MAX && Some(c) != k_self {
                    let set = used.entry(c).or_default();
                    for &i in &gnodes[h as usize] {
                        set.extend(
                            nodes[i]
                                .name
                                .iter()
                                .chain(nodes[i].extra.iter())
                                .map(String::as_str),
                        );
                    }
                }
            }
            let mut s = String::from(globals.as_str());
            for (d, ns) in &used {
                s.push_str(&use_lines(&crate_name(*d), ns.iter().copied(), &gated));
            }
            s.push('\n');
            (s, used.keys().copied().collect())
        };
    let mut libs: Vec<Lib> = Vec::new();
    for (k, gs) in crates.iter().enumerate() {
        let mut edges = gs
            .iter()
            .flat_map(|&g| adj[g as usize].clone().unwrap_or_default())
            .collect::<Vec<u32>>();
        edges.sort_unstable();
        edges.dedup();
        let (mut s, deps) = imports(&mut edges.into_iter(), Some(k));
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
            let t = publish_as(nd.text, nd.kind, cross[group_of[i]]);
            if nd.kind == Kind::Fn && !nd.pinned {
                let lines = crate::modsplit::split_lines(&t);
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
        libs.push(Lib {
            src: s,
            huge: false,
            mid: false,
            cold: false,
            low: k > 0,
            big: false,
            deps,
        });
    }
    // the binary: everything else, in source order
    let mut edges: Vec<u32> = main_adj
        .iter()
        .flat_map(|(_, e)| e.iter().copied())
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let (mut main_rs, main_deps) = imports(&mut edges.into_iter(), None);
    let mut idxs: Vec<usize> = main_groups
        .iter()
        .flat_map(|&g| gnodes[g as usize].iter().copied())
        .collect();
    idxs.sort_unstable();
    let msplit = std::env::var_os("CARC_NO_XMODSPLIT").is_none();
    for i in idxs {
        let nd = &nodes[i];
        if msplit && nd.kind == Kind::Fn && !nd.pinned {
            // `flatten_mods` left the `pub(crate)` of the module split: `split_modules` moves plain `fn`s
            let (rest, _) = crate::modsplit::strip_prefix_attrs(nd.text);
            let off = nd.text.len() - rest.len();
            main_rs.push_str(&nd.text[..off]);
            main_rs.push_str(strip_vis(rest));
        } else {
            main_rs.push_str(nd.text);
        }
        main_rs.push('\n');
    }
    // `flatten_mods` dissolved the `mod m<k>` blocks that the generator gave the hot crate: without them
    // the whole crate is one module and rustc puts it all in ONE codegen unit (EL2 four-state: 97 % of the
    // 4.3 M IR lines in cgu.00, the build serial on one LLVM thread). `CARC_NO_XMODSPLIT=1` keeps one module.
    if msplit {
        main_rs = crate::modsplit::split_modules(main_rs);
    }
    Some(Split {
        libs,
        main_rs,
        main_deps,
    })
}

#[cfg(test)]
mod tests {
    /// Debugging aid (`CARC_PRESPLIT_FILE=<dump of CARC_DUMP_PRESPLIT>`, `--ignored`): the first chunks whose classified name is not
    /// the function they hold, and the unit-family names the text calls that no chunk defines.
    #[test]
    #[ignore]
    fn presplit_file_names_every_function() {
        let Some(p) = std::env::var_os("CARC_PRESPLIT_FILE") else {
            return;
        };
        let src = std::fs::read_to_string(p).unwrap();
        let flat = alias_instance_types(&flatten_mods(&src));
        let chunks = items(&flat);
        let mut defined = std::collections::HashSet::new();
        let mut bad = 0;
        for c in &chunks {
            let nd = classify(c);
            if let Some(n) = &nd.name {
                defined.insert(n.clone());
            }
            let fns = c.matches("\nfn ").count()
                + c.matches("\npub fn ").count()
                + c.matches("\npub(crate) fn ").count()
                + usize::from(
                    c.trim_start().starts_with("fn ") || c.trim_start().starts_with("pub "),
                );
            if fns > 1 && bad < 5 {
                bad += 1;
                eprintln!(
                    "chunk named {:?} kind {:?} holds {fns} fn heads; first 300 bytes:\n{}\n---",
                    nd.name,
                    nd.kind,
                    &c[..c.len().min(300)]
                );
            }
        }
        let mut missing = 0;
        for w in [
            "u0_21036_s",
            "u0_21036_f",
            "u0_20827_s",
            "tt_set",
            "bv",
            "nbp",
        ] {
            if !defined.contains(w) {
                missing += 1;
                eprintln!("not defined by any chunk: {w}");
            }
        }
        let big = chunks.iter().max_by_key(|c| c.len()).unwrap();
        let off = big.as_ptr() as usize - flat.as_ptr() as usize;
        eprintln!(
            "largest chunk: {} bytes at offset {off} of {}, named {:?}; starts:\n{}",
            big.len(),
            flat.len(),
            classify(big).name,
            &big[..big.len().min(400)]
        );
        eprintln!(
            "{} chunks, {} named, {bad} multi-function chunks, {missing} of the probe names missing",
            chunks.len(),
            defined.len()
        );
    }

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
    fn an_import_of_a_recorder_item_is_configured_out_with_the_item() {
        let _g = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut src = sample();
        src = src.replace(
            "fn main()",
            "#[cfg(carc_xres)]\nstatic XR: [u8; 2] = [0, 1];\nfn hx(w: &mut W) { f1(w); #[cfg(carc_xres)] { let _ = XR[0]; } }\nfn main()",
        );
        src = src.replace("g(&mut w); }", "g(&mut w); hx(&mut w); }");
        let sp = split(&src, "t", 60, 100).expect("split");
        let mut texts: Vec<&str> = sp.libs.iter().map(|l| l.src.as_str()).collect();
        texts.push(&sp.main_rs);
        let mut seen = 0;
        for t in texts {
            for (i, l) in t.lines().enumerate() {
                if l.starts_with("use ") && l.trim_end_matches(';').ends_with("::XR") {
                    seen += 1;
                    assert_eq!(
                        t.lines().nth(i - 1),
                        Some("#[cfg(carc_xres)]"),
                        "an import of XR must be configured out with it:\n{t}"
                    );
                }
                assert!(
                    !(l == "XR" || l == "XR,"),
                    "XR in a plain import group:\n{t}"
                );
            }
        }
        assert!(seen > 0, "the sample never imports XR across crates");
    }

    #[test]
    fn splits_by_reference_graph() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
        // every library item is present exactly once
        let all: String = sp.libs.iter().map(|l| l.src.as_str()).collect();
        for i in 0..6 {
            assert_eq!(all.matches(&format!("fn f{i}(")).count(), 1, "f{i}");
        }
        assert!(all.contains("static X"));
        assert!(all.contains("pub fn new"), "inherent impl methods are pub");
        // `use` with a brace group keeps its semicolon in every crate
        assert!(
            sp.libs
                .iter()
                .all(|l| l.src.contains("use std::{fmt, io};"))
        );
    }

    #[test]
    fn only_what_another_crate_names_is_public_and_imported_by_name() {
        let _g = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sp = split(&sample(), "t", 60, 100).expect("split");
        let all: String = sp.libs.iter().map(|l| l.src.as_str()).collect();
        // `g` names f0 and f5 and `main` (the binary) names g: those cross a crate border
        assert!(all.contains("pub fn g("), "g is named by the binary");
        // f2 is named by nothing outside its own crate: it is `pub(crate)` (it sits in a module of its
        // crate and the other modules call it), not `pub`
        assert!(all.contains("\npub(crate) fn f2("), "{all}");
        assert!(!all.contains("pub fn f2("));
        // no glob import of a dependency crate
        assert!(!all.contains("use t_c0::*;"), "{all}");
        // the old forms come back with their switches
        unsafe {
            std::env::set_var("CARC_ALL_PUB", "1");
            std::env::set_var("CARC_GLOB_USE", "1");
        }
        let old = split(&sample(), "t", 60, 100).expect("split");
        unsafe {
            std::env::remove_var("CARC_ALL_PUB");
            std::env::remove_var("CARC_GLOB_USE");
        }
        let old_all: String = old.libs.iter().map(|l| l.src.as_str()).collect();
        assert!(old_all.contains("pub fn f2("), "{old_all}");
        assert!(old_all.contains("::*;"));
    }

    #[test]
    fn a_callee_with_one_caller_travels_with_it() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        // components 0..4 (dependencies first): 0 and 1 are units, 2 calls 0 and 1 (a chunk), 3 calls 1
        // and 2, 4 calls 3. Unit 0 has one caller (2), unit 1 has two (2 and 3).
        let deps: Vec<Vec<u32>> = vec![vec![], vec![], vec![0, 1], vec![1, 2], vec![3]];
        let size = [10usize, 10, 10, 10, 10];
        let pieces = tree_pieces(&deps, &[true; 5], &[false; 5], &[false; 5], &size, 1000);
        let of = |c: usize| pieces.iter().position(|p| p.members.contains(&c)).unwrap();
        assert_eq!(of(0), of(2), "a unit lives with its only caller");
        assert_eq!(of(2), of(3), "so does a chunk");
        assert_eq!(of(3), of(4));
        assert_ne!(of(1), of(2), "a unit with two callers is a root of its own");
        // over the budget a subtree closes its largest child as a piece of its own
        let pieces = tree_pieces(&deps, &[true; 5], &[false; 5], &[false; 5], &size, 25);
        let sizes: Vec<usize> = pieces
            .iter()
            .map(|p| p.members.iter().map(|&c| size[c]).sum())
            .collect();
        assert!(sizes.iter().all(|&z| z <= 25), "{sizes:?}");
        assert_eq!(sizes.iter().sum::<usize>(), 50);
        // a huge component is never glued to a neighbour
        let mut huge = [false; 5];
        huge[2] = true;
        let pieces = tree_pieces(&deps, &[true; 5], &huge, &[false; 5], &size, 1000);
        assert!(pieces.iter().any(|p| p.members == vec![2]));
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
            // every caller moves, whatever it does to the crate chain (that guard has its own test)
            unsafe { std::env::set_var("CARC_CALLER_MOVE_ALL", "1") };
            let sp = split(&src, "t", 6_000, 100_000).expect("split");
            unsafe { std::env::remove_var("CARC_CALLER_MOVE_ALL") };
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
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let s = "struct W { a: u8 }\n#[no_mangle]\npub extern \"C\" fn ex() {}\nfn f(w: W) { ex(); }\nfn main() {}\n";
        assert!(split(s, "t", 1, 100).is_none());
    }

    #[test]
    fn identical_instance_structs_share_one_type() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
                .all(|l| l.src.contains("fn big("))
        );
    }

    /// A huge function gets a crate of its own, so the small functions beside it are not built at
    /// the huge-function opt-level (XiangShan mini: 27 000 unit functions next to one 3.5 MB unit).
    /// Red first: with `CARC_NO_ISOLATE_HUGE=1` they share the crate.
    #[test]
    fn a_huge_function_does_not_drag_its_neighbours() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        for (name, mib, at0) in [
            ("u0_5", 1.5, false),
            ("u0_6", 4.2, false),
            ("u0_7", 7.0, true),
            ("dirty_scan", 1.5, true),
            // the out-of-line body of the scan (XiangShan: 5.5 MB, over 20 minutes at -O1 in the instrumented step)
            ("dirty_scan_go", 5.5, true),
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

    /// A 2 MB or bigger dynamic process (`p<N>`) of a giant design is built at opt-level 0 (XiangShan mini `p3762`, 2.9 MB: 30 minutes
    /// at -O1); in an ordinary design it stays a "mid" unit at the ordinary level, and a static unit of the same size is left alone.
    #[test]
    fn a_big_process_of_a_giant_design_is_built_at_opt_level_0() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let at0 = |name: &str, giant: bool| {
            let mut s = String::from("pub struct W { pub a: u8 }\n");
            s.push_str(&big_fn(name, 2.5));
            s.push_str("fn main() {}\n");
            // SAFETY: the tests that set generation-time variables hold `ENV`.
            unsafe {
                std::env::set_var(
                    "CARC_GIANT_DESIGN_BYTES",
                    if giant { "1000" } else { "100000000000" },
                )
            };
            let sp = split(&s, "t", 1 << 30, 100_000).expect("split");
            unsafe { std::env::remove_var("CARC_GIANT_DESIGN_BYTES") };
            let l = sp
                .libs
                .iter()
                .find(|l| l.src.contains(&format!("pub fn {name}")))
                .expect("crate");
            assert!(l.huge, "{name}");
            lib_opt_is_huge(l)
        };
        assert!(at0("p3762", true));
        assert!(!at0("p3762", false));
        assert!(!at0("u0_5", true));
    }

    #[test]
    fn start_up_code_and_the_model_class_are_cold() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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

    /// `real_main` is start-up code (a cold crate, opt-level 0); the scheduler loop it starts is run-time code, so
    /// `run_kernel` (the one function that names the generic `Kernel<World>::run`, which is instantiated in the crate
    /// of its caller) has to land in a hot crate.
    #[test]
    fn the_scheduler_entry_is_hot_although_real_main_is_cold() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = String::from(
            "pub struct W { pub a: u8 }\nstruct Vtop { w: W }\nimpl VerilatedModel for Vtop { fn name(&self) -> u8 { start(&mut W { a: 0 }); 1 } }\n",
        );
        for i in 0..4 {
            s.push_str(&format!("fn p{i}(w: &mut W) {{ w.a = {i}; }}\n"));
        }
        s.push_str("#[inline(never)]\nfn run_kernel(w: &mut W) -> u8 { p0(w); p1(w); w.a }\n");
        s.push_str("fn start(w: &mut W) { p0(w); p1(w); p2(w); p3(w); }\nfn real_main() { start(&mut W { a: 0 }); let _ = run_kernel(&mut W { a: 0 }); }\nfn main() { real_main(); }\n");
        let sp = split(&s, "t", 40, 100).expect("split");
        let rk = sp
            .libs
            .iter()
            .find(|l| l.src.contains("pub fn run_kernel"))
            .expect("run_kernel is in a library");
        assert!(!rk.cold, "the scheduler entry is hot code");
        let rm = sp
            .libs
            .iter()
            .find(|l| l.src.contains("pub fn real_main"))
            .expect("real_main");
        assert!(rm.cold, "real_main stays cold");
    }

    /// The model class (`impl VerilatedModel`) is start-up code too (a cold crate, opt-level 0) and its `eval_step` runs
    /// at every `eval()` of a Rust testbench: the kernel entry points it calls (`eval_kernel`, ...) have to be hot.
    #[test]
    fn the_model_class_eval_entries_are_hot_although_the_class_is_cold() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = String::from(
            "pub struct W { pub a: u8 }\npub struct Vtop { w: W }\nimpl VerilatedModel for Vtop { fn eval_step(&mut self) { eval_kernel(&mut self.w); preponed_kernel(&mut self.w); } fn name(&self) -> u8 { start(&mut W { a: 0 }); 1 } }\n",
        );
        for i in 0..4 {
            s.push_str(&format!("fn p{i}(w: &mut W) {{ w.a = {i}; }}\n"));
        }
        s.push_str("#[inline(never)]\nfn eval_kernel(w: &mut W) { p0(w); p1(w); }\n#[inline(never)]\nfn preponed_kernel(w: &mut W) { p1(w); p2(w); }\n");
        s.push_str("fn start(w: &mut W) { p0(w); p1(w); p2(w); p3(w); }\nfn real_main() { start(&mut W { a: 0 }); let _ = Vtop { w: W { a: 0 } }; }\nfn main() { real_main(); }\n");
        let sp = split(&s, "t", 40, 100).expect("split");
        for f in ["eval_kernel", "preponed_kernel"] {
            let l = sp
                .libs
                .iter()
                .find(|l| l.src.contains(&format!("pub fn {f}")))
                .unwrap_or_else(|| panic!("{f} is in a library"));
            assert!(!l.cold, "{f} is hot code");
        }
        let m = sp
            .libs
            .iter()
            .find(|l| l.src.contains("impl VerilatedModel for"))
            .expect("the model class");
        assert!(m.cold, "the model class stays cold");
    }

    #[test]
    fn words_in_strings_are_not_references() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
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
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let s = "use a::b;\nstruct S;\nuse m0::*;\n#[allow(unused_imports)]\nmod m0 {\nuse super::*;\npub(crate) fn p(s: &S) {}\n}\nfn main() {}\n";
        let c = flatten_mods(s);
        assert!(c.iter().any(|x| x.contains("fn p(")));
        assert!(!c.iter().any(|x| x.trim_start().starts_with("use m0")));
        assert!(!c.iter().any(|x| x.contains("mod m0")));
    }

    /// The hot crate that `split_xs` leaves (the binary) keeps a `mod m<k>` split: rustc makes one codegen unit per module,
    /// and a flat 25 MB crate held 97 % of its IR in one of them (EL2 four-state). Red first with `CARC_NO_XMODSPLIT=1`.
    #[test]
    fn xs_split_gives_the_hot_crate_its_modules_back() {
        let _g = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut src = String::from(
            "#![allow(unused)]\npub struct D0 { pub a: u8 }\npub fn u0_1_s(s: &mut D0) {\n  s.a = 1;\n}\n",
        );
        for i in 0..40 {
            src.push_str(&format!(
                "pub(crate) fn h{i}(s: &mut D0) {{\n  u0_1_s(s);\n  s.a += {i};\n  s.a ^= 1;\n}}\n"
            ));
        }
        src.push_str("fn main() { let mut s = D0 { a: 0 }; h0(&mut s); }\n");
        // SAFETY: the tests that set generation-time variables hold `ENV`.
        unsafe { std::env::set_var("CARC_MODSPLIT_LINES", "30") };
        let on = split_xs(&src, "t", 1 << 20, 20_000).expect("xs split");
        unsafe { std::env::set_var("CARC_NO_XMODSPLIT", "1") };
        let off = split_xs(&src, "t", 1 << 20, 20_000).expect("xs split");
        unsafe {
            std::env::remove_var("CARC_NO_XMODSPLIT");
            std::env::remove_var("CARC_MODSPLIT_LINES");
        }
        assert!(on.main_rs.contains("mod m1 {"), "{}", on.main_rs);
        assert!(on.main_rs.contains("fn main()"), "main stays in the root");
        assert!(
            !off.main_rs.contains("mod m0"),
            "the switch keeps one module"
        );
        for i in 0..40 {
            assert_eq!(on.main_rs.matches(&format!("fn h{i}(")).count(), 1);
        }
    }

    /// Call-dense chunk functions go into the crate of their latest callee only while the crate chain does not
    /// grow: chunks calling consecutive units made every unit crate import the one before (XiangShan mini: a
    /// critical chain of 235 of 537 MB). Red first with `CARC_CALLER_MOVE_ALL=1`.
    #[test]
    fn caller_move_does_not_chain_the_unit_crates() {
        let _g = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut src = String::from("#![allow(unused)]\npub struct D0 { pub a: u8 }\n");
        for i in 0..400 {
            src.push_str(&format!(
                "pub fn u0_{i}(s: &mut D0) {{\n  s.a = s.a.wrapping_add({}); s.a ^= {};\n  let _ = \"padding padding padding padding padding\";\n}}\n",
                i % 7,
                i % 5
            ));
        }
        // chunks of 100 consecutive units, shifted by 50 so that each spans two neighbouring unit crates
        for c in 0..6 {
            src.push_str(&format!("fn icochunk_{c}(s: &mut D0) {{\n"));
            for i in (c * 50)..(c * 50 + 100).min(400) {
                src.push_str(&format!("  u0_{i}(s);\n"));
            }
            src.push_str("}\n");
        }
        src.push_str("fn main() { let mut s = D0 { a: 0 };");
        for c in 0..6 {
            src.push_str(&format!(" icochunk_{c}(&mut s);"));
        }
        src.push_str(" }\n");
        let chain = |sp: &Split| -> usize {
            let mut path = vec![0usize; sp.libs.len()];
            for (k, l) in sp.libs.iter().enumerate() {
                let m = l.deps.iter().map(|&d| path[d]).max().unwrap_or(0);
                path[k] = m + l.src.len();
            }
            path.into_iter().max().unwrap_or(0)
        };
        let guarded = split(&src, "t", 4000, 100_000).expect("split");
        // SAFETY: the tests that set generation-time variables hold `ENV`.
        unsafe { std::env::set_var("CARC_CALLER_MOVE_ALL", "1") };
        let all = split(&src, "t", 4000, 100_000).expect("split");
        unsafe { std::env::remove_var("CARC_CALLER_MOVE_ALL") };
        assert!(
            chain(&guarded) < chain(&all),
            "chain {} bytes with the guard, {} without",
            chain(&guarded),
            chain(&all)
        );
    }

    /// A crate that holds a function of `BIG_FN_BYTES` or more is flagged for the lower opt-level (XiangShan four-state:
    /// a 544 KB process took 840 s at -O2 and 49 s at -O1); the crates beside it are not. Red first with
    /// `CARC_NO_BIG_OPT=1`.
    #[test]
    fn a_crate_with_a_big_function_is_flagged() {
        let _g = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut src = String::from("#![allow(unused)]\npub struct W { pub a: u64 }\n");
        for i in 0..40 {
            src.push_str(&format!("pub fn small{i}(w: &mut W) {{ w.a += {i}; }}\n"));
        }
        src.push_str("pub fn big(w: &mut W) {\n");
        for i in 0..8000 {
            src.push_str(&format!(
                "  w.a = w.a.wrapping_mul({}).wrapping_add({i});\n",
                i | 1
            ));
        }
        src.push_str("}\nfn main() { let mut w = W { a: 1 }; big(&mut w); }\n");
        assert!(src.len() > BIG_FN_BYTES);
        let sp = split(&src, "t", 20_000, 100_000).expect("split");
        let flagged: Vec<bool> = sp.libs.iter().map(|l| l.big).collect();
        assert_eq!(flagged.iter().filter(|&&b| b).count(), 1, "{flagged:?}");
        let k = flagged.iter().position(|&b| b).unwrap();
        assert!(sp.libs[k].src.contains("pub fn big("));
        // SAFETY: the tests that set generation-time variables hold `ENV`.
        unsafe { std::env::set_var("CARC_NO_BIG_OPT", "1") };
        let off = split(&src, "t", 20_000, 100_000).expect("split");
        unsafe { std::env::remove_var("CARC_NO_BIG_OPT") };
        assert!(off.libs.iter().all(|l| !l.big));
    }

    /// A giant design (`CARC_GIANT_DESIGN_BYTES`, default 256 MB of generated items) flags the crate of a function of 128 KB, not
    /// only one of 384 KB (NVDLA four-state: a 300 KB function took 25 minutes at -O2 and 35 s at -O1); an ordinary design keeps
    /// the 384 KB rule.
    #[test]
    fn a_giant_design_flags_a_crate_with_a_mid_sized_function() {
        let _g = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut src = String::from("#![allow(unused)]\npub struct W { pub a: u64 }\n");
        for i in 0..40 {
            src.push_str(&format!("pub fn small{i}(w: &mut W) {{ w.a += {i}; }}\n"));
        }
        src.push_str("pub fn mid(w: &mut W) {\n");
        for i in 0..2800 {
            src.push_str(&format!(
                "  w.a = w.a.wrapping_mul({}).wrapping_add({i});\n",
                i | 1
            ));
        }
        src.push_str("}\nfn main() { let mut w = W { a: 1 }; mid(&mut w); }\n");
        assert!(
            src.len() > BIG_FN_BYTES_GIANT && src.len() < BIG_FN_BYTES,
            "{}",
            src.len()
        );
        let flags = |s: &str| -> usize {
            split(s, "t", 20_000, 100_000)
                .expect("split")
                .libs
                .iter()
                .filter(|l| l.big)
                .count()
        };
        assert_eq!(flags(&src), 0);
        // SAFETY: the tests that set generation-time variables hold `ENV`.
        unsafe { std::env::set_var("CARC_GIANT_DESIGN_BYTES", "1000") };
        let giant = flags(&src);
        unsafe { std::env::remove_var("CARC_GIANT_DESIGN_BYTES") };
        assert_eq!(giant, 1);
    }

    /// The constructor of the state struct (an `impl` of a megabyte or more: XiangShan four-state, 17 MB, 354 s at -O1 and
    /// 5 s at -O0) builds at opt-level 0 like a huge function. Red first with `CARC_NO_HUGE_IMPL=1`.
    #[test]
    fn a_huge_constructor_impl_is_built_at_opt_level_zero() {
        let _g = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut src = String::from("#![allow(unused)]\npub struct W {\n");
        let n = 40_000;
        for i in 0..n {
            src.push_str(&format!("    pub f{i}: u64,\n"));
        }
        src.push_str("}\nimpl W {\n    pub fn new() -> Self {\n        W {\n");
        for i in 0..n {
            src.push_str(&format!("            f{i}: 0x{i:x}u64,\n"));
        }
        src.push_str("        }\n    }\n}\n");
        for i in 0..200 {
            src.push_str(&format!("pub fn g{i}(w: &mut W) {{ w.f1 += {i}; }}\n"));
        }
        src.push_str("fn main() { let w = W::new(); }\n");
        assert!(src.len() > HUGE_FN_BYTES, "{}", src.len());
        let sp = split(&src, "t", 200_000, 100_000).expect("split");
        let k = sp
            .libs
            .iter()
            .position(|l| l.src.contains("pub fn new("))
            .expect("the constructor's crate");
        assert!(
            lib_opt_is_huge(&sp.libs[k]),
            "huge {} mid {}",
            sp.libs[k].huge,
            sp.libs[k].mid
        );
        // SAFETY: the tests that set generation-time variables hold `ENV`.
        unsafe { std::env::set_var("CARC_NO_HUGE_IMPL", "1") };
        let off = split(&src, "t", 200_000, 100_000).expect("split");
        unsafe { std::env::remove_var("CARC_NO_HUGE_IMPL") };
        assert!(off.libs.iter().all(|l| !lib_opt_is_huge(l)));
    }
}
