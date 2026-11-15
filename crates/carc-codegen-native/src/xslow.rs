// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The guarded slow sequences call the four-state bodies (lane v9-vtx2).
//!
//! A cluster whose inputs hold an unknown bit runs its out-of-line slow sequence `dc<N>_x(s, k)`: the units of the cluster in
//! order, each one `u<d>_<u>(s);`, the wrapper `if xl(<X-present bit of its inputs>) { u<d>_<u>_s(s) } else { u<d>_<u>_f(s) }`
//! that `#[inline(always)]` puts into the sequence together with the whole fast body `_f`. The fast bodies are copies of the
//! two-state logic that the cluster's own fast branch holds already: in Vortex mini (12.3 MB of text, front-end bound on the
//! L2) the slow sequences are 3.0 MB of text, run in 12.5 % of the instructions and execute 264 KB (368 KB of 64-byte lines) of
//! inlined `_f` copies per 8 M instructions, the largest class of the executed footprint.
//!
//! In a design that takes the shared four-state bodies (`sshare.rs`) the sequence calls `u<d>_<u>_s(s)` directly instead: the
//! wrapper's test is not made and the body is the (shared, hot) four-state function, so the sequence is a list of 5-byte calls.
//! The four-state body is correct for any input, known or not; the fast branch of the wrapper is only a shortcut. Instructions
//! +1.5 %, executed footprint -13 %, cycles -10 % on Vortex mini saxpy.
//!
//! A unit without a four-state body (a plain unit) keeps its call; the plane-closed forms (`_qn`/`_qx`/`_qc`/`_f` branches of
//! `xq.rs`, which are not a `u<d>_<u>(s);` statement) stay as they are. `CARC_NO_XSLOW_S=1` (generation time) turns the pass
//! off. It runs where the shared bodies run ([`crate::sshare::enabled`]), before them.

use std::collections::HashSet;

/// Is the pass on for a design of `src_len` bytes of generated source?
pub(crate) fn enabled(src_len: usize) -> bool {
    crate::sshare::enabled(src_len) && std::env::var_os("CARC_NO_XSLOW_S").is_none()
}

/// The name `u<d>_<n>` of a four-state body head `... fn u<d>_<n>_s(s: &mut D..`.
fn s_body_name(line: &str) -> Option<&str> {
    let l = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub "))
        .unwrap_or(line);
    let rest = l.strip_prefix("fn ")?;
    let end = rest.find("_s(s: &mut D")?;
    let n = &rest[..end];
    let digits = n.strip_prefix('u')?;
    (digits.split('_').count() == 2
        && digits
            .split('_')
            .all(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())))
    .then_some(n)
}

/// Is `line` the head of a slow sequence `fn dc<N>_x(s: &mut D<k>, ..`?
fn is_slow_seq(line: &str) -> bool {
    let l = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub "))
        .unwrap_or(line);
    l.strip_prefix("fn dc").is_some_and(|r| {
        let d = r.bytes().take_while(u8::is_ascii_digit).count();
        d > 0 && r[d..].starts_with("_x(s: &mut D")
    })
}

/// `u<d>_<n>(s);` -> `u<d>_<n>_s(s);` in `seq` for the units of `has_s`; the count of the calls changed.
fn rewrite_seq(seq: &str, has_s: &HashSet<&str>, out: &mut String) -> usize {
    let b = seq.as_bytes();
    let mut changed = 0;
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < b.len() && b[j] == b'_' {
                let k0 = j + 1;
                let mut k = k0;
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                if k > k0 && seq[k..].starts_with("(s);") && has_s.contains(&seq[i..k]) {
                    out.push_str(&seq[last..k]);
                    out.push_str("_s");
                    last = k;
                    changed += 1;
                    i = k + 4;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push_str(&seq[last..]);
    changed
}

/// Rewrite the slow sequences of `src`; the new text and the number of calls changed.
pub(crate) fn slow_calls_to_four_state(src: &str) -> (String, usize) {
    let has_s: HashSet<&str> = src.lines().filter_map(s_body_name).collect();
    let mut out = String::with_capacity(src.len() + src.len() / 64);
    let mut total = 0;
    for line in src.split_inclusive('\n') {
        if is_slow_seq(line) {
            total += rewrite_seq(line, &has_s, &mut out);
        } else {
            out.push_str(line);
        }
    }
    (out, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_units_with_a_four_state_body_are_called_by_it() {
        let src = "pub(crate) fn u0_1_s(s: &mut D0) {\n}\npub(crate) fn u0_2(s: &mut D0) {\n}\n\
pub(crate) fn dc3_x(s: &mut D0, k: &mut Kernel<World>) -> u64 { let mut f0 = false; u0_1(s); u0_2(s); xu0_1(s); u0_1_f(s); if T { u0_1_qn(s); } }\n\
pub(crate) fn dc3(s: &mut D0, k: &mut Kernel<World>) { u0_1(s); }\n";
        let (out, n) = slow_calls_to_four_state(src);
        assert_eq!(n, 1, "{out}");
        assert!(
            out.contains("{ let mut f0 = false; u0_1_s(s); u0_2(s); xu0_1(s); u0_1_f(s); if T { u0_1_qn(s); } }"),
            "{out}"
        );
        assert!(
            out.contains("fn dc3(s: &mut D0, k: &mut Kernel<World>) { u0_1(s); }"),
            "only the slow sequence changes: {out}"
        );
    }
}
