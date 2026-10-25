// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Node generator: the Carcilator equivalent of Verilator's `src/astgen`.
//!
//! Reads `nodes.spec` (produced by `tools/spec_extract.py` from the V3AstNode*.h
//! headers) and writes three plain-Rust files into `OUT_DIR`:
//!
//! * `kind_gen.rs`    -- `NodeKind`, `Group`, range predicates, `NODE_INFO`, `GROUP_INFO`
//! * `data_gen.rs`    -- opaque placeholder value types and one `<Kind>Data` struct per kind
//! * `visitor_gen.rs` -- `trait Visitor` and `NodeKind` dispatch
//!
//! Plain string templates, no proc macros, no generics in the output.
//!
//! Type-id order follows astgen `Node.complete()`: depth first; the children of a
//! class are sorted by `(has_children, name)`, so leaves come before abstract
//! siblings and each abstract class owns one contiguous range of leaf ids.
//!
//! Spec grammar (one block per class; items separated by newline or `;`):
//!
//! ```text
//! opaque <Name>
//! ## header comment line        #? meaning inferred by recon      # plain comment
//! node|abstract <Name> : <Super> @ <header>:<line> {
//!   flag makeDfgVertex
//!   op<N>[?|*] [private] <name>: <Type>[|<Type>...]
//!   alias op<N> <name>
//!   ptr[?|*] <name>: <Type>
//!   field <name>: <RustType> cpp "<C++ type>"
//! }
//! ```

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::PathBuf;

#[derive(Clone, Debug)]
struct Op {
    name: String,
    arity: &'static str,
    ty: String,
}

#[derive(Clone, Debug)]
struct Ptr {
    name: String,
    arity: &'static str,
    ty: String,
}

#[derive(Clone, Debug)]
struct Field {
    name: String,
    rust: String,
    cpp: String,
}

#[derive(Debug, Default)]
struct Class {
    name: String,
    sup: Option<usize>,
    leaf: bool,
    header: String,
    line: u32,
    docs: Vec<String>,
    inferred: bool,
    dfg: bool,
    ops: Vec<(usize, Op, bool)>,
    aliases: Vec<(usize, String)>,
    ptrs: Vec<Ptr>,
    fields: Vec<Field>,
    subs: Vec<usize>,
    // computed
    type_id: usize,
    tmin: usize,
    tmax: usize,
}

fn arity_of(c: Option<char>) -> &'static str {
    match c {
        Some('?') => "Optional",
        Some('*') => "List",
        _ => "Required",
    }
}

fn parse_spec(text: &str) -> (Vec<Class>, Vec<String>) {
    let mut classes: Vec<Class> = Vec::new();
    let mut opaque = Vec::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut docs: Vec<String> = Vec::new();
    let mut inferred = false;
    let mut lines = text.lines().enumerate();
    while let Some((ln, raw)) = lines.next() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(d) = line.strip_prefix("##") {
            docs.push(d.trim().to_string());
            continue;
        }
        if let Some(d) = line.strip_prefix("#?") {
            docs.push(d.trim().to_string());
            inferred = true;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(n) = line.strip_prefix("opaque ") {
            opaque.push(n.trim().to_string());
            continue;
        }
        let (kw, rest) = line.split_once(' ').unwrap_or((line, ""));
        assert!(
            kw == "node" || kw == "abstract",
            "nodes.spec:{}: unexpected {line:?}",
            ln + 1
        );
        let (name, rest) = rest
            .split_once(" : ")
            .expect("missing ' : ' in class header");
        let (sup, rest) = rest
            .split_once(" @ ")
            .expect("missing ' @ ' in class header");
        let (loc, _) = rest.split_once('{').expect("missing '{'");
        let (header, lineno) = loc.trim().rsplit_once(':').expect("bad header:line");
        let mut body = rest[rest.find('{').unwrap() + 1..].to_string();
        while !body.contains('}') {
            let (_, l) = lines.next().expect("unterminated class block");
            body.push('\n');
            body.push_str(l);
        }
        let body = &body[..body.find('}').unwrap()];
        let sup = sup.trim();
        let mut c = Class {
            name: name.trim().to_string(),
            leaf: kw == "node",
            header: header.to_string(),
            line: lineno.parse().expect("line number"),
            docs: std::mem::take(&mut docs),
            inferred: std::mem::take(&mut inferred),
            ..Class::default()
        };
        c.sup = if sup == "-" {
            None
        } else {
            Some(
                *by_name
                    .get(sup)
                    .unwrap_or_else(|| panic!("super {sup} of {} declared later", c.name)),
            )
        };
        for item in body.split(['\n', ';']) {
            let item = item.trim();
            if item.is_empty() || item.starts_with('#') {
                continue;
            }
            parse_item(&mut c, item);
        }
        let id = classes.len();
        if let Some(s) = c.sup {
            classes[s].subs.push(id);
        }
        assert!(
            by_name.insert(c.name.clone(), id).is_none(),
            "duplicate class {}",
            c.name
        );
        classes.push(c);
    }
    (classes, opaque)
}

fn parse_item(c: &mut Class, item: &str) {
    let (kw, rest) = item.split_once(' ').unwrap_or((item, ""));
    let rest = rest.trim();
    if kw == "flag" {
        assert_eq!(rest, "makeDfgVertex");
        c.dfg = true;
    } else if kw == "alias" {
        let (op, name) = rest.split_once(' ').expect("alias opN name");
        c.aliases
            .push((op[2..].parse().unwrap(), name.trim().to_string()));
    } else if kw == "field" {
        let (name, rest) = rest.split_once(": ").expect("field name: type");
        let (rust, cpp) = rest.split_once(" cpp \"").expect("field cpp \"..\"");
        c.fields.push(Field {
            name: name.to_string(),
            rust: rust.to_string(),
            cpp: cpp.trim_end_matches('"').to_string(),
        });
    } else if let Some(suffix) = kw.strip_prefix("ptr") {
        let (name, ty) = rest.split_once(": ").expect("ptr name: type");
        c.ptrs.push(Ptr {
            name: name.to_string(),
            arity: arity_of(suffix.chars().next()),
            ty: ty.to_string(),
        });
    } else if let Some(suffix) = kw.strip_prefix("op") {
        let n: usize = suffix[..1].parse().expect("opN");
        assert!((1..=4).contains(&n));
        let (private, rest) = match rest.strip_prefix("private ") {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let (name, ty) = rest.split_once(": ").expect("op name: type");
        c.ops.push((
            n,
            Op {
                name: name.to_string(),
                arity: arity_of(suffix.chars().nth(1)),
                ty: ty.to_string(),
            },
            private,
        ));
    } else {
        panic!("nodes.spec: unknown item {item:?}");
    }
}

fn snake(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, &c) in cs.iter().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                let prev = cs[i - 1];
                let next_lower = cs.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
                if prev.is_ascii_lowercase()
                    || prev.is_ascii_digit()
                    || (prev.is_ascii_uppercase() && next_lower)
                {
                    out.push('_');
                }
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
];

fn rust_ident(s: &str) -> String {
    let n = snake(s);
    if KEYWORDS.contains(&n.as_str()) {
        format!("{n}_")
    } else {
        n
    }
}

fn assign_ids(classes: &mut [Class], id: usize, next: &mut usize) {
    let mut subs = classes[id].subs.clone();
    subs.sort_by(|&a, &b| {
        (!classes[a].subs.is_empty(), &classes[a].name)
            .cmp(&(!classes[b].subs.is_empty(), &classes[b].name))
    });
    classes[id].subs = subs.clone();
    if classes[id].subs.is_empty() {
        classes[id].type_id = *next;
        classes[id].tmin = *next;
        classes[id].tmax = *next;
        *next += 1;
        return;
    }
    let lo = *next;
    for s in subs {
        assign_ids(classes, s, next);
    }
    classes[id].tmin = lo;
    classes[id].tmax = *next - 1;
}

type EffOps = [Option<Op>; 4];

fn eff_ops(classes: &[Class], id: usize) -> EffOps {
    let mut ops: EffOps = match classes[id].sup {
        Some(s) => eff_ops(classes, s),
        None => [None, None, None, None],
    };
    for (n, op, _) in &classes[id].ops {
        assert!(
            ops[n - 1].is_none(),
            "{}: op{n} redefined",
            classes[id].name
        );
        ops[n - 1] = Some(op.clone());
    }
    for (n, name) in &classes[id].aliases {
        let o = ops[n - 1]
            .as_mut()
            .unwrap_or_else(|| panic!("{}: alias of undefined op{n}", classes[id].name));
        o.name = name.clone();
    }
    ops
}

fn chain(classes: &[Class], id: usize) -> Vec<usize> {
    let mut v = vec![id];
    while let Some(s) = classes[*v.last().unwrap()].sup {
        v.push(s);
    }
    v.reverse();
    v
}

fn q(s: &str) -> String {
    format!("{s:?}")
}

fn op_arrays(ops: &EffOps) -> String {
    let ar: Vec<String> = ops
        .iter()
        .map(|o| format!("Arity::{}", o.as_ref().map_or("Unused", |o| o.arity)))
        .collect();
    let nm: Vec<String> = ops
        .iter()
        .map(|o| q(o.as_ref().map_or("", |o| &o.name)))
        .collect();
    let ty: Vec<String> = ops
        .iter()
        .map(|o| q(o.as_ref().map_or("", |o| &o.ty)))
        .collect();
    format!(
        "op_arity: [{}], op_names: [{}], op_types: [{}],",
        ar.join(", "),
        nm.join(", "),
        ty.join(", ")
    )
}

fn doc_attr(c: &Class) -> String {
    let mut s = String::new();
    for d in &c.docs {
        let d = d.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(s, "    #[doc = \" {d}\"]");
    }
    if c.inferred {
        s.push_str(
            "    #[doc = \" (meaning inferred by the recon; the C++ header has no comment)\"]\n",
        );
    }
    s
}

/// Opaque names that have a real, hand-written definition in `attr.rs` / `number.rs`
/// instead of a generated `struct X(pub u32)` placeholder.
const REAL_TYPES: &[&str] = &[
    "VBasicTypeKey",
    "VNumRange",
    "V3Number",
    "VBasicDTypeKwd",
    "VTimescale",
    "VSelfPointerText",
];

/// Members the spec extractor does not list (BasicDType::m, V3AstNodeDType.h).
const EXTRA_FIELDS: &[(&str, &str, &str)] = &[
    ("BasicDType", "keyword", "VBasicDTypeKwd"),
    ("BasicDType", "nrange", "VNumRange"),
    // `AstSFormatF::m_exprFormat` / `m_optionalFormat` (multi-line members the spec scan misses)
    ("SFormatF", "expr_format", "bool"),
    ("SFormatF", "optional_format", "bool"),
    // `AstTypeTable::m_basicps[]`
    ("TypeTable", "basicps", "BTreeMap<VBasicDTypeKwd, NodeId>"),
];

/// `NodeData` enum, its constructors/visitors and the per-kind `Ast::<kind>_data` accessors.
fn gen_node_data(out: &mut String, classes: &[Class], leaves: &[usize]) {
    out.push_str("/// Per-node payload, one boxed `<Kind>Data` per concrete kind.\n#[derive(Clone, Debug, PartialEq)]\npub enum NodeData {\n    /// Freed slot.\n    Deleted,\n");
    for &l in leaves {
        let n = &classes[l].name;
        let _ = writeln!(out, "    {n}(Box<{n}Data>),");
    }
    out.push_str("}\n\nimpl NodeData {\n    /// Default payload for `kind`.\n    pub fn new(kind: NodeKind) -> NodeData {\n        match kind {\n            NodeKind::Deleted => NodeData::Deleted,\n");
    for &l in leaves {
        let n = &classes[l].name;
        let _ = writeln!(
            out,
            "            NodeKind::{n} => NodeData::{n}(Box::default()),"
        );
    }
    out.push_str("        }\n    }\n\n    /// Kind this payload belongs to.\n    pub fn kind(&self) -> NodeKind {\n        match self {\n            NodeData::Deleted => NodeKind::Deleted,\n");
    for &l in leaves {
        let n = &classes[l].name;
        let _ = writeln!(out, "            NodeData::{n}(_) => NodeKind::{n},");
    }
    out.push_str("        }\n    }\n\n");
    // ptr visitors
    out.push_str("    /// Call `f(name, target)` for every set non-owning `ptr` link.\n    pub fn for_each_ptr(&self, f: &mut dyn FnMut(&'static str, NodeId)) {\n        match self {\n");
    let mut mut_arms = String::new();
    for &l in leaves {
        let n = &classes[l].name;
        let mut ref_body = String::new();
        let mut mut_body = String::new();
        for &a in &chain(classes, l) {
            for p in &classes[a].ptrs {
                let id = rust_ident(&p.name);
                if p.arity == "List" {
                    let _ = write!(ref_body, "for t in &d.{id} {{ f({}, *t); }} ", q(&p.name));
                    let _ = write!(mut_body, "for t in &mut d.{id} {{ f(t); }} ");
                } else {
                    let _ = write!(
                        ref_body,
                        "if let Some(t) = d.{id} {{ f({}, t); }} ",
                        q(&p.name)
                    );
                    let _ = write!(mut_body, "if let Some(t) = &mut d.{id} {{ f(t); }} ");
                }
            }
        }
        if ref_body.is_empty() {
            continue;
        }
        let _ = writeln!(out, "            NodeData::{n}(d) => {{ {ref_body}}}");
        let _ = writeln!(mut_arms, "            NodeData::{n}(d) => {{ {mut_body}}}");
    }
    out.push_str("            _ => {}\n        }\n    }\n\n");
    out.push_str("    /// Call `f` on every set `ptr` link, allowing retargeting.\n    pub fn for_each_ptr_mut(&mut self, f: &mut dyn FnMut(&mut NodeId)) {\n        match self {\n");
    out.push_str(&mut_arms);
    out.push_str("            _ => {}\n        }\n    }\n\n");
    // name
    out.push_str("    /// The `name: String` member, for kinds that have one.\n    pub fn name(&self) -> Option<&str> {\n        match self {\n");
    for &l in leaves {
        let n = &classes[l].name;
        let has = chain(classes, l).iter().any(|&a| {
            classes[a]
                .fields
                .iter()
                .any(|f| f.name == "name" && f.rust == "String")
        });
        if has {
            let _ = writeln!(out, "            NodeData::{n}(d) => Some(&d.name),");
        }
    }
    out.push_str("            _ => None,\n        }\n    }\n\n");
    out.push_str("    /// Mutable `name: String` member, for kinds that have one.\n    pub fn name_mut(&mut self) -> Option<&mut String> {\n        match self {\n");
    for &l in leaves {
        let n = &classes[l].name;
        let has = chain(classes, l).iter().any(|&a| {
            classes[a]
                .fields
                .iter()
                .any(|f| f.name == "name" && f.rust == "String")
        });
        if has {
            let _ = writeln!(out, "            NodeData::{n}(d) => Some(&mut d.name),");
        }
    }
    out.push_str("            _ => None,\n        }\n    }\n}\n\n");
    // accessors
    out.push_str("impl Ast {\n");
    for &l in leaves {
        let n = &classes[l].name;
        let s = snake(n);
        let _ = writeln!(
            out,
            "    /// Payload of a `{n}` node; panics on a kind mismatch.\n    pub fn {s}_data(&self, id: NodeId) -> &{n}Data {{\n        match &self.data[id.index()] {{\n            NodeData::{n}(d) => d,\n            o => panic!(\"expected {n}, got {{:?}}\", o.kind()),\n        }}\n    }}\n\n    /// Mutable payload of a `{n}` node; panics on a kind mismatch.\n    pub fn {s}_data_mut(&mut self, id: NodeId) -> &mut {n}Data {{\n        match &mut self.data[id.index()] {{\n            NodeData::{n}(d) => d,\n            o => panic!(\"expected {n}, got {{:?}}\", o.kind()),\n        }}\n    }}\n"
        );
    }
    out.push_str("}\n");
}

fn main() {
    println!("cargo:rerun-if-changed=nodes.spec");
    println!("cargo:rerun-if-changed=build.rs");
    let text = std::fs::read_to_string("nodes.spec").expect("read nodes.spec");
    let (classes, opaque) = parse_spec(&text);
    finish(classes, opaque);
}

fn finish(mut classes: Vec<Class>, opaque: Vec<String>) {
    let root = classes
        .iter()
        .position(|c| c.name == "Node")
        .expect("spec must declare `abstract Node : - @ ...`");
    // validate
    for (i, c) in classes.iter().enumerate() {
        assert_eq!(
            c.leaf,
            c.subs.is_empty(),
            "{}: node/abstract keyword disagrees with children",
            c.name
        );
        assert_eq!(
            c.name.starts_with("Node") || i == root,
            !c.leaf,
            "{}: astgen naming rule violated",
            c.name
        );
    }
    let mut next = 0;
    assign_ids(&mut classes, root, &mut next);
    let nleaf = next;
    let leaves: Vec<usize> = {
        let mut v: Vec<usize> = (0..classes.len()).filter(|&i| classes[i].leaf).collect();
        v.sort_by_key(|&i| classes[i].type_id);
        v
    };
    // abstract groups in preorder
    let mut groups = Vec::new();
    fn pre(classes: &[Class], id: usize, out: &mut Vec<usize>) {
        if !classes[id].leaf {
            out.push(id);
        }
        for &s in &classes[id].subs {
            pre(classes, s, out);
        }
    }
    pre(&classes, root, &mut groups);

    let mut kind = String::new();
    // ---- NodeKind
    kind.push_str("/// Concrete node kinds in Verilator `VNType` order (astgen type-id order),\n/// followed by `Deleted`.\n#[repr(u16)]\n#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]\npub enum NodeKind {\n");
    let mut seen = BTreeSet::new();
    for &l in &leaves {
        let c = &classes[l];
        assert!(seen.insert(c.name.clone()));
        kind.push_str(&doc_attr(c));
        let _ = writeln!(kind, "    {} = {},", c.name, c.type_id);
    }
    assert!(!seen.contains("Deleted"));
    let _ = writeln!(
        kind,
        "    /// Slot of a freed arena node; not a Verilator type.\n    Deleted = {nleaf},\n}}\n"
    );
    let _ = writeln!(
        kind,
        "/// Number of concrete kinds (Verilator `VNType::NUM_TYPES()`), excluding `Deleted`.\npub const NUM_KINDS: usize = {nleaf};\n"
    );
    let _ = writeln!(
        kind,
        "impl NodeKind {{\n    /// All kinds in id order, `Deleted` last.\n    pub const ALL: [NodeKind; {}] = [",
        nleaf + 1
    );
    for &l in &leaves {
        let _ = writeln!(kind, "        NodeKind::{},", classes[l].name);
    }
    kind.push_str("        NodeKind::Deleted,\n    ];\n\n");
    kind.push_str("    /// Kind for a raw id, if in range.\n    pub fn from_u16(v: u16) -> Option<NodeKind> {\n        NodeKind::ALL.get(usize::from(v)).copied()\n    }\n\n");
    kind.push_str("    /// Static description of this kind.\n    pub const fn info(self) -> &'static NodeInfo {\n        &NODE_INFO[self as usize]\n    }\n\n");
    kind.push_str("    /// Class name without the `Ast` prefix.\n    pub const fn name(self) -> &'static str {\n        NODE_INFO[self as usize].name\n    }\n\n");
    kind.push_str("    /// Whether this kind lies in the contiguous leaf range of `g`.\n    pub const fn is_group(self, g: Group) -> bool {\n        let v = self as u16;\n        let i = &GROUP_INFO[g as usize];\n        v >= i.first && v <= i.last\n    }\n");
    let mut snames = HashMap::new();
    for &g in &groups {
        let c = &classes[g];
        let f = snake(&c.name);
        assert!(
            snames.insert(f.clone(), c.name.clone()).is_none(),
            "predicate collision {f}"
        );
        let test = if c.tmin == 0 {
            format!("v <= {}", c.tmax)
        } else {
            format!("v >= {} && v <= {}", c.tmin, c.tmax)
        };
        let _ = writeln!(
            kind,
            "\n    /// Verilator `Ast{}` range check.\n    pub const fn is_{f}(self) -> bool {{\n        let v = self as u16;\n        {test}\n    }}",
            c.name
        );
    }
    kind.push_str("}\n\n");
    // ---- Group
    kind.push_str("/// Abstract classes (`AstNode*`, plus the root `Node`).\n#[repr(u8)]\n#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]\npub enum Group {\n");
    for &g in &groups {
        let c = &classes[g];
        kind.push_str(&doc_attr(c));
        let _ = writeln!(kind, "    {},", c.name);
    }
    kind.push_str("}\n\n");
    let _ = writeln!(
        kind,
        "/// Number of abstract classes including the root `Node`.\npub const NUM_GROUPS: usize = {};\n",
        groups.len()
    );
    kind.push_str("impl Group {\n    /// All groups in preorder.\n    pub const ALL: [Group; NUM_GROUPS] = [\n");
    for &g in &groups {
        let _ = writeln!(kind, "        Group::{},", classes[g].name);
    }
    kind.push_str("    ];\n\n    /// Static description.\n    pub const fn info(self) -> &'static GroupInfo {\n        &GROUP_INFO[self as usize]\n    }\n}\n\n");
    // ---- NODE_INFO
    let _ = writeln!(
        kind,
        "/// Per-kind static description, indexed by `NodeKind as usize`.\npub static NODE_INFO: [NodeInfo; {}] = [",
        nleaf + 1
    );
    for &l in &leaves {
        let c = &classes[l];
        let ops = eff_ops(&classes, l);
        let ch = chain(&classes, l);
        let mut ptrs = String::new();
        let mut fields = String::new();
        let mut names = BTreeSet::new();
        for &a in &ch {
            for p in &classes[a].ptrs {
                assert!(
                    names.insert(rust_ident(&p.name)),
                    "{}: duplicate member {}",
                    c.name,
                    p.name
                );
                let _ = write!(
                    ptrs,
                    "PtrInfo {{ name: {}, arity: Arity::{}, ty: {} }}, ",
                    q(&p.name),
                    p.arity,
                    q(&p.ty)
                );
            }
            for f in &classes[a].fields {
                assert!(
                    names.insert(rust_ident(&f.name)),
                    "{}: duplicate member {}",
                    c.name,
                    f.name
                );
                let _ = write!(
                    fields,
                    "FieldInfo {{ name: {}, rust_type: {}, cpp_type: {} }}, ",
                    q(&f.name),
                    q(&f.rust),
                    q(&f.cpp)
                );
            }
        }
        let dfg = ch.iter().any(|&a| classes[a].dfg);
        let sup = &classes[c.sup.unwrap()].name;
        let _ = writeln!(
            kind,
            "    NodeInfo {{ name: {}, kind: NodeKind::{}, parent: Group::{}, header: {}, line: {}, {} ptrs: &[{}], fields: &[{}], make_dfg_vertex: {} }},",
            q(&c.name),
            c.name,
            sup,
            q(&c.header),
            c.line,
            op_arrays(&ops),
            ptrs,
            fields,
            dfg
        );
    }
    kind.push_str("    NodeInfo { name: \"Deleted\", kind: NodeKind::Deleted, parent: Group::Node, header: \"\", line: 0, op_arity: [Arity::Unused; 4], op_names: [\"\"; 4], op_types: [\"\"; 4], ptrs: &[], fields: &[], make_dfg_vertex: false },\n];\n\n");
    // ---- GROUP_INFO
    let _ = writeln!(
        kind,
        "/// Per-group static description, indexed by `Group as usize`.\npub static GROUP_INFO: [GroupInfo; {}] = [",
        groups.len()
    );
    for &g in &groups {
        let c = &classes[g];
        let ops = eff_ops(&classes, g);
        let parent = match c.sup {
            Some(s) => format!("Some(Group::{})", classes[s].name),
            None => "None".into(),
        };
        let _ = writeln!(
            kind,
            "    GroupInfo {{ name: {}, group: Group::{}, parent: {}, first: {}, last: {}, header: {}, line: {}, {} }},",
            q(&c.name),
            c.name,
            parent,
            c.tmin,
            c.tmax,
            q(&c.header),
            c.line,
            op_arrays(&ops)
        );
    }
    kind.push_str("];\n");

    // ---- data
    let mut data = String::new();
    for o in &opaque {
        if REAL_TYPES.contains(&o.as_str()) {
            continue;
        }
        let _ = writeln!(
            data,
            "/// Placeholder for the Verilator value type `{o}` (an enum/small class with no Rust definition yet).\n#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]\npub struct {o}(pub u32);\n"
        );
    }
    for &l in &leaves {
        let c = &classes[l];
        let _ = writeln!(
            data,
            "/// Payload of `Ast{0}` (inherited members first).\n#[derive(Clone, Debug, Default, PartialEq)]\npub struct {0}Data {{",
            c.name
        );
        for &a in &chain(&classes, l) {
            for p in &classes[a].ptrs {
                let ty = if p.arity == "List" {
                    "Vec<NodeId>"
                } else {
                    "Option<NodeId>"
                };
                let _ = writeln!(
                    data,
                    "    /// Non-owning `@astgen ptr` link `m_{}` ({}).\n    pub {}: {ty},",
                    p.name,
                    p.ty,
                    rust_ident(&p.name)
                );
            }
            for f in &classes[a].fields {
                let _ = writeln!(
                    data,
                    "    /// C++ `{}`.\n    pub {}: {},",
                    f.cpp,
                    rust_ident(&f.name),
                    f.rust
                );
            }
        }
        for (cls, name, ty) in EXTRA_FIELDS {
            if *cls == c.name {
                let _ = writeln!(
                    data,
                    "    /// Member not in nodes.spec (C++ nested `m` struct).\n    pub {name}: {ty},"
                );
            }
        }
        data.push_str("}\n\n");
    }
    gen_node_data(&mut data, &classes, &leaves);

    // ---- visitor
    let mut vis = String::new();
    vis.push_str("/// One `visit_*` per class. Defaults chain leaf -> parent group -> `visit_node`,\n/// which iterates the children (Verilator `VNVisitor` semantics).\npub trait Visitor: AsVisitorDyn {\n");
    let mut vnames = HashMap::new();
    for c in &classes {
        let f = snake(&c.name);
        assert!(
            vnames.insert(f.clone(), c.name.clone()).is_none(),
            "visitor collision {f}"
        );
        match c.sup {
            None => {
                let _ = writeln!(
                    vis,
                    "    /// Root default: iterate children.\n    fn visit_node(&mut self, ast: &mut Ast, id: NodeId) {{\n        ast.iterate_children(self.as_visitor_dyn(), id);\n    }}\n"
                );
            }
            Some(s) => {
                let _ = writeln!(
                    vis,
                    "    /// Default: forward to `visit_{}`.\n    fn visit_{f}(&mut self, ast: &mut Ast, id: NodeId) {{\n        self.visit_{}(ast, id);\n    }}\n",
                    snake(&classes[s].name),
                    snake(&classes[s].name)
                );
            }
        }
    }
    vis.push_str("}\n\n");
    vis.push_str("impl NodeKind {\n    /// Double-dispatch to the matching `visit_*` of `v`.\n    pub fn dispatch(self, v: &mut dyn Visitor, ast: &mut Ast, id: NodeId) {\n        match self {\n");
    for &l in &leaves {
        let _ = writeln!(
            vis,
            "            NodeKind::{} => v.visit_{}(ast, id),",
            classes[l].name,
            snake(&classes[l].name)
        );
    }
    vis.push_str("            NodeKind::Deleted => panic!(\"visiting a deleted node\"),\n        }\n    }\n}\n");

    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("kind_gen.rs"), kind).unwrap();
    std::fs::write(out.join("data_gen.rs"), data).unwrap();
    std::fs::write(out.join("visitor_gen.rs"), vis).unwrap();
}
