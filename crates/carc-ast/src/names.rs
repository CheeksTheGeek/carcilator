// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Static name helpers of `AstNode` (V3Ast.cpp:155-296): `encodeName`, `dedotName`,
//! `nameNoArray`, `prettyName`, `prettyNameQ`. Names are never hashed (`VName`
//! maxLength is 0 unless `--hierarchical`-style options enable it; not modelled).

use crate::{Ast, NodeId};

/// `AstNode::encodeName` (V3Ast.cpp:155).
pub fn encode_name(namein: &str) -> String {
    let b = namein.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut pos = 0;
    while pos < b.len() {
        let c = b[pos];
        let ok = if pos == 0 {
            c.is_ascii_alphabetic()
        } else {
            c.is_ascii_alphanumeric()
        };
        if ok {
            out.push(c as char);
        } else if c == b'_' {
            out.push('_');
            if pos + 1 == b.len() {
                break;
            }
            if b[pos + 1] == b'_' {
                pos += 1;
                out.push_str("__05F");
            }
        } else {
            out.push_str(&format!("__0{c:02x}"));
        }
        pos += 1;
    }
    out
}

/// `AstNode::encodeNumber` (V3Ast.cpp:188).
pub fn encode_number(num: i64) -> String {
    if num < 0 {
        format!("__02D{}", -num)
    } else {
        num.to_string()
    }
}

/// `AstNode::dedotName` (V3Ast.cpp:203).
pub fn dedot_name(namein: &str) -> String {
    let mut pretty = namein.replace("__DOT__", ".");
    if let Some(rest) = pretty.strip_prefix("TOP.") {
        pretty = rest.to_string();
    }
    pretty
}

/// `AstNode::nameNoArray` (V3Ast.cpp:211).
pub fn name_no_array(namein: &str) -> String {
    match namein.find("__BRA__") {
        Some(p) => namein[..p].to_string(),
        None => namein.to_string(),
    }
}

/// `AstNode::prettyName(const string&)` (V3Ast.cpp:227).
pub fn pretty_name(namein: &str) -> String {
    let b = namein.as_bytes();
    let mut pretty: Vec<u8> = Vec::with_capacity(b.len());
    let mut pos = 0;
    let starts = |p: usize, s: &str| b[p..].starts_with(s.as_bytes());
    while pos < b.len() {
        if b[pos] == b'-' && b.get(pos + 1) == Some(&b'>') {
            pretty.push(b'.');
            pos += 2;
            continue;
        }
        if b[pos] == b'_' && b.get(pos + 1) == Some(&b'_') {
            if starts(pos, "__BRA__") {
                pretty.push(b'[');
                pos += 7;
                continue;
            }
            if starts(pos, "__KET__") {
                pretty.push(b']');
                pos += 7;
                continue;
            }
            if starts(pos, "__DOT__") {
                pretty.push(b'.');
                pos += 7;
                continue;
            }
            if starts(pos, "__LIB__") {
                pretty.clear(); // Trim library name before module name
                pos += 7;
                continue;
            }
            if starts(pos, "__PVT__") {
                pos += 7;
                continue;
            }
            if starts(pos, "__Viftop") {
                pos += 8;
                continue;
            }
            if starts(pos, "__Vpkg") {
                pos += 6;
                continue;
            }
            if b.get(pos + 2) == Some(&b'0')
                && b.get(pos + 3).is_some_and(|c| c.is_ascii_hexdigit())
                && b.get(pos + 4).is_some_and(|c| c.is_ascii_hexdigit())
            {
                let hex = |c: u8| (c as char).to_digit(16).unwrap() as u8;
                pretty.push(16 * hex(b[pos + 3]) + hex(b[pos + 4]));
                pos += 5;
                continue;
            }
        }
        pretty.push(b[pos]);
        pos += 1;
    }
    let mut s = String::from_utf8_lossy(&pretty).into_owned();
    if let Some(r) = s.strip_prefix("TOP.") {
        s = r.to_string();
    } else if let Some(r) = s.strip_prefix("TOP->") {
        s = r.to_string();
    }
    s
}

impl Ast {
    /// `AstNode::prettyNameQ()` (V3Ast.h:688), without the per-class
    /// `prettyNameMsg` overrides.
    pub fn pretty_name_q(&self, id: NodeId) -> String {
        format!("'{}'", pretty_name(self.name(id)))
    }
}
