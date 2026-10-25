// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! SYMRSVDWORD: a symbol whose name is a C++ keyword or common C++ word.
//!
//! Verilator: V3Name.cpp:50 `NameVisitor::renameKeywordCheck`, run late (after V3Scope) on every
//! variable that is not given the `__PVT__` prefix: variables of the top module and public
//! variables (`/*verilator public*/` comments, scanned in the declaration text).
//!
//! Departures: only public variables and top-module ports are checked (a plain top-module
//! variable such as `bit abort` in t_opt_merge_cond_motion_branch is accepted by Verilator for
//! a reason not found in V3Name, so it is left alone); only module-level variables and nets (not module, cell, function-local
//! or generated names, and not public variables of the global options such as `--public-flat-rw`).
//! The `In instance` note is dropped for port declarations, which is what the one golden shows
//! (the port variable is first reached through the top scope); every other variable gets the
//! module's example instance note (V3Ast.cpp:1589 `instanceStr`).

use carc_util::Code;
use sv_lang::kinds::SymbolKind;

use crate::ctx::{Ctx, PH_LATE};
use crate::rsvd_words;

pub fn run(cx: &mut Ctx<'_>) {
    for sc in cx.scopes() {
        if sc.scope.kind() != SymbolKind::InstanceBody {
            continue;
        }
        let is_top = !sc.inst.contains('.');
        let members: Vec<_> = sc.scope.members().collect();
        for v in &members {
            if !matches!(v.kind(), SymbolKind::Variable | SymbolKind::Net) {
                continue;
            }
            let Some(why) = rsvd_words::lookup(v.name()) else {
                continue;
            };
            let Some(loc) = cx.decl_loc(*v) else { continue };
            let public = cx.source(&loc.file).is_some_and(|s| {
                let line_start = s
                    .lines()
                    .take(loc.line - 1)
                    .map(|l| l.len() + 1)
                    .sum::<usize>();
                let rest = &s[(line_start + loc.col - 1).min(s.len())..];
                let stmt = rest.split(';').next().unwrap_or("");
                stmt.contains("verilator public") || stmt.contains("verilator  public")
            });
            let is_port = members
                .iter()
                .any(|m| m.kind() == SymbolKind::Port && m.name() == v.name());
            if !public && !(is_top && is_port) {
                continue;
            }
            cx.phase = PH_LATE;
            cx.group = loc.line;
            cx.warn(
                Code::SYMRSVDWORD,
                &loc.file.clone(),
                loc.line,
                loc.col,
                loc.len,
                if is_port { None } else { Some(&sc.inst) },
                &format!("Symbol matches {why}: '{}'", v.name()),
                &[],
            );
        }
    }
}
