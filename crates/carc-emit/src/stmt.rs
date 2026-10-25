// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Statement emission.
//!
//! Port of the statement half of V3EmitCFunc.h / V3EmitCFunc.cpp (Verilator 5.053 rev
//! 1838b6ed0): `visit(AstNodeAssign*)`, `visit(AstIf*)`, `visit(AstLoop*)`, `visit(AstDisplay*)`,
//! `visit(AstFinish*)`, `visit(AstCStmt*)`, `visit(AstCAwait*)`, `visit(AstStmtExpr*)` and the
//! variable reset of `EmitCFunc::emitVarReset`.

use carc_ast::{NodeId, NodeKind as K, VVarType};

use crate::expr::{pow10, pretty_name};
use crate::types::{Ty, ident};
use crate::{Gen, Sig};

/// Indentation of a nesting level.
fn ind(n: usize) -> String {
    "    ".repeat(n)
}

impl Gen<'_> {
    /// In a coroutine every statement re-derives `root`/`ctx` from the raw pointers so no
    /// `&mut` lives across a suspension point.
    pub(crate) fn wrap(&self, body: String) -> String {
        if self.fx.is_async {
            format!(
                "{{ let root = unsafe {{ &mut *root_p }}; let ctx = unsafe {{ &mut *ctx_p }}; {body} }}"
            )
        } else {
            body
        }
    }

    /// Like [`Self::wrap`] for an expression.
    pub(crate) fn wrapx(&self, e: String) -> String {
        self.wrap(e)
    }

    /// Emit the statements of operand list `n` of `parent`.
    pub(crate) fn stmts(&mut self, parent: NodeId, n: usize, out: &mut String, lvl: usize) {
        for s in self.ast.op_list(parent, n) {
            self.stmt(s, out, lvl);
        }
    }

    /// One statement.
    pub(crate) fn stmt(&mut self, id: NodeId, out: &mut String, lvl: usize) {
        let kind = self.ast.kind(id);
        self.handled(kind);
        let i = ind(lvl);
        match kind {
            K::Comment => {}
            K::CLocalScope => {
                out.push_str(&format!("{i}{{\n"));
                self.stmts(id, 1, out, lvl + 1);
                out.push_str(&format!("{i}}}\n"));
            }
            K::Assign | K::AssignDly | K::AssignW => self.assign(id, out, lvl),
            K::Var => {
                // function-local declaration inside a CLOCALSCOPE (inlined CFunc locals)
                let name = self.ast.var_data(id).name.clone();
                let ty = self.var_ty(id);
                out.push_str(&format!(
                    "{i}let mut {}: {} = {};\n",
                    ident(&name),
                    ty.rust(),
                    ty.zero()
                ));
                self.fx
                    .locals
                    .insert(id, crate::LocalVar { ty, by_ref: false });
                self.fx.local_names.insert(name, id);
            }
            K::If => {
                let Some(c) = self.ast.op1p(id) else { return };
                let cs = self.exc(c, &Ty::Bool);
                let cs = self.wrapx(cs);
                out.push_str(&format!("{i}if {cs} {{\n"));
                self.stmts(id, 2, out, lvl + 1);
                if !self.ast.op_list(id, 3).is_empty() {
                    out.push_str(&format!("{i}}} else {{\n"));
                    self.stmts(id, 3, out, lvl + 1);
                }
                out.push_str(&format!("{i}}}\n"));
            }
            K::Loop => {
                out.push_str(&format!("{i}loop {{\n"));
                self.stmts(id, 1, out, lvl + 1);
                out.push_str(&format!("{i}}}\n"));
            }
            K::LoopTest => {
                let Some(c) = self.ast.op1p(id) else { return };
                let cs = self.exc(c, &Ty::Bool);
                let cs = self.wrapx(cs);
                out.push_str(&format!("{i}if !{cs} {{ break; }}\n"));
            }
            K::CReturn => {
                let s = match self.ast.op1p(id) {
                    Some(v) => {
                        let rt = self.fx.ret.clone().unwrap_or(Ty::Void);
                        if rt == Ty::Void {
                            "return;".to_string()
                        } else {
                            let e = self.exc(v, &rt);
                            let e = self.wrapx(e);
                            format!("return {e};")
                        }
                    }
                    None => "return;".to_string(),
                };
                out.push_str(&format!("{i}{s}\n"));
            }
            K::StmtExpr => {
                let Some(e) = self.ast.op1p(id) else { return };
                let s = self.stmt_expr(e);
                out.push_str(&format!("{i}{s}\n"));
            }
            K::CStmt => {
                let s = self.cstmt(id);
                if !s.is_empty() {
                    out.push_str(&format!("{i}{}\n", self.wrap(s)));
                }
            }
            K::Display => {
                let s = self.display(id);
                out.push_str(&format!("{i}{}\n", self.wrap(s)));
            }
            K::Finish => {
                let (f, l) = self.file_line(id);
                let s = format!("ctx.finish(FileLine::new({f:?}, {l}));");
                out.push_str(&format!("{i}{}\n", self.wrap(s)));
            }
            K::CAwait => {
                let s = self.cawait(id);
                out.push_str(&format!("{i}{s}\n"));
            }
            _ => {
                let what = format!("{} (statement)", kind.name());
                self.unsupported(what);
                out.push_str(&format!("{i}unimplemented!();\n"));
            }
        }
    }

    /// `visit(AstNodeAssign*)`.
    fn assign(&mut self, id: NodeId, out: &mut String, lvl: usize) {
        let (Some(rhs), Some(lhs)) = (self.ast.op1p(id), self.ast.op2p(id)) else {
            return;
        };
        let i = ind(lvl);
        if self.ast.kind(rhs) == K::CReset {
            self.handled(K::CReset);
            if self.fx.in_ctor_reset {
                self.var_reset(lhs, out, lvl);
            }
            return;
        }
        let lt = self.nat_ty(lhs);
        if matches!(lt, Ty::Sched | Ty::TrigSched | Ty::Void) {
            return;
        }
        let l = self.ex(lhs);
        let r = self.exc(rhs, &lt);
        let s = self.wrap(format!("{} = {r};", l.s));
        out.push_str(&format!("{i}{s}\n"));
    }

    /// `EmitCFunc::emitVarReset` / `emitVarResetRecurse` for a member variable.
    fn var_reset(&mut self, lhs: NodeId, out: &mut String, lvl: usize) {
        let i = ind(lvl);
        if self.ast.kind(lhs) != K::VarRef {
            self.unsupported("CRESET of a non-VARREF");
            return;
        }
        let Some(vp) = self.ast.var_ref_data(lhs).varp else {
            return;
        };
        let vd = self.ast.var_data(vp);
        let name = vd.name.clone();
        let vt = vd.var_type;
        let ty = self.var_ty(vp);
        let (w, wm) = self
            .ast
            .dtype(vp)
            .map_or((0, 0), |d| crate::types::dtype_widths(self.ast, d));
        let _ = w;
        // zeroit: a temp that is not an XTEMP, or XTEMP with the default --x-assign
        // (V3EmitCFunc.cpp:584).
        let zeroit = vd.func_local
            || matches!(
                vt,
                VVarType::BLOCKTEMP | VVarType::MODULETEMP | VVarType::STMTTEMP | VVarType::XTEMP
            );
        let place = format!("root.{}", ident(&name));
        let salt = carcilator_rt::rand::murmur64_hash(&pretty_name(&name));
        let (elem, count) = match &ty {
            Ty::Arr(e, n) => ((**e).clone(), Some(*n)),
            t => (t.clone(), None),
        };
        let elem_place = if count.is_some() {
            format!("{place}[0]")
        } else {
            place.clone()
        };
        let init = match (&elem, zeroit) {
            (Ty::Sched | Ty::TrigSched | Ty::Str | Ty::Void | Ty::Bool, _) => return,
            (Ty::F64, _) => format!("{elem_place} = 0.0;"),
            (t, true) if t.is_int() => format!("{elem_place} = 0;"),
            (Ty::Wide(_), true) => format!("{elem_place} = [0u32; {}];", wide_words(&elem)),
            (Ty::U8 | Ty::U16 | Ty::U32, false) => format!(
                "{elem_place} = ctx.scoped_rand_reset_i({wm}, __VscopeHash, {salt}u64) as {};",
                elem.rust()
            ),
            (Ty::U64, false) => {
                format!("{elem_place} = ctx.scoped_rand_reset_q({wm}, __VscopeHash, {salt}u64);")
            }
            (Ty::Wide(_), false) => {
                format!(
                    "ctx.scoped_rand_reset_w({wm}, &mut {elem_place}, __VscopeHash, {salt}u64);"
                )
            }
            _ => {
                self.unsupported(format!("variable reset of {name}"));
                return;
            }
        };
        out.push_str(&format!("{i}{init}\n"));
        if let Some(n) = count {
            if n > 1 {
                out.push_str(&format!(
                    "{i}{{ let __v = {place}[0]; {place}.fill(__v); }}\n"
                ));
            }
        }
    }

    /// `visit(AstCStmt*)`: only the textual forms the scheduler emits are understood.
    fn cstmt(&mut self, id: NodeId) -> String {
        let kids = self.ast.op_list(id, 1);
        let mut texts = Vec::new();
        for k in &kids {
            if self.ast.kind(*k) == K::Text {
                texts.push(self.ast.text_data(*k).text.clone());
            } else {
                texts.push(String::new());
            }
        }
        let first = texts.first().cloned().unwrap_or_default();
        if first.starts_with("#ifdef VL_DEBUG") {
            return String::new();
        }
        let joined: String = texts.concat();
        if let Some(rest) = joined.trim().strip_prefix("VL_FATAL_MT(") {
            if let Some(args) = parse_fatal(rest) {
                self.handled(K::Text);
                return format!(
                    "ctx.fatal(FileLine::new({:?}, {}), {:?});",
                    args.0, args.1, args.3
                );
            }
        }
        self.unsupported(format!("CSTMT text `{}`", joined.trim()));
        "unimplemented!();".into()
    }

    /// `visit(AstDisplay*)` + `EmitCFunc::emitDisplay`.
    fn display(&mut self, id: NodeId) -> String {
        let Some(sf) = self.ast.op1p(id) else {
            return String::new();
        };
        if self.ast.kind(sf) != K::SFormatF {
            self.unsupported("DISPLAY without SFORMATF");
            return String::new();
        }
        self.handled(K::SFormatF);
        let sd = self.ast.s_format_f_data(sf);
        let mut text = sd.text.clone();
        let tu = sd.timeunit;
        if text.is_empty() {
            return String::new();
        }
        let is_display = self.ast.display_data(id).display_type.0 == 0;
        if is_display {
            text.push('\n');
        }
        let mut pre = String::new();
        let mut args: Vec<String> = Vec::new();
        let convs = conversions(&text);
        if convs.contains(&b'm') {
            let (module, scope) = self.scope_parts(sf);
            args.push(format!(
                "Arg::Scope {{ module: {module:?}, scope: {scope:?} }}"
            ));
        }
        if convs.contains(&b't') {
            let exp = if tu.is_none() {
                pow10(self.ast.netlist_data(self.netlist).timeunit)
            } else {
                pow10(tu)
            };
            args.push(format!("Arg::TimeUnit({exp})"));
        }
        for (n, a) in self.ast.op_list(sf, 1).into_iter().enumerate() {
            let a = if self.ast.kind(a) == K::SFormatArg {
                self.handled(K::SFormatArg);
                match self.ast.op1p(a) {
                    Some(x) => x,
                    None => continue,
                }
            } else {
                a
            };
            let t = self.nat_ty(a);
            if self.is_double_dtype(a) || t == Ty::F64 {
                let e = self.exc(a, &Ty::F64);
                args.push(format!("Arg::Real({e})"));
                continue;
            }
            if t == Ty::Str {
                let e = self.ex(a);
                pre.push_str(&format!("let __s{n} = {}; ", e.s));
                args.push(format!("Arg::Str(__s{n}.as_bytes())"));
                continue;
            }
            let (_, wm) = self.widths(a);
            let signed = self.is_signed(a);
            let e = self.ex(a);
            let wsrc = match &e.t {
                Ty::Wide(_) => format!("ops::limbs64(&{})", e.s),
                Ty::Bool => format!("[({}) as u64]", e.s),
                _ => format!("[({}) as u64]", e.s),
            };
            pre.push_str(&format!("let __w{n} = {wsrc}; "));
            args.push(format!(
                "Arg::Int {{ bits: {wm}, signed: {signed}, words: &__w{n} }}"
            ));
        }
        format!(
            "{{ {pre}fmt::display(ctx, &FmtSpec::from({text:?}), &[{}]); }}",
            args.join(", ")
        )
    }

    /// Module / scope strings of `%m` (`EmitCFunc::displayNode`).
    fn scope_parts(&mut self, sf: NodeId) -> (String, String) {
        let top = self.opts.top_name.clone();
        let Some(sn) = self.ast.op2p(sf) else {
            return (top, String::new());
        };
        if self.ast.kind(sn) != K::ScopeName {
            return (top, String::new());
        }
        let attr = self.ast.scope_name_data(sn).scope_attr.clone();
        let mut p = attr.replace("__DOT__", ".");
        while p.starts_with('.') {
            p.remove(0);
        }
        if let Some(r) = p.strip_prefix("TOP.") {
            p = r.to_string();
        } else if p == "TOP" {
            p.clear();
        }
        let _ = &top;
        match p.split_once('.') {
            Some((m, rest)) => (m.to_string(), rest.to_string()),
            None => (p, String::new()),
        }
    }

    /// `AstStmtExpr` wrapping a call or a hard method.
    fn stmt_expr(&mut self, e: NodeId) -> String {
        match self.ast.kind(e) {
            K::CCall => self.call_stmt(e),
            K::CMethodHard => self.method_stmt(e),
            _ => {
                let x = self.ex(e);
                self.wrap(format!("let _ = {};", x.s))
            }
        }
    }

    /// A call used as a statement.
    fn call_stmt(&mut self, id: NodeId) -> String {
        self.handled(K::CCall);
        let Some(fp) = self.ast.c_call_data(id).funcp else {
            self.unsupported("unlinked CCALL");
            return "unimplemented!();".into();
        };
        let Some(sig) = self.sigs.get(&fp).cloned() else {
            self.unsupported("CCALL to unknown function");
            return "unimplemented!();".into();
        };
        if sig.skipped {
            return String::new();
        }
        if sig.is_async {
            return self.spawn_coro(id, &sig);
        }
        let (pre, mut args) = self.call_args(id, &sig);
        if !sig.is_static {
            args.insert(0, "ctx".into());
            args.insert(0, "root".into());
        }
        let name = ident(&sig.name);
        let call = format!("{name}({});", args.join(", "));
        let ret = if sig.ret == Ty::Void {
            String::new()
        } else {
            "let _ = ".to_string()
        };
        self.wrap(format!("{pre}{ret}{call}"))
    }

    /// A coroutine called without `co_await`: run it to its first suspension.
    fn spawn_coro(&mut self, id: NodeId, sig: &Sig) -> String {
        let (pre, args) = self.call_args(id, sig);
        let mut all = vec!["__rp".to_string(), "__cp".to_string()];
        all.extend(args);
        let name = ident(&sig.name);
        let ptrs = if self.fx.is_async {
            "let __rp = root_p; let __cp = ctx_p;".to_string()
        } else {
            "let __rp = std::hint::black_box(&mut *root as *mut Root); let __cp = std::hint::black_box(&mut *ctx as *mut Context);".to_string()
        };
        let body = format!("{pre}{ptrs} timing::spawn({name}({}));", all.join(", "));
        if self.fx.is_async {
            self.wrap(format!("{{ {body} }}"))
        } else {
            format!("{{ {body} }}")
        }
    }

    /// `AstCMethodHard` as a statement.
    fn method_stmt(&mut self, id: NodeId) -> String {
        self.handled(K::CMethodHard);
        let Some(from) = self.ast.op1p(id) else {
            return String::new();
        };
        let method = self.ast.c_method_hard_data(id).method.ascii();
        let args = self.ast.op_list(id, 2);
        let ft = self.nat_ty(from);
        let fs = self.ex(from).s;
        match (method, &ft) {
            ("fill", Ty::Arr(el, _)) => {
                let Some(a) = args.first() else {
                    return String::new();
                };
                let v = self.exc(*a, el);
                self.wrap(format!("{fs}.fill({v});"))
            }
            ("resume", Ty::Sched | Ty::TrigSched) => {
                let raw = fs.replacen("root.", "(*__rp).", 1);
                let cref = if ft == Ty::Sched {
                    "&mut *__cp"
                } else {
                    "&*__cp"
                };
                let ptrs = if self.fx.is_async {
                    "let __rp = root_p; let __cp = ctx_p;".to_string()
                } else {
                    "let __rp = std::hint::black_box(&mut *root as *mut Root); let __cp = std::hint::black_box(&mut *ctx as *mut Context);".to_string()
                };
                format!("{{ {ptrs} unsafe {{ {raw}.resume({cref}); }} }}")
            }
            ("ready", Ty::TrigSched) => self.wrap(format!("{fs}.ready(&*ctx);")),
            ("moveToResumeQueue", Ty::TrigSched) => {
                self.wrap(format!("{fs}.move_to_resume_queue(&*ctx);"))
            }
            _ => {
                self.unsupported(format!("CMETHODHARD {method} on {}", ft.rust()));
                "unimplemented!();".into()
            }
        }
    }

    /// `visit(AstCAwait*)`.
    fn cawait(&mut self, id: NodeId) -> String {
        if !self.fx.is_async {
            self.unsupported("CAWAIT outside a coroutine");
            return "unimplemented!();".into();
        }
        let Some(inner) = self.ast.op1p(id) else {
            return String::new();
        };
        match self.ast.kind(inner) {
            K::CMethodHard => {
                self.handled(K::CMethodHard);
                let method = self.ast.c_method_hard_data(inner).method.ascii();
                let Some(from) = self.ast.op1p(inner) else {
                    return String::new();
                };
                let args = self.ast.op_list(inner, 2);
                let fs = self.ex(from).s;
                match method {
                    "delay" => {
                        let Some(a) = args.first() else {
                            return String::new();
                        };
                        let n = self.exc(*a, &Ty::U64);
                        let d = self.wrap(format!("{fs}.delay(&*ctx, {n})"));
                        format!("{{ let __d = {d}; __d.await; }}")
                    }
                    "trigger" => {
                        let Some(a) = args.first() else {
                            return String::new();
                        };
                        let r = self.exc(*a, &Ty::Bool);
                        let d = self.wrap(format!("{fs}.trigger({r})"));
                        format!("{{ let __d = {d}; __d.await; }}")
                    }
                    _ => {
                        self.unsupported(format!("CAWAIT of {method}"));
                        "unimplemented!();".into()
                    }
                }
            }
            K::CCall => {
                self.handled(K::CCall);
                let Some(fp) = self.ast.c_call_data(inner).funcp else {
                    return String::new();
                };
                let Some(sig) = self.sigs.get(&fp).cloned() else {
                    self.unsupported("CAWAIT of unknown function");
                    return String::new();
                };
                let (pre, args) = self.call_args(inner, &sig);
                let mut all = vec!["root_p".to_string(), "ctx_p".to_string()];
                all.extend(args);
                let name = ident(&sig.name);
                let f = self.wrap(format!("{pre}{name}({})", all.join(", ")));
                format!("{{ let __f = {f}; __f.await; }}")
            }
            k => {
                self.unsupported(format!("CAWAIT of {}", k.name()));
                "unimplemented!();".into()
            }
        }
    }
}

/// Number of `u32` words of a wide type.
fn wide_words(t: &Ty) -> usize {
    match t {
        Ty::Wide(n) => *n,
        _ => 1,
    }
}

/// Parse `"file", line, "", "message");` into `(file, line, hier, message)`.
fn parse_fatal(s: &str) -> Option<(String, i32, String, String)> {
    let s = s.replace("\\\"", "\"");
    let b: Vec<char> = s.chars().collect();
    let mut p = 0;
    let mut parts: Vec<String> = Vec::new();
    while p < b.len() && parts.len() < 4 {
        while p < b.len() && (b[p] == ' ' || b[p] == ',') {
            p += 1;
        }
        if p >= b.len() {
            break;
        }
        if b[p] == '"' {
            p += 1;
            let mut t = String::new();
            while p < b.len() && b[p] != '"' {
                if b[p] == '\\' && p + 1 < b.len() {
                    p += 1;
                }
                t.push(b[p]);
                p += 1;
            }
            p += 1;
            parts.push(t);
        } else {
            let mut t = String::new();
            while p < b.len() && b[p] != ',' && b[p] != ')' {
                t.push(b[p]);
                p += 1;
            }
            parts.push(t.trim().to_string());
        }
    }
    if parts.len() < 4 {
        return None;
    }
    Some((
        parts[0].clone(),
        parts[1].parse().ok()?,
        parts[2].clone(),
        parts[3].clone(),
    ))
}

/// Conversion characters of a format string (`%[flags/width][.prec]c`), `%%` excluded.
fn conversions(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            i += 1;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'-' || b[i] == b'.') {
                i += 1;
            }
            if i < b.len() && b[i] != b'%' {
                out.push(b[i].to_ascii_lowercase());
            }
        }
        i += 1;
    }
    out
}
