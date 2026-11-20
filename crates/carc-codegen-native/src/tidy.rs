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

/// `src` with every shift by an unsuffixed integer literal (`x << 1`, `x >> 12`) given the amount type `u32` (`x << 1u32`).
///
/// `u8: Shl<?int>` has an impl for every integer type, so rustc cannot choose one and leaves the obligation pending until the
/// function's integer fallback: every later binary operator in the function re-scans the pending set (`check_overloaded_binop` ->
/// `resolve_vars_with_obligations`), so the type check is quadratic in the number of shifts. NVDLA at the LRM default: the 62 000-line
/// `static_eval` (about 14 000 of them) took over 30 minutes to type check, per build step; 3 000 of its trigger lines took 65 s and
/// 12.7 s once their amounts were suffixed (docs/spikes/v10-big.md). String and character literals and comments are left alone, and
/// so is anything that is not `<<` or `>>`, one space, plain decimal digits and then a non-identifier character (`<<=`, `1u8`, `0x1f`).
pub(crate) fn suffix_shift_amounts(src: &str) -> String {
    if std::env::var_os("CARC_NO_SHIFT_SUFFIX").is_some() {
        return src.to_string();
    }
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len() + src.len() / 64);
    let (mut i, mut last) = (0, 0);
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'.';
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'\''
                if i + 2 < b.len()
                    && (b[i + 2] == b'\''
                        || (b[i + 1] == b'\\' && i + 3 < b.len() && b[i + 3] == b'\'')) =>
            {
                // a character literal (`'"'`, `'a'`, `'\n'`); a lifetime has no closing tick two bytes on
                i += if b[i + 1] == b'\\' { 4 } else { 3 };
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            c @ (b'<' | b'>') if b.get(i + 1) == Some(&c) && b.get(i + 2) == Some(&b' ') => {
                let d0 = i + 3;
                let mut d1 = d0;
                while d1 < b.len() && b[d1].is_ascii_digit() {
                    d1 += 1;
                }
                if d1 > d0 && (d1 == b.len() || !ident(b[d1])) {
                    out.push_str(&src[last..d1]);
                    out.push_str("u32");
                    last = d1;
                }
                i = d1.max(i + 2);
            }
            _ => i += 1,
        }
    }
    out.push_str(&src[last..]);
    out
}

/// [`tidy_parens`] and [`suffix_shift_amounts`]: the text pass every generated crate goes through.
pub(crate) fn tidy_text(src: &str) -> String {
    suffix_shift_amounts(&tidy_parens(src))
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

/// The parentheses [`strip_assign_parens`] leaves: whole assigned values that contain braces
/// (`v = (match .. { A => (x), B => 0 });`), a block's tail value (`{ (a << b) }`), a match arm
/// (`=> (x),`) and an `if`/`while` condition. rustc's `unused_parens` early lint builds a suggestion
/// for each with `SourceMap::span_to_prev_source`, which copies the file up to the span, so the
/// cost is the hit count times the file position: 15 000 hits in the 55 MB crate of VeeR-EH2
/// hiperf took about 850 of its 1 000 build seconds. `CARC_NO_PAREN_STRIP=1` keeps only
/// [`strip_assign_parens`].
pub(crate) fn tidy_parens(src: &str) -> String {
    let base = strip_assign_parens(src);
    let base = if std::env::var_os("CARC_KEEP_DEAD_LETS").is_some() {
        base
    } else {
        drop_dead_const_lets(&base)
    };
    let base = if std::env::var_os("CARC_KEEP_UNUSED_PARAMS").is_some() {
        base
    } else {
        underscore_unused_params(&base)
    };
    if std::env::var_os("CARC_NO_PAREN_STRIP").is_some() {
        return base;
    }
    let mut out = String::with_capacity(base.len());
    for l in base.split_inclusive('\n') {
        let (body, nl) = match l.strip_suffix('\n') {
            Some(b) => (b, "\n"),
            None => (l, ""),
        };
        if !body.contains('(') {
            out.push_str(l);
            continue;
        }
        let mut cur = std::borrow::Cow::Borrowed(body);
        for _ in 0..16 {
            match strip_ctx_line(&cur).or_else(|| strip_double_braces(&cur)) {
                Some(n) => cur = std::borrow::Cow::Owned(n),
                None => break,
            }
        }
        out.push_str(&cur);
        out.push_str(nl);
    }
    out
}

/// The name `vN` when `line` is exactly `let vN[: T] = <integer literal>;` (a constant binding the
/// emitter writes for every constant operand, whether or not an expression names it afterwards).
fn const_let_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("let v")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let name = &line[4..5 + digits];
    let mut rest = &rest[digits..];
    if let Some(r) = rest.strip_prefix(": ") {
        let tl = r.bytes().take_while(|b| b.is_ascii_alphanumeric()).count();
        rest = &r[tl..];
    }
    let lit = rest.strip_prefix(" = ")?.strip_suffix(';')?;
    let first = lit.bytes().next()?;
    (first.is_ascii_digit() && lit.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some(name)
}

/// Every `vN` local token of `text` (not a field `.vN`, not part of a longer identifier).
fn local_tokens<'a>(text: &'a str, mut f: impl FnMut(&'a str)) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'v'
            && (i == 0
                || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.'))
        {
            let d = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
            let end = i + 1 + d;
            if d > 0
                && !b
                    .get(end)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            {
                f(&text[i..end]);
                i = end;
                continue;
            }
        }
        i += 1;
    }
}

/// Drop `let vN: T = <literal>;` lines nothing else in the same function names. The emitter binds
/// every constant operand (index, shift amount, mask) to a local although the expression that
/// uses it carries the literal itself: 17 000 of VeeR-EL2's 186 000 `let` lines. A function is the
/// text from one column-0 `fn` line to the next, so a name that appears once in it is the binding
/// alone; a name bound twice (shadowing) appears twice and both stay. `CARC_KEEP_DEAD_LETS=1`
/// keeps them.
pub(crate) fn drop_dead_const_lets(src: &str) -> String {
    if !src.contains("\nlet v") && !src.starts_with("let v") {
        return src.to_string();
    }
    let is_fn = |l: &str| {
        l.starts_with("fn ") || l.starts_with("pub fn ") || l.starts_with("pub(crate) fn ")
    };
    let mut out = String::with_capacity(src.len());
    let mut seg_start = 0usize;
    let mut pos = 0usize;
    let mut segs: Vec<(usize, usize)> = Vec::new();
    for l in src.split_inclusive('\n') {
        if is_fn(l) && pos > seg_start {
            segs.push((seg_start, pos));
            seg_start = pos;
        }
        pos += l.len();
    }
    segs.push((seg_start, src.len()));
    let mut counts: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
    for (a, b) in segs {
        let seg = &src[a..b];
        counts.clear();
        local_tokens(seg, |t| *counts.entry(t).or_insert(0) += 1);
        for l in seg.split_inclusive('\n') {
            let t = l.strip_suffix('\n').unwrap_or(l);
            if let Some(n) = const_let_name(t)
                && counts.get(n) == Some(&1)
            {
                continue;
            }
            out.push_str(l);
        }
    }
    out
}

/// Does the identifier `name` occur in `text` as a whole token (not a field `.name`, not part of a longer identifier)?
/// Counts every occurrence; a name inside a string literal counts too (the safe direction: it only keeps a rename away).
fn ident_count(text: &str, name: &str) -> usize {
    let (b, n) = (text.as_bytes(), name.as_bytes());
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut count = 0;
    let mut from = 0;
    while let Some(off) = text[from..].find(name) {
        let i = from + off;
        let end = i + n.len();
        // `x.name` is a field, `0..name` (a range) is the variable
        let field = i > 0 && b[i - 1] == b'.' && !(i > 1 && b[i - 2] == b'.');
        if (i == 0 || !(word(b[i - 1]) || field)) && !b.get(end).is_some_and(|&c| word(c)) {
            count += 1;
        }
        from = end;
    }
    count
}

/// Rename a function parameter nothing in the function names (`k: &mut Kernel<World>` of the 1 400 slow sequences and
/// clocked arms of VeeR-EH1, which take it for a uniform signature) to `_name`. rustc's liveness pass reports each such
/// parameter as an unused variable, and building that report scans every definition of the crate
/// (`maybe_suggest_unit_pattern_typos`: 5 % of the CPU time of the 25 MB crate of VeeR-EH1, with every `unused` lint allowed).
/// The call sites are positional, so nothing else changes. A function is the text from one column-0 `fn` line to the next.
/// `CARC_KEEP_UNUSED_PARAMS=1` keeps the names.
pub(crate) fn underscore_unused_params(src: &str) -> String {
    let is_fn = |l: &str| {
        l.starts_with("fn ") || l.starts_with("pub fn ") || l.starts_with("pub(crate) fn ")
    };
    let mut out = String::with_capacity(src.len());
    let mut seg_start = 0usize;
    let mut pos = 0usize;
    let mut segs: Vec<(usize, usize)> = Vec::new();
    for l in src.split_inclusive('\n') {
        if is_fn(l) && pos > seg_start {
            segs.push((seg_start, pos));
            seg_start = pos;
        }
        pos += l.len();
    }
    segs.push((seg_start, src.len()));
    for (a, b) in segs {
        let seg = &src[a..b];
        let Some(h) = seg.find("fn ") else {
            out.push_str(seg);
            continue;
        };
        // only the function itself (a segment that starts with other items before its `fn` is left alone)
        let head_line = seg.split('\n').next().unwrap_or("");
        if !is_fn(head_line) || h > 12 {
            out.push_str(seg);
            continue;
        }
        let Some(open) = seg[h..].find('(').map(|o| h + o) else {
            out.push_str(seg);
            continue;
        };
        // the parameter list ends at the first `)` that closes the `(` (types nest `<>` and `()`, never a `)` unmatched)
        let mut depth = 0i32;
        let mut close = None;
        for (j, c) in seg[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + j);
                        break;
                    }
                }
                '\n' | '{' => break,
                _ => {}
            }
        }
        let Some(close) = close else {
            out.push_str(seg);
            continue;
        };
        let params = &seg[open + 1..close];
        let mut renames: Vec<(usize, usize)> = Vec::new(); // byte range of the name inside `seg`
        let off = open + 1;
        let mut d = 0i32;
        let mut start = 0usize;
        let bytes = params.as_bytes();
        for i in 0..=bytes.len() {
            let c = bytes.get(i).copied();
            match c {
                Some(b'<' | b'(' | b'[') => d += 1,
                Some(b'>' | b')' | b']') => d -= 1,
                _ => {}
            }
            if (c == Some(b',') && d == 0) || c.is_none() {
                let p = &params[start..i];
                let t = p.trim_start();
                let lead = p.len() - t.len();
                let t2 = t.strip_prefix("mut ").unwrap_or(t);
                let name_off = off + start + lead + (t.len() - t2.len());
                let n = t2
                    .bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                    .count();
                if n > 0
                    && t2[n..].starts_with(": ")
                    && !t2.starts_with('_')
                    && ident_count(seg, &t2[..n]) == 1
                {
                    renames.push((name_off, n));
                }
                start = i + 1;
            }
        }
        let mut last = 0usize;
        for (o, _n) in renames {
            out.push_str(&seg[last..o]);
            out.push('_');
            last = o;
        }
        out.push_str(&seg[last..]);
    }
    out
}

/// `{ { A } }` -> `{ A }` (rustc's `unused_braces`: "braces around block return value", built the
/// same expensive way as `unused_parens`; the group dispatch emits one per unit). The outer braces
/// go only when the inner block is the outer one's whole content.
fn strip_double_braces(line: &str) -> Option<String> {
    let b = line.as_bytes();
    if line.contains('"') || has_char_literal(b) || !line.contains("{ {") {
        return None;
    }
    let mut edits: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i] == b'{' && b[i + 1] == b' ' && b[i + 2] == b'{' {
            let mut depth = 0usize;
            let mut close = None;
            for (j, &c) in b.iter().enumerate().skip(i + 2) {
                match c {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(j) = close
                && line[j + 1..].starts_with(" }")
            {
                // outer `{` at i, outer `}` at j + 2
                edits.push((i, j + 2));
                i = j + 3;
                continue;
            }
        }
        i += 1;
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    for (o, c) in edits {
        out.push_str(&line[last..o]);
        out.push_str(&line[o + 2..c - 1]);
        last = c + 1;
    }
    out.push_str(&line[last..]);
    Some(out)
}

/// True when `b` holds a char literal (`'x'`, `'\n'`); lifetimes and labels (`'u12:`) do not count.
fn has_char_literal(b: &[u8]) -> bool {
    (0..b.len())
        .any(|i| b[i] == b'\'' && (b.get(i + 1) == Some(&b'\\') || b.get(i + 2) == Some(&b'\'')))
}

/// The index of the `)` matching the `(` at `open`.
fn matching_close(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// No comma outside every bracket pair of `b` (a tuple, an argument list or a match arm list has one).
fn no_top_comma(b: &[u8]) -> bool {
    let mut depth = 0i32;
    for &c in b {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => return false,
            _ => {}
        }
    }
    depth == 0
}

/// Which whole-expression position a `(` at the end of `before` opens, with what must follow its `)`.
fn paren_context(before: &str) -> Option<&'static [&'static str]> {
    const ASSIGN: [&str; 11] = [
        " = ", "|= ", "&= ", "^= ", "+= ", "-= ", "*= ", "/= ", "%= ", "<<= ", ">>= ",
    ];
    if ASSIGN.iter().any(|a| before.ends_with(a)) {
        return Some(&[";"]);
    }
    if before.ends_with("{ ") {
        return Some(&[" }"]);
    }
    if before.ends_with("=> ") {
        return Some(&[",", " }"]);
    }
    for kw in ["if ", "while "] {
        if let Some(pre) = before.strip_suffix(kw)
            && !pre.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        {
            return Some(&[" {"]);
        }
    }
    None
}

/// `line` with the parentheses of [`tidy_parens`] removed (the outermost ones of each position;
/// the caller repeats for nested ones), or `None` when there is nothing to remove.
fn strip_ctx_line(line: &str) -> Option<String> {
    let b = line.as_bytes();
    if line.contains('"') || has_char_literal(b) {
        return None;
    }
    let mut edits: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'('
            && let Some(after_ok) = paren_context(&line[..i])
            && let Some(q) = matching_close(b, i)
            && q > i + 1
            && after_ok.iter().any(|a| line[q + 1..].starts_with(a))
            && no_top_comma(&b[i + 1..q])
        {
            edits.push((i, q));
            i = q + 1;
            continue;
        }
        i += 1;
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    for (o, c) in edits {
        out.push_str(&line[last..o]);
        out.push_str(&line[o + 1..c]);
        last = c + 1;
    }
    out.push_str(&line[last..]);
    Some(out)
}

/// Fields of the state struct above which [`split_state`] groups its `v<N>`/`n<N>` fields.
pub(crate) const STATE_SPLIT_FIELDS: usize = 4000;
/// Fields per group of the split state struct.
pub(crate) const STATE_GROUP: usize = 1500;

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The state fields [`split_state`] moves into groups: variables (`v<N>`, `n<N>`), the previous
/// values of level-sensitive units (`lvi<N>`, `lp<N>_<K>`) and of inputs, non-blocking outputs
/// and triggers (`ip<N>`, `np<N>`, `tp<N>`). A flattened NVDLA has 405 000 of the latter kinds:
/// left in the one struct they made `#[derive(Clone)]` more than rustc could hold in 24 GB.
fn movable(name: &str) -> bool {
    [
        "lvi", "lp", "ip", "np", "tp", "rs", "re", "qv", "qx", "nv", "nx", "v", "n",
    ]
    .iter()
    .any(|p| {
        name.strip_prefix(p).is_some_and(|r| {
            r.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && r.bytes().all(|c| c.is_ascii_digit() || c == b'_')
        })
    })
}

/// Group the fields of a very large state struct `pub struct D<k> { pub v1: u8, .. }` into
/// sub-structs of `per` fields (`pub g<j>: D<k>g<j>`), and rewrite the accesses `s.v<N>`,
/// `s.n<N>` and `w.sd.v<N>` to `s.g<j>.v<N>`.
///
/// rustc looks a field up by name in the struct's field list; the cost grows faster than
/// linearly with the number of fields (synthetic, 60 000 accesses: 2.1 s up to 4 000 fields, 4.8 s
/// at 15 000, 15.2 s at 60 000). The flattened VeeR-EH2 hiperf has a 60 000-field state and a million
/// accesses: 170 of its 430 s were type checking. Nested groups keep every lookup short.
///
/// Returns `None` (no change) unless the source has exactly one struct `D<k>` with more than
/// `min_fields` movable fields. The struct and its `impl D<k> { pub fn new() }` literal must be
/// in the formats `emit` writes (one field per line).
pub(crate) fn split_state(src: &str, min_fields: usize, per: usize) -> Option<String> {
    // the one state struct
    let mut at = None;
    let mut count = 0;
    let mut pos = 0;
    while let Some(i) = src[pos..].find("\npub struct D") {
        let h = pos + i + 1;
        let rest = &src[h + "pub struct D".len()..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && rest[digits..].starts_with(" {\n") {
            count += 1;
            at = Some((h, rest[..digits].to_string()));
        }
        pos = h;
    }
    let (head, k) = at?;
    if count != 1 {
        return None;
    }
    let st_head = format!("pub struct D{k} {{\n");
    let body_start = head + st_head.len();
    let body_end = body_start + src[body_start..].find("\n}\n")? + 1;
    let body = &src[body_start..body_end];
    // movable fields in order, with their group
    let mut group_of: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut groups: Vec<Vec<&str>> = Vec::new();
    // a block of contiguous outputs (`rs<k>` .. `re<k>`, `region.rs`) stays in one group
    let mut in_block = false;
    for l in body.lines() {
        let f = l.trim().strip_prefix("pub ")?;
        let name = f.split(':').next()?;
        if !movable(name) {
            continue;
        }
        if groups.last().is_none_or(|g| g.len() >= per) && !in_block {
            groups.push(Vec::new());
        }
        if name.starts_with("rs") {
            in_block = true;
        } else if name.starts_with("re") {
            in_block = false;
        }
        group_of.insert(name, groups.len() - 1);
        groups.last_mut()?.push(l);
    }
    if group_of.len() <= min_fields {
        return None;
    }
    // the literal in `impl D<k>`: `D<k> {` + one `name: expr,` per line + `}`
    let imp = format!("impl D{k} {{\n    pub fn new() -> Self {{\n        D{k} {{\n");
    let lit_start = src.find(&imp)? + imp.len();
    let lit_end = lit_start + src[lit_start..].find("\n        }\n    }\n}\n")? + 1;
    let lit = &src[lit_start..lit_end];
    let mut lit_groups: Vec<Vec<&str>> = vec![Vec::new(); groups.len()];
    let mut new_lit = String::new();
    let mut first = vec![usize::MAX; groups.len()];
    let mut order: Vec<Option<usize>> = Vec::new();
    for l in lit.lines() {
        let name = l.trim().split(':').next()?;
        match group_of.get(name) {
            Some(&g) => {
                if first[g] == usize::MAX {
                    first[g] = order.len();
                    order.push(Some(g));
                }
                lit_groups[g].push(l);
            }
            None => order.push(None),
        }
    }
    let mut plain = lit.lines().filter(|l| {
        l.trim()
            .split(':')
            .next()
            .is_none_or(|n| !group_of.contains_key(n))
    });
    for o in &order {
        match o {
            Some(g) => {
                // a group of integers, booleans and arrays of them, all zero, is zeroed memory:
                // a 1 500-field literal makes rustc's MIR borrow check build 1 500 operands
                let zero = |l: &&str| {
                    let e = l
                        .trim()
                        .split_once(": ")
                        .map_or("", |x| x.1)
                        .trim_end_matches(',');
                    let arr =
                        (e.starts_with("[0u64; ") || e.starts_with("[0; ")) && e.ends_with(']');
                    e == "0" || e == "false" || (arr && e.matches('[').count() == 1)
                };
                if lit_groups[*g].iter().all(zero) {
                    new_lit.push_str(&format!(
                        "            g{g}: unsafe {{ std::mem::zeroed() }},\n"
                    ));
                    continue;
                }
                new_lit.push_str(&format!("            g{g}: D{k}g{g} {{\n"));
                for l in &lit_groups[*g] {
                    new_lit.push_str("    ");
                    new_lit.push_str(l);
                    new_lit.push('\n');
                }
                new_lit.push_str("            },\n");
            }
            None => {
                new_lit.push_str(plain.next()?);
                new_lit.push('\n');
            }
        }
    }
    // the struct: group fields replace the movable ones (at the first of each group)
    let mut new_body = String::new();
    let mut emitted = vec![false; groups.len()];
    for l in body.lines() {
        let name = l.trim().strip_prefix("pub ")?.split(':').next()?;
        match group_of.get(name) {
            Some(&g) => {
                if !emitted[g] {
                    emitted[g] = true;
                    new_body.push_str(&format!("    pub g{g}: D{k}g{g},\n"));
                }
            }
            None => {
                new_body.push_str(l);
                new_body.push('\n');
            }
        }
    }
    let mut group_structs = String::new();
    for (g, fs) in groups.iter().enumerate() {
        group_structs.push_str(&format!(
            "#[derive(Clone)]\n#[repr(C)]\npub struct D{k}g{g} {{\n"
        ));
        for l in fs {
            group_structs.push_str(l);
            group_structs.push('\n');
        }
        group_structs.push_str("}\n\n");
    }
    // assemble: everything before the struct (its `#[derive]` line stays attached), the group
    // structs, the new struct, the text between struct and literal, the new literal, the rest
    let head_with_attr = ["#[derive(Clone)]\n#[repr(C)]\n", "#[derive(Clone)]\n"]
        .iter()
        .find(|d| src[..head].ends_with(**d))
        .map_or(head, |d| head - d.len());
    if lit_start < body_end {
        return None;
    }
    let mut out = String::with_capacity(src.len() + group_structs.len());
    out.push_str(&src[..head_with_attr]);
    out.push_str(&group_structs);
    out.push_str(&src[head_with_attr..head]);
    out.push_str(&st_head);
    out.push_str(&new_body);
    out.push_str(&src[body_end..lit_start]);
    out.push_str(&new_lit);
    out.push_str(&src[lit_end..]);
    // accesses
    let b = out.as_bytes();
    let mut res = String::with_capacity(out.len() + out.len() / 16);
    let mut last = 0;
    let mut i = 0;
    while i + 3 < b.len() {
        // `s.v<N>` / `s.lp<N>_<K>` / ..., or `w.sd.v<N>` / ...
        if b[i] == b'.' && matches!(b[i + 1], b'v' | b'n' | b'l' | b'i' | b't' | b'q') {
            let recv_ok = (i >= 1
                && b[i - 1] == b's'
                && (i < 2 || !(is_ident(b[i - 2]) || b[i - 2] == b'.')))
                // `w.sd.v3`, `self.w.sd.v3`, `(*w).sd.v3`: the state of the world, whoever holds it
                || (i >= 3 && &b[i - 3..i] == b".sd");
            if recv_ok {
                let d = b[i + 1..].iter().take_while(|c| is_ident(**c)).count();
                let name = &out[i + 1..i + 1 + d];
                if let Some(g) = group_of.get(name) {
                    res.push_str(&out[last..=i]);
                    res.push_str(&format!("g{g}."));
                    last = i + 1;
                }
            }
        }
        i += 1;
    }
    res.push_str(&out[last..]);
    Some(res)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_shift_by_a_plain_literal_gets_the_amount_type() {
        let cases = [
            (
                "let c = (a as u8) | ((b as u8) << 1);",
                "let c = (a as u8) | ((b as u8) << 1u32);",
            ),
            ("x = (y >> 12) & 0xf;", "x = (y >> 12u32) & 0xf;"),
            (
                "x <<= 1; y = a << b; z = a << 1u8; w = a << 0x1f; v = a << 1.5;",
                "x <<= 1; y = a << b; z = a << 1u8; w = a << 0x1f; v = a << 1.5;",
            ),
            (
                "let m: Vec<Vec<u8>> = v; r = a << 3",
                "let m: Vec<Vec<u8>> = v; r = a << 3u32",
            ),
            (
                "println!(\"a << 1 and \\\" >> 2\"); q = a << 2;",
                "println!(\"a << 1 and \\\" >> 2\"); q = a << 2u32;",
            ),
            (
                "// a << 1\nq = a << 2; /* b >> 3 */ r = c >> 4;",
                "// a << 1\nq = a << 2u32; /* b >> 3 */ r = c >> 4u32;",
            ),
            (
                "let q = '\"'; r = a << 5; let l: &'a u8 = x; s = b >> 6;",
                "let q = '\"'; r = a << 5u32; let l: &'a u8 = x; s = b >> 6u32;",
            ),
        ];
        for (i, o) in cases {
            assert_eq!(suffix_shift_amounts(i), o, "{i:?}");
        }
    }

    use super::*;

    #[test]
    fn drops_only_unused_constant_lets() {
        let src = "fn f() {\nlet v0: u32 = 0x0u32;\nlet v1: u8 = 1u8;\nlet v2: u8 = s.v1;\nlet v3: u8 = v1 & v2;\nlet v4 = 5;\nlet v4 = 6;\ns.v0 = v3;\n}\nfn g() {\nlet v0: u32 = 7u32;\nlet v9: u32 = v0;\n}\n";
        let want = "fn f() {\nlet v1: u8 = 1u8;\nlet v2: u8 = s.v1;\nlet v3: u8 = v1 & v2;\nlet v4 = 5;\nlet v4 = 6;\ns.v0 = v3;\n}\nfn g() {\nlet v0: u32 = 7u32;\nlet v9: u32 = v0;\n}\n";
        assert_eq!(drop_dead_const_lets(src), want);
    }

    #[test]
    fn unused_parameters_get_an_underscore() {
        let src = "#[inline(never)]\npub(crate) fn dc0_x(s: &mut D0, k: &mut Kernel<World>) -> u64 { s.f = 1; 0 }\nfn g(a: u8, mut b: u8, c: [u8; 2], d: u8) -> u8 { a + d }\nfn h(k: &mut K) { k.go(); }\nfn i(s: &S, _t: u8) { let _ = \"s\"; }\nfn r(w: u32) { for i in 0..w {} }\n";
        let want = "#[inline(never)]\npub(crate) fn dc0_x(s: &mut D0, _k: &mut Kernel<World>) -> u64 { s.f = 1; 0 }\nfn g(a: u8, mut _b: u8, _c: [u8; 2], d: u8) -> u8 { a + d }\nfn h(k: &mut K) { k.go(); }\nfn i(s: &S, _t: u8) { let _ = \"s\"; }\nfn r(w: u32) { for i in 0..w {} }\n";
        assert_eq!(underscore_unused_params(src), want);
    }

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
    fn strips_block_arm_and_condition_parentheses() {
        for (i, o) in [
            (
                "let v: u8 = (match Some(x) { Some(lb) => (f(lb) as u8), None => 0 });\n",
                "let v: u8 = match Some(x) { Some(lb) => f(lb) as u8, None => 0 };\n",
            ),
            (
                "let v: u8 = if c < 4u8 { (((a << b)) & 0xfu8) } else { (0) };\n",
                "let v: u8 = if c < 4u8 { ((a << b)) & 0xfu8 } else { 0 };\n",
            ),
            (
                "let v = if (v0 != 0) { a } else { b };\n",
                "let v = if v0 != 0 { a } else { b };\n",
            ),
            (
                "x |= (c1 & 0xffu64); y = (c2 | 1u8); z = 1;\n",
                "x |= c1 & 0xffu64; y = c2 | 1u8; z = 1;\n",
            ),
            (
                "s.dm[19] |= (c1 & 0xffu64);\n",
                "s.dm[19] |= c1 & 0xffu64;\n",
            ),
        ] {
            assert_eq!(tidy_parens(i), o, "{i:?}");
        }
    }

    #[test]
    fn strips_braces_around_a_block_value() {
        assert_eq!(
            tidy_parens("4 => { { { let b = 1; f(s); { let ch = 2; } } }{ { g(s); } } }\n"),
            "4 => { { let b = 1; f(s); { let ch = 2; } }{ g(s); } }\n"
        );
        assert_eq!(tidy_parens("x { { a } b }\n"), "x { { a } b }\n");
        assert_eq!(tidy_parens("x { { a } { b } }\n"), "x { { a } { b } }\n");
    }

    #[test]
    fn paren_tidy_keeps_what_matters() {
        for s in [
            "let t = { (a, b) };\n",
            "let v = { (a) as u8 };\n",
            "let v = { (a) + 1 };\n",
            "match x { (a) => 1, }\n",
            "if a == (b) { }\n",
            "if a >= (b) { }\n",
            "let v = if x { 1 } else { 2 } as u32;\n",
            "let s = { (\"a)\") };\n",
            "elif(x) { }\n",
            "let v = (0i64..4096i64).contains(&d).then_some(d);\n",
            "break 'u4425;\n",
        ] {
            assert_eq!(tidy_parens(s), s, "{s:?}");
        }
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

    #[test]
    fn splits_a_big_state_struct_and_its_accesses() {
        let src = "use x;\n#[derive(Clone)]\npub struct D0 {\n    pub v1: u8,\n    pub v2: u16,\n    pub n3: u8,\n    pub v4: [u64; 3],\n    pub dm: [u64; 2],\n    pub v5: u8,\n}\n\nimpl D0 {\n    pub fn new() -> Self {\n        D0 {\n            v1: 0,\n            v2: 0,\n            n3: 0,\n            v4: [0u64; 3],\n            dm: [0; 2],\n            v5: 0,\n        }\n    }\n}\n\npub fn u0_1(s: &mut D0) {\nlet a: u8 = s.v1;\ns.n3 = (s.v2 as u8) + s.v5 + s.v4[0] as u8 + s.dm[0] as u8;\n}\npub struct F5 { pub v1: u8 }\nfn q(w: &mut World) { let x = w.sd.v2; let m = self.w.sd.n3; let y = w.f5.v1; let z = ws.v1; let t = xs.v1; let u = w.sd.v22; }\n";
        let out = split_state(src, 3, 2).expect("split");
        // groups of two movable fields: (v1, v2), (n3, v4), (v5)
        assert!(
            out.contains("pub struct D0g0 {\n    pub v1: u8,\n    pub v2: u16,\n}"),
            "{out}"
        );
        assert!(out.contains("pub struct D0g1 {\n    pub n3: u8,\n    pub v4: [u64; 3],\n}"));
        assert!(out.contains("pub struct D0g2 {\n    pub v5: u8,\n}"));
        assert!(out.contains("#[derive(Clone)]\npub struct D0 {\n    pub g0: D0g0,\n    pub g1: D0g1,\n    pub dm: [u64; 2],\n    pub g2: D0g2,\n}"), "{out}");
        // an all-zero group is zeroed memory; one with a non-zero field keeps its literal
        assert!(
            out.contains("            g0: unsafe { std::mem::zeroed() },"),
            "{out}"
        );
        assert!(
            out.contains("            g1: unsafe { std::mem::zeroed() },"),
            "{out}"
        );
        assert!(out.contains("let a: u8 = s.g0.v1;"));
        assert!(
            out.contains("s.g1.n3 = (s.g0.v2 as u8) + s.g2.v5 + s.g1.v4[0] as u8 + s.dm[0] as u8;"),
            "{out}"
        );
        // another struct's `v1` and receivers that merely end in `s` stay
        assert!(
            out.contains(
                "w.sd.g0.v2; let m = self.w.sd.g1.n3; let y = w.f5.v1; let z = ws.v1; let t = xs.v1; let u = w.sd.v22;"
            ),
            "{out}"
        );
        // too few fields, or two state structs: no change
        assert!(split_state(src, 10, 2).is_none());
        let two = format!("{src}\npub struct D1 {{\n    pub v1: u8,\n}}\n");
        assert!(split_state(&two, 3, 2).is_none());
    }

    #[test]
    fn groups_the_level_input_and_trigger_fields_too() {
        let src = "#[derive(Clone)]\npub struct D0 {\n    pub v1: u8,\n    pub lvi7: bool,\n    pub lp7_0: u8,\n    pub ip3: u16,\n    pub np3: u16,\n    pub tp0: u8,\n    pub init_done: bool,\n    pub q9: Vec<(usize, u8, u8)>,\n}\n\nimpl D0 {\n    pub fn new() -> Self {\n        D0 {\n            v1: 0,\n            lvi7: false,\n            lp7_0: 0,\n            ip3: 0,\n            np3: 0,\n            tp0: 0,\n            init_done: false,\n            q9: Vec::new(),\n        }\n    }\n}\n\npub fn u(s: &mut D0, w: &mut World) { s.lvi7 = true; s.lp7_0 = s.v1; w.sd.ip3 = w.sd.np3; let t = s.tp0; s.init_done = false; s.q9.clear(); s.lp7_0.max(1); }\n";
        let out = split_state(src, 3, 4).expect("split");
        assert!(out.contains("pub struct D0g0 {\n    pub v1: u8,\n    pub lvi7: bool,\n    pub lp7_0: u8,\n    pub ip3: u16,\n}"), "{out}");
        assert!(
            out.contains("pub struct D0g1 {\n    pub np3: u16,\n    pub tp0: u8,\n}"),
            "{out}"
        );
        assert!(out.contains("s.g0.lvi7 = true; s.g0.lp7_0 = s.g0.v1; w.sd.g0.ip3 = w.sd.g1.np3; let t = s.g1.tp0; s.init_done = false; s.q9.clear(); s.g0.lp7_0.max(1);"), "{out}");
        assert!(
            out.contains("    pub init_done: bool,\n    pub q9: Vec<(usize, u8, u8)>,"),
            "{out}"
        );
    }
}

/// Drop the `v<N>` / `n<N>` fields of the state structs that no code names (lane v8-veer).
///
/// A variable the plan proved dead (an unused `SE` tie of every clock gate, an unread enable) keeps
/// its field and its initialiser: 2.9 KB of VeeR-EL2's 37 KB state, all of it cache the hot fields
/// could use. A field is named by `<expr>.v<N>` wherever it is read, written or compared, so a field
/// whose name occurs nowhere else than in its struct and in `D<k>::new()` is not observable. Names
/// are matched across all structs (a field of another Definition with the same number keeps it).
/// Fields between an `rs<k>` and the matching `re<k>` stay (a block is read as bytes).
/// `CARC_NO_DEADFIELD=1` (generation time) keeps them. Returns the new text and the number
/// dropped; `None` when a struct is not in the emitted shape (one field per line).
pub(crate) fn drop_dead_fields(src: &str) -> Option<(String, usize)> {
    if std::env::var_os("CARC_NO_DEADFIELD").is_some() {
        return None;
    }
    // every `.v<N>` / `.n<N>` of the text (the declaration is `pub v<N>:`, the literal `v<N>:`)
    let mut named: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(p) = src[i..].find('.') {
        let s = i + p + 1;
        i = s;
        // `.v<N>`, `.n<N>`, and the planes of a split two-plane variable `.qv<N>` / `.qx<N>`
        if s < b.len()
            && (b[s] == b'v'
                || b[s] == b'n'
                || (b[s] == b'q' && s + 1 < b.len() && matches!(b[s + 1], b'v' | b'x')))
        {
            let two = (b[s] == b'q' || b[s] == b'n')
                && s + 1 < b.len()
                && matches!(b[s + 1], b'v' | b'x');
            let p = if two { 2 } else { 1 };
            let e = s + p + b[s + p..].iter().take_while(|c| c.is_ascii_digit()).count();
            if e > s + p && !(e < b.len() && is_ident(b[e])) {
                named.insert(&src[s..e]);
            }
        }
    }
    // the state structs
    let mut ks: Vec<String> = Vec::new();
    let mut pos = 0;
    while let Some(i) = src[pos..].find("\npub struct D") {
        let h = pos + i + 1;
        let rest = &src[h + "pub struct D".len()..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && rest[digits..].starts_with(" {\n") {
            ks.push(rest[..digits].to_string());
        }
        pos = h;
    }
    let mut out = src.to_string();
    let mut total = 0usize;
    for k in ks {
        let st_head = format!("\npub struct D{k} {{\n");
        let Some(h) = out.find(&st_head) else {
            continue;
        };
        let body_start = h + st_head.len();
        let body_end = body_start + out[body_start..].find("\n}\n")? + 1;
        let body = &out[body_start..body_end];
        let mut dead: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut in_block = false;
        for l in body.lines() {
            let f = l.trim().strip_prefix("pub ")?;
            let name = f.split(':').next()?;
            if name.starts_with("rs") && name[2..].bytes().all(|c| c.is_ascii_digit()) {
                in_block = true;
            } else if name.starts_with("re") && name[2..].bytes().all(|c| c.is_ascii_digit()) {
                in_block = false;
            }
            let var = ((name.starts_with('v') || name.starts_with('n'))
                && name.len() > 1
                && name[1..].bytes().all(|c| c.is_ascii_digit()))
                || ((name.starts_with("qv")
                    || name.starts_with("qx")
                    || name.starts_with("nv")
                    || name.starts_with("nx"))
                    && name.len() > 2
                    && name[2..].bytes().all(|c| c.is_ascii_digit()));
            if var && !in_block && !named.contains(name) {
                dead.insert(name);
            }
        }
        if dead.is_empty() {
            continue;
        }
        let imp = format!("impl D{k} {{\n    pub fn new() -> Self {{\n        D{k} {{\n");
        let lit_start = out.find(&imp)? + imp.len();
        let lit_end = lit_start + out[lit_start..].find("\n        }\n    }\n}\n")? + 1;
        let mut n = String::with_capacity(out.len());
        n.push_str(&out[..body_start]);
        for l in body.lines() {
            let name = l.trim().strip_prefix("pub ")?.split(':').next()?;
            if !dead.contains(name) {
                n.push_str(l);
                n.push('\n');
            }
        }
        n.push_str(&out[body_end..lit_start]);
        for l in out[lit_start..lit_end].lines() {
            let name = l.trim().split(':').next()?;
            if !dead.contains(name) {
                n.push_str(l);
                n.push('\n');
            }
        }
        n.push_str(&out[lit_end..]);
        total += dead.len();
        out = n;
    }
    Some((out, total))
}

#[cfg(test)]
mod dead_field_tests {
    use super::drop_dead_fields;

    const SRC: &str = "#[derive(Clone)]\npub struct D0 {\n    pub v1: u8,\n    pub v2: u32,\n    pub n2: u32,\n    pub rs3: [u8; 0],\n    pub v3: u8,\n    pub re3: [u8; 0],\n    pub v4: u8,\n    pub tp0: u8,\n}\n\nimpl D0 {\n    pub fn new() -> Self {\n        D0 {\n            v1: 0,\n            v2: 0,\n            n2: 0,\n            rs3: [0; 0],\n            v3: 0,\n            re3: [0; 0],\n            v4: 0,\n            tp0: 0,\n        }\n    }\n}\n\nfn f(s: &mut D0) { s.v1 = s.v4; s.n2 = 1; }\n";

    #[test]
    fn a_field_nothing_names_goes_and_the_rest_stays() {
        let (out, n) = drop_dead_fields(SRC).expect("in shape");
        // v2 is never named; v3 sits inside a block; n2, v1, v4 are named; tp0 is not a variable
        assert_eq!(n, 1, "{out}");
        assert!(!out.contains("v2:") && !out.contains("pub v2"), "{out}");
        for keep in ["v1", "n2", "v3", "v4", "tp0", "rs3", "re3"] {
            assert!(out.contains(&format!("pub {keep}:")), "{keep} in {out}");
            assert!(
                out.contains(&format!("            {keep}:")),
                "{keep} literal in {out}"
            );
        }
    }
}
