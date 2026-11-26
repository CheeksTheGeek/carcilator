// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Names of the reserved DPI imports of foreign modules (`docs/design/foreign.md`): `carc-front` generates them, the native generator
//! recognises them.

/// Lower-case hex of `s`: an identifier-safe spelling of a Rust path.
pub fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

/// Prefix of the creating call's DPI name.
pub const NEW_PREFIX: &str = "__carc_foreign_new__";
/// Prefix of the evaluating call's DPI name; `c` (clocked) or `m` (combinational) and the hex path follow.
pub const EVAL_PREFIX: &str = "__carc_foreign_eval__";

/// What a DPI name with one of the reserved prefixes names: `None` for an ordinary import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reserved {
    /// The creating call of the type at this path.
    New(String),
    /// The evaluating call; `true`: a clocked model.
    Eval(String, bool),
}

/// The reserved call a DPI name spells (the Rust path in [`hex`]).
pub fn reserved(c_name: &str) -> Option<Reserved> {
    let unhex = |h: &str| -> Option<String> {
        if !h.len().is_multiple_of(2) {
            return None;
        }
        let bytes: Option<Vec<u8>> = (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok())
            .collect();
        String::from_utf8(bytes?).ok()
    };
    if let Some(h) = c_name.strip_prefix(NEW_PREFIX) {
        return Some(Reserved::New(unhex(h)?));
    }
    let r = c_name.strip_prefix(EVAL_PREFIX)?;
    let (clocked, h) = match r.as_bytes().first()? {
        b'c' => (true, &r[1..]),
        b'm' => (false, &r[1..]),
        _ => return None,
    };
    Some(Reserved::Eval(unhex(h)?, clocked))
}
