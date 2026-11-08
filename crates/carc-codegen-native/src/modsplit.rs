// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Spread the functions of a generated crate over inline modules.
//!
//! rustc builds one codegen unit (CGU) per Rust module and only then merges CGUs down to
//! `-C codegen-units`; it never splits a module. A generated `main.rs` that keeps every function
//! in the crate root is therefore compiled by ONE LLVM thread whatever `codegen-units` says
//! (observed: `t_clang_constructor_limit` sat 38 minutes in a single `opt cgu.00` thread with 15
//! cores idle). Moving plain top-level `fn` items into `mod m<k> { use super::*; ... }` blocks
//! gives the partitioner units it can distribute and LLVM runs them in parallel.
//!
//! Only top-level functions move. Everything else (structs, impls, statics, macros, `main`,
//! `make`, exported/`no_mangle` functions) stays in the root, so layouts, field privacy and
//! symbol names are unchanged; the moved functions become `pub(crate)` and the root re-imports
//! them with `use m<k>::*;`.
//!
//! The pass is a small lexer (comments, strings, raw strings, char literals vs lifetimes,
//! bracket depth) that cuts the source into top-level items; it does not parse Rust.

/// Functions that must stay in the crate root.
const KEEP: [&str; 6] = ["main", "real_main", "sim_main", "make", "testbench", "drop"];

/// Split `src` into top-level items: each ends at a `;` or at a `}` that returns every bracket
/// depth to zero. (`static X: T = T { .. };` becomes `static X: T = T { .. }` and a lone `;`,
/// which is harmless: only function items are ever moved.)
pub(crate) fn items(src: &str) -> Vec<&str> {
    let b = src.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0i32;
    let mut i = 0;
    while i < n {
        let c = b[i];
        match c {
            b'/' if i + 1 < n && b[i + 1] == b'/' => {
                while i < n && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if i + 1 < n && b[i + 1] == b'*' => {
                let mut d = 1;
                i += 2;
                while i < n && d > 0 {
                    if b[i] == b'/' && i + 1 < n && b[i + 1] == b'*' {
                        d += 1;
                        i += 2;
                    } else if b[i] == b'*' && i + 1 < n && b[i + 1] == b'/' {
                        d -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                continue;
            }
            b'"' => {
                i = skip_string(b, i);
                continue;
            }
            b'r' if is_raw_start(b, i) => {
                i = skip_raw(b, i);
                continue;
            }
            b'\'' => {
                i = skip_char_or_lifetime(src, i);
                continue;
            }
            b'{' | b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(&src[start..=i]);
                    start = i + 1;
                }
            }
            b';' if depth == 0 => {
                out.push(&src[start..=i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < n {
        out.push(&src[start..]);
    }
    out
}

fn skip_string(b: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

/// `r"`, `r#"`, `br"` ...: an `r` that is not the tail of an identifier.
fn is_raw_start(b: &[u8], i: usize) -> bool {
    let id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    if i > 0 && id(b[i - 1]) && !(b[i - 1] == b'b' && (i < 2 || !id(b[i - 2]))) {
        return false;
    }
    let mut j = i + 1;
    while j < b.len() && b[j] == b'#' {
        j += 1;
    }
    j < b.len() && b[j] == b'"'
}

fn skip_raw(b: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    let mut hashes = 0;
    while b[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    j += 1; // the opening quote
    while j < b.len() {
        if b[j] == b'"'
            && b[j + 1..].iter().take(hashes).all(|&c| c == b'#')
            && b.len() - j > hashes
        {
            return j + 1 + hashes;
        }
        j += 1;
    }
    j
}

/// At a `'`: a char literal (`'x'`, `'\n'`, `'é'`) is skipped whole, a lifetime only its tick.
fn skip_char_or_lifetime(src: &str, i: usize) -> usize {
    let b = src.as_bytes();
    if i + 1 >= b.len() {
        return i + 1;
    }
    if b[i + 1] == b'\\' {
        let mut j = i + 2;
        while j < b.len() && b[j] != b'\'' {
            j += 1;
        }
        return j + 1;
    }
    let mut it = src[i + 1..].char_indices();
    if let Some((_, ch)) = it.next() {
        let after = i + 1 + ch.len_utf8();
        if b.get(after) == Some(&b'\'') {
            return after + 1;
        }
    }
    i + 1
}

/// Skip leading whitespace, comments and attributes; returns the rest and whether an attribute
/// forbids moving the item.
pub(crate) fn strip_prefix_attrs(mut t: &str) -> (&str, bool) {
    let mut pinned = false;
    loop {
        t = t.trim_start();
        if let Some(r) = t.strip_prefix("//") {
            t = r.split_once('\n').map_or("", |x| x.1);
        } else if t.starts_with("#![") {
            // an inner attribute: the chunk is not a bare function
            return (t, true);
        } else if t.starts_with("#[") {
            let mut d = 0;
            let mut end = t.len();
            for (k, c) in t.char_indices() {
                match c {
                    '[' => d += 1,
                    ']' => {
                        d -= 1;
                        if d == 0 {
                            end = k + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let attr = &t[..end];
            if attr.contains("no_mangle")
                || attr.contains("export_name")
                || attr.contains("link_name")
            {
                pinned = true;
            }
            t = &t[end..];
        } else {
            return (t, pinned);
        }
    }
}

/// The name of a movable plain function item, with the byte offset of its `fn` keyword.
fn movable_fn(chunk: &str) -> Option<(&str, usize)> {
    let (rest, pinned) = strip_prefix_attrs(chunk);
    if pinned {
        return None;
    }
    let off = chunk.len() - rest.len();
    let (kw_len, fn_at) = if rest.starts_with("fn ") {
        (3, 0)
    } else if rest.starts_with("unsafe fn ") {
        (10, 0)
    } else {
        return None;
    };
    let name = rest[kw_len..]
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()?;
    if name.is_empty() || KEEP.contains(&name) || !rest.contains('{') {
        return None;
    }
    Some((name, off + fn_at))
}

/// A comment `// carc-lines: <n>` in a function makes the module split count it as `n` lines (a
/// function that replaces `n` lines of statements by a table, `design::init_chunks`).
pub(crate) const WEIGHT_MARK: &str = "carc-lines: ";

/// The lines of a function item for the module split: its newlines, or the weight it declares.
pub(crate) fn split_lines(item: &str) -> usize {
    item.find(WEIGHT_MARK)
        .and_then(|at| {
            let r = &item[at + WEIGHT_MARK.len()..];
            r[..r.find('\n').unwrap_or(r.len())].trim().parse().ok()
        })
        .unwrap_or_else(|| item.bytes().filter(|&b| b == b'\n').count() + 1)
}

/// Move the top-level functions of `src` into `mod m<k>` blocks of about `per` lines each. A
/// source with fewer than two modules' worth of function lines is returned unchanged.
pub(crate) fn split_modules(src: String) -> String {
    let per = std::env::var("CARC_MODSPLIT_LINES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    split_at(src, per)
}

fn split_at(src: String, per: usize) -> String {
    if per == 0 {
        return src;
    }
    let its = items(&src);
    let movable: Vec<Option<usize>> = its
        .iter()
        .map(|c| movable_fn(c).map(|(_, at)| at))
        .collect();
    let total: usize = its
        .iter()
        .zip(&movable)
        .filter(|(_, m)| m.is_some())
        .map(|(c, _)| split_lines(c))
        .sum();
    if total < 2 * per {
        return src;
    }
    let mut root = String::with_capacity(src.len() / 8);
    let mut mods: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_lines = 0;
    for (c, m) in its.iter().zip(&movable) {
        match m {
            None => root.push_str(c),
            Some(at) => {
                let lines = split_lines(c);
                if cur_lines > 0 && cur_lines + lines > per {
                    mods.push(std::mem::take(&mut cur));
                    cur_lines = 0;
                }
                cur.push_str(&c[..*at]);
                cur.push_str("pub(crate) ");
                cur.push_str(&c[*at..]);
                cur_lines += lines;
            }
        }
    }
    if !cur.is_empty() {
        mods.push(cur);
    }
    // The root keeps its items in order; the modules and their imports follow, so any
    // `macro_rules!` of the root is textually in scope inside them.
    for k in 0..mods.len() {
        root.push_str(&format!("\nuse m{k}::*;"));
    }
    for (k, body) in mods.iter().enumerate() {
        root.push_str(&format!(
            "\n#[allow(unused_imports)]\nmod m{k} {{\nuse super::*;\n{body}\n}}\n"
        ));
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_respect_strings_chars_and_brackets() {
        let src = "use a::b;\nfn f(x: [u8; 2]) -> u8 { let s = \"}\"; let c = '}'; let l: &'static str = r#\"{\"#; x[0] }\nstruct S { a: u8 }\nstatic X: S = S { a: 1 };\n";
        let its = items(src);
        assert_eq!(its[0], "use a::b;");
        assert!(
            its[1].trim_start().starts_with("fn f") && its[1].ends_with("x[0] }"),
            "{its:?}"
        );
        assert!(its[2].trim_start().starts_with("struct S"));
        assert!(its[3].trim_start().starts_with("static X") && its[3].ends_with("}"));
        assert_eq!(its[4], ";");
    }

    #[test]
    fn a_table_function_counts_the_lines_it_replaced() {
        // a table function of 4 lines that stands for 20 statements: with the weight it fills a
        // module of its own, without it it shares one with the function before it
        let f = |i: usize| {
            format!(
                "#[inline(never)]\nfn f{i}(w: &mut W) {{\n  w.a = 1;\n  w.a = 2;\n  w.a = 3;\n}}\n"
            )
        };
        let tab = |mark: bool| {
            format!(
                "#[inline(never)]\nunsafe fn t(p: *mut W) {{\n{}  init(p, \"00\");\n}}\n",
                if mark {
                    format!("  // {}20\n", WEIGHT_MARK)
                } else {
                    String::new()
                }
            )
        };
        let mk = |mark: bool| {
            format!(
                "struct W {{ a: u8 }}\n{}{}{}{}{}",
                f(0),
                tab(mark),
                f(1),
                f(2),
                f(3)
            )
        };
        assert_eq!(split_lines(&tab(true)), 20);
        assert_eq!(split_lines(&f(0)), 7);
        let with = split_at(mk(true), 12);
        let without = split_at(mk(false), 12);
        assert!(with.contains("mod m4 {"), "{with}");
        assert!(
            without.contains("mod m3 {") && !without.contains("mod m4 {"),
            "{without}"
        );
    }

    #[test]
    fn moves_plain_functions_only() {
        let mut src = String::from("use a::b;\nstruct W { a: u8 }\nimpl W { fn m(&self) {} }\n");
        for i in 0..6 {
            src.push_str(&format!(
                "#[inline(never)]\nfn f{i}(w: &mut W) {{\n  w.a = {i};\n}}\n"
            ));
        }
        src.push_str(
            "#[no_mangle]\npub extern \"C\" fn ex() {}\nfn main() { f0(&mut W { a: 0 }); }\n",
        );
        let out = split_at(src, 8);
        assert!(
            out.contains("mod m0 {") && out.contains("mod m1 {"),
            "{out}"
        );
        assert!(out.contains("pub(crate) fn f0") && out.contains("pub(crate) fn f5"));
        assert!(out.contains("\nfn main()"));
        assert!(out.contains("#[no_mangle]\npub extern \"C\" fn ex()"));
        assert!(out.contains("impl W { fn m(&self) {} }"));
        assert!(out.contains("use m0::*;"));
        // small input: unchanged
        let s = "fn a() {}\nfn b() {}\n".to_string();
        assert_eq!(split_at(s.clone(), 100), s);
    }
}
