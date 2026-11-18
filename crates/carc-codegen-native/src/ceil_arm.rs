// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The clocked side of the tier-S ceiling build (lane v10-arm, `CARC_CEIL_ARM=1` on top of `CARC_CEIL=<hot-unit file>`,
//! generation time; `docs/spikes/v10-arm.md`).
//!
//! `ceil.rs` makes the guards of the dual path constants but leaves the non-blocking-assignment (NBA) machinery of the
//! clocked arms as in the dual path: every NBA store of a cold arm still tests the shadow's unknown-bit flag (`s.nb[..]`,
//! `/*XN<id>*/ if xl(s.nb[w] & m != 0) { clear the shadow's unknown bits; nb_put(..) } /*XNE*/`), the commit (`ccm`) tests it
//! again and compares both planes, and the wide shadows are packed (`qpack`/`qunpack`) four-state values.
//!
//! This pass runs BEFORE `ceil::rewrite` on the finished source and gives the clocked side the tier-S split:
//!
//! * an arm (`cra<g>_<n>`, or a match arm of `crun<g>`) is **hot** when it names a hot unit; its NBA bits (the `nb_put`
//!   indices it writes) are the hot NBA bits;
//! * the match arms of `crun` that are hot take the "unknown bits present" constants (`ceil::HOT`), as hot `cra` arms do;
//! * every `nb` bit that no hot arm writes is **cold**: its reads (`s.nb[w]`, `xbw(&s.nb, k)`) become `0` (masked by the
//!   hot bits of the byte/word), and its `nb_put` statements are removed. The unknown-bit tests of the NBA stores and of
//!   the commit then fold away: a cold arm stores the value plane only, a cold commit compares and copies the value plane.
//!
//! Inexact (a measurement knob, like `ceil.rs`): an unknown value committed into a cold variable by a hot arm is not
//! detected (the exact version checks it at that store).

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;

use crate::ceil::{HOT, close_of, fn_name, is_ident, subst, unit_tokens};

/// Is the knob on (`CARC_CEIL_ARM` set and non-empty)?
pub(crate) fn enabled() -> bool {
    std::env::var_os("CARC_CEIL_ARM").is_some_and(|v| !v.is_empty())
}

/// Is the NBA unknown-commit counter on (`CARC_ARM_CNT=1`, generation time)? A measurement instrument for the deopt rate of
/// the exact tier-S commit check: every `ccm*` commit of a value with a non-zero unknown plane bumps a counter per X-present
/// bit, and the process writes `bit count` lines to `$CARC_ARM_CNT_OUT` at exit (`docs/spikes/v10-arm.md`).
pub(crate) fn count_enabled() -> bool {
    std::env::var_os("CARC_ARM_CNT").is_some_and(|v| !v.is_empty())
}

const CNT_RT: &str = "
pub static mut ARMCNT: [u64; 1 << 17] = [0; 1 << 17];
static mut ARMCNT_REG: bool = false;
unsafe extern \"C\" {
    fn atexit(f: extern \"C\" fn()) -> i32;
}
extern \"C\" fn armcnt_dump() {
    use std::io::Write as _;
    let Some(p) = std::env::var_os(\"CARC_ARM_CNT_OUT\") else { return };
    let mut o = String::new();
    // SAFETY: single-threaded read at exit.
    let a = unsafe { &*core::ptr::addr_of!(ARMCNT) };
    for (b, n) in a.iter().enumerate() {
        if *n != 0 {
            o.push_str(&format!(\"{b} {n}\\n\"));
        }
    }
    let _ = std::fs::File::create(p).and_then(|mut f| f.write_all(o.as_bytes()));
}
#[inline(never)]
pub fn armcnt(b: usize) {
    // SAFETY: the simulation is single-threaded; counters are only bumped here.
    unsafe {
        let r = core::ptr::addr_of_mut!(ARMCNT_REG);
        if !*r {
            *r = true;
            atexit(armcnt_dump);
        }
        (*core::ptr::addr_of_mut!(ARMCNT))[b & ((1 << 17) - 1)] += 1;
    }
}
";

/// `src` with every `xbp(s, <bit>, nz|on);` of a `ccm*` function preceded by a count when the committed value's unknown
/// plane is non-zero (`nz`/`on`), and the counter runtime appended.
pub(crate) fn instrument(src: &str) -> (String, usize) {
    let mut out = String::with_capacity(src.len() + src.len() / 50);
    let mut n = 0usize;
    let mut in_ccm = false;
    for l in src.split_inclusive('\n') {
        let t = l
            .trim_start_matches("pub(crate) ")
            .trim_start_matches("pub ");
        if t.starts_with("fn ") {
            in_ccm = fn_name(l).is_some_and(|nm| {
                nm.strip_prefix("ccm")
                    .is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit()))
            });
        }
        if !in_ccm || !l.contains("xbp(s, ") {
            out.push_str(l);
            continue;
        }
        let mut rest = l;
        while let Some(i) = rest.find("xbp(s, ") {
            let after = &rest[i + 7..];
            let d = after.bytes().take_while(u8::is_ascii_digit).count();
            let flag = if after[d..].starts_with(", nz);") {
                Some("nz")
            } else if after[d..].starts_with(", on);") {
                Some("on")
            } else {
                None
            };
            match (d > 0, flag) {
                (true, Some(f)) => {
                    let bit = &after[..d];
                    out.push_str(&rest[..i]);
                    let _ = write!(out, "if {f} {{ armcnt({bit}); }} ");
                    n += 1;
                    out.push_str(&rest[i..i + 7]);
                    rest = after;
                }
                _ => {
                    out.push_str(&rest[..i + 7]);
                    rest = after;
                }
            }
        }
        out.push_str(rest);
    }
    out.push_str(CNT_RT);
    (out, n)
}

/// `CARC_CEIL_ARM=nb`: only the NBA unknown-bit flags; the hot match arms of `crun` stay as `ceil.rs` leaves them (cold form).
fn nb_only() -> bool {
    std::env::var_os("CARC_CEIL_ARM").is_some_and(|v| v == "nb")
}

/// What [`rewrite`] did.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stats {
    pub(crate) hot_cra: usize,
    pub(crate) hot_crun_arms: usize,
    pub(crate) hot_nb_bits: usize,
    pub(crate) nb_put_total: usize,
    pub(crate) nb_put_dropped: usize,
    pub(crate) nb_reads_masked: usize,
}

/// One-line summary for the log.
pub(crate) fn describe(st: &Stats) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        "{} hot cra arms, {} hot crun match arms, {} hot NBA bits, {} of {} nb_put dropped, {} nb reads masked",
        st.hot_cra,
        st.hot_crun_arms,
        st.hot_nb_bits,
        st.nb_put_dropped,
        st.nb_put_total,
        st.nb_reads_masked
    );
    s
}

const NB_PUT: &str = "carcilator_rt::native::quad::nb_put(&mut s.nb, ";
const NB_XBW: &str = "carcilator_rt::native::quad::xbw(&s.nb, ";

/// The `nb_put` bit indices written in `text`.
fn nb_bits(text: &str) -> Vec<usize> {
    let mut v = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(NB_PUT) {
        let after = &rest[i + NB_PUT.len()..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        if d > 0
            && after[d..].starts_with(", ")
            && let Ok(b) = after[..d].parse()
        {
            v.push(b);
        }
        rest = after;
    }
    v
}

/// The byte ranges `(start, end)` of the match arms `N => { .. }` of the `match b {` of a `crun` body `text` whose
/// text names a hot unit.
fn hot_crun_arms(text: &str, hot: &HashSet<String>) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let Some(m) = text.find("match b {") else {
        return Vec::new();
    };
    let mut i = m + "match b {".len();
    let mut out = Vec::new();
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let d = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if d == 0 {
            break; // `_ => {}` or the closing brace
        }
        let mut j = i + d;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if !text[j..].starts_with("=>") {
            break;
        }
        j += 2;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if b.get(j) != Some(&b'{') {
            break;
        }
        let Some(e) = close_of(b, j) else { break };
        if unit_tokens(&text[j..e]).iter().any(|u| hot.contains(*u)) {
            out.push((j, e));
        }
        i = e;
        // an arm may be followed by a comma
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
    }
    out
}

/// Remove the statements `{ let nz = <e>; nb_put(&mut s.nb, B, nz); }` of the cold bits `B`; the number removed.
fn drop_cold_nb_put(text: &str, hot_bits: &BTreeSet<usize>, st: &mut Stats) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(NB_PUT) {
        st.nb_put_total += 1;
        let after = &rest[i + NB_PUT.len()..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        let bit: Option<usize> = after[..d].parse().ok();
        let head = &rest[..i];
        let open = head.rfind("{ let nz = ");
        let close = after.find("); }");
        match (bit, open, close) {
            (Some(b), Some(o), Some(c))
                if !hot_bits.contains(&b)
                    && head.len() - o < 160
                    && !head[o + 1..].contains(['{', '}'])
                    && after[d..c].trim_start_matches(", ").trim() == "nz" =>
            {
                out.push_str(&head[..o]);
                rest = &after[c + "); }".len()..];
                st.nb_put_dropped += 1;
            }
            _ => {
                out.push_str(&rest[..i + NB_PUT.len()]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The hot mask of the `nb` byte `w` (`word == false`) or of the 8-byte word `w` (`word == true`).
fn hot_mask(hot_bits: &BTreeSet<usize>, w: usize, word: bool) -> u64 {
    let (lo, n) = if word { (w * 64, 64) } else { (w * 8, 8) };
    hot_bits
        .range(lo..lo + n)
        .fold(0u64, |m, b| m | (1u64 << (b - lo)))
}

/// `s.nb[w]` and `xbw(&s.nb, k)` reads masked by the hot bits.
fn mask_nb_reads(text: &str, hot_bits: &BTreeSet<usize>, st: &mut Stats) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // the earliest of the two forms
    loop {
        let a = rest.find("s.nb[");
        let b = rest.find(NB_XBW);
        let (i, word) = match (a, b) {
            (Some(a), Some(b)) if b < a => (b, true),
            (Some(a), _) => (a, false),
            (None, Some(b)) => (b, true),
            (None, None) => break,
        };
        let plen = if word { NB_XBW.len() } else { "s.nb[".len() };
        let after = &rest[i + plen..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        let close = if word { b')' } else { b']' };
        let bound = i == 0 || !is_ident(rest.as_bytes()[i - 1]);
        if d == 0 || after.as_bytes().get(d) != Some(&close) || (!word && !bound) {
            out.push_str(&rest[..i + plen]);
            rest = after;
            continue;
        }
        let w: usize = after[..d].parse().unwrap_or(0);
        let m = hot_mask(hot_bits, w, word);
        out.push_str(&rest[..i]);
        let orig = &rest[i..i + plen + d + 1];
        if m == 0 {
            out.push_str(if word { "0u64" } else { "0u8" });
        } else if word {
            let _ = write!(out, "({orig} & {m:#x}u64)");
        } else {
            let _ = write!(out, "({orig} & {m:#x}u8)");
        }
        st.nb_reads_masked += 1;
        rest = &after[d + 1..];
    }
    out.push_str(rest);
    out
}

/// The clocked-side tier-S form of the source `src` (before `ceil::rewrite`) for the hot units `hot`.
pub(crate) fn rewrite(src: &str, hot: &HashSet<String>) -> (String, Stats) {
    let mut st = Stats::default();
    let lines: Vec<&str> = src.split('\n').collect();
    // function items: first attribute/head line, head line
    let mut starts: Vec<usize> = Vec::new();
    let mut head_of: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let mut j = i;
        while j < lines.len() && lines[j].starts_with("#[") {
            j += 1;
        }
        if j < lines.len() && fn_name(lines[j]).is_some() {
            starts.push(i);
            head_of.push(j);
            i = j + 1;
        } else {
            i = j.max(i + 1);
        }
    }
    let n_items = starts.len();
    let item_end = |k: usize| {
        if k + 1 < n_items {
            starts[k + 1]
        } else {
            lines.len()
        }
    };
    let name_of = |k: usize| fn_name(lines[head_of[k]]).unwrap_or("");
    let is_cra = |nm: &str| {
        nm.strip_prefix("cra").is_some_and(|r| {
            r.split_once('_').is_some_and(|(a, b)| {
                !a.is_empty()
                    && !b.is_empty()
                    && a.bytes().all(|c| c.is_ascii_digit())
                    && b.bytes().all(|c| c.is_ascii_digit())
            })
        })
    };
    let is_crun = |nm: &str| {
        nm.strip_prefix("crun")
            .is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit()))
    };

    // hot arms and their NBA bits
    let mut hot_bits: BTreeSet<usize> = BTreeSet::new();
    let mut hot_cra: HashSet<usize> = HashSet::new();
    let mut crun_regions: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();
    for k in 0..n_items {
        let nm = name_of(k);
        if is_cra(nm) {
            let text = lines[head_of[k]..item_end(k)].join("\n");
            if unit_tokens(&text).iter().any(|u| hot.contains(*u)) {
                hot_cra.insert(k);
                st.hot_cra += 1;
                hot_bits.extend(nb_bits(&text));
            }
        } else if is_crun(nm) {
            let text = lines[head_of[k]..item_end(k)].join("\n");
            let regs = hot_crun_arms(&text, hot);
            for &(a, e) in &regs {
                hot_bits.extend(nb_bits(&text[a..e]));
            }
            st.hot_crun_arms += regs.len();
            if !regs.is_empty() {
                crun_regions.push((k, regs));
            }
        }
    }
    st.hot_nb_bits = hot_bits.len();

    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    for k in 0..n_items {
        for l in &lines[cursor..starts[k]] {
            out.push_str(l);
            out.push('\n');
        }
        let (a0, h, e) = (starts[k], head_of[k], item_end(k));
        cursor = e;
        for l in &lines[a0..h] {
            out.push_str(l);
            out.push('\n');
        }
        let mut body = lines[h..e].join("\n");
        if !nb_only()
            && let Some((_, regs)) = crun_regions.iter().find(|(kk, _)| *kk == k)
        {
            for &(a, z) in regs.iter().rev() {
                let hotted = subst(&body[a..z], HOT);
                body.replace_range(a..z, &hotted);
            }
        }
        let body = if body.contains("s.nb[") || body.contains(NB_XBW) || body.contains(NB_PUT) {
            let b = drop_cold_nb_put(&body, &hot_bits, &mut st);
            mask_nb_reads(&b, &hot_bits, &mut st)
        } else {
            body
        };
        out.push_str(&body);
        out.push('\n');
    }
    for l in lines.get(cursor..).unwrap_or_default() {
        out.push_str(l);
        out.push('\n');
    }
    // the split on '\n' and the re-join added one trailing newline
    if !src.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    (out, st)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hot(u: &[&str]) -> HashSet<String> {
        u.iter().map(|s| s.to_string()).collect()
    }

    const NB: &str = "carcilator_rt::native::quad::nb_put(&mut s.nb, ";

    fn src() -> String {
        format!(
            "\
#[inline(never)]
pub(crate) fn cra0_0(s: &mut D0, k: &mut Kernel<World>) {{
s.g6.nv1 = v; /*XN1*/if carcilator_rt::native::quad::xl(s.nb[0] & 0x2 != 0) {{ s.g7.nx1 &= !0x1u16; {{ let nz = s.g7.nx1 != 0; {NB}1, nz); }} }}/*XNE*/
s.g6.nv2 = v; /*XN2*/if carcilator_rt::native::quad::xl(s.nb[1] & 0x1 != 0) {{ s.g7.nx2 &= !0x1u16; {{ let nz = s.g7.nx2 != 0; {NB}8, nz); }} }}/*XNE*/
}}
#[inline(never)]
pub(crate) fn cra0_1(s: &mut D0, k: &mut Kernel<World>) {{
u0_7_s(s); s.g6.nv3 = v; {{ let nz = s.g7.nx3 != 0; {NB}9, nz); }}
}}
#[inline(never)]
pub(crate) fn crun0(s: &mut D0, k: &mut Kernel<World>, fw: u64) {{
    match b {{
        0 => {{ cra0_0(s, k); }}
        1 => {{ if s.xb[3] != 0 {{ u0_9_s(s); }} {{ let nz = s.g7.nx4 != 0; {NB}20, nz); }} }}
        2 => {{ if s.xb[4] != 0 {{ u0_10_s(s); }} }}
        _ => {{}}
    }}
}}
#[inline(never)]
pub(crate) fn ccm0(s: &mut D0) {{
    let ch = (s.g3.qv1 != s.g6.nv1) | (carcilator_rt::native::quad::xl((s.nb[0] | s.xb[0]) & 0x2 != 0) && x);
    let w = carcilator_rt::native::quad::xbw(&s.nb, 0) & 0x303u64;
    let t = s.nb[1] & 0x1; let u = s.nb[2] & 0x1;
}}
"
        )
    }

    #[test]
    fn hot_bits_come_from_hot_arms_only() {
        // u0_7 is hot (cra0_1: bit 9), u0_9 is hot (match arm 1 of crun0: bit 20)
        let (t, st) = rewrite(&src(), &hot(&["u0_7", "u0_9"]));
        assert_eq!((st.hot_cra, st.hot_crun_arms), (1, 1));
        assert_eq!(st.hot_nb_bits, 2);
        // bits 1 and 8 (cra0_0) are cold: their nb_put statements are gone, the arm keeps its value stores
        let cra0 = t.split("fn cra0_1").next().unwrap();
        assert!(!cra0.contains("nb_put"), "{cra0}");
        assert!(cra0.contains("s.g6.nv1 = v;"));
        // the hot bits keep theirs
        assert!(t.contains(&format!("{NB}9, nz)")));
        assert!(t.contains(&format!("{NB}20, nz)")));
        assert_eq!(st.nb_put_dropped, 2);
    }

    #[test]
    fn cold_nb_reads_are_zero_and_hot_ones_masked() {
        let (t, _) = rewrite(&src(), &hot(&["u0_7", "u0_9"]));
        // byte 0 and byte 1: cold bits only -> constant 0
        assert!(t.contains("xl(0u8 & 0x2 != 0)"), "{t}");
        assert!(t.contains("xl((s.nb[1] & 0x2u8) & 0x1 != 0)"), "{t}");
        // byte 1 holds hot bit 9 (bit 1 of byte 1): the read is masked, not constant
        assert!(t.contains("let t = (s.nb[1] & 0x2u8) & 0x1;"), "{t}");
        // byte 2 holds hot bit 20 (bit 4 of byte 2)
        assert!(t.contains("let u = (s.nb[2] & 0x10u8) & 0x1;"), "{t}");
        // the word form: bits 9 and 20 of word 0
        assert!(
            t.contains("(carcilator_rt::native::quad::xbw(&s.nb, 0) & 0x100200u64) & 0x303u64")
        );
    }

    #[test]
    fn hot_crun_match_arm_takes_the_hot_constants_only_there() {
        let (t, _) = rewrite(&src(), &hot(&["u0_9"]));
        assert!(t.contains("1 => { if 0xffu8 != 0 { u0_9_s(s); }"), "{t}");
        // the cold arm keeps its guard for `ceil::rewrite`
        assert!(
            t.contains("2 => { if s.xb[4] != 0 { u0_10_s(s); } }"),
            "{t}"
        );
    }

    #[test]
    fn match_arm_parser_finds_nested_arms() {
        let t = "match b { 3 => { { if a { u1_2(s); } } } 4 => { x(); } _ => {} }";
        let r = hot_crun_arms(t, &hot(&["u1_2"]));
        assert_eq!(r.len(), 1);
        assert!(t[r[0].0..r[0].1].starts_with("{ { if a"));
    }

    #[test]
    fn commit_counter_precedes_each_xbp_of_a_ccm_only() {
        let src = "pub(crate) fn ccm0(s: &mut D0) {\n a; { let nz = p(&s.x); xbp(s, 10348, nz); } b; xbp(s, 7, on); c; xbp(s, 9, true);\n}\nfn cra0_0() { xbp(s, 5, nz); }\n";
        let (t, n) = instrument(src);
        assert_eq!(n, 2);
        assert!(
            t.contains("if nz { armcnt(10348); } xbp(s, 10348, nz);"),
            "{t}"
        );
        assert!(t.contains("if on { armcnt(7); } xbp(s, 7, on);"), "{t}");
        assert!(t.contains(" xbp(s, 9, true);"));
        assert!(
            t.contains("fn cra0_0() { xbp(s, 5, nz); }"),
            "arms are not counted"
        );
        assert!(t.contains("pub fn armcnt(b: usize)"));
    }

    #[test]
    fn no_hot_unit_means_every_nb_bit_is_cold() {
        let (t, st) = rewrite(&src(), &hot(&[]));
        assert_eq!(st.hot_nb_bits, 0);
        assert!(!t.contains("nb_put("), "{t}");
        assert!(!t.contains("s.nb["), "{t}");
        assert!(!t.contains("xbw(&s.nb"), "{t}");
    }
}
