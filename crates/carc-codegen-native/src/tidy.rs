// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Drop the parentheses that wrap a whole assigned value (`let v: u8 = (a & b);`, `s.v = (x);`).
//!
//! The generator parenthesises every sub-expression, so most assignments come out as `= (..);`.
//! rustc's `unused_parens` early lint flags each of them, and building the suggestion
//! (`SourceMap::span_to_prev_source`) costs time proportional to the position in the file: with
//! 56 000 hits in a 13 MB crate (VeeR-EL2) and 112 000 in a 27 MB one (VeeR-EH2) the front end
//! spent minutes in `early_lint_checks` before any lint level was consulted, even under
//! `#![allow(unused)]`. A line-level pass over the finished text removes the cause.
//!
//! Only single-line statements `<place> = (<expr>);` are rewritten, and only when the first
//! parenthesis closes at the very end of the value, the value has no top-level comma (a tuple)
//! and the line has no string or character literal.

/// The statement `line` without the parentheses around its assigned value, if it has such.
fn strip_line(line: &str) -> Option<String> {
    let t = line.trim_end();
    let body = t.strip_suffix(");")?;
    let at = body.find(" = (")?;
    let (lhs, rest) = (&body[..at], &body[at + 4..]);
    if lhs.contains(['(', '{', '"', '\'', '=']) || rest.contains(['"', '\'']) {
        return None;
    }
    // `rest` is the value without its outer parentheses: they belong together only when the
    // depth never drops below zero inside and there is no top-level comma.
    let mut depth = 0i32;
    for c in rest.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if depth == 0 => return None,
            _ => {}
        }
    }
    if depth != 0 || rest.trim().is_empty() {
        return None;
    }
    let mut out = String::with_capacity(line.len());
    out.push_str(lhs);
    out.push_str(" = ");
    out.push_str(rest);
    out.push(';');
    Some(out)
}

/// `src` with the assigned-value parentheses of every single-line statement removed.
pub(crate) fn strip_assign_parens(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for l in src.split_inclusive('\n') {
        let (body, nl) = match l.strip_suffix('\n') {
            Some(b) => (b, "\n"),
            None => (l, ""),
        };
        let mut cur = std::borrow::Cow::Borrowed(body);
        while let Some(n) = strip_line(&cur) {
            cur = std::borrow::Cow::Owned(n);
        }
        out.push_str(&cur);
        out.push_str(nl);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_whole_value_parentheses() {
        assert_eq!(
            strip_assign_parens("let v3: u8 = ((v1 == v2) as u8);\n"),
            "let v3: u8 = (v1 == v2) as u8;\n"
        );
        assert_eq!(strip_assign_parens("s.v1 = (x & y);\n"), "s.v1 = x & y;\n");
        assert_eq!(strip_assign_parens("v1 = ((v0));\n"), "v1 = v0;\n");
        assert_eq!(
            strip_assign_parens("let v3: u32 = (if v0 != 0 { 1 } else { 2 });"),
            "let v3: u32 = if v0 != 0 { 1 } else { 2 };"
        );
    }

    #[test]
    fn keeps_parentheses_that_matter() {
        // a tuple, a value that only starts with a parenthesis, a call, a literal, an `if`
        for s in [
            "let t = (a, b);\n",
            "let v: u8 = (a) + (b);\n",
            "let v: u8 = f(a);\n",
            "let v: u8 = (a + b) as u8;\n",
            "let s = (\"a)\");\n",
            "if (a) { x = 1; }\n",
            "x += (y);\n",
            "if a == (b) { }\n",
            "let v = ();\n",
            "foo(a = (b));\n",
        ] {
            assert_eq!(strip_assign_parens(s), s, "{s:?}");
        }
    }
}
