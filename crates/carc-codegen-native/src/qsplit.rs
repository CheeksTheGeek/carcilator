// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The generic text of a design that names a split two-plane variable by its old packed field (lane v8-xsplit).
//!
//! A four-state variable `N` of the top struct that the plan keeps as a native two-plane field is two fields,
//! the value plane `qv<N>` and the unknown plane `qx<N>` (`stat.rs`, `fast/qfield.rs`): the code that knows the
//! planes (the fast bodies, the four-state bodies, the entry tests) names them. The rest of the emitted text
//! (change detection, the commit of a non-blocking assignment, the copies the kernel boundary makes, forces,
//! initial values, ...) was written against the packed field `s.v<N>` (`[value | unknown]` in one integer, or
//! `[u64; 2K]` limbs). [`rewrite`] turns each such access into the planes:
//!
//! * a read becomes the packed value built from the two planes (`((qv as T) | ((qx as T) << w))`, or
//!   `qpack::<2K>(&qv, &qx)` for a wide field);
//! * a statement `s.v<N> = expr;` becomes a block that splits `expr` into the planes.
//!
//! There is no `v<N>` field left in the struct, so a packed access this pass misses is a rustc error; the pass
//! also checks its own output and returns an error when one survives.

use crate::fast::{MAX_QUAD, kw, nshadow_split, ty};
use std::collections::BTreeMap;

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Lane v9-calperf2: the wide commit rules (the commit of a wide split variable compares and unpacks in place, a second copy of
/// a commit line is dropped, the store is behind the change test). `CARC_NO_WCOMMIT=1` (generation time) turns them off.
pub(crate) fn wcommit_on() -> bool {
    std::env::var_os("CARC_NO_WCOMMIT").is_none()
}

/// The packed type of a two-plane field of logical width `qw <= MAX_QUAD`.
fn packed_ty(qw: u32) -> &'static str {
    ty(2 * qw)
}

/// The expression building the packed field of variable `n` (logical width `qw`) held in the receiver `r`.
pub(crate) fn packed_read(r: &str, n: usize, qw: u32, sh: bool) -> String {
    // the planes of the variable (`qv`, `qx`) or of its non-blocking shadow (`nv`, `nx`)
    let (pv, px) = if sh { ("nv", "nx") } else { ("qv", "qx") };
    if qw > MAX_QUAD {
        format!(
            "carcilator_rt::native::quad::qpack::<{}>(&{r}.{pv}{n}, &{r}.{px}{n})",
            2 * kw(qw)
        )
    } else {
        let t = packed_ty(qw);
        format!("(({r}.{pv}{n} as {t}) | (({r}.{px}{n} as {t}) << {qw}))")
    }
}

/// The statement storing the packed value `e` into the planes of variable `n` held in the receiver `r`.
pub(crate) fn packed_write(r: &str, n: usize, qw: u32, e: &str, sh: bool) -> String {
    let (pv, px) = if sh { ("nv", "nx") } else { ("qv", "qx") };
    // the X-present bit (of the shadow: the shadow-X bit) follows the unknown plane just written
    let sync = if sh {
        crate::fast::nb_sync(r, n)
    } else {
        crate::fast::xb_sync(r, n, qw)
    };
    let sync = if sync.is_empty() {
        sync
    } else {
        format!(" {sync}")
    };
    if qw > MAX_QUAD {
        let k = kw(qw);
        // a stored value that is a place (the shadow of a commit) is unpacked from where it is: the temporary
        // copied all `2K` limbs first (lane v9-calperf2; `CARC_NO_WCOMMIT=1` keeps it)
        if wcommit_on() && !e.is_empty() && e.bytes().all(|c| is_ident(c) || c == b'.') {
            return format!(
                "{{ carcilator_rt::native::quad::qunpack(&{e}, &mut {r}.{pv}{n}, &mut {r}.{px}{n});{sync} }}"
            );
        }
        format!(
            "{{ let t: [u64; {}] = {e}; carcilator_rt::native::quad::qunpack(&t, &mut {r}.{pv}{n}, &mut {r}.{px}{n});{sync} }}",
            2 * k
        )
    } else {
        let t = packed_ty(qw);
        let pt = ty(qw);
        // a plane type wider than the variable keeps the other plane's bits unless masked
        let m = if qw == crate::fast::tbits(qw) {
            String::new()
        } else {
            format!(" & {:#x}", (1u128 << qw) - 1)
        };
        format!(
            "{{ let t: {t} = {e}; {r}.{pv}{n} = (t{m}) as {pt}; {r}.{px}{n} = ((t >> {qw}){m}) as {pt};{sync} }}"
        )
    }
}

/// The index just past the `;` that ends the expression starting at `from` (brackets and literals skipped).
fn stmt_end(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            b';' if depth == 0 => return Some(i),
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'\'' => {
                // a char literal (`'a'`, `'\n'`); a lifetime or label has no closing quote right after
                if i + 2 < b.len() && b[i + 2] == b'\'' {
                    i += 2;
                } else if i + 3 < b.len() && b[i + 1] == b'\\' && b[i + 3] == b'\'' {
                    i += 3;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The start of the path (`w.sd.g97.np5`) that ends `src` (a statement's left side), when a statement starts right before it
/// (after `;`, `{` or `}`), and the path is not a `let` binding.
fn simple_lhs(src: &str) -> Option<usize> {
    let b = src.as_bytes();
    let mut i = b.len();
    while i > 0 && (is_ident(b[i - 1]) || b[i - 1] == b'.') {
        i -= 1;
    }
    if i == b.len() {
        return None;
    }
    let before = src[..i].trim_end();
    (before.is_empty() || before.ends_with([';', '{', '}'])).then_some(i)
}

/// Where a split variable is named in `src`: the byte range of the receiver (`s`, `w.sd`) and the variable.
fn find_access(
    b: &[u8],
    from: usize,
    vars: &BTreeMap<usize, u32>,
) -> Option<(usize, usize, usize, usize, bool)> {
    // (receiver start, field start (the `.`), end of the name, variable, is the non-blocking shadow `n<N>`)
    let mut i = from;
    while i + 2 < b.len() {
        if b[i] == b'.' && matches!(b[i + 1], b'v' | b'n') && b[i + 2].is_ascii_digit() {
            let sh = b[i + 1] == b'n';
            let d = b[i + 2..].iter().take_while(|c| c.is_ascii_digit()).count();
            let end = i + 2 + d;
            let boundary = end >= b.len() || !is_ident(b[end]);
            let recv = if i >= 1
                && b[i - 1] == b's'
                && (i < 2 || !(is_ident(b[i - 2]) || b[i - 2] == b'.'))
            {
                Some(i - 1)
            } else if i >= 3 && &b[i - 3..i] == b".sd" {
                // `w.sd`, `self.w.sd`, `(*w).sd`: the receiver text runs back over the path
                let mut s = i - 3;
                while s > 0 && (is_ident(b[s - 1]) || b[s - 1] == b'.') {
                    s -= 1;
                }
                if s > 0 && b[s - 1] == b')' {
                    // `(*w)`
                    let mut k = s - 1;
                    while k > 0 && b[k] != b'(' {
                        k -= 1;
                    }
                    s = k;
                }
                Some(s)
            } else {
                None
            };
            if boundary
                && let Some(r0) = recv
                && let Ok(n) = std::str::from_utf8(&b[i + 2..end])
                    .unwrap_or("")
                    .parse::<usize>()
                && vars.get(&n).is_some_and(|qw| !sh || nshadow_split(*qw))
            {
                return Some((r0, i, end, n, sh));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    None
}

/// Does the access `src[r0..end]` (receiver start, end of `v<N>`) take part in a mutation: `&mut X.v<N>`, an
/// indexed place assigned to (`X.v<N>[i] = ..`, `|=`), or a mutating method (`copy_from_slice`, `fill`, ...)?
fn mutation_through(src: &str, r0: usize, end: usize) -> Option<&'static str> {
    if src[..r0].trim_end().ends_with("&mut") {
        return Some("`&mut`");
    }
    let b = src.as_bytes();
    let mut p = end;
    // skip index and range suffixes `[..]`
    while p < b.len() && b[p] == b'[' {
        let mut depth = 0;
        while p < b.len() {
            match b[p] {
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        p += 1;
                        break;
                    }
                }
                _ => {}
            }
            p += 1;
        }
    }
    let rest = src[p..].trim_start();
    for m in [
        ".copy_from_slice(",
        ".clone_from_slice(",
        ".fill(",
        ".swap(",
        ".iter_mut(",
        ".as_mut",
        ".to_field(",
        ".split_at_mut(",
        ".reverse(",
        ".rotate",
    ] {
        if rest.starts_with(m) {
            return Some("a mutating method");
        }
    }
    let rb = rest.as_bytes();
    if rb.first() == Some(&b'=') && rb.get(1) != Some(&b'=') && rb.get(1) != Some(&b'>') {
        return Some("an assignment through an index");
    }
    if rb.len() > 1 && rb[1] == b'=' && matches!(rb[0], b'|' | b'&' | b'^' | b'+' | b'-' | b'*') {
        return Some("a compound assignment");
    }
    None
}

/// The simple path (`s.n5`, `w.sd.n5`) after ` != ` at `end`, with the index just past it.
fn ne_operand(src: &str, end: usize) -> Option<(&str, usize)> {
    let rest = src[end..].strip_prefix(" != ")?;
    let start = end + 4;
    let len = rest
        .bytes()
        .take_while(|b| is_ident(*b) || *b == b'.')
        .count();
    let p = &rest[..len];
    let last = p.rsplit('.').next()?;
    (last.starts_with('n') && last[1..].bytes().all(|b| b.is_ascii_digit()) && last.len() > 1)
        .then_some((p, start + len))
}

/// The statement of a copy between a split variable and its shadow that moves the unknown plane only when a bitmap
/// says one of them may be non-zero: the commit `R.v<N> = R.n<N>;` and the copy-in `R.n<N> = R.v<N>;` (narrow variables).
fn shadow_copy(recv: &str, n: usize, qw: u32, sh: bool, rhs: &str) -> Option<String> {
    if qw > MAX_QUAD || !nshadow_split(qw) {
        return None;
    }
    let g = crate::fast::xnb_gate(recv, n)?;
    if !sh && rhs == format!("{recv}.n{n}") {
        let b = crate::fast::xbit(n)?;
        return Some(format!(
            "{{ {recv}.qv{n} = {recv}.nv{n}; if {g} {{ {recv}.qx{n} = {recv}.nx{n}; let on = {recv}.nx{n} != 0; {}; }} }}",
            crate::fast::xb_put_txt(recv, b, "on")
        ));
    }
    if sh && rhs == format!("{recv}.v{n}") {
        let sync = crate::fast::nb_sync(recv, n);
        return Some(format!(
            "{{ {recv}.nv{n} = {recv}.qv{n}; if {g} {{ {recv}.nx{n} = {recv}.qx{n}; {sync} }} }}"
        ));
    }
    None
}

/// `src` with every packed access of the split variables `vars` (variable, logical width) rewritten to the
/// planes; an error names an access the pass could not rewrite.
#[cfg(test)]
pub(crate) fn rewrite(src: &str, vars: &[(usize, u32)]) -> Result<String, String> {
    let vm: BTreeMap<usize, u32> = vars.iter().copied().collect();
    rewrite_in(src, &vm)
}

/// [`rewrite`] with the set of split variables already a map: the recursion on the expression of a store (one call per
/// statement) and the callers over many texts must not rebuild it (NVDLA at the LRM default: 100 000+ split variables
/// made the rebuilds 55 % of the generator's emission time, about 10 of 25 minutes).
pub(crate) fn rewrite_in(src: &str, vm: &BTreeMap<usize, u32>) -> Result<String, String> {
    if vm.is_empty() {
        return Ok(src.to_string());
    }
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len() + src.len() / 8);
    let mut last = 0;
    let mut pos = 0;
    while let Some((r0, dot, end, n, sh)) = find_access(b, pos, vm) {
        let fc = if sh { 'n' } else { 'v' };
        let qw = vm[&n];
        let recv = &src[r0..dot];
        // a statement `R.v<N> = expr;`
        let mut p = end;
        while p < b.len() && b[p] == b' ' {
            p += 1;
        }
        let assign = p + 1 < b.len() && b[p] == b'=' && b[p + 1] != b'=' && b[p + 1] != b'>';
        let mut q = r0;
        while q > 0 && (b[q - 1] == b' ' || b[q - 1] == b'\n') {
            q -= 1;
        }
        let stmt_start = q == 0 || matches!(b[q - 1], b';' | b'{' | b'}');
        if assign && stmt_start {
            let from = p + 1;
            let Some(semi) = stmt_end(b, from) else {
                return Err(format!("no end of the statement storing {recv}.{fc}{n}"));
            };
            let raw = src[from..semi].trim();
            out.push_str(&src[last..r0]);
            if let Some(t) = shadow_copy(recv, n, qw, sh, raw) {
                out.push_str(&t);
                last = semi + 1;
                pos = semi + 1;
                continue;
            }
            // the stored expression may read split variables itself
            let e = rewrite_in(raw, vm)?;
            out.push_str(&packed_write(recv, n, qw, &e, sh));
            last = semi + 1;
            pos = semi + 1;
        } else {
            // a read builds a temporary: a mutation through it would be lost without a word, so the
            // emitter of such a site must name the planes itself
            if let Some(why) = mutation_through(src, r0, end) {
                let from = src.floor_char_boundary(r0.saturating_sub(60));
                let to = src.ceil_char_boundary((end + 40).min(src.len()));
                return Err(format!(
                    "{recv}.{fc}{n} of a split two-plane variable is mutated in place ({why}): {:?}",
                    &src[from..to]
                ));
            }
            // `R.v<N> != P` against a packed value (the shadow of a non-blocking target): compare the planes
            if qw <= MAX_QUAD
                && !sh
                && let Some((p, pend)) = ne_operand(src, end)
                && p == format!("{recv}.n{n}")
                && nshadow_split(qw)
                && let Some(g) = crate::fast::xnb_gate(recv, n)
            {
                // the commit test of a non-blocking target against its own shadow: the value planes always, the
                // unknown planes only when a bitmap says one of them may be non-zero
                out.push_str(&src[last..r0]);
                out.push_str(&format!(
                    "(({recv}.qv{n} != {recv}.nv{n}) | ({g} && carcilator_rt::native::quad::xld(&{recv}.qx{n}) != carcilator_rt::native::quad::xld(&{recv}.nx{n})))"
                ));
                last = pend;
                pos = pend;
                continue;
            }
            if qw <= MAX_QUAD
                && !sh
                && let Some((p, pend)) = ne_operand(src, end)
            {
                let (t, pt) = (packed_ty(qw), ty(qw));
                let m = (1u128 << qw) - 1;
                // the operand may be the shadow of a split variable itself
                let p = rewrite_in(p, vm)?;
                out.push_str(&src[last..r0]);
                out.push_str(&format!(
                    "({{ let t: {t} = {p}; ({recv}.qv{n} != ((t & {m:#x}) as {pt})) | ({recv}.qx{n} != (((t >> {qw}) & {m:#x}) as {pt})) }})"
                ));
                last = pend;
                pos = pend;
                continue;
            }
            // `ne_all(&R.v<N>, &P)` of a wide variable: compare the planes with the packed `P` in place
            const NE: &str = "carcilator_rt::native::track::ne_all(&";
            if qw > MAX_QUAD
                && !sh
                && wcommit_on()
                && src[..r0].ends_with(NE)
                && let Some(rest) = src[end..].strip_prefix(", &")
            {
                let len = rest
                    .bytes()
                    .take_while(|c| is_ident(*c) || *c == b'.')
                    .count();
                let p = &rest[..len];
                if len > 0
                    && rest[len..].starts_with(')')
                    && find_access(p.as_bytes(), 0, vm).is_none()
                {
                    out.push_str(&src[last..r0 - NE.len()]);
                    out.push_str(&format!(
                        "carcilator_rt::native::quad::{f}(&{recv}.{pv}{n}, &{recv}.{px}{n}, &{p}",
                        f = if std::env::var_os("CARC_NO_NE_PL_INLINE").is_some() {
                            "ne_pl_bcmp"
                        } else {
                            "ne_pl"
                        },
                        pv = "qv",
                        px = "qx"
                    ));
                    last = end + 3 + len;
                    pos = last;
                    continue;
                }
            }
            // `qsel::<U, W>(&R.v<N>, QW, OFF)` of a wide variable: the select reads the planes in place (`qsel_pl`), the packed copy
            // of the whole variable is not built (the shared slow sequences read one bit of a 7 000-bit field through it)
            if qw > MAX_QUAD
                && !sh
                && wcommit_on()
                && src[end..].starts_with(", ")
                && src[..r0].ends_with("(&")
                && let Some(t0) = src[..r0].rfind("::qsel::<")
                && t0 >= last
                && r0 - t0 < 40
                && !src[t0..r0].contains([';', '{', '}'])
            {
                out.push_str(&src[last..t0 + 2]);
                out.push_str("qsel_pl");
                out.push_str(&src[t0 + 2 + 4..r0]);
                out.push_str(&format!("{recv}.qv{n}, &{recv}.qx{n}"));
                last = end;
                pos = end;
                continue;
            }
            // `bvq_wide(W, &R.v<N>)` of a wide variable (the `BitVec` of it): built from the planes, the packed copy between them is
            // not made (`bvq_wide_pl`)
            if qw > MAX_QUAD
                && !sh
                && wcommit_on()
                && src[end..].starts_with(')')
                && src[..r0].ends_with(", &")
                && let Some(t0) = src[..r0].rfind("quad::bvq_wide(")
                && t0 >= last
                && src[t0 + 15..r0 - 3].bytes().all(|c| c.is_ascii_digit())
                && r0 - t0 < 40
            {
                out.push_str(&src[last..t0]);
                out.push_str("quad::bvq_wide_pl(");
                out.push_str(&src[t0 + 15..r0]);
                out.push_str(&format!("{recv}.qv{n}, &{recv}.qx{n}"));
                last = end;
                pos = end;
                continue;
            }
            // `&R.v<N>[..K]` / `&R.v<N>[K..]` of a wide variable (`K` words a plane: the value half and the unknown half of the
            // packed value, read by a bit select such as a trigger on one bit) is that plane: no packed copy of the whole variable
            // (NVDLA's per-bit gated clocks built a 512-bit copy four times per bit). `CARC_NO_HALF_PLANE=1` keeps the copy.
            if qw > MAX_QUAD
                && src[..r0].ends_with('&')
                && !src[..r0].ends_with("&&")
                && std::env::var_os("CARC_NO_HALF_PLANE").is_none()
            {
                let k = kw(qw);
                let (pv, px) = if sh { ("nv", "nx") } else { ("qv", "qx") };
                let lo = format!("[..{k}]");
                let hi = format!("[{k}..]");
                let plane = if src[end..].starts_with(&lo) {
                    Some((pv, lo.len()))
                } else if src[end..].starts_with(&hi) {
                    Some((px, hi.len()))
                } else {
                    None
                };
                if let Some((p, l)) = plane {
                    out.push_str(&src[last..r0]);
                    out.push_str(&format!("{recv}.{p}{n}[..{k}]"));
                    last = end + l;
                    pos = last;
                    continue;
                }
            }
            // `P = R.v<N>;` of a wide variable (the told copy `np` of a store): the planes are copied to `P`, no temporary
            if qw > MAX_QUAD
                && !sh
                && wcommit_on()
                && src[end..].starts_with(';')
                && src[..r0].ends_with(" = ")
                && let Some(l0) = simple_lhs(&src[..r0 - 3])
                && l0 >= last
                && let Some(lhs) = src.get(l0..r0 - 3)
                && find_access(lhs.as_bytes(), 0, vm).is_none()
            {
                out.push_str(&src[last..l0]);
                out.push_str(&format!(
                    "carcilator_rt::native::quad::qpack_into(&mut {lhs}, &{recv}.qv{n}, &{recv}.qx{n})"
                ));
                last = end;
                pos = end;
                continue;
            }
            out.push_str(&src[last..r0]);
            out.push_str(&packed_read(recv, n, qw, sh));
            last = end;
            pos = end;
        }
    }
    out.push_str(&src[last..]);
    if let Some((r0, _, end, ..)) = find_access(out.as_bytes(), 0, vm) {
        let from = r0.saturating_sub(40);
        let to = (end + 40).min(out.len());
        let ctx: String = out
            .char_indices()
            .filter(|(i, _)| (from..to).contains(i))
            .map(|(_, c)| c)
            .collect();
        return Err(format!(
            "a packed access of a split two-plane variable survived: `{ctx}`"
        ));
    }
    Ok(out)
}

/// [`rewrite`] for everything the emitter produced: the main text, the prelude and the group crates.
pub(crate) fn apply(
    s: String,
    pre_rs: Option<String>,
    mut groups: Vec<crate::design::GroupSrc>,
) -> Result<(String, Option<String>, Vec<crate::design::GroupSrc>), crate::GenError> {
    let qs = crate::fast::qsplit_vars();
    if qs.is_empty() {
        return Ok((s, pre_rs, groups));
    }
    let vm: BTreeMap<usize, u32> = qs.iter().copied().collect();
    let f = |t: &str| {
        rewrite_in(t, &vm).map_err(|e| {
            if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                eprintln!("carc-native: split two-plane variables: {e}");
            }
            crate::GenError::Unsupported(e)
        })
    };
    let s = f(&s)?;
    let pre_rs = match pre_rs {
        Some(p) => Some(f(&p)?),
        None => None,
    };
    for g in &mut groups {
        g.src = f(&g.src)?;
    }
    // the set belongs to the design just emitted; it is dropped only once the text is rewritten: a failed
    // rewrite makes the caller emit the same plan again (`hier::emit_planned` after `emit_with`), and that
    // emission needs the same set (an empty one rewrites nothing and leaves `w.sd.v<N>` of a struct that
    // only has `qv<N>`)
    crate::fast::qsplit_reset();
    Ok((s, pre_rs, groups))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_of_a_wide_packed_read_is_its_plane() {
        // 256 bits: four words a plane; the value half and the unknown half of the packed value are the planes themselves
        let v = [(7usize, 256u32)];
        let src = "let c = (w_get(&s.v7[..4], 256, 62, 1)) | ((w_get(&s.v7[4..], 256, 62, 1)) << 1u32); let d = s.v7[..4].len(); let e = w_get(&s.v7[..2], 256, 3, 1);";
        let out = rewrite(src, &v).unwrap();
        assert!(
            out.contains("let c = (w_get(&s.qv7[..4], 256, 62, 1)) | ((w_get(&s.qx7[..4], 256, 62, 1)) << 1u32);"),
            "{out}"
        );
        // not after a `&`, or not exactly one half: the packed copy as before
        assert!(
            out.contains(
                "let d = carcilator_rt::native::quad::qpack::<8>(&s.qv7, &s.qx7)[..4].len();"
            ),
            "{out}"
        );
        assert!(out.contains("let e = w_get(&carcilator_rt::native::quad::qpack::<8>(&s.qv7, &s.qx7)[..2], 256, 3, 1);"), "{out}");
    }

    #[test]
    fn reads_become_the_composite_and_statements_split() {
        let v = [(2usize, 8u32), (3, 100)];
        let src = "let a = s.v2 as u128; s.v2 = s.n2; if s.v2 != s.n2 { s.v2 = (q.v as u16) | ((q.u as u16) << 8); } let z = s.v21; w.sd.v3 = x(1, [2; 3]);\nlet y = w.sd.v3[0] | s.v3[1];";
        let out = rewrite(src, &v).unwrap();
        assert!(
            out.contains("let a = ((s.qv2 as u16) | ((s.qx2 as u16) << 8)) as u128;"),
            "{out}"
        );
        assert!(
            out.contains("{ let t: u16 = ((s.nv2 as u16) | ((s.nx2 as u16) << 8)); s.qv2 = (t) as u8; s.qx2 = ((t >> 8)) as u8; }"),
            "{out}"
        );
        assert!(
            out.contains("if ({ let t: u16 = ((s.nv2 as u16) | ((s.nx2 as u16) << 8)); (s.qv2 != ((t & 0xff) as u8)) | (s.qx2 != (((t >> 8) & 0xff) as u8)) }) {"),
            "{out}"
        );
        assert!(out.contains("let z = s.v21;"), "{out}");
        assert!(out.contains("{ let t: [u64; 4] = x(1, [2; 3]); carcilator_rt::native::quad::qunpack(&t, &mut w.sd.qv3, &mut w.sd.qx3); }"), "{out}");
        assert!(out.contains("qpack::<4>(&w.sd.qv3, &w.sd.qx3)[0]"), "{out}");
    }

    #[test]
    fn no_packed_read_of_a_split_variable_survives() {
        let v = [(5usize, 1u32), (6, 70), (7, 64)];
        let mut src = String::new();
        for n in [5, 6, 7] {
            for form in [
                "let t = s.vN;",
                "s.vN = 0;",
                "foo(&s.vN);",
                "if s.vN != s.nN { s.vN = s.nN; }",
                "w.sd.vN = w.sd.vN | 1;",
                "let c = self.w.sd.vN;",
                "x = (*w).sd.vN;",
                "{ let ch = ((s.vN != s.nN) as u64).wrapping_neg(); s.vN = s.nN; }",
            ] {
                src.push_str(&form.replace('N', &n.to_string()));
                src.push('\n');
            }
        }
        let out = rewrite(&src, &v).unwrap();
        assert!(
            find_access(out.as_bytes(), 0, &v.iter().copied().collect()).is_none(),
            "{out}"
        );
        for n in [5, 6, 7] {
            assert!(!out.contains(&format!("s.v{n}")), "{out}");
            assert!(!out.contains(&format!("sd.v{n}")), "{out}");
        }
    }

    #[test]
    fn commit_and_copy_in_of_a_shadow_read_the_unknown_planes_only_when_a_bitmap_says_so() {
        // variable 2 has bit 0 of the bitmaps (the thread-local set of this test's thread)
        crate::fast::set_quad_native([(0usize, 2usize)].into_iter().collect());
        let v = [(2usize, 8u32), (3, 100)];
        let out = rewrite(
            "if s.v2 != s.n2 { s.v2 = s.n2; } s.n2 = s.v2; if s.n3[0] != 0 { s.n2 = 5; } s.v3 = s.n3;",
            &v,
        );
        let out = out.unwrap();
        assert!(
            out.contains(
                "if ((s.qv2 != s.nv2) | (carcilator_rt::native::quad::xl((s.nb[0] | s.xb[0]) & 0x1 != 0) && carcilator_rt::native::quad::xld(&s.qx2) != carcilator_rt::native::quad::xld(&s.nx2))) {"
            ),
            "{out}"
        );
        assert!(
            out.contains("{ s.qv2 = s.nv2; if carcilator_rt::native::quad::xl((s.nb[0] | s.xb[0]) & 0x1 != 0) { s.qx2 = s.nx2;"),
            "{out}"
        );
        assert!(
            out.contains("{ s.nv2 = s.qv2; if carcilator_rt::native::quad::xl((s.nb[0] | s.xb[0]) & 0x1 != 0) { s.nx2 = s.qx2;"),
            "{out}"
        );
        // a wide shadow stays one packed field
        assert!(out.contains("s.n3[0]"), "{out}");
    }

    /// A select, a compare and a copy of a wide split variable read the planes in place (lane v9-calperf2): no packed temporary of the whole
    /// field is built for them.
    #[test]
    fn wide_selects_compares_and_copies_read_the_planes_in_place() {
        let v = [(5usize, 7176u32), (6, 300)];
        let src = "let a = carcilator_rt::native::qp::qsel::<u8, 1>(&s.v5, 7176, 3i64); { let ch = ((carcilator_rt::native::track::ne_all(&s.v5, &s.n5)) as u64).wrapping_neg(); if ch != 0 { s.v5 = s.n5; } } w.sd.np5 = w.sd.v5; let b = s.v6;";
        let out = rewrite(src, &v).unwrap();
        assert!(
            out.contains("qp::qsel_pl::<u8, 1>(&s.qv5, &s.qx5, 7176, 3i64)"),
            "{out}"
        );
        assert!(out.contains("quad::ne_pl(&s.qv5, &s.qx5, &s.n5)"), "{out}");
        assert!(
            out.contains("qunpack(&s.n5, &mut s.qv5, &mut s.qx5)"),
            "{out}"
        );
        assert!(
            out.contains("quad::qpack_into(&mut w.sd.np5, &w.sd.qv5, &w.sd.qx5);"),
            "{out}"
        );
        let w = rewrite(
            "let c = carcilator_rt::native::quad::bvq_wide(300, &s.v6).clone();",
            &v,
        )
        .unwrap();
        assert!(
            w.contains("quad::bvq_wide_pl(300, &s.qv6, &s.qx6).clone()"),
            "{w}"
        );
        // a binding keeps the packed value
        assert!(
            out.contains("let b = carcilator_rt::native::quad::qpack::<"),
            "{out}"
        );
    }
}
