// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CASEINCOMPLETE: a `case` without `default` that leaves values uncovered.
//!
//! Verilator: V3Case.cpp:337 `analyzeCaseDetails` and :320 `checkExhaustivePacked` /
//! :293 `checkExhaustiveEnum`. Only cases whose selector is at most 16 bits wide and whose
//! items are all constants are analysed. `unique`/`unique0` cases over an enum check the enum's
//! values instead of all bit patterns; `unique0` never warns; `priority` and `full_case` get a
//! default added by V3Assert.cpp:1061 and so never warn. 4-state items that can never match
//! under two-state simulation (`neverItem`) are ignored.
//!
//! Departure: the common width of selector and items is the larger of the selector width and
//! each item's self-determined width (an unsized literal contributes only the bits its value
//! needs), approximating V3Width's `handleCase` unification.

use carc_util::Code;
use sv_lang::kinds::StatementKind;
use sv_lang::{Bit, CaseStatementCondition, SemNode, Statement, UniquePriorityCheck};

use crate::ctx::{Ctx, PH_CASE, line_col};
use crate::sem::walk;

const MAX_WIDTH: u32 = 16;

/// Parse a slang enum value such as `2'b10`, `8'hff` or `5'sd3` into an integer.
fn parse_enum_value(s: &str) -> Option<u64> {
    let (_, rest) = s.split_once('\'')?;
    let rest = rest.trim_start_matches(['s', 'S']);
    let mut it = rest.chars();
    let radix = match it.next()?.to_ascii_lowercase() {
        'b' => 2,
        'o' => 8,
        'd' => 10,
        'h' => 16,
        _ => return None,
    };
    u64::from_str_radix(&it.as_str().replace('_', ""), radix).ok()
}

pub fn run(cx: &mut Ctx<'_>) {
    let blocks = cx.blocks().to_vec();
    for b in blocks {
        let Some(body) = b.sym.body() else { continue };
        let Some(src) = cx.source(&b.file) else {
            continue;
        };
        let mut cases: Vec<Statement<'_>> = Vec::new();
        walk(body.as_sem_node(), &mut |n: SemNode<'_>| {
            if let Some(s) = n.as_statement()
                && s.kind() == StatementKind::Case
            {
                cases.push(s);
            }
            true
        });
        for c in cases {
            check_case(cx, &b, &src, c);
        }
    }
}

fn check_case(cx: &mut Ctx<'_>, b: &crate::ctx::ProcBlock<'_>, src: &str, c: Statement<'_>) {
    let check = c.check().unwrap_or(UniquePriorityCheck::None);
    if c.default_case().is_some() || check == UniquePriorityCheck::Priority {
        return;
    }
    let Some(sel) = c.expr() else { return };
    let Some(sel_ty) = sel.expr_type() else {
        return;
    };
    if !sel_ty.is_integral() || sel_ty.is_floating() {
        return;
    }
    let start = c.source_range().start.offset as usize;
    // The statement may start at a `unique`/`priority` prefix; the node is the case keyword.
    let kw_off = {
        let mut p = start;
        let bytes = src.as_bytes();
        loop {
            let w: String = src[p..]
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric())
                .collect();
            if w.starts_with("case") || w.is_empty() {
                break p;
            }
            p += w.len();
            while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
        }
    };
    let kw_len = src[kw_off..]
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric())
        .count();
    // `full_case` metacomments land between the selector and the first item.
    let first_item = c
        .case_items()
        .first()
        .map_or(c.source_range().end.offset as usize, |i| {
            i.stmt().source_range().start.offset as usize
        });
    if src[kw_off..first_item.max(kw_off)].contains("full_case") {
        return;
    }
    let Some(cover) = cover(c, sel_ty.bit_width() as u32) else {
        return;
    };
    let (width, kept) = (cover.width, cover.kept);
    let n = 1u32 << width;
    let covered = |i: u32| kept.iter().any(|(m, b)| (i & m) == *b);
    let (line, col) = line_col(src, kw_off);
    let inst = b.scope_note.as_deref();
    let enum_ty = (check == UniquePriorityCheck::Unique || check == UniquePriorityCheck::Unique0)
        .then(|| sel_ty.canonical())
        .filter(|t| t.is_enum());
    if let Some(t) = enum_ty {
        let mut missing: Vec<String> = Vec::new();
        for m in t.enum_members() {
            let Some(v) = m.enum_member_value().and_then(|s| parse_enum_value(&s)) else {
                continue;
            };
            let hit = (0..n).all(|i| {
                // An enum value is a full-width pattern: only i == v is that value.
                i != v as u32 || covered(i)
            });
            if !hit {
                missing.push(format!("'{}'", m.name()));
            }
        }
        if !missing.is_empty() && check != UniquePriorityCheck::Unique0 {
            cx.phase = PH_CASE;
            cx.group = b.index;
            cx.warn(
                Code::CASEINCOMPLETE,
                &b.file,
                line,
                col,
                kw_len,
                inst,
                &format!("Enum item(s) not covered by case: {}", missing.join(", ")),
                &[],
            );
        }
        return;
    }
    if check == UniquePriorityCheck::Unique0 {
        return;
    }
    if let Some(i) = (0..n).find(|&i| !covered(i)) {
        cx.phase = PH_CASE;
        cx.group = b.index;
        cx.warn(
            Code::CASEINCOMPLETE,
            &b.file,
            line,
            col,
            kw_len,
            inst,
            &format!("Case values incompletely covered (example pattern 0x{i:x})"),
            &[],
        );
    }
}

/// What the items of a constant-item `case` cover, over the common width (V3Case.cpp
/// `analyzeCaseDetails`). `None` when the details are not valid there: an item is not constant
/// or the width exceeds 16 bits.
pub(crate) struct Cover {
    pub width: u32,
    /// `(mask, bits)` of every item that can match.
    pub kept: Vec<(u32, u32)>,
}

impl Cover {
    pub fn covered(&self, i: u32) -> bool {
        self.kept.iter().any(|(m, b)| (i & m) == *b)
    }
    pub fn exhaustive(&self) -> bool {
        (0..1u32 << self.width).all(|i| self.covered(i))
    }
}

pub(crate) fn cover(c: Statement<'_>, sel_width: u32) -> Option<Cover> {
    let kind = c.case_condition().unwrap_or(CaseStatementCondition::Normal);
    // Patterns as (mask, bits) over the common width.
    let mut width = sel_width;
    let mut pats: Vec<(Vec<bool>, Vec<bool>)> = Vec::new(); // (care, one) per bit
    for item in c.case_items() {
        for e in item.expressions() {
            let Some(cv) = e.constant_value() else {
                return None;
            };
            let Some(v) = cv.as_integer() else {
                return None;
            };
            let bits = v.bits();
            let iw = if e.is_declared_unsized().unwrap_or(false) {
                let used = bits
                    .iter()
                    .rposition(|b| *b != Bit::Zero)
                    .map_or(0, |p| p + 1);
                used as u32
            } else {
                bits.len() as u32
            };
            width = width.max(iw);
            pats.push((
                bits.iter().map(|b| !b.is_unknown()).collect(),
                bits.iter().map(|b| *b == Bit::One).collect(),
            ));
        }
    }
    if width > MAX_WIDTH {
        return None;
    }
    // Drop items that can never match under two-state simulation (V3Case.cpp:neverItem).
    let mut kept: Vec<(u32, u32)> = Vec::new();
    {
        let mut idx = 0;
        for item in c.case_items() {
            for e in item.expressions() {
                let (care, one) = &pats[idx];
                idx += 1;
                let unknown = care.iter().any(|c| !c);
                let any_x = e
                    .constant_value()
                    .and_then(|v| v.as_integer().map(|i| i.bits().contains(&Bit::X)))
                    .unwrap_or(false);
                let never = match kind {
                    CaseStatementCondition::Normal => unknown,
                    CaseStatementCondition::WildcardJustZ => any_x,
                    _ => false,
                };
                if never {
                    continue;
                }
                let mut mask = 0u32;
                let mut bits = 0u32;
                for i in 0..width as usize {
                    // Bits above the item's own width are zero-extended and must match 0.
                    let (cr, on) = (care.get(i).copied().unwrap_or(true), one.get(i).copied());
                    if cr {
                        mask |= 1 << i;
                        if on == Some(true) {
                            bits |= 1 << i;
                        }
                    }
                }
                kept.push((mask, bits));
            }
        }
    }
    Some(Cover { width, kept })
}
