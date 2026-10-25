// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Generic walks over slang's elaborated behavioural tree.

use sv_lang::SemNode;

/// The children of any node kind.
pub fn kids<'d>(n: SemNode<'d>) -> Vec<SemNode<'d>> {
    if let Some(s) = n.as_statement() {
        s.children()
    } else if let Some(e) = n.as_expression() {
        e.children()
    } else if let Some(t) = n.as_timing_control() {
        t.children()
    } else {
        Vec::new()
    }
}

/// Pre-order walk; `f` returns false to skip a node's children.
pub fn walk<'d>(n: SemNode<'d>, f: &mut dyn FnMut(SemNode<'d>) -> bool) {
    if f(n) {
        for k in kids(n) {
            walk(k, f);
        }
    }
}

/// Identifier byte.
pub fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}
