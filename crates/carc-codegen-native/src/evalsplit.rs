// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Cut the generated `static_eval` of a design with thousands of clocked groups into functions.
//!
//! `stat.rs` writes one local per trigger (`let t12;`), one per group (`let g7 = t12 | t40;`) and
//! one `if g7 { .. }` block per group into the body of a single function. XuanTie-C910 has 7 000
//! triggers and 7 100 groups: an 8.4 MB function with 130 000 locals that rustc needs more than 9 GB
//! and 15 minutes for (and overflowed its stack on, before `RUST_MIN_STACK`). Here the flags live
//! in two arrays (`tv`, `gv`) and every 200 statements or blocks become an `#[inline(never)]`
//! function taking `(s, k, tv/gv)`.
//!
//! It is a text pass over the sections `stat.rs` built, applied only when there are more than
//! [`MIN_GROUPS`] groups, so every smaller design keeps its exact output. A section that is not
//! in the expected shape leaves the whole thing unsplit.

use std::fmt::Write as _;

/// Groups (plus triggers) above which the evaluation is split (`CARC_EVALSPLIT_MIN` overrides it at
/// generation time; the tests use it to reach this shape with a small design).
pub(crate) const MIN_GROUPS: usize = 3000;

pub(crate) fn min_groups() -> usize {
    std::env::var("CARC_EVALSPLIT_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(MIN_GROUPS)
}

/// Statements per generated function.
const CHUNK: usize = 200;

/// The pieces of `static_eval` that replace the sampling, flag, copy-in, run and commit sections.
pub(crate) struct Split {
    pub sample: String,
    pub gflags: String,
    pub copyin: String,
    pub run: String,
    pub commit: String,
    /// `any_expr` over the group flags.
    pub any_expr: String,
    /// The helper functions.
    pub code: String,
    pub functions: usize,
}

fn digits(s: &str) -> Option<(usize, &str)> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0).then(|| s[..n].parse().ok().map(|v| (v, &s[n..])))?
}

/// `let tN = tM;` / `let tN; { .. tN = EXPR; .. }` as statements on `tv`.
fn sample_stmt(line: &str, ti: usize) -> Option<String> {
    let t = line.trim();
    let r = t.strip_prefix("let t")?;
    let (n, rest) = digits(r)?;
    if n != ti {
        return None;
    }
    if let Some(alias) = rest.strip_prefix(" = t") {
        let (lead, tail) = digits(alias)?;
        return (tail == ";").then(|| format!("tv[{n}] = tv[{lead}];"));
    }
    let body = rest.strip_prefix("; ")?;
    let pat = format!(" t{n} = ");
    body.contains(&pat)
        .then(|| body.replacen(&pat, &format!(" tv[{n}] = "), 1))
}

/// `let gN = t1 | t2;` as a statement on `gv`.
fn flag_stmt(line: &str, gi: usize) -> Option<String> {
    let t = line.trim();
    let r = t.strip_prefix("let g")?;
    let (n, rest) = digits(r)?;
    if n != gi {
        return None;
    }
    let cond = rest.strip_prefix(" = ")?.strip_suffix(';')?;
    let mut out = String::new();
    for (i, part) in cond.split(" | ").enumerate() {
        if i > 0 {
            out.push_str(" | ");
        }
        match part.strip_prefix('t').and_then(digits) {
            Some((t, "")) => {
                let _ = write!(out, "tv[{t}]");
            }
            _ if part == "false" => out.push_str("false"),
            _ => return None,
        }
    }
    Some(format!("gv[{gi}] = {out};"))
}

/// `fw[W] |= (gN as T).wrapping_neg() & MASK;` with the flag read from `gv`.
fn fw_stmt(l: &str) -> Option<String> {
    let t = l.strip_prefix("        fw[")?;
    let i = t.find("(g")?;
    let (n, rest) = digits(&t[i + 2..])?;
    rest.starts_with(" as ")
        .then(|| format!("        fw[{}(gv[{n}]{rest}\n", &t[..i]))
}

/// The items of a section, each rewritten to read `gv`: the blocks `        if gN {` .. `        }`,
/// the one-line `fw[W] |= (gN as T)..;` flag masks of the dispatching groups, and the one-line
/// `if fw[W] != 0 {..}` / `if s.rn[W] != 0 {..}` calls (`flush_seg`).
fn blocks(section: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for l in section.lines() {
        if let Some(r) = l.strip_prefix("        if g")
            && let Some((n, mut rest)) = digits(r)
            && (rest.starts_with(" {") || rest.starts_with(" | g"))
        {
            // `if gA | gB {`: adjacent blocks with one body (`sparse::merge_identical_blocks`)
            let mut cond = format!("gv[{n}]");
            while let Some(r2) = rest.strip_prefix(" | g") {
                let (m, r3) = digits(r2)?;
                let _ = write!(cond, " | gv[{m}]");
                rest = r3;
            }
            if !rest.starts_with(" {") {
                return None;
            }
            out.push(format!("        if {cond}{rest}\n"));
        } else if l.starts_with("        fw[") {
            out.push(fw_stmt(l)?);
        } else if l.starts_with("        if fw[") || l.starts_with("        if s.rn[") {
            out.push(format!("{l}\n"));
        } else {
            out.last_mut()?.push_str(&format!("{l}\n"));
        }
    }
    Some(out)
}

/// Group the items into functions named `<name>_<k>` with `params`; returns the calls.
fn chunk_fns(
    name: &str,
    params: &str,
    call_args: &str,
    items: &[String],
    code: &mut String,
    functions: &mut usize,
) -> String {
    let mut calls = String::new();
    for (j, ch) in items.chunks(CHUNK).enumerate() {
        let _ = write!(
            code,
            "#[inline(never)]\n#[allow(unused_variables)]\nfn {name}_{j}({params}) {{\n{}\n}}\n\n",
            ch.concat()
        );
        let _ = writeln!(calls, "        {name}_{j}({call_args});");
        *functions += 1;
    }
    calls
}

/// Split the sections of a `static_eval` of `n_trig` triggers and `n_grp` groups; `None` when it
/// is small enough or a section is not in the shape this pass knows.
#[allow(clippy::too_many_arguments)]
pub(crate) fn split(
    defn: usize,
    n_trig: usize,
    n_grp: usize,
    sample: &str,
    gflags: &str,
    copyin: &str,
    run: &str,
    commit: &str,
) -> Option<Split> {
    if n_trig + n_grp < min_groups() {
        return None;
    }
    // the sampling lines, then the statement that clears `xie`
    let mut lines: Vec<&str> = sample.lines().collect();
    let tail_start = lines.len().checked_sub(1)?;
    if lines[tail_start].trim() != "xie = false;" {
        return None;
    }
    lines.truncate(tail_start);
    let mut tstmts: Vec<String> = Vec::with_capacity(lines.len());
    for (ti, l) in lines.iter().enumerate() {
        tstmts.push(format!("    {}\n", sample_stmt(l, ti)?));
    }
    let mut gstmts: Vec<String> = Vec::new();
    for (gi, l) in gflags.lines().enumerate() {
        gstmts.push(format!("    {}\n", flag_stmt(l, gi)?));
    }
    if gstmts.len() != n_grp {
        return None;
    }
    // the dispatching form (`use_disp`) keeps the group masks in `fw`, declared first in `run`
    let (fw_decl, run_body) = match run.split_once('\n') {
        Some((l, rest)) if l.trim_start().starts_with("let mut fw = [0u64; ") => {
            let n: usize = l
                .trim_start()
                .strip_prefix("let mut fw = [0u64; ")?
                .strip_suffix("];")?
                .parse()
                .ok()?;
            (Some(n), rest)
        }
        _ => (None, run),
    };
    let (rb, cb, mb) = (blocks(run_body)?, blocks(copyin)?, blocks(commit)?);
    let mut code = String::new();
    let mut functions = 0usize;
    let d = format!("D{defn}");
    let tcalls = chunk_fns(
        "evs",
        &format!(
            "s: &mut {d}, k: &mut Kernel<World>, xie: bool, dfr: bool, cf: bool, tv: &mut [bool; {n_trig}]"
        ),
        "s, k, xie, dfr, cf, &mut tv",
        &tstmts,
        &mut code,
        &mut functions,
    );
    let gcalls = chunk_fns(
        "evg",
        &format!("tv: &[bool; {n_trig}], gv: &mut [bool; {n_grp}]"),
        "&tv, &mut gv",
        &gstmts,
        &mut code,
        &mut functions,
    );
    let gp = format!("s: &mut {d}, k: &mut Kernel<World>, gv: &[bool; {n_grp}]");
    let run_calls = match fw_decl {
        Some(c) => {
            let rp = format!("{gp}, fw: &mut [u64; {c}]");
            let calls = chunk_fns(
                "evr",
                &rp,
                "s, k, &gv, &mut fw",
                &rb,
                &mut code,
                &mut functions,
            );
            format!("        let mut fw = [0u64; {c}];\n{calls}")
        }
        None => chunk_fns("evr", &gp, "s, k, &gv", &rb, &mut code, &mut functions),
    };
    let copy_calls = chunk_fns("evc", &gp, "s, k, &gv", &cb, &mut code, &mut functions);
    let commit_calls = chunk_fns("evm", &gp, "s, k, &gv", &mb, &mut code, &mut functions);
    Some(Split {
        sample: format!("        let mut tv = [false; {n_trig}];\n{tcalls}        xie = false;\n"),
        gflags: format!("        let mut gv = [false; {n_grp}];\n{gcalls}"),
        copyin: copy_calls,
        run: run_calls,
        commit: commit_calls,
        any_expr: "gv.iter().any(|b| *b)".to_string(),
        code,
        functions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_move_onto_the_arrays() {
        assert_eq!(
            sample_stmt("        let t3 = t1;", 3).as_deref(),
            Some("tv[3] = tv[1];")
        );
        assert_eq!(
            sample_stmt(
                "        let t4; { let c = ((s.v2) & 1) as u8; t4 = s.tp4 == 0 && c == 1 || xie; s.tp4 = c; }",
                4
            )
            .as_deref(),
            Some("{ let c = ((s.v2) & 1) as u8; tv[4] = s.tp4 == 0 && c == 1 || xie; s.tp4 = c; }")
        );
        assert_eq!(
            flag_stmt("        let g2 = t1 | t4;", 2).as_deref(),
            Some("gv[2] = tv[1] | tv[4];")
        );
        assert_eq!(
            flag_stmt("        let g0 = false;", 0).as_deref(),
            Some("gv[0] = false;")
        );
        assert!(flag_stmt("        let g0 = foo();", 0).is_none());
    }

    #[test]
    fn splits_a_big_evaluation_and_leaves_a_small_one() {
        let mut sample = String::new();
        let mut gflags = String::new();
        let mut run = String::new();
        let n = 2100;
        for i in 0..n {
            sample.push_str(&format!(
                "        let t{i}; {{ let c = ((s.v{i}) & 1) as u8; t{i} = s.tp{i} == 0 && c == 1 || xie; s.tp{i} = c; }}\n"
            ));
            gflags.push_str(&format!("        let g{i} = t{i};\n"));
            run.push_str(&format!("        if g{i} {{ \nu_{i}(s);\n        }}\n"));
        }
        sample.push_str("        xie = false;\n");
        assert!(split(0, n, n, &sample, &gflags, "", &run, "").is_some());
        assert!(split(0, 10, 10, "", "", "", "", "").is_none());
        let sp = split(0, n, n, &sample, &gflags, "", &run, "").expect("split");
        assert!(sp.run.contains("evr_0(s, k, &gv);") && sp.code.contains("fn evr_0("));
        assert!(sp.code.contains("if gv[5] {"));
        let merged = "        if g1 | g2 {\nu(s);\n        }\n";
        let b = blocks(merged).expect("blocks");
        assert_eq!(b[0], "        if gv[1] | gv[2] {\nu(s);\n        }\n");
        assert_eq!(sp.any_expr, "gv.iter().any(|b| *b)");
    }

    /// A change trigger reads `cf` (the `--legacy-change-init` fire): the split sampling
    /// functions must receive it, else the generated crate fails with E0425 (OpenPiton 2x2).
    #[test]
    fn change_trigger_chunks_receive_cf() {
        let mut sample = String::new();
        let mut gflags = String::new();
        let n = 2100;
        for i in 0..n {
            sample.push_str(&format!(
                "        let t{i}; {{ let c = s.v{i}; t{i} = s.tp{i} != c || xie || cf; s.tp{i} = c; }}\n"
            ));
            gflags.push_str(&format!("        let g{i} = t{i};\n"));
        }
        sample.push_str("        xie = false;\n");
        let sp = split(0, n, n, &sample, &gflags, "", "", "").expect("split");
        assert!(
            sp.code.contains("dfr: bool, cf: bool, tv:"),
            "{}",
            &sp.code[..400]
        );
        assert!(sp.sample.contains("evs_0(s, k, xie, dfr, cf, &mut tv);"));
    }
}
