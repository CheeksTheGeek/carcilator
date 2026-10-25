// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! VARHIDDEN: a declaration that hides a declaration in an upper scope.
//!
//! Verilator: V3LinkDot.cpp:2015 (`LinkDotParamVisitor`/`LinkDotScopeVisitor`, AstVar) and
//! :2143 (AstEnumItem). Verilator looks the new name up from the enclosing symbol table
//! (`findIdFallback`), which walks the lexical scopes up to the module, then `$unit`; a name
//! equal to the cell's (top: module's) own name also counts (:1912). Parent modules are not
//! searched. Each hit is reported at the new declaration with the original
//! as a second location.
//!
//! Departures: the found symbol is limited to variables, nets, parameters, enum values and
//! instances; a name found only in a package or via import never warns; DPI-import arguments
//! are exempt (the test says "we won't throw a hidden warning").

use carc_util::Code;
use sv_lang::kinds::SymbolKind;
use sv_lang::{MethodFlags, Symbol};

use crate::ctx::{Ctx, PH_LINKDOT, Seg};

fn is_candidate(k: SymbolKind) -> bool {
    matches!(
        k,
        SymbolKind::Variable
            | SymbolKind::Net
            | SymbolKind::Parameter
            | SymbolKind::EnumValue
            | SymbolKind::Instance
            | SymbolKind::FormalArgument
    )
}

fn find_upper<'a>(cx: &Ctx<'a>, sym: Symbol<'a>, chain: &[Symbol<'a>]) -> Option<Symbol<'a>> {
    let name = sym.name();
    // `chain` runs outermost first and ends with the scope holding `sym`.
    for (i, p) in chain.iter().enumerate().rev() {
        let own = i + 1 == chain.len();
        if p.kind() == SymbolKind::Instance {
            // The cell's symbol table falls back to $unit only, never to the parent module
            // (V3LinkDot.cpp:410 `insertCell`), so the walk ends at the nearest instance.
            if p.name() == name {
                return Some(*p);
            }
            break;
        }
        if !own
            && let Some(f) = p.find(name)
            && is_candidate(f.kind())
            && f.kind() != SymbolKind::FormalArgument
        {
            return Some(f);
        }
    }
    for cu in cx.design.compilation_units() {
        if let Some(f) = cu.find(name)
            && is_candidate(f.kind())
        {
            return Some(f);
        }
    }
    None
}

fn visit<'a>(cx: &mut Ctx<'a>, scope: Symbol<'a>, chain: &mut Vec<Symbol<'a>>) {
    chain.push(scope);
    visit_members(cx, scope, chain);
    chain.pop();
}

fn visit_members<'a>(cx: &mut Ctx<'a>, scope: Symbol<'a>, chain: &mut Vec<Symbol<'a>>) {
    for m in scope.members() {
        // Enum values are wrapped in a transparent member; `find` unwraps them.
        let m = if m.kind() == SymbolKind::TransparentMember {
            scope.find(m.name()).unwrap_or(m)
        } else {
            m
        };
        match m.kind() {
            SymbolKind::Instance => {
                if let Some(b) = m.instance_body() {
                    chain.push(m);
                    visit(cx, b, chain);
                    chain.pop();
                }
                continue;
            }
            SymbolKind::GenerateBlock if m.generate_block_is_uninstantiated() => continue,
            SymbolKind::GenerateBlock
            | SymbolKind::StatementBlock
            | SymbolKind::Subroutine
            | SymbolKind::GenerateBlockArray => {
                visit(cx, m, chain);
                continue;
            }
            SymbolKind::Variable
            | SymbolKind::Net
            | SymbolKind::Parameter
            | SymbolKind::EnumValue
            | SymbolKind::FormalArgument => {}
            _ => continue,
        }
        if m.name().is_empty() || m.kind() == SymbolKind::Parameter && scope.parent().is_none() {
            continue;
        }
        if m.kind() == SymbolKind::FormalArgument
            && scope.subroutine_flags().contains(MethodFlags::DPI_IMPORT)
        {
            continue;
        }
        let Some(found) = find_upper(cx, m, chain) else {
            continue;
        };
        let (Some(new), Some(old)) = (
            cx.decl_loc(m),
            cx.decl_loc(found).or_else(|| {
                found
                    .instance_body()
                    .and_then(|b| cx.decl_loc_named(b, found.name()))
            }),
        ) else {
            continue;
        };
        if cx.waived_at(&old, Code::VARHIDDEN) {
            continue;
        }
        let msg = if m.kind() == SymbolKind::EnumValue {
            format!(
                "Declaration of enum value hides declaration in upper scope: {}",
                m.name()
            )
        } else {
            format!(
                "Declaration of signal hides declaration in upper scope: '{}'",
                m.name()
            )
        };
        cx.phase = PH_LINKDOT;
        cx.group = 0;
        cx.warn_segs(
            Code::VARHIDDEN,
            &new.file.clone(),
            new.line,
            new.col,
            new.len,
            None,
            &msg,
            vec![
                Seg::Context(new.clone()),
                Seg::Other(old.clone(), "... Location of original declaration".into()),
                Seg::Context(old),
            ],
        );
    }
}

pub fn run(cx: &mut Ctx<'_>) {
    let tops: Vec<_> = cx.design.top_instances().collect();
    for t in tops {
        if let Some(b) = t.instance_body() {
            visit(cx, b, &mut vec![t]);
        }
    }
}
