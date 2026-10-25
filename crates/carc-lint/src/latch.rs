// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! LATCH / NOLATCH, re-expressed from slang's inferred-latch analysis.
//!
//! Verilator: V3Active.cpp `ActiveLatchCheckVisitor` (v3_active.rs:352 in the frozen port):
//! `Latch inferred for signal 'x' (not all control paths of combinational always assign a
//! value)` at the `always` node, plus `Suggest use of always_latch for intentional latches`;
//! `No latches detected in always_latch block` at the always_latch node. slang decides whether
//! a variable is a latch; Verilator's message text and location (the block keyword, not the
//! assignment) are re-applied here.

use carc_util::Code;
use sv_lang::kinds::diag;
use sv_lang::{Diagnostic, ProceduralBlockKind};

use crate::ctx::{Ctx, PH_ACTIVE};

/// First `'quoted'` word of a slang message.
fn quoted(msg: &str) -> Option<&str> {
    let a = msg.find('\'')? + 1;
    let b = msg[a..].find('\'')? + a;
    Some(&msg[a..b])
}

pub fn run(cx: &mut Ctx<'_>, items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut rest = Vec::with_capacity(items.len());
    for d in items {
        let is_latch = d.code == diag::InferredLatch;
        let is_comb = d.code == diag::InferredComb;
        if !(is_latch || is_comb) {
            rest.push(d);
            continue;
        }
        let blk = cx
            .blocks()
            .iter()
            .find(|b| b.file == d.file && (b.body_lo..=b.body_hi).contains(&d.byte_offset))
            .cloned();
        let Some(b) = blk else {
            rest.push(d);
            continue;
        };
        let Some(name) = quoted(&d.message).map(str::to_string) else {
            rest.push(d);
            continue;
        };
        if is_latch {
            let msg = format!(
                "Latch inferred for signal '{name}' (not all control paths of combinational \
                 always assign a value)"
            );
            let inst = (!b.inst_is_top).then_some(b.inst.as_str());
            cx.phase = PH_ACTIVE;
            cx.group = b.index;
            cx.warn(
                Code::LATCH,
                &b.file,
                b.kw_line,
                b.kw_col,
                6,
                inst,
                &msg,
                &["... Suggest use of always_latch for intentional latches"],
            );
        } else if b.kind == ProceduralBlockKind::AlwaysLatch {
            cx.phase = PH_ACTIVE;
            cx.group = b.index;
            cx.warn(
                Code::NOLATCH,
                &b.file,
                b.kw_line,
                b.kw_col,
                6,
                (!b.inst_is_top).then_some(b.inst.as_str()),
                "No latches detected in always_latch block",
                &[],
            );
        }
    }
    rest
}
