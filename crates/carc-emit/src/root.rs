// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The model struct (`V<top>___024root.h`) and the `V<top>` model class glue.
//!
//! Port of V3EmitCModel.cpp / V3EmitCHeaders (Verilator 5.053 rev 1838b6ed0): the root
//! struct, its constructor (`Vtop__Syms` + `_ctor_var_reset`), the `eval_*` hooks of the
//! `Model` trait and the `eventsPending` / `nextTimeSlot` / `final` model methods.

use carc_ast::{NodeId, NodeKind as K};

use crate::Gen;
use crate::expr::pow10;
use crate::types::{Ty, ident};

impl Gen<'_> {
    /// Collect the root module's member variables (tree order).
    pub(crate) fn collect_root_vars(&mut self, m: NodeId) -> Vec<(String, Ty)> {
        let mut vars = Vec::new();
        for v in self.ast.op_list(m, 1) {
            if self.ast.kind(v) != K::Var {
                continue;
            }
            self.handled(K::Var);
            let name = self.ast.var_data(v).name.clone();
            let ty = self.var_ty(v);
            self.root_vars.insert(name.clone(), ty.clone());
            vars.push((name, ty));
        }
        vars
    }

    /// Emit `root.rs`.
    pub(crate) fn emit_root(&mut self, vars: &[(String, Ty)]) -> String {
        let mut s = String::new();
        s.push_str("//! Model state and `Model` hooks (generated).\nuse crate::*;\n\n");
        s.push_str("/// `V<top>___024root`.\n#[repr(C)]\npub struct Root {\n    pub __vm_did_init: bool,\n");
        for (n, t) in vars {
            s.push_str(&format!("    pub {}: {},\n", ident(n), t.rust()));
        }
        s.push_str("}\n\n");
        let nl = self.ast.netlist_data(self.netlist);
        let (tu, tp) = (pow10(nl.timeunit), pow10(nl.timeprecision));
        s.push_str("impl Root {\n");
        s.push_str(
            "    /// `V<top>::V<top>`: construct, set the time units and reset the variables.\n",
        );
        s.push_str("    pub fn new(ctx: &mut Context) -> Box<Root> {\n");
        s.push_str(&format!(
            "        ctx.set_time_unit({tu});\n        ctx.set_time_precision({tp});\n"
        ));
        s.push_str("        let mut root = Box::new(Root {\n            __vm_did_init: false,\n");
        for (n, t) in vars {
            s.push_str(&format!("            {}: {},\n", ident(n), t.zero()));
        }
        s.push_str("        });\n");
        if self.sig_named("_ctor_var_reset").is_some() {
            s.push_str("        _ctor_var_reset(&mut root, ctx);\n");
        }
        s.push_str("        root\n    }\n\n");
        let sched = vars
            .iter()
            .find(|(_, t)| *t == Ty::Sched)
            .map(|(n, _)| ident(n));
        match &sched {
            Some(n) => {
                s.push_str("    /// `eventsPending()`.\n    pub fn events_pending(&self, ctx: &Context) -> bool {\n");
                s.push_str(&format!(
                    "        !self.{n}.empty() && !ctx.got_finish\n    }}\n\n"
                ));
                s.push_str("    /// `nextTimeSlot()`.\n    pub fn next_time_slot(&mut self, ctx: &mut Context) -> u64 {\n");
                s.push_str(&format!("        self.{n}.next_time_slot(ctx)\n    }}\n\n"));
            }
            None => {
                s.push_str("    /// `eventsPending()`: no delay scheduler, so never.\n    pub fn events_pending(&self, _ctx: &Context) -> bool {\n        false\n    }\n\n");
                s.push_str("    /// `nextTimeSlot()`.\n    pub fn next_time_slot(&mut self, _ctx: &mut Context) -> u64 {\n        0\n    }\n\n");
            }
        }
        s.push_str("    /// `final()`: run the `$final` blocks.\n    pub fn final_(&mut self, ctx: &mut Context) {\n");
        s.push_str("        ctx.executing_final = true;\n        Model::eval_final(self, ctx);\n        ctx.executing_final = false;\n    }\n}\n\n");
        s.push_str("impl Model for Root {\n");
        s.push_str("    fn did_init(&self) -> bool {\n        self.__vm_did_init\n    }\n\n");
        s.push_str(
            "    fn set_did_init(&mut self, v: bool) {\n        self.__vm_did_init = v;\n    }\n\n",
        );
        if let Some(n) = &sched {
            s.push_str("    fn eval_end(&mut self, _ctx: &mut Context) {\n");
            s.push_str(&format!(
                "        self.{n}.cleanup_forevered();\n    }}\n\n"
            ));
        }
        for (hook, func, has_first) in [
            ("eval_static", "_eval_static", false),
            ("eval_initial", "_eval_initial", false),
            ("eval_sample", "_eval_sample", false),
            ("eval_stl", "_eval_stl", true),
            ("eval_ico", "_eval_ico", true),
            ("eval_act", "_eval_act", false),
            ("eval_inact", "_eval_inact", false),
            ("eval_nba", "_eval_nba", false),
            ("eval_obs", "_eval_obs", false),
            ("eval_react", "_eval_react", false),
            ("eval_postponed", "_eval_postponed", false),
            ("eval_final", "_eval_final", false),
        ] {
            let sig = self.sig_named(func);
            let returns_bool = matches!(
                hook,
                "eval_stl"
                    | "eval_ico"
                    | "eval_act"
                    | "eval_inact"
                    | "eval_nba"
                    | "eval_obs"
                    | "eval_react"
            );
            let first = if has_first { ", first: bool" } else { "" };
            let rt = if returns_bool { " -> bool" } else { "" };
            let ctxn = if sig.is_some() { "ctx" } else { "_ctx" };
            s.push_str(&format!(
                "    fn {hook}(&mut self, {ctxn}: &mut Context{first}){rt} {{\n"
            ));
            match sig {
                Some(sg) => {
                    let mut args = String::from("self, ctx");
                    if has_first {
                        let t = sg.params.first().map(|p| p.1.clone()).unwrap_or(Ty::U8);
                        args.push_str(if t == Ty::Bool {
                            ", first"
                        } else {
                            ", first as u8"
                        });
                    }
                    let call = format!("{}({args})", ident(func));
                    match (returns_bool, &sg.ret) {
                        (true, Ty::Bool) => s.push_str(&format!("        {call}\n")),
                        (true, _) => s.push_str(&format!("        {call};\n        false\n")),
                        (false, Ty::Void) => s.push_str(&format!("        {call};\n")),
                        (false, _) => s.push_str(&format!("        let _ = {call};\n")),
                    }
                }
                None => {
                    if returns_bool {
                        s.push_str("        false\n");
                    }
                    if has_first {
                        s.push_str("        // no such region in this model\n");
                    }
                }
            }
            s.push_str("    }\n\n");
        }
        s.push_str("}\n");
        s
    }

    /// Signature of the root CFunc with this name, if emitted.
    pub(crate) fn sig_named(&self, name: &str) -> Option<crate::Sig> {
        self.sigs
            .values()
            .find(|s| s.name == name && !s.skipped)
            .cloned()
    }
}
