// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CFunc emission.
//!
//! Port of `EmitCFunc::emitCFuncDecl` / `emitCFuncImp` (V3EmitCFunc.cpp, Verilator 5.053 rev
//! 1838b6ed0). Non-static functions take the root model and the context; static functions
//! take only their parameters; coroutines (`VlCoroutine`) become `async fn`s over raw
//! pointers so no `&mut` is held across a suspension point.

use carc_ast::{NodeId, NodeKind as K, VDirection};

use crate::types::{Ty, ident};
use crate::{Gen, LocalVar, Sig};

/// A generated function and where it goes.
pub(crate) struct Func {
    pub text: String,
    pub units: usize,
    pub slow: bool,
}

impl Gen<'_> {
    /// Rust return type of a CFunc's `rtn_type`; the flag tells whether it is a coroutine.
    fn ret_of(&mut self, rtn: &str) -> (Ty, bool) {
        match rtn {
            "" | "void" => (Ty::Void, false),
            "bool" => (Ty::Bool, false),
            "CData" => (Ty::U8, false),
            "SData" => (Ty::U16, false),
            "IData" => (Ty::U32, false),
            "QData" => (Ty::U64, false),
            "VlCoroutine" => (Ty::Void, true),
            other => {
                self.unsupported(format!("CFunc return type `{other}`"));
                (Ty::Void, false)
            }
        }
    }

    /// Whether a CFunc is skipped entirely (debug-only helpers).
    fn skipped(&self, f: NodeId) -> bool {
        let d = self.ast.c_func_data(f);
        !d.ifdef.is_empty() || d.name.starts_with("_eval_dump_triggers__")
    }

    /// Compute the call signature of every CFunc (before any body is emitted).
    pub(crate) fn collect_sigs(&mut self, m: NodeId) {
        for f in self.ast.op_list(m, 1) {
            if self.ast.kind(f) != K::CFunc {
                continue;
            }
            let d = self.ast.c_func_data(f);
            let (name, is_static, rtn) = (d.name.clone(), d.is_static, d.rtn_type.clone());
            let (ret, is_async) = self.ret_of(&rtn);
            let mut params = Vec::new();
            for p in self.ast.op_list(f, 1) {
                if self.ast.kind(p) != K::Var {
                    continue;
                }
                let dir = self.ast.var_data(p).direction;
                let kind = if self.ast.var_data(p).name == "__VeventDescription" {
                    3
                } else if dir == VDirection::CONSTREF {
                    1
                } else if dir == VDirection::INOUT || dir == VDirection::OUTPUT {
                    2
                } else {
                    0
                };
                params.push((kind, self.var_ty(p)));
            }
            let skipped = self.skipped(f);
            self.sigs.insert(
                f,
                Sig {
                    name,
                    is_static,
                    is_async,
                    params,
                    ret,
                    skipped,
                },
            );
        }
    }

    /// Node count of a subtree (the "units" of `--output-split`).
    pub(crate) fn count_nodes(&self, id: NodeId) -> usize {
        let mut n = 1;
        for k in 1..=4 {
            for c in self.ast.op_list(id, k) {
                n += self.count_nodes(c);
            }
        }
        n
    }

    /// Emit one CFunc; `None` when it is skipped.
    pub(crate) fn emit_func(&mut self, f: NodeId) -> Option<Func> {
        self.handled(K::CFunc);
        let sig = self.sigs.get(&f)?.clone();
        if sig.skipped {
            return None;
        }
        let d = self.ast.c_func_data(f);
        let slow = d.slow;
        let is_ctor_reset = sig.name == "_ctor_var_reset";
        self.fx = crate::FnCtx {
            is_async: sig.is_async,
            is_static: sig.is_static,
            ret: Some(sig.ret.clone()),
            name: sig.name.clone(),
            in_ctor_reset: is_ctor_reset,
            ..crate::FnCtx::default()
        };
        // Parameters.
        let mut plist: Vec<String> = Vec::new();
        if sig.is_async {
            plist.push("root_p: *mut Root".into());
            plist.push("ctx_p: *mut Context".into());
        } else if !sig.is_static {
            plist.push("root: &mut Root".into());
            plist.push("ctx: &mut Context".into());
        }
        let mut pi = 0;
        for p in self.ast.op_list(f, 1) {
            if self.ast.kind(p) != K::Var {
                continue;
            }
            self.handled(K::Var);
            let (kind, ty) = sig.params[pi].clone();
            pi += 1;
            if kind == 3 {
                // event description (a C++ string used only by debug tracing): not passed
                continue;
            }
            let name = self.ast.var_data(p).name.clone();
            let id = ident(&name);
            let t = ty.rust();
            plist.push(match kind {
                1 => format!("{id}: &{t}"),
                2 => format!("{id}: &mut {t}"),
                _ => format!("{id}: {t}"),
            });
            self.fx.locals.insert(
                p,
                LocalVar {
                    ty,
                    by_ref: kind != 0,
                },
            );
            self.fx.local_names.insert(name, p);
        }
        // Locals.
        let mut body = String::new();
        for v in self.ast.op_list(f, 2) {
            if self.ast.kind(v) != K::Var {
                continue;
            }
            self.handled(K::Var);
            let name = self.ast.var_data(v).name.clone();
            let ty = self.var_ty(v);
            if matches!(ty, Ty::Sched | Ty::TrigSched | Ty::Str) {
                self.unsupported(format!("local `{name}` of type {}", ty.rust()));
            }
            body.push_str(&format!(
                "    let mut {}: {} = {};\n",
                ident(&name),
                ty.rust(),
                ty.zero()
            ));
            self.fx.locals.insert(v, LocalVar { ty, by_ref: false });
            self.fx.local_names.insert(name, v);
        }
        if is_ctor_reset {
            body.push_str("    // __VscopeHash = VL_MURMUR64_HASH(vlNamep) with an empty name\n");
            body.push_str(&format!(
                "    let __VscopeHash: u64 = {}u64;\n",
                carcilator_rt::rand::murmur64_hash("")
            ));
        }
        self.stmts(f, 3, &mut body, 1);
        let ret = if sig.ret == Ty::Void {
            String::new()
        } else {
            format!(" -> {}", sig.ret.rust())
        };
        let kw = if sig.is_async {
            "pub async fn"
        } else {
            "pub fn"
        };
        let (file, line) = self.file_line(f);
        let text = format!(
            "/// `{}` ({file}:{line})\n{kw} {}({}){ret} {{\n{body}}}\n",
            sig.name,
            ident(&sig.name),
            plist.join(", ")
        );
        let units = self.count_nodes(f);
        self.fx = crate::FnCtx::default();
        Some(Func { text, units, slow })
    }
}
