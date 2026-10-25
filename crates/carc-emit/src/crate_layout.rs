// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Crate layout: `--output-split` into `hot_N.rs` / `cold_N.rs`.
//!
//! Port of the file splitting of V3EmitC.cpp (`EmitCImp::emitImp`, Verilator 5.053 rev
//! 1838b6ed0): slow functions go to separate files, and a new file is started once the
//! accumulated node count exceeds `--output-split`.

use carc_ast::NodeId;

use crate::{Gen, cargo_toml, main_rs};

impl Gen<'_> {
    /// Emit every file of the crate.
    pub(crate) fn emit_all(&mut self, m: NodeId) -> Vec<(String, String)> {
        let vars = self.collect_root_vars(m);
        self.collect_sigs(m);
        let mut hot: Vec<Vec<String>> = vec![Vec::new()];
        let mut cold: Vec<Vec<String>> = vec![Vec::new()];
        let (mut hot_units, mut cold_units) = (0usize, 0usize);
        let split = self.opts.output_split.max(1);
        for f in self.ast.op_list(m, 1) {
            if self.ast.kind(f) != carc_ast::NodeKind::CFunc {
                continue;
            }
            let Some(func) = self.emit_func(f) else {
                continue;
            };
            let (files, units) = if func.slow {
                (&mut cold, &mut cold_units)
            } else {
                (&mut hot, &mut hot_units)
            };
            if *units > 0 && *units + func.units > split {
                files.push(Vec::new());
                *units = 0;
            }
            *units += func.units;
            if let Some(last) = files.last_mut() {
                last.push(func.text);
            }
        }
        let mut out: Vec<(String, String)> = Vec::new();
        let mut mods = Vec::new();
        for (prefix, files) in [("hot", &hot), ("cold", &cold)] {
            for (i, fns) in files.iter().enumerate() {
                if fns.is_empty() {
                    continue;
                }
                let name = format!("{prefix}_{i}");
                let mut text = String::from("//! Generated model functions.\nuse crate::*;\n\n");
                text.push_str(&fns.join("\n"));
                out.push((format!("src/{name}.rs"), text));
                mods.push(name);
            }
        }
        out.push(("src/root.rs".into(), self.emit_root(&vars)));
        let root_file = if self.opts.binary {
            "src/main.rs"
        } else {
            "src/lib.rs"
        };
        out.push((
            root_file.into(),
            main_rs::crate_root(&mods, self.opts.binary),
        ));
        out.push(("Cargo.toml".into(), cargo_toml::cargo_toml(self.opts)));
        out
    }
}
