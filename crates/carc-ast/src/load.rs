// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Loader for Verilator `--dump-tree-addrids` tree dumps: the inverse of [`crate::dump`].
//!
//! [`load_tree`] rebuilds an [`Ast`] from the text of a `*.tree` file written by
//! `AstNode::dumpTreeFile` (`--dumpi-tree N --dump-tree-addrids`): node kinds, the
//! `N:` operand-slot prefixes and sibling order, file lines, names, the `@dt=` data-type
//! links, every pointer and flag the per-class `dump()` overrides print, the `TYPETABLE`
//! detail lines and `Const` values (through `Number::from_verilog` on the printed ascii).
//! Loading a dump and dumping the result again reproduces the original text byte for
//! byte (`tests/load.rs` checks this on the committed fixtures and on every stage of the
//! reference designs).
//!
//! # Pointer labels
//!
//! `(ABC)` labels are only meaningful inside one file. The loader resolves each label to
//! one [`NodeId`]; a label first seen as a pointer to a node that the file prints later
//! gets a placeholder node that is upgraded in place once its line (or an inline `-> KIND
//! (L) ...` expansion) is read. A label whose node is never printed stays a detached
//! placeholder `Text` node, so re-dumping still shows the same label.
//!
//! # Fields the dump does not print (unrecoverable)
//!
//! The loader leaves these at their payload defaults. They do not influence the dump, so
//! they cannot be recovered from it. Pointers that are derivable from the printed ones
//! are filled in (see each bullet).
//!
//! * Every kind: `userN` values other than the pointer labels `uN=(X)` (kept in
//!   [`Ast::dump_user`]); the per-node `editCount`, `clonep`, `cloneCnt`; the
//!   `m_didWidth`-style bits that no `dump()` prints.
//! * Data types (`dumpSmall`): `numeric` loses UNSIGNED vs "nothing printed" (UNSIGNED is
//!   assumed), a signed `double` is shown without `s`; width/widthMin of `double`/`string`
//!   basic types are not printed (set to 0); array declared ranges are derived from the
//!   child `Range` constants, not stored; `ClassRefDType` class name and `AssocArray` key
//!   are not recoverable.
//! * `BasicDType`: `nrange` when a `Range` child exists (the dump only prints
//!   `range=[l:r]` without one).
//! * `Var`: `origName`, `tag`, `pinNum`, `fsmExpand`, `sc`-related details, the
//!   `declDirection` value (the dump prints `direction` after `dd=`, so a differing
//!   declared direction is reconstructed as an arbitrary different one), `attrClocker`,
//!   `attrIsolateAssign`, `attrSFormat`, `attrSplitVar`, every `m_*` flag without a
//!   `[...]` tag (e.g. `isDpiOpenArray` for non-array, `trace`, `isStatic`, `funcLocal`
//!   for tasks), `varType` details such as `isGenVar`.
//! * `Module`/`Class`/`Package`/`Iface`: `origName`, `someInstanceName`, `hierParams`,
//!   `hierBlock`, `recursive` vs `recursiveClone` distinction beyond the printed tag,
//!   `modTrace`, `classOrPackagep`, `defaultDisablep`, `hasGParam`, `hasParameterList`,
//!   `unconnectedDrive` (the dump prints `[UCDRV]` for TRUE and DEFAULT_TRUE alike; loaded as
//!   `TRUE`), `declTokenNum`, `coverage`/`covergroup` internals not tagged, `cgAutoBinMax`
//!   when zero.
//! * `Cell`: `modNameFileline`, `origName`, `hasIfaceVar`, `trace`; `modName` only when the
//!   cell is unlinked.
//! * `Pin`: `modPTypep`, `pinNum`, `origName`, `svImplicit` beyond tag.
//! * `Func`/`Task`: `cname` (unless a DPI `c=`), `dpiCDecl`, `dpiOpenParent` (any value is
//!   loaded as 1), `isConstructor`, `didProto`, `dpiContext`, `dpiPure`, `dpiTask`,
//!   `isHideLocal`, `isHideProtected`, `underGenerate`, `isCovergroupSample`, `purity`.
//! * `CFunc`: the `scopep` link (re-derived: the enclosing `Scope`), `isTrace`, `dontCombine`, `declPrivate`, `keepIfEmpty`,
//!   `funcPublic` (re-derived: entry point and not loose, under a Scope), `recursive`, `isCovergroupSample` and `slow` details not tagged;
//!   `isConst` is `UNKNOWN` when neither `[CONST]` nor `[!CONST]` is printed.
//! * `CMethodHard`: `VIsCached` is stored as `0`/`1` (only the cached bit is printed).
//! * `FuncRef`/`TaskRef`/`New`: `inlinedDots` only with `inline.=`; `purity`, `isImplicit`
//!   when untagged. `taskp` is set from the inline task dump.
//! * `VarRef`: `varp` is taken from the inline `VarScope`/`Var` dump; `varScopep` and `varp`
//!   are both set when a `VarScope` is printed (the dump shows only the scope).
//! * `VarScope`: `optimizeLifePost`, `forkByValue`. `Scope`: `name` is printed.
//! * `SFormatF`: nothing beyond text/flags (`exprFormat`/`optionalFormat` are payload extras).
//! * `Const`: `V3Number` internals beyond the ascii (`origParamName` is restored through
//!   `Netlist::const_orig_param_names`).
//! * `Netlist`: `typeTablep`, `topScopep`, `constPoolPkgp`, `dollarUnitPkgp` are re-derived
//!   from the tree shape and names; the remaining global pointers
//!   (`stdPackagep`, `dpiExportTriggerp`, `delaySchedulerp`, `nbaEventp`, ...) are not printed.
//! * `TypeTable`: `constraintRefp`, `emptyQueuep`, `queueIndexp`, `streamp`, `voidp`
//!   (children are printed, the cached pointers are not).
//! * `Text`: text longer than 120 characters is truncated by the dump.
//! * `Always`/`Initial`/`Begin`: flags without tags (`unnamed` is `[UNNAMED]`, etc.).
//! * `Triggered`, `Typedef`: `tag`, `declTokenNum`, `isHideLocal`/`isHideProtected`.
//! * `Active`: `name` is printed; nothing else lost. `CCall`: `argTypes` (not printed);
//!   `funcp` from the inline dump.

use std::collections::{BTreeMap, HashMap, HashSet};

use carc_util::{FileLineId, FileLineTable};

use crate::data::*;
use crate::dump::{DumpUser as DU, has_dtype, set_dtype_info, set_virt_ref_dtype};
use crate::{Ast, NodeId, NodeKind};

type R<T> = Result<T, String>;

/// Text cursor over the tail of a dump line.
struct Cur<'a> {
    s: &'a str,
    line: usize,
}

impl<'a> Cur<'a> {
    fn eat(&mut self, lit: &str) -> bool {
        if let Some(r) = self.s.strip_prefix(lit) {
            self.s = r;
            true
        } else {
            false
        }
    }
    fn starts(&self, lit: &str) -> bool {
        self.s.starts_with(lit)
    }
    fn err<T>(&self, msg: &str) -> R<T> {
        let ctx: String = self.s.chars().take(80).collect();
        Err(format!("tree line {}: {msg} at `{ctx}`", self.line))
    }
    fn expect(&mut self, lit: &str) -> R<()> {
        if self.eat(lit) {
            Ok(())
        } else {
            self.err(&format!("expected `{lit}`"))
        }
    }
    /// Up to (not including) the next space.
    fn word(&mut self) -> &'a str {
        let n = self.s.find(' ').unwrap_or(self.s.len());
        let (w, r) = self.s.split_at(n);
        self.s = r;
        w
    }
    /// Up to (not including) `stop`; the stop character is consumed.
    fn until(&mut self, stop: char) -> R<&'a str> {
        match self.s.find(stop) {
            Some(n) => {
                let (w, r) = self.s.split_at(n);
                self.s = &r[stop.len_utf8()..];
                Ok(w)
            }
            None => self.err(&format!("missing `{stop}`")),
        }
    }
    fn int(&mut self) -> R<i64> {
        let neg = self.eat("-");
        let n = self
            .s
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(self.s.len());
        if n == 0 {
            return self.err("expected integer");
        }
        let (d, r) = self.s.split_at(n);
        self.s = r;
        let v: i64 = d.parse().map_err(|_| format!("bad integer `{d}`"))?;
        Ok(if neg { -v } else { v })
    }
    /// A pointer label: `0` or `(ABC)`.
    fn label(&mut self) -> R<&'a str> {
        if self.starts("(") {
            let n = self.s.find(')').ok_or("unterminated label")?;
            let (w, r) = self.s.split_at(n + 1);
            self.s = r;
            Ok(w)
        } else if self.eat("0") {
            Ok("0")
        } else {
            self.err("expected label")
        }
    }
    fn is_end(&self) -> bool {
        self.s.is_empty()
    }
    /// `" [X]"` where `f(X)` is an enumerator; consumes it on success.
    fn eat_enum<T>(&mut self, f: impl Fn(&str) -> Option<T>) -> Option<T> {
        let r = self.s.strip_prefix(" [")?;
        let end = r.find(']')?;
        let v = f(&r[..end])?;
        self.s = &r[end + 1..];
        Some(v)
    }
}

macro_rules! flags {
    ($cur:expr, $d:expr; $($lit:literal => $field:ident),+ $(,)?) => {
        $(if $cur.eat($lit) { $d.$field = true; })+
    };
}

macro_rules! data_mut {
    ($ast:expr, $id:expr, $v:ident) => {
        match &mut $ast.data[$id.index()] {
            NodeData::$v(d) => d,
            _ => unreachable!("kind checked by caller"),
        }
    };
}

/// Inverse of `Number::ascii()`.
fn parse_const(t: &str) -> Result<carc_number::Number, String> {
    use carc_number::Number;
    if t == "null" {
        return Ok(Number::null());
    }
    if t == "1step" {
        return Ok(Number::one_step());
    }
    if let Some(body) = t.strip_prefix('"') {
        let body = body
            .strip_suffix('"')
            .ok_or("unterminated string constant")?;
        let bytes: Vec<u8> = body.chars().map(|c| c as u32 as u8).collect();
        return Ok(Number::from_bytes_string(&bytes));
    }
    if let Some(rest) = t.strip_prefix('?') {
        let (w, tail) = rest.split_once('?').ok_or("bad unsized constant")?;
        let width: i32 = w.parse().map_err(|_| "bad unsized width".to_string())?;
        let mut n = Number::from_verilog(&format!("{w}'{tail}"))?;
        n.set_width(width, false);
        return Ok(n);
    }
    if !t.contains('\'') && (t.contains('.') || t.contains("inf") || t.contains("nan")) {
        let v: f64 = t.parse().map_err(|_| "bad real constant".to_string())?;
        return Ok(Number::from_f64(v));
    }
    // `Number::ascii` drops leading zero digits, but `from_verilog` extends a leading x/z
    // digit; restore the zeros so e.g. `4'bz1z` (= 4'b0z1z) round-trips.
    if let Some((w, rest)) = t.split_once('\'') {
        let rest = rest.strip_prefix(['s', 'S']).unwrap_or(rest);
        if let (Ok(width), Some(base), digits) = (
            w.parse::<usize>(),
            rest.chars().next().map(|c| c.to_ascii_lowercase()),
            rest.get(1..).unwrap_or(""),
        ) && let Some(bits) = match base {
            'b' => Some(1),
            'o' => Some(3),
            'h' => Some(4),
            _ => None,
        } && digits.starts_with(['x', 'X', 'z', 'Z', '?'])
        {
            let want = width.div_ceil(bits);
            if digits.len() < want {
                let (sg, _) = t.split_at(t.find('\'').unwrap() + 1);
                let signed = if rest.len() != t.len() - sg.len() {
                    "s"
                } else {
                    ""
                };
                let pad = "0".repeat(want - digits.len());
                return Number::from_verilog(&format!("{sg}{signed}{base}{pad}{digits}"));
            }
        }
    }
    Number::from_verilog(t)
}

/// Inverse of `quote_name_controls`.
fn unquote_name(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            match b[i + 1] {
                b'\\' | b'"' => {
                    out.push(b[i + 1]);
                    i += 2;
                }
                b'n' => {
                    out.push(b'\n');
                    i += 2;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 2;
                }
                b't' => {
                    out.push(b'\t');
                    i += 2;
                }
                b'0'..=b'3'
                    if i + 3 < b.len()
                        && b[i + 2].is_ascii_digit()
                        && b[i + 3].is_ascii_digit() =>
                {
                    let v = ((b[i + 1] - b'0') << 6) | ((b[i + 2] - b'0') << 3) | (b[i + 3] - b'0');
                    out.push(v);
                    i += 4;
                }
                _ => {
                    out.push(b[i]);
                    i += 1;
                }
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Inverse of the `AstText::dump` escaping.
fn unescape_text(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

struct Loader<'a> {
    ast: Ast,
    fls: &'a mut FileLineTable,
    labels: HashMap<String, NodeId>,
    stubs: HashSet<NodeId>,
    /// dtype descriptions seen at a use site before the dtype node's own line
    stub_small: HashMap<NodeId, (i32, i32, VSigning, bool)>,
    kinds: HashMap<String, NodeKind>,
    /// Highest file number already interned in `fls`.
    files: u32,
    orig_params: BTreeMap<NodeId, String>,
    line: usize,
}

/// Parsed `(width, widthMin, numeric, generic)` of a `dumpSmall` text.
type Small = Option<(i32, i32, VSigning, bool)>;

impl<'a> Loader<'a> {
    fn node_for(&mut self, label: &str) -> Option<NodeId> {
        if label == "0" {
            return None;
        }
        if let Some(&n) = self.labels.get(label) {
            return Some(n);
        }
        let n = self.ast.new_node(NodeKind::Text, FileLineId::NONE);
        self.stubs.insert(n);
        self.labels.insert(label.to_string(), n);
        self.ast.dump_labels.insert(n, label.to_string());
        Some(n)
    }

    fn lab(&mut self, cur: &mut Cur) -> R<Option<NodeId>> {
        let l = cur.label()?;
        Ok(self.node_for(l))
    }

    /// Define the node behind `label` with `kind`, upgrading a placeholder in place.
    fn define(&mut self, label: &str, kind: NodeKind, fl: FileLineId, cur: &Cur) -> R<NodeId> {
        if label == "0" {
            return cur.err("node with null label");
        }
        if let Some(&id) = self.labels.get(label) {
            if self.stubs.remove(&id) {
                self.ast.hdr[id.index()].kind = kind;
                self.ast.data[id.index()] = NodeData::new(kind);
                if let Some(v) = self.stub_small.remove(&id) {
                    set_dtype_info(&mut self.ast.data[id.index()], v);
                }
            } else if self.ast.kind(id) != kind {
                return cur.err(&format!(
                    "label {label} redefined as {} (was {})",
                    kind.name(),
                    self.ast.kind(id).name()
                ));
            }
            self.ast.set_fileline(id, fl);
            return Ok(id);
        }
        let id = self.ast.new_node(kind, fl);
        self.labels.insert(label.to_string(), id);
        self.ast.dump_labels.insert(id, label.to_string());
        Ok(id)
    }

    fn fileline(&mut self, text: &str, cur: &Cur) -> R<FileLineId> {
        // {letters}{lineno}{two column letters}
        let nl = text
            .find(|c: char| !c.is_ascii_lowercase())
            .ok_or_else(|| format!("bad fileline `{text}`"))?;
        let (letters, rest) = text.split_at(nl);
        let nd = rest
            .find(|c: char| !c.is_ascii_digit())
            .ok_or_else(|| format!("bad fileline `{text}`"))?;
        let (digits, col) = rest.split_at(nd);
        if letters.is_empty() || digits.is_empty() || col.len() != 2 {
            return cur.err(&format!("bad fileline `{text}`"));
        }
        let mut file = 0u32;
        for c in letters.bytes() {
            file = file * 26 + (c - b'a') as u32;
        }
        let line: u32 = digits.parse().map_err(|_| format!("bad line `{digits}`"))?;
        let cb = col.as_bytes();
        let column = (cb[0] - b'a') as u32 * 26 + (cb[1] - b'a') as u32;
        while self.files < file {
            self.files += 1;
            let n = self.files;
            let id = self.fls.intern(&format!("tree#{n}"), 0, 0, 0, 0);
            if self.fls.file_number(id) != n {
                return cur.err("FileLineTable was not fresh (file numbers do not line up)");
            }
        }
        let name = if file == 0 {
            "COMMAND_LINE".to_string()
        } else {
            format!("tree#{file}")
        };
        Ok(self.fls.intern(&name, line, column, line, column))
    }

    /// Header `KIND (L) {fl}` -> (kind, label, fileline).
    fn head(&mut self, cur: &mut Cur) -> R<(NodeKind, String, FileLineId)> {
        let kw = cur.word();
        let Some(&kind) = self.kinds.get(kw) else {
            return cur.err(&format!("unknown node kind `{kw}`"));
        };
        cur.expect(" ")?;
        let label = cur.label()?.to_string();
        cur.expect(" {")?;
        let fl = cur.until('}')?;
        let fl = self.fileline(fl, cur)?;
        Ok((kind, label, fl))
    }

    /// `KIND (L) {fl}...` embedded in another node's tail.
    fn inline(&mut self, cur: &mut Cur) -> R<NodeId> {
        let (kind, label, fl) = self.head(cur)?;
        let id = self.define(&label, kind, fl, cur)?;
        self.body(id, kind, cur)?;
        Ok(id)
    }

    /// Skip/parse a `dumpSmall` text `(G/sw32)u[1:0]` etc.
    fn small(&mut self, cur: &mut Cur) -> R<Small> {
        cur.expect("(")?;
        let res: Small;
        if cur.eat("?)") {
            res = None;
        } else {
            let generic = cur.eat("G/");
            let (mut signed, mut nosign) = (false, false);
            if !cur.starts("str") {
                signed = cur.eat("s");
                nosign = cur.eat("n");
            }
            let width = if cur.eat("d") || cur.eat("str") {
                // double / string: no width printed (VBasicDTypeKwd width is 64)
                64
            } else if cur.eat("w") {
                cur.eat("u");
                cur.int()? as i32
            } else {
                return cur.err("bad dumpSmall");
            };
            let mut min = width;
            if cur.eat("/") {
                min = cur.int()? as i32;
            }
            cur.expect(")")?;
            let numeric = if signed {
                VSigning::SIGNED
            } else if nosign {
                VSigning::NOSIGN
            } else {
                VSigning::UNSIGNED
            };
            res = Some((width, min, numeric, generic));
        }
        if res.is_none() {
            // `(?)` has no suffix
            return Ok(None);
        }
        // class-specific suffix
        if cur.eat("uc[") || cur.eat("u[") || cur.eat("p[") {
            cur.until(']')?;
        } else if cur.eat("class:") {
            cur.word();
        } else if cur.eat("[assoc-") {
            cur.until(']')?;
        } else {
            for lit in [
                "ref", "enum", "member", "void", "stream", "[*]", "[queue]", "$[]", "iface",
            ] {
                if cur.eat(lit) {
                    break;
                }
            }
        }
        Ok(res)
    }

    fn apply_small(&mut self, node: NodeId, small: Small) {
        if let Some(v) = small {
            if self.stubs.contains(&node) {
                self.stub_small.insert(node, v);
            }
            set_dtype_info(&mut self.ast.data[node.index()], v);
        }
    }

    /// Everything after the header up to (excluding) the next token the parent owns.
    fn body(&mut self, id: NodeId, kind: NodeKind, cur: &mut Cur) -> R<()> {
        // user pointers
        while cur.starts(" u") {
            let b = cur.s.as_bytes();
            if b.len() > 3 && (b'1'..=b'4').contains(&b[2]) && b[3] == b'=' {
                let n = (b[2] - b'0') as usize;
                cur.s = &cur.s[4..];
                if cur.eat("#") {
                    let v = cur.int()? as u64;
                    self.ast.set_dump_user(id, n, Some(DU::Int(v)));
                } else {
                    let p = self.lab(cur)?;
                    self.ast.set_dump_user(id, n, p.map(DU::Ptr));
                }
            } else {
                break;
            }
        }
        if has_dtype(kind) {
            cur.expect(" @dt=")?;
            let target = cur.until('@')?;
            let dt = if target == "this" {
                Some(id)
            } else {
                self.node_for(target)
            };
            self.ast.set_dtype(id, dt);
            if let Some(dt) = dt {
                let small = self.small(cur)?;
                self.apply_small(dt, small);
            }
        }
        // `IF` prints "  [UNQ]" (empty verilogKwd), which is not a name field.
        if cur.starts("  ") && kind != NodeKind::If {
            self.name(id, kind, cur)?;
        }
        self.extras(id, kind, cur)
    }

    fn name(&mut self, id: NodeId, kind: NodeKind, cur: &mut Cur) -> R<()> {
        cur.expect("  ")?;
        match kind {
            NodeKind::Const => {
                let mut t = cur.s;
                cur.s = "";
                if let Some(n) = t.rfind(" origParamName=") {
                    let orig = t[n + " origParamName=".len()..].to_string();
                    t = &t[..n];
                    self.orig_params.insert(id, orig);
                }
                let num = parse_const(t)
                    .map_err(|e| format!("tree line {}: bad constant `{t}`: {e}", self.line))?;
                data_mut!(self.ast, id, Const).num = num;
            }
            NodeKind::Comment | NodeKind::SFormatF => {
                // free text with spaces: strip the known trailing tags
                let full = cur.s;
                let mut t = full;
                loop {
                    let mut hit = false;
                    for tag in [" [SHOWAT]", " [HID]", " [EXPRFMT]", " [OPTFMT]"] {
                        if let Some(r) = t.strip_suffix(tag) {
                            t = r;
                            hit = true;
                        }
                    }
                    if !hit {
                        break;
                    }
                }
                // SFormatF `[c]` (missing arg char) sits right after the text
                if kind == NodeKind::SFormatF {
                    let b = t.as_bytes();
                    if b.len() >= 4 && t.ends_with(']') && &t[t.len() - 4..t.len() - 2] == " [" {
                        t = &t[..t.len() - 4];
                    }
                }
                let text = unquote_name(t);
                match kind {
                    NodeKind::Comment => data_mut!(self.ast, id, Comment).name = text,
                    _ => data_mut!(self.ast, id, SFormatF).text = text,
                }
                cur.s = &full[t.len()..];
            }
            NodeKind::BasicDType => {
                let w = cur.word();
                match VBasicDTypeKwd::from_ascii(w) {
                    Some(k) => data_mut!(self.ast, id, BasicDType).keyword = k,
                    None => return cur.err(&format!("unknown basic type `{w}`")),
                }
            }
            NodeKind::CMethodHard => {
                let w = cur.word();
                match VCMethod::from_ascii(w) {
                    Some(m) => data_mut!(self.ast, id, CMethodHard).method = m,
                    None => return cur.err(&format!("unknown method `{w}`")),
                }
            }
            _ => {
                let w = cur.word();
                if let Some(n) = self.ast.data[id.index()].name_mut() {
                    *n = unquote_name(w);
                } else if kind == NodeKind::Netlist || kind == NodeKind::VarScope {
                    // derived names
                } else if kind == NodeKind::ClassRefDType {
                    // class name derives from classp
                } else {
                    // no payload slot for this kind's name: unrecoverable
                }
            }
        }
        Ok(())
    }

    fn array_range(cur: &mut Cur) -> R<()> {
        cur.expect(" [")?;
        cur.until(']')?;
        Ok(())
    }

    #[allow(clippy::cognitive_complexity)]
    fn extras(&mut self, id: NodeId, kind: NodeKind, cur: &mut Cur) -> R<()> {
        // ---- super classes
        if kind.is_node_d_type() {
            cur.eat(" [GENERIC]");
            if cur.eat(" refdt=") {
                let p = self.lab(cur)?;
                let small = self.small(cur)?;
                if let Some(p) = p {
                    self.apply_small(p, small);
                }
                set_virt_ref_dtype(&mut self.ast.data[id.index()], p);
            }
        }
        match kind {
            NodeKind::UnpackArrayDType => {
                for _ in 0..2 {
                    if cur.eat(" [COMPOUND]") {
                        data_mut!(self.ast, id, UnpackArrayDType).is_compound = true;
                    }
                    Self::array_range(cur)?;
                }
            }
            NodeKind::PackArrayDType => Self::array_range(cur)?,
            NodeKind::StructDType | NodeKind::UnionDType => {
                let (mut packed, mut four, mut csrand, mut emit) = (false, false, false, false);
                packed |= cur.eat(" [PACKED]");
                four |= cur.eat(" [4STATE]");
                csrand |= cur.eat(" [CSRAND]");
                emit |= cur.eat(" [EMITSTR]");
                let pkg = if cur.eat(" pkg=") {
                    self.lab(cur)?
                } else {
                    None
                };
                let tdn = if cur.eat(" typedefName=") {
                    cur.word().to_string()
                } else {
                    String::new()
                };
                macro_rules! set {
                    ($v:ident) => {{
                        let d = data_mut!(self.ast, id, $v);
                        d.packed = packed;
                        d.is_fourstate = four;
                        d.constrained_rand = csrand;
                        d.emit_to_string = emit;
                        d.class_or_packagep = pkg;
                        d.typedef_name = tdn;
                    }};
                }
                if kind == NodeKind::StructDType {
                    set!(StructDType)
                } else {
                    set!(UnionDType)
                }
            }
            _ => {}
        }
        if kind.is_node_procedure() {
            let (mut susp, mut nprc) = (false, false);
            susp |= cur.eat(" [SUSP]");
            nprc |= cur.eat(" [NPRC]");
            match &mut self.ast.data[id.index()] {
                NodeData::Always(d) => {
                    d.suspendable = susp;
                    d.need_process = nprc;
                }
                NodeData::Initial(d) => {
                    d.suspendable = susp;
                    d.need_process = nprc;
                }
                _ => {}
            }
        }
        if kind.is_node_block() && cur.eat(" [UNNAMED]") {
            match &mut self.ast.data[id.index()] {
                NodeData::Begin(d) => d.unnamed = true,
                NodeData::Fork(d) => d.unnamed = true,
                _ => {}
            }
        }
        if kind.is_node_assign() && cur.eat(" [TIMING=") {
            let l = cur.until(']')?;
            self.node_for(l);
        }
        if kind.is_node_var_ref() {
            let pkg = if cur.eat(" pkg=") {
                self.lab(cur)?
            } else {
                None
            };
            let mut access = None;
            for a in [
                VAccess::READ,
                VAccess::WRITE,
                VAccess::READWRITE,
                VAccess::NOCHANGE,
            ] {
                if cur.eat(&format!(" {} ", a.arrow())) {
                    access = Some(a);
                    break;
                }
            }
            let Some(access) = access else {
                return cur.err("expected access arrow");
            };
            match &mut self.ast.data[id.index()] {
                NodeData::VarRef(d) => {
                    d.class_or_packagep = pkg;
                    d.access = access;
                }
                NodeData::VarXRef(d) => {
                    d.class_or_packagep = pkg;
                    d.access = access;
                }
                _ => {}
            }
        }
        if kind.is_node_f_task() {
            self.ftask(id, cur)?;
        }
        if matches!(kind, NodeKind::FuncRef | NodeKind::TaskRef | NodeKind::New) {
            self.ftask_ref(id, kind, cur)?;
        }
        if kind.is_node_module() {
            self.module(id, kind, cur)?;
        }
        if kind == NodeKind::If {
            let d = data_mut!(self.ast, id, If);
            flags!(cur, d; " [BOUNDS]" => is_bounds_check);
            if cur.eat(" [L]") {
                d.branch_pred = VBranchPred::LIKELY;
            } else if cur.eat(" [!L]") {
                d.branch_pred = VBranchPred::UNLIKELY;
            }
            cur.expect(" ")?;
            flags!(cur, d; " [PRI]" => priority_pragma, " [UNQ]" => unique_pragma, " [UNQ0]" => unique0_pragma);
        }
        // ---- leaf classes
        match kind {
            NodeKind::Active => {
                cur.expect(" => ")?;
                let p = self.opt_inline(cur)?;
                data_mut!(self.ast, id, Active).sentreep = p;
            }
            NodeKind::Always => {
                if let Some(k) = cur.eat_enum(VAlwaysKwd::from_ascii) {
                    data_mut!(self.ast, id, Always).keyword = k;
                }
            }
            NodeKind::BasicDType => {
                cur.expect(" kwd=")?;
                // The name word is `typeName()` (integer2state prints as integer);
                // `kwd=` is the exact keyword.
                let w = cur.word();
                match VBasicDTypeKwd::from_ascii(w) {
                    Some(k) => data_mut!(self.ast, id, BasicDType).keyword = k,
                    None => return cur.err(&format!("unknown basic type `{w}`")),
                }
                if cur.eat(" range=[") {
                    let l = cur.int()? as i32;
                    cur.expect(":")?;
                    let r = cur.int()? as i32;
                    cur.expect("]")?;
                    data_mut!(self.ast, id, BasicDType).nrange = VNumRange::new(l, r);
                }
            }
            NodeKind::CoverInc => {
                // `-> COVERTOGGLEDECL ...` or `-> %E:UNLINKED` (AstCoverInc::dump)
                cur.expect(" -> ")?;
                let declp = if cur.eat("%E:UNLINKED") {
                    None
                } else {
                    Some(self.inline(cur)?)
                };
                let dup = cur.eat(" [DUPLICATE]");
                let d = data_mut!(self.ast, id, CoverInc);
                d.declp = declp;
                d.is_duplicate = dup;
            }
            NodeKind::CoverToggleDecl | NodeKind::CoverOtherDecl => {
                self.cover_decl(id, kind, cur)?
            }
            NodeKind::Fork => {
                cur.expect(" [")?;
                let w = cur.until(']')?;
                let jt = VJoinType::from_ascii(w)
                    .ok_or_else(|| format!("tree line {}: bad join type `{w}`", self.line))?;
                let imm = cur.eat(" [IMMEDIATE]");
                let d = data_mut!(self.ast, id, Fork);
                d.join_type = jt;
                d.immediate_start = imm;
            }
            NodeKind::CellInline | NodeKind::CellInlineScope => {
                cur.expect(" -> ")?;
                let o = cur.word().to_string();
                if kind == NodeKind::CellInline {
                    data_mut!(self.ast, id, CellInline).orig_mod_name = o;
                } else {
                    data_mut!(self.ast, id, CellInlineScope).orig_mod_name = o;
                }
            }
            NodeKind::Begin => {
                let d = data_mut!(self.ast, id, Begin);
                flags!(cur, d; " [IMPLIED]" => implied, " [NPRC]" => need_process);
            }
            NodeKind::GenBlock => {
                let d = data_mut!(self.ast, id, GenBlock);
                flags!(cur, d; " [IMPLIED]" => implied, " [UNNAMED]" => unnamed);
            }
            NodeKind::Iface => {
                let d = data_mut!(self.ast, id, Iface);
                flags!(cur, d; " [VIRTREF]" => has_virtual_ref);
                if cur.eat(" dtypeName=") {
                    d.dtype_name_full = cur.word().to_string();
                }
                if cur.eat(" dtypeNameShort=") {
                    d.dtype_name_short = cur.word().to_string();
                }
            }
            NodeKind::Case => {
                let Some(t) = cur.eat_enum(VCaseType::from_ascii) else {
                    return cur.err("expected case type");
                };
                let d = data_mut!(self.ast, id, Case);
                d.case_type = t;
                flags!(cur, d; " [FULL]" => full_pragma, " [PAR]" => parallel_pragma,
                    " [PRI]" => priority_pragma, " [UNQ]" => unique_pragma, " [UNQ0]" => unique0_pragma);
            }
            NodeKind::CAwait => {
                if cur.eat(" => ") {
                    let p = self.inline(cur)?;
                    data_mut!(self.ast, id, CAwait).sentreep = Some(p);
                }
            }
            // AstPragma::dump (:3573)
            NodeKind::Pragma => {
                cur.expect(" ")?;
                let w = cur.word();
                let t = VPragmaType::from_ascii(w).ok_or_else(|| format!("bad pragma `{w}`"))?;
                let mut ts = None;
                if cur.eat(" timescale=") {
                    let w = cur.word();
                    ts = Some(
                        VTimescale::from_ascii(w).ok_or_else(|| format!("bad timescale `{w}`"))?,
                    );
                }
                let d = data_mut!(self.ast, id, Pragma);
                d.prag_type = t;
                if let Some(ts) = ts {
                    d.timescale = ts;
                }
            }
            NodeKind::Time | NodeKind::TimeD => {
                cur.expect(" ")?;
                let w = cur.word();
                let tu = VTimescale::from_ascii(w).ok_or_else(|| format!("bad timeunit `{w}`"))?;
                match &mut self.ast.data[id.index()] {
                    NodeData::Time(d) => d.timeunit = tu,
                    NodeData::TimeD(d) => d.timeunit = tu,
                    _ => unreachable!(),
                }
            }
            NodeKind::CCall => {
                let sup = cur.eat(" [SUPERREF]");
                cur.expect(" ")?;
                let mut funcp = None;
                if !cur.is_end() {
                    // `name => CFUNC ...`
                    let _name = cur.word();
                    if cur.eat(" => ") {
                        funcp = Some(self.inline(cur)?);
                    }
                }
                let d = data_mut!(self.ast, id, CCall);
                d.super_reference = sup;
                d.funcp = funcp;
            }
            NodeKind::CCast => {
                cur.expect(" sz")?;
                let v = cur.int()? as _;
                data_mut!(self.ast, id, CCast).size = v;
            }
            NodeKind::MemberSel => {
                // `name [LV] => VAR ...` or `[LV] => %E:UNLINKED` (AstMemberSel::dump)
                for a in [
                    VAccess::READ,
                    VAccess::WRITE,
                    VAccess::READWRITE,
                    VAccess::NOCHANGE,
                ] {
                    if cur.eat(&format!(" {} ", a.arrow())) {
                        data_mut!(self.ast, id, MemberSel).access = a;
                        if !cur.eat("%E:UNLINKED") {
                            let p = self.inline(cur)?;
                            data_mut!(self.ast, id, MemberSel).varp = Some(p);
                        }
                        break;
                    }
                }
            }
            NodeKind::EnumItemRef => {
                // `name -> ENUMITEM ...` (AstEnumItemRef::dump, V3AstNodes.cpp)
                if cur.eat(" [GENBLK]") {
                    data_mut!(self.ast, id, EnumItemRef).contains_gen_block = true;
                }
                if cur.eat(" .=") {
                    data_mut!(self.ast, id, EnumItemRef).dotted = cur.word().to_string();
                }
                if cur.eat(" -> ") && !cur.eat("UNLINKED") {
                    let p = self.inline(cur)?;
                    data_mut!(self.ast, id, EnumItemRef).itemp = Some(p);
                }
            }
            NodeKind::Cell => {
                let rec = cur.eat(" [RECURSIVE]");
                let idx = if cur.eat(" [ARRAYIDX=") {
                    let v = cur.int()? as _;
                    cur.expect("]")?;
                    v
                } else {
                    -1
                };
                let mut modp = None;
                let mut mod_name = String::new();
                if cur.eat(" -> ") {
                    modp = Some(self.inline(cur)?);
                } else if cur.eat(" ->UNLINKED:") {
                    mod_name = cur.word().to_string();
                } else {
                    return cur.err("expected cell link");
                }
                let d = data_mut!(self.ast, id, Cell);
                d.recursive = rec;
                d.array_idx = idx;
                d.modp = modp;
                d.mod_name = mod_name;
                // AstCell::m_trace is not dumped; the constructor default is true
                // (V3AstNodeOther.h:756).
                d.trace = true;
            }
            NodeKind::CExpr => {
                let d = data_mut!(self.ast, id, CExpr);
                flags!(cur, d; " [PURE]" => pure);
            }
            NodeKind::CExprUser => {
                let d = data_mut!(self.ast, id, CExprUser);
                flags!(cur, d; " [PURE]" => pure);
            }
            NodeKind::CFile => {
                let d = data_mut!(self.ast, id, CFile);
                flags!(cur, d; " [SRC]" => source, " [SLOW]" => slow);
            }
            NodeKind::CFunc => self.cfunc(id, cur)?,
            NodeKind::Class => self.class(id, cur)?,
            NodeKind::ClassOrPackageRef => {
                let p = if cur.eat(" cpkg=") {
                    self.lab(cur)?
                } else {
                    None
                };
                cur.expect(" -> ")?;
                if !cur.eat("UNLINKED") {
                    self.inline(cur)?;
                }
                data_mut!(self.ast, id, ClassOrPackageRef).class_or_package_nodep = p;
            }
            NodeKind::CMethodHard => {
                let d = data_mut!(self.ast, id, CMethodHard);
                if cur.eat(" [PURE]") {
                    d.purity = VIsCached(1);
                }
                flags!(cur, d; " [USEPTR]" => use_ptr);
            }
            NodeKind::Comment => {
                let d = data_mut!(self.ast, id, Comment);
                flags!(cur, d; " [SHOWAT]" => show_at);
            }
            NodeKind::CReset => {
                let d = data_mut!(self.ast, id, CReset);
                flags!(cur, d; " [CONS]" => constructing);
            }
            NodeKind::CStmt => {
                if let Some(t) = cur.eat_enum(VCStmtType::from_ascii) {
                    data_mut!(self.ast, id, CStmt).stmt_type = t;
                }
            }
            NodeKind::CStmtUser => {
                let d = data_mut!(self.ast, id, CStmtUser);
                d.from_dollar_c = !cur.eat(" [$C]");
            }
            NodeKind::Delay => {
                let d = data_mut!(self.ast, id, Delay);
                flags!(cur, d; " [CYCLE]" => is_cycle_delay);
            }
            NodeKind::Display => {
                let Some(t) = cur.eat_enum(VDisplayType::from_ascii) else {
                    return cur.err("expected display type");
                };
                data_mut!(self.ast, id, Display).display_type = t;
            }
            NodeKind::Dot => {
                let d = data_mut!(self.ast, id, Dot);
                flags!(cur, d; " [::]" => colon);
            }
            NodeKind::EnumDType => {
                cur.expect(" enum")?;
                if cur.eat(" typedefName=") {
                    data_mut!(self.ast, id, EnumDType).typedef_name = cur.word().to_string();
                }
            }
            NodeKind::JumpGo => {
                cur.expect(" -> ")?;
                let p = if cur.eat("%E:UNLINKED") {
                    None
                } else {
                    Some(self.inline(cur)?)
                };
                data_mut!(self.ast, id, JumpGo).blockp = p;
            }
            NodeKind::LogNot => {
                let d = data_mut!(self.ast, id, LogNot);
                flags!(cur, d; " [fromProperty]" => from_property);
            }
            NodeKind::Loop => {
                let d = data_mut!(self.ast, id, Loop);
                if cur.eat(" [unrollfull]") {
                    d.unroll = VOptionBool::TRUE;
                } else if cur.eat(" [unrollnone]") {
                    d.unroll = VOptionBool::FALSE;
                }
            }
            NodeKind::LoopTest => {
                cur.expect(" -> ")?;
                if !cur.is_end() {
                    let p = self.inline(cur)?;
                    data_mut!(self.ast, id, LoopTest).loopp = Some(p);
                }
            }
            NodeKind::MemberDType => {
                let rnd = cur.eat(" [CSRAND]");
                let rand = cur
                    .eat_enum(|s| VRandAttr::from_ascii(s).filter(|r| *r != VRandAttr::NONE))
                    .unwrap_or(VRandAttr::NONE);
                let lsb = if cur.eat(" lsb=") { cur.int()? as _ } else { 0 };
                let name = if cur.eat(" name=") {
                    cur.word().to_string()
                } else {
                    String::new()
                };
                let tag = if cur.eat(" tag=") {
                    cur.word().to_string()
                } else {
                    String::new()
                };
                let d = data_mut!(self.ast, id, MemberDType);
                d.constrained_rand = rnd;
                d.rand = rand;
                d.lsb = lsb;
                d.name = name;
                d.tag = tag;
            }
            NodeKind::Module => {
                let d = data_mut!(self.ast, id, Module);
                flags!(cur, d; " [CHECKER]" => is_checker, " [PROGRAM]" => is_program,
                    " [HASGENERICIFACE]" => has_generic_iface);
            }
            NodeKind::IntfRef => {
                // AstIntfRef::dump (V3AstNodes.cpp:2026)
                let d = data_mut!(self.ast, id, IntfRef);
                if cur.eat(" parent=") {
                    d.parent_name = cur.word().to_string();
                }
                if cur.eat(" base=") {
                    d.base_name = cur.word().to_string();
                }
                if cur.eat(" mp=") {
                    d.modport_name = cur.word().to_string();
                }
            }
            NodeKind::Netlist => {
                let mut ts = false;
                ts |= cur.eat(" [TIMESCALES]");
                cur.expect(" [")?;
                let unit = cur.until('/')?;
                let prec = cur.until(']')?;
                let tu = VTimescale::from_ascii(unit).ok_or("bad timeunit")?;
                let tp = VTimescale::from_ascii(prec).ok_or("bad timeprecision")?;
                let top = if cur.eat(" top=") {
                    cur.word().to_string()
                } else {
                    String::new()
                };
                let mut l2 = Vec::new();
                while cur.eat(" l2Name=") {
                    l2.push(cur.word().to_string());
                }
                let d = data_mut!(self.ast, id, Netlist);
                d.timescale_specified = ts;
                d.timeunit = tu;
                d.timeprecision = tp;
                d.resolved_top_module_name = top;
                d.l2_names = l2;
            }
            NodeKind::New => {} // handled in ftask_ref
            NodeKind::ParseTypeDType => {
                if let Some(t) = cur.eat_enum(VFwdType::from_ascii) {
                    data_mut!(self.ast, id, ParseTypeDType).fwd_type = t;
                }
            }
            NodeKind::PatMember => {
                let d = data_mut!(self.ast, id, PatMember);
                flags!(cur, d; " [CONCAT]" => is_concat, " [DEFAULT]" => is_default);
            }
            NodeKind::Pin => {
                let mut mod_varp = None;
                if cur.eat(" -> ") {
                    mod_varp = Some(self.inline(cur)?);
                } else {
                    cur.expect(" ->UNLINKED")?;
                }
                let d = data_mut!(self.ast, id, Pin);
                d.mod_varp = mod_varp;
                flags!(cur, d; " [PAR]" => param);
                if cur.eat(" paramPath=") {
                    d.param_path = cur.word().to_string();
                }
                flags!(cur, d; " [.n]" => sv_dot_name, " [.SV]" => sv_implicit);
            }
            NodeKind::Range => {
                let d = data_mut!(self.ast, id, Range);
                flags!(cur, d; " [FB]" => from_bracket);
                cur.eat(" [ASCENDING]");
            }
            NodeKind::RefDType => self.ref_dtype(id, cur)?,
            NodeKind::Scope => {
                cur.expect(" [abovep=")?;
                let l = cur.until(']')?;
                let above = self.node_for(l);
                cur.expect(" [cellp=")?;
                let l = cur.until(']')?;
                let cell = self.node_for(l);
                cur.expect(" [modp=")?;
                let l = cur.until(']')?;
                let modp = self.node_for(l);
                let d = data_mut!(self.ast, id, Scope);
                d.above_scopep = above;
                d.above_cellp = cell;
                d.modp = modp;
            }
            NodeKind::SliceSel => {
                if cur.eat(" decl[") {
                    let l = cur.int()? as i32;
                    cur.expect(":")?;
                    let r = cur.int()? as i32;
                    cur.expect("]")?;
                    data_mut!(self.ast, id, SliceSel).decl_range = VNumRange::new(l, r);
                }
            }
            NodeKind::Sel => {
                cur.expect(" widthConst=")?;
                let wc = cur.int()? as _;
                let mut range = VNumRange::default();
                let mut elw = 1;
                if cur.eat(" decl[") {
                    let l = cur.int()? as i32;
                    cur.expect(":")?;
                    let r = cur.int()? as i32;
                    cur.expect("]]")?;
                    range = VNumRange::new(l, r);
                    if cur.eat("/") {
                        elw = cur.int()? as _;
                    }
                }
                let d = data_mut!(self.ast, id, Sel);
                d.width_const = wc;
                d.decl_range = range;
                d.decl_el_width = elw;
            }
            NodeKind::SelBit => {
                cur.expect(" ")?;
                let mut access = None;
                for a in [
                    VAccess::READ,
                    VAccess::WRITE,
                    VAccess::READWRITE,
                    VAccess::NOCHANGE,
                ] {
                    if cur.eat(a.arrow()) {
                        access = Some(a);
                        break;
                    }
                }
                data_mut!(self.ast, id, SelBit).access = access.ok_or("bad SelBit access")?;
            }
            NodeKind::FireEvent => {
                let d = data_mut!(self.ast, id, FireEvent);
                flags!(cur, d; " [DLY]" => delayed);
            }
            NodeKind::NBACommitQueueDType => {
                let d = data_mut!(self.ast, id, NBACommitQueueDType);
                flags!(cur, d; " [PARTIAL]" => partial);
            }
            NodeKind::ConsArray => {
                let d = data_mut!(self.ast, id, ConsArray);
                flags!(cur, d; " [CONSTTREE]" => known_constant_tree);
            }
            NodeKind::ConsArrayItem => {
                let known = cur.eat(" [CONSTTREE]");
                if !cur.eat(" [") {
                    return cur.err("expected ConsArrayItem index");
                }
                let index = cur.int()? as u64;
                if !cur.eat("]") {
                    return cur.err("expected ']'");
                }
                let d = data_mut!(self.ast, id, ConsArrayItem);
                d.known_constant_tree = known;
                d.index = index;
            }
            NodeKind::Sampled => {
                // AstSampled::dump (V3AstNodes.cpp:3754)
                let d = data_mut!(self.ast, id, Sampled);
                flags!(cur, d; " [INTERNAL]" => internal);
            }
            NodeKind::SenItem => {
                let Some(t) = cur.eat_enum(VEdgeType::from_ascii) else {
                    return cur.err("expected edge type");
                };
                data_mut!(self.ast, id, SenItem).edge_type = t;
            }
            NodeKind::SFormatF => {
                let mut mac = b'd';
                if cur.starts(" [") && cur.s.len() >= 4 && &cur.s[3..4] == "]" {
                    let c = cur.s.as_bytes()[2];
                    if c != b'H' {
                        mac = c;
                        cur.s = &cur.s[4..];
                    }
                }
                let d = data_mut!(self.ast, id, SFormatF);
                d.missing_arg_char = mac;
                flags!(cur, d; " [EXPRFMT]" => expr_format, " [HID]" => hidden,
                    " [OPTFMT]" => optional_format);
            }
            NodeKind::Stop => {
                let d = data_mut!(self.ast, id, Stop);
                flags!(cur, d; " [FATAL]" => is_fatal);
            }
            NodeKind::SystemCSection => {
                cur.expect(" sectionType=")?;
                let w = cur.word();
                let t = VSystemCSectionType::from_ascii(w).ok_or("bad sectionType")?;
                data_mut!(self.ast, id, SystemCSection).section_type = t;
            }
            NodeKind::ScopeName => {
                let d = data_mut!(self.ast, id, ScopeName);
                flags!(cur, d; " [DPIEX]" => dpi_export, " [FMT]" => for_format,
                    " [SELFREL]" => self_relative);
                cur.expect(" scopeAttr=\"")?;
                let a = cur.s.find("\" scopeEntr=\"").ok_or("bad scopeAttr")?;
                d.scope_attr = unescape_text(&cur.s[..a]);
                cur.s = &cur.s[a + 13..];
                let e = cur.s.strip_suffix('"').ok_or("unterminated scopeEntr")?;
                d.scope_entr = unescape_text(e);
                cur.s = "";
            }
            NodeKind::Text => {
                cur.expect(" \"")?;
                let body = cur.s.strip_suffix('"').ok_or("unterminated Text")?;
                let t = unescape_text(body);
                cur.s = "";
                data_mut!(self.ast, id, Text).text = t;
            }
            NodeKind::SFormatArg => {
                // AstSFormatArg::dump: ` [<VFormatAttr ascii>]` (one character)
                cur.expect(" [")?;
                let a = cur.until(']')?;
                data_mut!(self.ast, id, SFormatArg).format_attr =
                    crate::data::VFormatAttr(a.chars().next().map_or(0, |c| c as u32));
            }
            NodeKind::Triggered => {
                cur.expect(" indices=")?;
                let mut v = Vec::new();
                loop {
                    if cur.s.is_empty() || cur.starts(" ") {
                        break;
                    }
                    v.push(cur.int()? as u32);
                    if !cur.eat(",") {
                        break;
                    }
                }
                data_mut!(self.ast, id, Triggered).indices = v;
            }
            NodeKind::Typedef => {
                let d = data_mut!(self.ast, id, Typedef);
                flags!(cur, d; " [PUBLIC]" => attr_public, " [UNDCLS]" => is_under_class);
                if cur.eat(" -> ") {
                    self.inline(cur)?;
                }
            }
            NodeKind::TypedefFwd => {
                if let Some(t) = cur.eat_enum(VFwdType::from_ascii) {
                    data_mut!(self.ast, id, TypedefFwd).fwd_type = t;
                }
            }
            NodeKind::Var => self.var(id, cur)?,
            NodeKind::VarRef | NodeKind::VarXRef => self.var_ref_target(id, kind, cur)?,
            NodeKind::IfaceRefDType => {
                // AstIfaceRefDType::dump (V3AstNodes.cpp:1931)
                let virt = cur.eat(" [VIRT]");
                let mut cell_name = String::new();
                let mut iface_name = String::new();
                let mut modport_name = String::new();
                if cur.eat(" cell=") {
                    cell_name = cur.word().to_string();
                }
                if cur.eat(" if=") {
                    iface_name = cur.word().to_string();
                }
                if cur.eat(" mp=") {
                    modport_name = cur.word().to_string();
                }
                let (mut cellp, mut ifacep) = (None, None);
                if cur.eat(" c-> ") {
                    cellp = Some(self.inline(cur)?);
                } else if cur.eat(" i-> ") {
                    ifacep = Some(self.inline(cur)?);
                } else {
                    cur.expect(" -> UNLINKED")?;
                }
                let d = data_mut!(self.ast, id, IfaceRefDType);
                d.virtual_ = virt;
                d.cell_name = cell_name;
                d.iface_name = iface_name;
                d.modport_name = modport_name;
                d.cellp = cellp;
                d.ifacep = ifacep;
            }
            NodeKind::ModportVarRef => {
                // AstModportVarRef::dump (V3AstNodes.cpp:2202)
                let dir = cur.eat_enum_bare(|s| VDirection::from_ascii(s).filter(|v| v.is_any()));
                let varp = if cur.eat(" -> UNLINKED") {
                    None
                } else {
                    cur.expect(" -> ")?;
                    Some(self.inline(cur)?)
                };
                let d = data_mut!(self.ast, id, ModportVarRef);
                if let Some(dir) = dir {
                    d.direction = dir;
                }
                d.varp = varp;
            }
            NodeKind::VarScope => {
                let d = data_mut!(self.ast, id, VarScope);
                flags!(cur, d; " [T]" => trace);
                let sc = if cur.eat(" [scopep=") {
                    let l = cur.until(']')?;
                    self.node_for(l)
                } else {
                    None
                };
                let mut varp = None;
                if cur.eat(" -> ") {
                    varp = Some(self.inline(cur)?);
                } else {
                    cur.expect(" ->UNLINKED")?;
                }
                let d = data_mut!(self.ast, id, VarScope);
                d.scopep = sc;
                d.varp = varp;
            }
            _ => {}
        }
        Ok(())
    }

    /// `AstNodeCoverDecl::dump` and its `CoverToggleDecl`/`CoverOtherDecl` tails.
    fn cover_decl(&mut self, id: NodeId, kind: NodeKind, cur: &mut Cur) -> R<()> {
        let mut lbin = 0;
        if cur.eat(" lbin=") {
            lbin = cur.int()? as i32;
        }
        let per_inst = cur.eat(" [PERINST]");
        let mut page = String::new();
        if cur.eat(" page=") {
            page = cur.word().to_string();
        }
        let mut hier = String::new();
        if cur.eat(" hier=") {
            hier = cur.word().to_string();
        }
        let (mut data_declp, mut bin) = (None, 0);
        if cur.eat(" -> ") {
            data_declp = Some(self.inline(cur)?);
        } else if cur.eat(" bin") {
            bin = cur.int()? as i32;
        }
        macro_rules! common {
            ($d:expr) => {{
                $d.local_bin_num = lbin;
                $d.per_instance = per_inst;
                $d.page = page;
                $d.hier = hier;
                $d.data_declp = data_declp;
                $d.bin_num = bin;
            }};
        }
        if kind == NodeKind::CoverToggleDecl {
            let range = if cur.eat(" range=[") {
                let l = cur.int()? as i32;
                cur.expect(":")?;
                let r = cur.int()? as i32;
                cur.expect("]")?;
                Some(VNumRange::new(l, r))
            } else {
                None
            };
            let d = data_mut!(self.ast, id, CoverToggleDecl);
            common!(d);
            if let Some(r) = range {
                d.range = r;
            }
        } else {
            let mut strs: [String; 5] = Default::default();
            for (i, tag) in [" lc=", " fv=", " ff=", " ft=", " fg="]
                .into_iter()
                .enumerate()
            {
                if cur.eat(tag) {
                    strs[i] = cur.word().to_string();
                }
            }
            let offset = if cur.eat(" offset=") {
                cur.int()? as i32
            } else {
                0
            };
            let [linescov, fsm_var, fsm_from, fsm_to, fsm_tag] = strs;
            let d = data_mut!(self.ast, id, CoverOtherDecl);
            common!(d);
            d.linescov = linescov;
            d.fsm_var = fsm_var;
            d.fsm_from = fsm_from;
            d.fsm_to = fsm_to;
            d.fsm_tag = fsm_tag;
            d.offset = offset;
        }
        Ok(())
    }

    fn opt_inline(&mut self, cur: &mut Cur) -> R<Option<NodeId>> {
        if cur.eat("UNLINKED") {
            Ok(None)
        } else {
            Ok(Some(self.inline(cur)?))
        }
    }

    fn var_ref_target(&mut self, id: NodeId, kind: NodeKind, cur: &mut Cur) -> R<()> {
        let mut gen_blk = false;
        let mut ro = false;
        let mut dotted = String::new();
        let mut inl = String::new();
        if kind == NodeKind::VarXRef {
            gen_blk = cur.eat(" [GENBLK]");
            ro = cur.eat(" [ROMODPORT]");
            cur.expect(".=")?;
            dotted = cur.word().to_string();
            cur.expect(" ")?;
            if cur.eat(" inline.=") {
                let w = cur.s.find(" - ").ok_or("bad inline.=")?;
                inl = cur.s[..w].to_string();
                cur.s = &cur.s[w + 3..];
            }
        }
        let (mut vs, mut v) = (None, None);
        if !cur.eat("UNLINKED") {
            let t = self.inline(cur)?;
            if self.ast.kind(t) == NodeKind::VarScope {
                vs = Some(t);
                v = self.ast.var_scope_data(t).varp;
            } else {
                v = Some(t);
            }
        }
        match &mut self.ast.data[id.index()] {
            NodeData::VarRef(d) => {
                d.var_scopep = vs;
                d.varp = v;
            }
            NodeData::VarXRef(d) => {
                d.var_scopep = vs;
                d.varp = v;
                d.contains_gen_block = gen_blk;
                d.read_only_modport = ro;
                d.dotted = dotted;
                d.inlined_dots = inl;
            }
            _ => {}
        }
        Ok(())
    }

    fn ref_dtype(&mut self, id: NodeId, cur: &mut Cur) -> R<()> {
        let mut cpkg = None;
        let mut refd = None;
        let mut tdef = None;
        if cur.eat(" -> UNLINKED") {
            // nothing linked
        } else {
            if cur.eat(" cpkg=") {
                cpkg = self.lab(cur)?;
            }
            if cur.eat(" refDTypep=") {
                refd = self.lab(cur)?;
            }
            if cur.eat(" typedefp=") {
                tdef = self.lab(cur)?;
            }
            if cur.eat(" -> ") && !cur.is_end() {
                self.inline(cur)?;
            }
        }
        let d = data_mut!(self.ast, id, RefDType);
        d.class_or_packagep = cpkg;
        d.typedefp = tdef;
        // `refDTypep` is printed separately and was set above when present
        if refd.is_some() {
            d.ref_d_typep = refd;
        } else if let Some(r) = d.ref_d_typep {
            let _ = r;
        }
        Ok(())
    }

    fn module(&mut self, id: NodeId, kind: NodeKind, cur: &mut Cur) -> R<()> {
        if !matches!(
            kind,
            NodeKind::Class
                | NodeKind::ClassPackage
                | NodeKind::Iface
                | NodeKind::Module
                | NodeKind::NotFoundModule
                | NodeKind::Package
                | NodeKind::Primitive
        ) {
            return Ok(());
        }
        cur.expect("  L")?;
        let level = cur.int()? as i32;
        cur.expect(" D")?;
        let depth = cur.int()? as i32;
        let mut f = [false; 4];
        for (i, lit) in [" [P]", " [LIB]", " [CVRESET]", " [DEAD]"]
            .iter()
            .enumerate()
        {
            f[i] = cur.eat(lit);
        }
        let (mut rec, mut rclone) = (false, false);
        if cur.eat(" [RECURSIVE-CLONE]") {
            rclone = true;
        } else if cur.eat(" [RECURSIVE]") {
            rec = true;
        }
        let templ = cur.eat(" [PAR-TEMPL]");
        let vlib = cur.eat(" [VERILATOR-LIB]");
        let ucdrv = cur.eat(" [UCDRV]");
        let mut lifetime = VLifetime::NONE;
        if let Some(l) =
            cur.eat_enum(|s| VLifetime::from_ascii(s).filter(|l| *l != VLifetime::NONE))
        {
            lifetime = l;
            cur.expect(" ")?;
        }
        cur.expect(" [")?;
        let ts = cur.until(']')?;
        let timeunit = VTimescale::from_ascii(ts).ok_or_else(|| format!("bad timeunit `{ts}`"))?;
        let libname = if cur.eat(" libname=") {
            cur.word().to_string()
        } else {
            "work".to_string()
        };
        macro_rules! set {
            ($($v:ident),+) => {
                match &mut self.ast.data[id.index()] {
                    $(NodeData::$v(d) => {
                        d.level = level;
                        d.depth = depth;
                        d.mod_public = f[0];
                        d.in_library = f[1];
                        d.ctor_var_reset = f[2];
                        d.dead = f[3];
                        d.recursive = rec;
                        d.recursive_clone = rclone;
                        d.parameterized_template = templ;
                        d.verilator_lib = vlib;
                        if ucdrv { d.unconnected_drive = VOptionBool::TRUE; }
                        d.lifetime = lifetime;
                        d.timeunit = timeunit;
                        d.libname = libname;
                    })+
                    _ => {}
                }
            };
        }
        set!(
            Class,
            ClassPackage,
            Iface,
            Module,
            NotFoundModule,
            Package,
            Primitive
        );
        Ok(())
    }

    fn class(&mut self, id: NodeId, cur: &mut Cur) -> R<()> {
        let d = data_mut!(self.ast, id, Class);
        flags!(cur, d; " [CG]" => covergroup, " [EXT]" => extended, " [IFCCLS]" => interface_class,
            " [PRINTED]" => printed_from, " [VIRT]" => virtual_, " [NRNG]" => need_rng,
            "[RANDVARUPD]" => has_rand_vars_update, " [VIRPUB]" => use_virtual_public);
        if let Some(b) = cur.eat_enum(VBaseOverride::from_ascii) {
            d.base_override = b;
        }
        if cur.eat(" cost=") {
            d.cg_auto_bin_max = cur.int()? as _;
        }
        if cur.eat(" dtypeName=") {
            d.dtype_name_full = cur.word().to_string();
        }
        if cur.eat(" dtypeNameShort=") {
            d.dtype_name_short = cur.word().to_string();
        }
        Ok(())
    }

    fn ftask(&mut self, id: NodeId, cur: &mut Cur) -> R<()> {
        macro_rules! body {
            ($d:expr) => {{
                let d = $d;
                flags!(cur, d; " [METHOD]" => class_method, " [DPIX]" => dpi_export,
                    " [DPII]" => dpi_import, " [DPIOPENCHILD]" => dpi_open_child);
                if cur.eat(" [DPIOPENPARENT]") {
                    d.dpi_open_parent = 1;
                }
                flags!(cur, d; " [EXTDEF]" => is_extern_def, " [EXTPROTO]" => is_extern_proto,
                    " [VIRT]" => virtual_, " [KALIVE]" => keep_alive, " [PROTOTYPE]" => prototype,
                    " [PUREVIRTUAL]" => pure_virtual, " [RECURSIVE]" => recursive,
                    " [PUBLIC]" => task_public, " [STATIC]" => static_, " [VTASK]" => verilog_task,
                    " [VFUNC]" => verilog_function, " [NPRC]" => need_process);
                if cur.eat(" ifp=") {
                    d.iface_port_name = cur.word().to_string();
                }
                if let Some(l) = cur.eat_enum(|s| VLifetime::from_ascii(s).filter(|l| *l != VLifetime::NONE)) {
                    d.lifetime = l;
                    cur.expect(" ")?;
                }
                if cur.eat(" [c=") {
                    d.cname = cur.until(']')?.to_string();
                }
                if let Some(b) = cur.eat_enum(VBaseOverride::from_ascii) {
                    d.base_override = b;
                }
            }};
        }
        match &mut self.ast.data[id.index()] {
            NodeData::Func(d) => body!(d),
            NodeData::Task(d) => body!(d),
            _ => {}
        }
        Ok(())
    }

    fn ftask_ref(&mut self, id: NodeId, kind: NodeKind, cur: &mut Cur) -> R<()> {
        let pkg = if cur.eat(" pkg=") {
            self.lab(cur)?
        } else {
            None
        };
        let gen_blk = cur.eat(" [GENBLK]");
        let pli = cur.eat(" [PLI]");
        let sup = cur.eat(" [SUPERREF]");
        cur.expect(" -> ")?;
        let mut dotted = String::new();
        let mut inl = String::new();
        if cur.eat(".=") {
            dotted = cur.word().to_string();
            cur.expect(" ")?;
        }
        if cur.eat(" inline.=") {
            let w = cur.s.find(" - ").ok_or("bad inline.=")?;
            inl = cur.s[..w].to_string();
            cur.s = &cur.s[w + 3..];
        }
        let taskp = self.opt_inline(cur)?;
        let (mut imp, mut sco) = (false, false);
        if kind == NodeKind::New {
            imp = cur.eat(" [IMPLICIT]");
            sco = cur.eat(" [SCOPED]");
        }
        macro_rules! set {
            ($v:ident) => {{
                let d = data_mut!(self.ast, id, $v);
                d.class_or_packagep = pkg;
                d.contains_gen_block = gen_blk;
                d.pli = pli;
                d.super_reference = sup;
                d.dotted = dotted;
                d.inlined_dots = inl;
                d.taskp = taskp;
            }};
        }
        match kind {
            NodeKind::FuncRef => set!(FuncRef),
            NodeKind::TaskRef => set!(TaskRef),
            _ => {
                set!(New);
                let d = data_mut!(self.ast, id, New);
                d.is_implicit = imp;
                d.is_scoped = sco;
            }
        }
        Ok(())
    }

    fn cfunc(&mut self, id: NodeId, cur: &mut Cur) -> R<()> {
        let d = data_mut!(self.ast, id, CFunc);
        flags!(cur, d; " [SLOW]" => slow, " [STATIC]" => is_static, " [DPICTX]" => dpi_context,
            " [DPIED]" => dpi_export_dispatcher, " [DPIEI]" => dpi_export_impl,
            " [DPIIP]" => dpi_import_prototype, " [DPIIW]" => dpi_import_wrapper,
            " [DPIPURE]" => dpi_pure, " [CTOR]" => is_constructor, " [DTOR]" => is_destructor,
            " [METHOD]" => is_method, " [LOOSE]" => is_loose, " [UNL]" => unlikely,
            " [VIRT]" => is_virtual);
        let coro = cur.eat(" [CORO]");
        flags!(cur, d; " [NPRC]" => need_process, " [ENTRY]" => entry_point, " [NOLIFE]" => no_life,
            " [VOIDSELF]" => void_self);
        d.is_const = if cur.eat(" [CONST]") {
            VBoolOrUnknown::TRUE
        } else if cur.eat(" [!CONST]") {
            VBoolOrUnknown::FALSE
        } else {
            VBoolOrUnknown::UNKNOWN
        };
        if cur.eat(" cost=") {
            d.cost = cur.int()? as _;
        }
        if cur.eat(" rt=") {
            let end = [" (", " ifdef=", " c=", " cdecl="]
                .iter()
                .filter_map(|m| cur.s.find(m))
                .min()
                .unwrap_or(cur.s.len());
            d.rtn_type = cur.s[..end].to_string();
            cur.s = &cur.s[end..];
        } else if coro {
            d.rtn_type = "VlCoroutine".to_string();
        }
        if cur.eat(" (") {
            let end = [")  ifdef=", ") ifdef=", ") c=", ") cdecl="]
                .iter()
                .filter_map(|m| cur.s.find(m))
                .min()
                .or_else(|| cur.s.rfind(')'))
                .ok_or("bad CFunc arg types")?;
            d.arg_types = cur.s[..end].to_string();
            cur.s = &cur.s[end + 1..];
        }
        if cur.eat(" ifdef=") {
            let end = [" c=", " cdecl="]
                .iter()
                .filter_map(|m| cur.s.find(m))
                .min()
                .unwrap_or(cur.s.len());
            d.ifdef = cur.s[..end].to_string();
            cur.s = &cur.s[end..];
        }
        if cur.eat(" c=") {
            let end = cur.s.find(" cdecl=").unwrap_or(cur.s.len());
            d.cname = cur.s[..end].to_string();
            cur.s = &cur.s[end..];
        } else {
            // The AstCFunc constructor leaves `m_cname` empty (unlike AstNodeFTask).
            d.cname = String::new();
        }
        if cur.eat(" cdecl=") {
            d.dpi_c_decl = cur.s.to_string();
            cur.s = "";
        }
        Ok(())
    }

    fn var(&mut self, id: NodeId, cur: &mut Cur) -> R<()> {
        let d = data_mut!(self.ast, id, Var);
        if cur.eat(" libInoutId=") {
            d.lib_inout_id = cur.int()? as _;
        }
        flags!(cur, d; " [LIBINOUTEN]" => lib_inout_enable);
        if let Some(dir) = cur.eat_enum_bare(|s| VDirection::from_ascii(s).filter(|v| v.is_any())) {
            d.direction = dir;
        }
        d.decl_direction = d.direction;
        let dd_seen = cur.eat(" dd=");
        if dd_seen {
            cur.word();
            // The dump prints only `direction()`, never the declared one; fixed up below once
            // the variable type is known.
            d.decl_direction = if d.direction == VDirection::INPUT {
                VDirection::OUTPUT
            } else {
                VDirection::INPUT
            };
        }
        flags!(cur, d; " [CONSTPOOL]" => const_pool_entry, " [CGREF]" => covergroup_ref_member,
            " [EMBCG]" => embedded_covergroup, " [SC]" => sc);
        if cur.eat(" [PIO]") || cur.eat(" [PO]") || cur.eat(" [PI]") {
            d.primary_io = true;
        }
        flags!(cur, d; " [PCLK]" => primary_clock, " [CONST]" => is_const, " [PULLUP]" => is_pullup,
            " [PULLDOWN]" => is_pulldown, " [IFACEARRAYSPLIT]" => is_iface_array_split,
            " [P]" => sig_public, " [PRD]" => sig_user_rd_public, " [PWR]" => sig_user_rw_public,
            " [DPIRD]" => is_read_by_dpi, " [DPIWR]" => is_written_by_dpi,
            " [INTERNAL]" => is_internal, " [LATCHED]" => is_latched, " [LOOPIDX]" => used_loop_idx);
        if let Some(r) =
            cur.eat_enum(|s| VRandAttr::from_ascii(s).filter(|r| *r != VRandAttr::NONE))
        {
            d.rand = r;
        }
        flags!(cur, d; " [!CRST]" => no_c_reset, " [!RST]" => no_reset, " [PROCQ]" => process_queue,
            " [SAMPLED]" => sampled, " [aFSMSTATE]" => attr_fsm_state,
            " [aFSMARCCOND]" => attr_fsm_arc_incl_cond, " [aFD]" => attr_file_descr);
        if cur.eat(" [FUNCRTN]") {
            d.func_return = true;
        } else if cur.eat(" [FUNC]") {
            d.func_local = true;
        }
        flags!(cur, d; " [UINIT]" => has_user_init, " [ICOMAYBEWRITTEN]" => ico_maybe_written,
            " [CLOCKINGDRIVEN]" => is_clocking_driven, " [DPIOPENA]" => is_dpi_open_array,
            " [IGNPWR]" => ignore_post_write, " [IGNWR]" => ignore_sched_write,
            " [STDRANDARG]" => is_std_randomize_arg);
        if let Some(l) =
            cur.eat_enum(|s| VLifetime::from_ascii(s).filter(|l| *l != VLifetime::NONE))
        {
            d.lifetime = l;
            cur.expect(" ")?;
        }
        cur.expect(" ")?;
        let w = cur.word();
        d.var_type = VVarType::from_ascii(w).ok_or_else(|| format!("bad var type `{w}`"))?;
        // Compiler-made temporaries (V3Tristate `__out`/`__en`...) never set the declared
        // direction, so it is NONE; a port declared INPUT/OUTPUT/INOUT is the other case.
        if dd_seen && d.var_type == VVarType::MODULETEMP && d.direction != VDirection::NONE {
            d.decl_direction = VDirection::NONE;
        }
        Ok(())
    }
}

impl Cur<'_> {
    /// `" WORD"` where `f(WORD)` is an enumerator.
    fn eat_enum_bare<T>(&mut self, f: impl Fn(&str) -> Option<T>) -> Option<T> {
        let r = self.s.strip_prefix(' ')?;
        let end = r.find(' ').unwrap_or(r.len());
        let v = f(&r[..end])?;
        self.s = &r[end..];
        Some(v)
    }
}

/// Parse a Verilator `.tree` dump (the text written by `dumpTreeFile`, e.g. with
/// `--dumpi-tree N --dump-tree-addrids`) into an [`Ast`]; returns it with the root node
/// (the `NETLIST`).
///
/// `files` must be a fresh [`FileLineTable`]: the dump only carries file *numbers*
/// (`filenameLetters`), so the loader interns placeholder names `tree#N` for them (file 0
/// is the table's `COMMAND_LINE`), keeping `file_number()` equal to the printed letters.
/// `Err` carries the line number and the unparsed text.
pub fn load_tree(text: &str, files: &mut FileLineTable) -> Result<(Ast, NodeId), String> {
    let mut ld = Loader {
        ast: Ast::new(),
        fls: files,
        labels: HashMap::new(),
        stubs: HashSet::new(),
        stub_small: HashMap::new(),
        kinds: NodeKind::ALL
            .iter()
            .map(|k| (k.name().to_uppercase(), *k))
            .collect(),
        files: 0,
        orig_params: BTreeMap::new(),
        line: 0,
    };
    let mut lines = text.lines().enumerate().peekable();
    let (_, header) = lines.next().ok_or("empty tree dump")?;
    let h = header
        .strip_prefix("Verilator Tree Dump (format 0x3900) from <e")
        .ok_or("not a Verilator tree dump header")?;
    let (last, rest) = h.split_once("> to <e").ok_or("bad header")?;
    let global = rest.strip_suffix('>').ok_or("bad header")?;
    let last: u32 = last.parse().map_err(|_| "bad header edit count")?;
    let global: u32 = global.parse().map_err(|_| "bad header edit count")?;

    let mut stack: Vec<NodeId> = Vec::new();
    let mut root = None;
    let mut typetable: Option<NodeId> = None;
    while let Some((ln, line)) = lines.next() {
        ld.line = ln + 1;
        if line.is_empty() {
            continue;
        }
        let mut cur = Cur {
            s: line,
            line: ln + 1,
        };
        // `    ` + `N:`* + ` ` + dump
        cur.expect("    ")?;
        let mut slots = Vec::new();
        while cur.s.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            let n = cur.int()?;
            cur.expect(":")?;
            slots.push(n as usize);
        }
        cur.expect(" ")?;
        let (kind, label, fl) = ld.head(&mut cur)?;
        let id = ld.define(&label, kind, fl, &cur)?;
        let depth = slots.len();
        if depth == 0 {
            if root.is_some() {
                return cur.err("second root node");
            }
            root = Some(id);
            stack.clear();
        } else {
            if depth > stack.len() {
                return cur.err("tree depth jumps");
            }
            stack.truncate(depth);
            let parent = stack[depth - 1];
            let slot = slots[depth - 1];
            if !(1..=4).contains(&slot) {
                return cur.err("bad operand slot");
            }
            ld.ast.add_op(parent, slot, id);
        }
        stack.truncate(depth);
        stack.push(id);
        ld.body(id, kind, &mut cur)?;
        if !cur.is_end() {
            return cur.err("unparsed tail");
        }
        if kind == NodeKind::TypeTable {
            typetable.get_or_insert(id);
            // `\t\t` detail lines follow
            while let Some(&(dn, dl)) = lines.peek() {
                if !dl.starts_with("\t\t") {
                    break;
                }
                lines.next();
                ld.line = dn + 1;
                let mut c = Cur {
                    s: &dl[2..],
                    line: dn + 1,
                };
                if c.eat("detailed  ->  ") {
                    let n = ld.inline(&mut c)?;
                    if !c.is_end() {
                        return c.err("unparsed tail");
                    }
                    let key = ld.ast.basic_type_key(n);
                    // The dump prints `widthMin` only when it is neither 0 nor `width`, so
                    // a loaded `widthMin == width` may really have been 0 (a sized
                    // `AstConst`'s type, `initWithNumber`).  Index both spellings so
                    // `findLogicBitDType` finds the same node Verilator's cache would.
                    let mut alt = key;
                    if alt.width_min == alt.width {
                        alt.width_min = 0;
                    }
                    let map = &mut data_mut!(ld.ast, id, TypeTable).detailed_map;
                    map.insert(key, n);
                    map.entry(alt).or_insert(n);
                } else {
                    let w = c.until(' ')?;
                    let kw = if w.is_empty() {
                        // right-aligned: leading spaces
                        let t = c.s.trim_start();
                        c.s = t;
                        c.word()
                    } else {
                        w
                    };
                    let kwd = VBasicDTypeKwd::from_ascii(kw)
                        .ok_or_else(|| format!("tree line {}: bad keyword `{kw}`", dn + 1))?;
                    c.expect("  -> ")?;
                    let n = ld.inline(&mut c)?;
                    if !c.is_end() {
                        return c.err("unparsed tail");
                    }
                    data_mut!(ld.ast, id, TypeTable).basicps.insert(kwd, n);
                }
            }
        }
    }
    let root = root.ok_or("tree dump has no nodes")?;
    // `AstCFunc::scopep` is not printed; every scoped function sits in its AstScope's
    // `blocksp`, which is where `new AstCFunc{fl, name, scopep}` callers put it.
    let mut work = vec![root];
    while let Some(n) = work.pop() {
        let is_scope = ld.ast.kind(n) == NodeKind::Scope;
        for slot in 1..=4 {
            for c in ld.ast.op_list(n, slot) {
                if is_scope && ld.ast.kind(c) == NodeKind::CFunc {
                    let d = data_mut!(ld.ast, c, CFunc);
                    if d.scopep.is_none() {
                        d.scopep = Some(n);
                    }
                    // `funcPublic` is not printed either. A scoped function that is an entry
                    // point yet not `[LOOSE]` is a user `public` task/function (V3Task
                    // makeUserFunc); the scheduler's `_eval_*` entry points are all loose.
                    if d.entry_point && !d.is_loose {
                        d.func_public = true;
                    }
                }
                work.push(c);
            }
        }
    }
    // Netlist globals derivable from the tree
    if ld.ast.kind(root) == NodeKind::Netlist {
        let mut top_scope = None;
        let mut const_pool = None;
        let mut unit = None;
        for n in 1..=4 {
            for c in ld.ast.op_list(root, n) {
                match ld.ast.kind(c) {
                    NodeKind::Module => {
                        // AstNodeModule::stmtsp is op1 (V3AstNodeOther.h:3382)
                        for m in ld.ast.op_list(c, 1) {
                            if ld.ast.kind(m) == NodeKind::TopScope {
                                top_scope = Some(m);
                            }
                        }
                    }
                    NodeKind::Package => match ld.ast.package_data(c).name.as_str() {
                        "__Vconstpool" => const_pool = Some(c),
                        "__024unit" => unit = Some(c),
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        // `AstCFunc::m_scopep` is not printed; a function in a scope's blocks belongs to it.
        let mut scopes = Vec::new();
        for c in ld.ast.op_list(root, 1) {
            if ld.ast.kind(c) != NodeKind::Module {
                continue;
            }
            for m in ld.ast.op_list(c, 1) {
                match ld.ast.kind(m) {
                    NodeKind::Scope => scopes.push(m),
                    NodeKind::TopScope => scopes.extend(ld.ast.op2p(m)),
                    _ => {}
                }
            }
        }
        for sc in scopes {
            for f in ld.ast.op_list(sc, 2) {
                if ld.ast.kind(f) == NodeKind::CFunc && ld.ast.c_func_data(f).scopep.is_none() {
                    data_mut!(ld.ast, f, CFunc).scopep = Some(sc);
                }
            }
        }
        let origs = std::mem::take(&mut ld.orig_params);
        let d = data_mut!(ld.ast, root, Netlist);
        d.type_tablep = typetable;
        if d.top_scopep.is_none() {
            d.top_scopep = top_scope;
        }
        d.const_pool_pkgp = const_pool;
        d.dollar_unit_pkgp = unit;
        d.const_orig_param_names = origs;
        // `TypeTable::m_voidp` is not printed; recover it from the first VoidDType.
        if let Some(tt) = typetable {
            let mut c = ld.ast.op1p(tt);
            while let Some(n) = c {
                if ld.ast.kind(n) == NodeKind::VoidDType {
                    data_mut!(ld.ast, tt, TypeTable).voidp = Some(n);
                    break;
                }
                c = ld.ast.next(n);
            }
        }
    }
    ld.ast.edit_count = global;
    ld.ast.edit_count_last = last;
    Ok((ld.ast, root))
}
