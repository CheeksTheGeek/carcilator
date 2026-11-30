// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The function-based interface (SCE-MI 2.4 sections 4.7 and 5.6): the DPI subset SCE-MI allows, the scope utilities, the rules on
//! call nesting and the SV-Connect pairing rules, as checkers a host can run.
//!
//! * [`DpiType`], [`Signature`] and [`check_signature`]: Table 5.3 (the supported argument types) and 5.6.1.3.2 (strings on imports
//!   only), applied to the declarations of a design; [`lint_sv`] reads them out of SystemVerilog source (`import "DPI-C"` and
//!   `export "DPI-C"` declarations, typedefs of packed structs).
//! * [`check_pair`]: the HDL/HVL pairing rules of 5.6.3.1 (prefix naming, return type, the extra leading `chandle`, functions only).
//! * [`ScopeTable`]: `svGetScopeFromName`, `svGetNameFromScope`, `svSetScope`/`svGetScope`, `svPutUserData`/`svGetUserData` (5.6.2.4)
//!   with the elaboration restriction; the context binding of 4.7.8 (a host object per HDL scope) is a user-data entry.
//! * [`CallTracker`]: the call chain at run time: two levels of nesting (5.6.2.3), exported tasks only inside a context import
//!   chain and imported tasks in zero time (5.6.2.1).
//!
//! Carcilator reaches this through DPI; what its DPI supports and where it falls short of 5.6 is in `docs/ref/scemi/README.md`.

use crate::rules::{FuncRule, Violations};
use std::any::Any;
use std::collections::HashMap;

/// A DPI argument or result type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DpiType {
    // Table 5.3
    Byte { unsigned: bool },
    ShortInt { unsigned: bool },
    Int { unsigned: bool },
    LongInt { unsigned: bool },
    /// A scalar `bit`.
    Bit,
    /// A packed one- or multi-dimensional array of `bit`, linearised to `width` bits (5.6.1.4).
    BitVec { width: u32 },
    /// A packed array of `logic`.
    LogicVec { width: u32 },
    /// `string` (a `const char *`).
    Str,
    /// A packed struct (5.6.1.3.3), `width` bits, 4-state if any field is.
    PackedStruct { width: u32, four_state: bool },
    // outside the SCE-MI subset
    /// A scalar `logic` (not listed in Table 5.3).
    Logic,
    Real,
    ShortReal,
    /// `chandle`: allowed only as the leading scope argument of an SV-Connect HVL-side function (5.6.3.1.3).
    Chandle,
    UnpackedArray { elem: Box<DpiType>, dims: u32 },
    Other(String),
    Void,
}

impl DpiType {
    /// Is the type in the SCE-MI 2 subset of Table 5.3?
    pub fn in_subset(&self) -> bool {
        !matches!(
            self,
            DpiType::Logic | DpiType::Real | DpiType::ShortReal | DpiType::Chandle | DpiType::UnpackedArray { .. } | DpiType::Other(_)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgDir {
    Input,
    Output,
    InOut,
    Ref,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arg {
    pub name: String,
    pub dir: ArgDir,
    pub ty: DpiType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Function,
    Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Import,
    Export,
}

/// A DPI declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// The SystemVerilog name.
    pub name: String,
    /// The C name (the SV name unless aliased).
    pub c_name: String,
    pub kind: Kind,
    pub side: Side,
    pub context: bool,
    pub ret: DpiType,
    pub args: Vec<Arg>,
}

impl Signature {
    pub fn import(name: &str, kind: Kind, ret: DpiType, args: Vec<Arg>) -> Signature {
        Signature { name: name.into(), c_name: name.into(), kind, side: Side::Import, context: true, ret, args }
    }
    pub fn export(name: &str, kind: Kind, ret: DpiType, args: Vec<Arg>) -> Signature {
        Signature { name: name.into(), c_name: name.into(), kind, side: Side::Export, context: false, ret, args }
    }
}

pub fn arg(name: &str, dir: ArgDir, ty: DpiType) -> Arg {
    Arg { name: name.into(), dir, ty }
}

/// The rules a single declaration is checked against (Table 5.3, 5.6.1.3.2): `(rule, message)` per finding.
pub fn check_signature(sig: &Signature) -> Vec<(FuncRule, String)> {
    let mut v = Vec::new();
    let mut ty_check = |what: &str, ty: &DpiType, dir: Option<ArgDir>| {
        if !ty.in_subset() {
            crate::rules::note(&mut v, FuncRule::Type, format!("{}: {what} has type {ty:?}, outside Table 5.3", sig.name));
        }
        if *ty == DpiType::Str {
            if sig.side == Side::Export {
                crate::rules::note(&mut v, FuncRule::StrDir, format!("{}: a string {what} on an export", sig.name));
            } else if matches!(dir, Some(ArgDir::Output | ArgDir::InOut | ArgDir::Ref)) || dir.is_none() {
                crate::rules::note(&mut v, FuncRule::StrDir, format!("{}: a string {what} on an import must be a constant input", sig.name));
            }
        }
    };
    ty_check("result", &sig.ret, None);
    for a in &sig.args {
        ty_check(&format!("argument `{}`", a.name), &a.ty, Some(a.dir));
    }
    v
}

/// The pairing rules of an SV-Connect pair (5.6.3.1): `hdl` is the HDL-side declaration, `hvl` the HVL-side one; `prefix` is the
/// configured prefix (the default of 5.6.3.1.1 is `svc_`).
pub fn check_pair(hdl: &Signature, hvl: &Signature, prefix: &str) -> Vec<(FuncRule, String)> {
    let mut v = Vec::new();
    if hdl.kind == Kind::Task || hvl.kind == Kind::Task {
        crate::rules::note(&mut v, FuncRule::FuncOnly, format!("{} / {}: SV-Connect pairs are functions only", hdl.name, hvl.name));
    }
    if hvl.name != format!("{prefix}{}", hdl.name) {
        crate::rules::note(&mut v, FuncRule::PairName, format!("HVL-side `{}` should be `{prefix}{}`", hvl.name, hdl.name));
    }
    if hvl.ret != hdl.ret {
        crate::rules::note(&mut v, FuncRule::PairRet, format!("{}: return types differ ({:?} / {:?})", hdl.name, hdl.ret, hvl.ret));
    }
    let lead_ok = hvl.args.first().is_some_and(|a| a.ty == DpiType::Chandle && a.dir == ArgDir::Input);
    let rest: Vec<(&DpiType, ArgDir)> = hvl.args.iter().skip(1).map(|a| (&a.ty, a.dir)).collect();
    let want: Vec<(&DpiType, ArgDir)> = hdl.args.iter().map(|a| (&a.ty, a.dir)).collect();
    if !lead_ok || rest != want {
        crate::rules::note(&mut v, FuncRule::PairArgs, format!("{}: the HVL side must have the HDL arguments, in order, behind a leading input chandle", hdl.name));
    }
    v
}

// ---------------------------------------------------------------------------------------------------------------------------
// SV declaration reader
// ---------------------------------------------------------------------------------------------------------------------------

/// Read the DPI declarations (and the packed struct typedefs they use) out of SystemVerilog source. A small reader for the
/// declaration forms of the standard's examples, not a SystemVerilog parser: comments are skipped, then every
/// `import "DPI-C" [context|pure] [cname =] function|task <type> name ( args ) ;` and
/// `export "DPI-C" [cname =] function|task name ;` (the export's argument list is taken from the function declared in the same
/// source) is turned into a [`Signature`].
pub fn parse_sv_decls(src: &str) -> Vec<Signature> {
    let text = strip_comments(src);
    let structs = packed_structs(&text);
    let toks: Vec<String> = tokenize(&text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if (toks[i] == "import" || toks[i] == "export") && toks.get(i + 1).map(String::as_str) == Some("\"DPI-C\"") {
            let side = if toks[i] == "import" { Side::Import } else { Side::Export };
            let mut j = i + 2;
            let mut context = false;
            while let Some(t) = toks.get(j) {
                match t.as_str() {
                    "context" => context = true,
                    "pure" => {}
                    _ => break,
                }
                j += 1;
            }
            // optional `cname =`
            let mut c_name = None;
            if toks.get(j + 1).map(String::as_str) == Some("=") {
                c_name = Some(toks[j].clone());
                j += 2;
            }
            let kind = match toks.get(j).map(String::as_str) {
                Some("task") => Kind::Task,
                Some("function") => Kind::Function,
                _ => {
                    i += 1;
                    continue;
                }
            };
            j += 1;
            let end = toks[j..].iter().position(|t| t == ";").map_or(toks.len(), |p| j + p);
            let decl = &toks[j..end];
            match side {
                Side::Import => {
                    if let Some(mut s) = parse_import(decl, kind, &structs) {
                        s.context = context;
                        if let Some(c) = c_name {
                            s.c_name = c;
                        }
                        out.push(s);
                    }
                }
                Side::Export => {
                    // `export "DPI-C" [cname =] function name;` : the name and the arguments of the SV definition
                    let name = decl.last().cloned().unwrap_or_default();
                    let c = c_name.clone().unwrap_or_else(|| name.clone());
                    let sv_name = if c_name.is_some() { name.clone() } else { c.clone() };
                    let mut sig = find_definition(&toks, &sv_name, kind, &structs).unwrap_or_else(|| Signature::export(&sv_name, kind, DpiType::Void, vec![]));
                    sig.c_name = c;
                    sig.side = Side::Export;
                    sig.context = false;
                    out.push(sig);
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn strip_comments(s: &str) -> String {
    let mut out = String::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if b[i] == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

fn tokenize(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' {
            let st = i;
            i += 1;
            while i < b.len() && b[i] != '"' {
                i += 1;
            }
            i += 1;
            v.push(b[st..i.min(b.len())].iter().collect());
        } else if c.is_alphanumeric() || c == '_' || c == '$' || c == '\'' {
            let st = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '$' || b[i] == '\'') {
                i += 1;
            }
            v.push(b[st..i].iter().collect());
        } else {
            v.push(c.to_string());
            i += 1;
        }
    }
    v
}

/// `typedef struct packed { ... } Name;` : name -> width in bits (fields of the scalar widths; a field of another struct adds its width).
fn packed_structs(text: &str) -> HashMap<String, (u32, bool)> {
    let toks = tokenize(text);
    let mut map: HashMap<String, (u32, bool)> = HashMap::new();
    let mut i = 0;
    while i + 3 < toks.len() {
        if toks[i] == "typedef" && toks[i + 1] == "struct" && toks[i + 2] == "packed" && toks[i + 3] == "{" {
            let close = toks[i + 3..].iter().position(|t| t == "}").map_or(toks.len(), |p| i + 3 + p);
            let name = toks.get(close + 1).cloned().unwrap_or_default();
            let body = &toks[i + 4..close];
            let (mut width, mut four) = (0u32, false);
            for field in body.split(|t| t == ";").filter(|f| !f.is_empty()) {
                let (ty, _used) = parse_type(field, &map);
                match ty {
                    DpiType::Byte { .. } => width += 8,
                    DpiType::ShortInt { .. } => width += 16,
                    DpiType::Int { .. } => width += 32,
                    DpiType::LongInt { .. } => width += 64,
                    DpiType::Bit => width += 1,
                    DpiType::Logic => {
                        width += 1;
                        four = true;
                    }
                    DpiType::BitVec { width: w } => width += w,
                    DpiType::LogicVec { width: w } => {
                        width += w;
                        four = true;
                    }
                    DpiType::PackedStruct { width: w, four_state } => {
                        width += w;
                        four |= four_state;
                    }
                    _ => {}
                }
            }
            map.insert(name, (width, four));
            i = close;
        }
        i += 1;
    }
    map
}

/// Parse a type at the head of `toks`: returns the type and the number of tokens it used.
fn parse_type(toks: &[String], structs: &HashMap<String, (u32, bool)>) -> (DpiType, usize) {
    let mut i;
    let mut unsigned = false;
    let first = toks.first().map(String::as_str).unwrap_or("");
    let base = match first {
        "byte" | "shortint" | "int" | "longint" | "integer" => {
            i = 1;
            if toks.get(1).map(String::as_str) == Some("unsigned") {
                unsigned = true;
                i = 2;
            } else if toks.get(1).map(String::as_str) == Some("signed") {
                i = 2;
            }
            match first {
                "byte" => DpiType::Byte { unsigned },
                "shortint" => DpiType::ShortInt { unsigned },
                "int" => DpiType::Int { unsigned },
                "longint" => DpiType::LongInt { unsigned },
                // `integer` is a 32 bit packed 4-state vector (the standard's own examples use it)
                _ => DpiType::LogicVec { width: 32 },
            }
        }
        "bit" | "logic" | "reg" => {
            i = 1;
            let four = first != "bit";
            let mut width = 1u32;
            let mut vec = false;
            while toks.get(i).map(String::as_str) == Some("[") {
                // [a:b]
                let close = toks[i..].iter().position(|t| t == "]").map_or(toks.len(), |p| i + p);
                let inner = &toks[i + 1..close];
                if let (Some(a), Some(b)) = (inner.first().and_then(|t| t.parse::<i64>().ok()), inner.last().and_then(|t| t.parse::<i64>().ok())) {
                    let w = (a - b).unsigned_abs() as u32 + 1;
                    width = if vec { width * w } else { w };
                } else {
                    width = 0;
                }
                vec = true;
                i = close + 1;
            }
            if vec {
                if four { DpiType::LogicVec { width } } else { DpiType::BitVec { width } }
            } else if four {
                DpiType::Logic
            } else {
                DpiType::Bit
            }
        }
        "string" => {
            i = 1;
            DpiType::Str
        }
        "real" => {
            i = 1;
            DpiType::Real
        }
        "shortreal" => {
            i = 1;
            DpiType::ShortReal
        }
        "chandle" => {
            i = 1;
            DpiType::Chandle
        }
        "void" => {
            i = 1;
            DpiType::Void
        }
        name if structs.contains_key(name) => {
            i = 1;
            let (w, f) = structs[name];
            DpiType::PackedStruct { width: w, four_state: f }
        }
        other => {
            i = 1;
            DpiType::Other(other.to_string())
        }
    };
    (base, i)
}

fn parse_args(toks: &[String], structs: &HashMap<String, (u32, bool)>) -> Vec<Arg> {
    let mut args = Vec::new();
    let mut dir = ArgDir::Input;
    for part in toks.split(|t| t == ",") {
        let mut p = part;
        if p.is_empty() {
            continue;
        }
        match p[0].as_str() {
            "input" => {
                dir = ArgDir::Input;
                p = &p[1..];
            }
            "output" => {
                dir = ArgDir::Output;
                p = &p[1..];
            }
            "inout" => {
                dir = ArgDir::InOut;
                p = &p[1..];
            }
            "ref" => {
                dir = ArgDir::Ref;
                p = &p[1..];
            }
            _ => {}
        }
        if p.is_empty() {
            continue;
        }
        // a bare name has an implicit type (`input enableParity;` in the standard's own 5.6.1.3.3 example): read as a scalar `bit`
        let is_type_word = |t: &str| {
            matches!(t, "byte" | "shortint" | "int" | "longint" | "integer" | "bit" | "logic" | "reg" | "string" | "real" | "shortreal" | "chandle" | "void")
                || structs.contains_key(t)
        };
        let (mut ty, used) = if p.len() == 1 && !is_type_word(&p[0]) { (DpiType::Bit, 0) } else { parse_type(p, structs) };
        let rest = &p[used..];
        // `name` then maybe unpacked dimensions `[1:10]`
        let name = rest.first().cloned().unwrap_or_default();
        if rest.iter().skip(1).any(|t| t == "[") {
            let dims = rest.iter().filter(|t| *t == "[").count() as u32;
            ty = DpiType::UnpackedArray { elem: Box::new(ty), dims };
        }
        args.push(Arg { name, dir, ty });
    }
    args
}

fn parse_import(decl: &[String], kind: Kind, structs: &HashMap<String, (u32, bool)>) -> Option<Signature> {
    // [type] name ( args )
    let open = decl.iter().position(|t| t == "(")?;
    let head = &decl[..open];
    let name = head.last()?.clone();
    let ret_toks = &head[..head.len() - 1];
    let ret = if ret_toks.is_empty() { DpiType::Void } else { parse_type(ret_toks, structs).0 };
    let close = decl.iter().rposition(|t| t == ")")?;
    let args = parse_args(&decl[open + 1..close], structs);
    Some(Signature { name: name.clone(), c_name: name, kind, side: Side::Import, context: false, ret, args })
}

/// The SV definition `function [type] name ( args );` or `function [type] name; input ...;` of an exported function.
fn find_definition(toks: &[String], name: &str, kind: Kind, structs: &HashMap<String, (u32, bool)>) -> Option<Signature> {
    let kw = if kind == Kind::Task { "task" } else { "function" };
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == kw && toks.get(i - usize::from(i > 0)).map(String::as_str) != Some("\"DPI-C\"") {
            // find the name at or before the first `(` or `;`
            let stop = toks[i..].iter().position(|t| t == "(" || t == ";").map_or(toks.len(), |p| i + p);
            let head: Vec<String> = toks[i + 1..stop].iter().filter(|t| *t != "automatic" && *t != "static").cloned().collect();
            if head.last().map(String::as_str) == Some(name) {
                let ret_toks = &head[..head.len() - 1];
                let ret = if ret_toks.is_empty() { DpiType::Void } else { parse_type(ret_toks, structs).0 };
                let mut args = Vec::new();
                if toks[stop] == "(" {
                    let close = toks[stop..].iter().position(|t| t == ")").map_or(toks.len(), |p| stop + p);
                    args = parse_args(&toks[stop + 1..close], structs);
                } else {
                    // old style: `input type name;` statements before the first statement
                    let mut k = stop + 1;
                    while k < toks.len() && matches!(toks[k].as_str(), "input" | "output" | "inout") {
                        let end = toks[k..].iter().position(|t| t == ";").map_or(toks.len(), |p| k + p);
                        args.extend(parse_args(&toks[k..end], structs));
                        k = end + 1;
                    }
                }
                return Some(Signature { name: name.to_string(), c_name: name.to_string(), kind, side: Side::Export, context: false, ret, args });
            }
        }
        i += 1;
    }
    None
}

/// Check every DPI declaration in `src` against the subset rules (Table 5.3 and 5.6.1.3.2); returns the violations as
/// `(declaration, rule, message)`.
pub fn lint_sv(src: &str) -> Vec<(String, FuncRule, String)> {
    let mut out = Vec::new();
    for s in parse_sv_decls(src) {
        for (r, m) in check_signature(&s) {
            out.push((s.name.clone(), r, m));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------
// Scopes and user data (5.6.2.4)
// ---------------------------------------------------------------------------------------------------------------------------

/// A DPI scope handle (`svScope`); never 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scope(pub usize);

/// The scope registry of the function-based interface: names, the current scope and per scope user data keyed by `userKey`.
#[derive(Default)]
pub struct ScopeTable {
    names: Vec<String>,
    by_name: HashMap<String, usize>,
    current: Option<usize>,
    user: HashMap<(usize, usize), Box<dyn Any + Send>>,
    elaborated: bool,
    t_ps: u64,
    viol: Violations,
}

impl ScopeTable {
    pub fn new() -> ScopeTable {
        ScopeTable::default()
    }
    pub fn set_time(&mut self, t_ps: u64) {
        self.t_ps = t_ps;
    }
    /// A scope appears during elaboration (a context import's calling scope, a module with an export).
    pub fn define(&mut self, name: &str) -> Scope {
        if let Some(&i) = self.by_name.get(name) {
            return Scope(i + 1);
        }
        self.names.push(name.to_string());
        self.by_name.insert(name.to_string(), self.names.len() - 1);
        Scope(self.names.len())
    }
    /// Design elaboration is complete: the scope functions are usable from now on.
    pub fn elaboration_done(&mut self) {
        self.elaborated = true;
    }
    fn early(&mut self, what: &str) {
        if !self.elaborated {
            self.viol.push(FuncRule::ScopeEarly, self.t_ps, "-", format!("{what} before the end of elaboration"));
        }
    }
    /// `svGetScopeFromName`.
    pub fn get_scope_from_name(&mut self, name: &str) -> Option<Scope> {
        self.early("svGetScopeFromName");
        self.by_name.get(name).map(|i| Scope(i + 1))
    }
    /// `svGetNameFromScope`.
    pub fn get_name_from_scope(&mut self, s: Scope) -> Option<&str> {
        self.early("svGetNameFromScope");
        self.names.get(s.0.wrapping_sub(1)).map(String::as_str)
    }
    /// `svSetScope`: returns the previous scope.
    pub fn set_scope(&mut self, s: Scope) -> Option<Scope> {
        self.early("svSetScope");
        self.current.replace(s.0 - 1).map(|i| Scope(i + 1))
    }
    /// `svGetScope`: the scope of the running context import.
    pub fn get_scope(&mut self) -> Option<Scope> {
        self.early("svGetScope");
        self.current.map(|i| Scope(i + 1))
    }
    /// `svPutUserData(scope, userKey, userData)`.
    pub fn put_user_data<T: Any + Send>(&mut self, s: Scope, key: usize, data: T) {
        self.early("svPutUserData");
        self.user.insert((s.0, key), Box::new(data));
    }
    /// `svGetUserData(scope, userKey)`: the data stored for exactly this scope and key.
    pub fn get_user_data<T: Any + Send>(&mut self, s: Scope, key: usize) -> Option<&mut T> {
        self.early("svGetUserData");
        self.user.get_mut(&(s.0, key)).and_then(|b| b.downcast_mut::<T>())
    }
    pub fn violations(&self) -> &Violations {
        &self.viol
    }
    pub fn take_violations(&mut self) -> Vec<crate::rules::Violation> {
        self.viol.take()
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// Call chain (5.6.2.1, 5.6.2.3)
// ---------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Frame {
    name: String,
    side: Side,
    kind: Kind,
    context: bool,
    t_ps: u64,
}

/// Tracks the DPI call chain: the glue reports every import and export entry and exit.
#[derive(Default)]
pub struct CallTracker {
    stack: Vec<Frame>,
    max_depth: usize,
    viol: Violations,
}

impl CallTracker {
    pub fn new() -> CallTracker {
        CallTracker::default()
    }
    pub fn depth(&self) -> usize {
        self.stack.len()
    }
    pub fn max_depth(&self) -> usize {
        self.max_depth
    }

    fn push(&mut self, f: Frame) {
        let t = f.t_ps;
        let who = f.name.clone();
        self.stack.push(f);
        self.max_depth = self.max_depth.max(self.stack.len());
        if self.stack.len() as i64 > crate::mutation::off("nest_depth", 2) {
            let chain: Vec<&str> = self.stack.iter().map(|x| x.name.as_str()).collect();
            self.viol.push(FuncRule::Nest, t, &who, format!("call chain of {} levels ({}): SCE-MI 2 supports two", self.stack.len(), chain.join(" -> ")));
        }
    }

    /// An imported function or task is entered (called from HDL, or from an export).
    pub fn enter_import(&mut self, name: &str, kind: Kind, context: bool, t_ps: u64) {
        self.push(Frame { name: name.into(), side: Side::Import, kind, context, t_ps });
    }

    /// The imported call returns at `t_ps`: an imported task chain must take no simulation time (5.6.2.1).
    pub fn exit_import(&mut self, t_ps: u64) {
        if let Some(f) = self.stack.pop()
            && f.kind == Kind::Task
            && t_ps != f.t_ps
        {
            self.viol.push(FuncRule::TaskTime, t_ps, &f.name, format!("imported task entered at {} ps returned at {t_ps} ps", f.t_ps));
        }
    }

    /// An exported function or task is called (from C).
    pub fn enter_export(&mut self, name: &str, kind: Kind, t_ps: u64) {
        if kind == Kind::Task && !self.stack.iter().any(|f| f.side == Side::Import && f.context) {
            self.viol.push(FuncRule::TaskCtx, t_ps, name, "exported task called outside a context imported call chain".into());
        }
        self.push(Frame { name: name.into(), side: Side::Export, kind, context: false, t_ps });
    }

    pub fn exit_export(&mut self) {
        self.stack.pop();
    }

    pub fn violations(&self) -> &Violations {
        &self.viol
    }
    pub fn take_violations(&mut self) -> Vec<crate::rules::Violation> {
        self.viol.take()
    }
}
