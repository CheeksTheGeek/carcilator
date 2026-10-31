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

use crate::ctx::{Ctx, PH_CASE, Seg};
use crate::sem::walk;

const MAX_WIDTH: u32 = 16;

/// Parse a slang enum value such as `2'b10`, `8'hff`, `5'sd3` or the wildcard `2'b0x` into the
/// `(mask, bits)` pair of V3Case.cpp `matchPattern`: mask bit set where the value is 0/1.
fn parse_enum_value(s: &str) -> Option<(u64, u64)> {
    let (size, rest) = s.split_once('\'')?;
    let size: u32 = size.parse().unwrap_or(64);
    let rest = rest.trim_start_matches(['s', 'S']);
    let mut it = rest.chars();
    let radix = match it.next()?.to_ascii_lowercase() {
        'b' => 1,
        'o' => 3,
        'h' => 4,
        'd' => {
            let v = it.as_str().replace('_', "").parse::<u64>().ok()?;
            return Some((u64::MAX, v));
        }
        _ => return None,
    };
    let (mut mask, mut bits) = (0u64, 0u64);
    let mut used = 0u32;
    for ch in it.filter(|c| *c != '_') {
        used += radix;
        mask <<= radix;
        bits <<= radix;
        match ch.to_ascii_lowercase() {
            'x' | 'z' | '?' => {}
            d => {
                mask |= (1 << radix) - 1;
                bits |= u64::from(d.to_digit(16)?);
            }
        }
    }
    // slang prints the shortest digit string; the leading digits it drops are zeros.
    if used < size.min(64) {
        mask |= (u64::MAX >> (64 - size.min(64))) & !(u64::MAX >> (64 - used.min(64)));
    }
    Some((mask, bits))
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
    // Overlap depends on the item values, which parameters can change per instance
    // (t_param_scope_bad), so every instance body is walked, not one per source position.
    for root in crate::exprs::roots(cx) {
        let mut cases: Vec<Statement<'_>> = Vec::new();
        walk(root.node, &mut |n: SemNode<'_>| {
            if let Some(s) = n.as_statement()
                && s.kind() == StatementKind::Case
            {
                cases.push(s);
            }
            true
        });
        for c in cases {
            check_overlap(cx, root.note.as_deref(), c);
        }
    }
}

/// CASEOVERLAP (V3Case.cpp:338-444 `analyzeCaseDetails`). Items are visited in order; each
/// value an item matches is claimed by the first item that covers it. A later item that hits
/// a value claimed by a *different* item is an overlap (a repeat inside one item is legal). A
/// `priority` case only complains when the item adds no new value. Only the first overlap of a
/// case is reported. Skipped, as in Verilator, when the details are not computed (selector
/// wider than 16 bits, non-constant item).
fn check_overlap(cx: &mut Ctx<'_>, inst_note: Option<&str>, c: Statement<'_>) {
    let Some(sel_ty) = c.expr().and_then(|e| e.expr_type()) else {
        return;
    };
    if !sel_ty.is_integral() || sel_ty.is_floating() {
        return;
    }
    let Some(cover) = cover(c, sel_ty.bit_width() as u32) else {
        return;
    };
    let priority = c.check() == Some(UniquePriorityCheck::Priority);
    let n = 1usize << cover.width;
    // First claimant of each value: index into `cover.items`.
    let mut owner: Vec<Option<usize>> = vec![None; n];
    for (k, it) in cover.items.iter().enumerate() {
        let mut found_new = false;
        let mut first_overlap: Option<(usize, usize)> = None; // (claimant, value)
        for (i, slot) in owner.iter_mut().enumerate() {
            if (i as u32 & it.mask) != it.bits {
                continue;
            }
            match *slot {
                None => {
                    *slot = Some(k);
                    found_new = true;
                }
                Some(o) if cover.items[o].item == it.item => {}
                Some(o) => {
                    if first_overlap.is_none() {
                        first_overlap = Some((o, i));
                    }
                }
            }
        }
        let Some((o, value)) = first_overlap else {
            continue;
        };
        let range = it.expr.source_range();
        let prev = cover.items[o].expr.source_range();
        let (Some(here), Some(there)) = (
            cx.loc_of(range.start, range.end),
            cx.loc_of(prev.start, prev.end),
        ) else {
            continue;
        };
        let (msg, label) = if priority {
            if found_new {
                continue;
            }
            (
                "Case item ignored: every matching value is covered by an earlier condition"
                    .to_string(),
                "... Location of previous condition",
            )
        } else {
            let example = if it.any_xz {
                format!(" (example pattern 0x{value:x})")
            } else {
                String::new()
            };
            (
                format!("Case conditions overlap{example}"),
                "... Location of overlapping condition",
            )
        };
        cx.phase = PH_CASE;
        cx.group = 0;
        let inst = inst_note;
        cx.warn_segs(
            Code::CASEOVERLAP,
            &here.file.clone(),
            here.line,
            here.col,
            here.len,
            inst,
            &msg,
            vec![
                Seg::Context(here.clone()),
                Seg::Other(there.clone(), label.into()),
                Seg::Context(there),
            ],
        );
        return;
    }
}

/// The type of `e` before slang's implicit conversions.
fn declared_type<'d>(mut e: sv_lang::Expression<'d>) -> Option<sv_lang::Type<'d>> {
    while e.kind() == sv_lang::kinds::ExpressionKind::Conversion
        && e.conversion_is_implicit() == Some(true)
    {
        e = e.conversion_operand()?;
    }
    e.expr_type()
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
    let (line, col) = cx.line_col_of(&b.file, src, kw_off);
    let inst = b.scope_note.as_deref();
    // slang wraps the selector in an implicit conversion to the common type of selector and
    // items; Verilator keeps the declared type (V3Case.cpp:279 `skipRefToEnump` of `exprp`).
    let enum_ty = (check == UniquePriorityCheck::Unique || check == UniquePriorityCheck::Unique0)
        .then(|| declared_type(sel).unwrap_or(sel_ty).canonical())
        .filter(|t| t.is_enum());
    if let Some(t) = enum_ty {
        let mut missing: Vec<String> = Vec::new();
        for m in t.enum_members() {
            let Some((mask, bits)) = m.enum_member_value().and_then(|s| parse_enum_value(&s))
            else {
                continue;
            };
            // V3Case.cpp:293 checkExhaustiveEnum: every value matching the enum item's pattern
            // must be claimed by some case item.
            let hit = (0..n).all(|i| (u64::from(i) & mask) != bits || covered(i));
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
pub(crate) struct Cover<'d> {
    pub width: u32,
    /// `(mask, bits)` of every item that can match.
    pub kept: Vec<(u32, u32)>,
    /// The same items with their position, in `kept` order.
    pub items: Vec<KeptItem<'d>>,
}

/// One condition of a `case` item that can match (V3Case.cpp `analyzeCaseDetails` iconstp).
pub(crate) struct KeptItem<'d> {
    pub mask: u32,
    pub bits: u32,
    /// Index of the `case` item (comma-separated conditions share one).
    pub item: usize,
    pub expr: sv_lang::Expression<'d>,
    /// `V3Number::isAnyXZ`.
    pub any_xz: bool,
}

impl Cover<'_> {
    pub fn covered(&self, i: u32) -> bool {
        self.kept.iter().any(|(m, b)| (i & m) == *b)
    }
    pub fn exhaustive(&self) -> bool {
        (0..1u32 << self.width).all(|i| self.covered(i))
    }
}

pub(crate) fn cover<'d>(c: Statement<'d>, sel_width: u32) -> Option<Cover<'d>> {
    let kind = c.case_condition().unwrap_or(CaseStatementCondition::Normal);
    // Patterns as (mask, bits) over the common width.
    let mut width = sel_width;
    let mut pats: Vec<(Vec<bool>, Vec<bool>)> = Vec::new(); // (care, one) per bit
    for item in c.case_items() {
        for e in item.expressions() {
            let cv = e.constant_value()?;
            let v = cv.as_integer()?;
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
    let mut items: Vec<KeptItem<'d>> = Vec::new();
    {
        let mut idx = 0;
        for (item_idx, item) in c.case_items().into_iter().enumerate() {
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
                items.push(KeptItem {
                    mask,
                    bits,
                    item: item_idx,
                    expr: e,
                    any_xz: unknown,
                });
            }
        }
    }
    Some(Cover { width, kept, items })
}
