// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook for the bus-family protocol checkers (AMBA, Wishbone, Avalon, TileLink); see `tools/mutate/run.sh`.
//!
//! Every checker reports a violation through ONE funnel function (`Checker::v`, `viol`, ...). With the crate feature `mutation`
//! that funnel asks [`off`] first; with the environment variable `BUSMUT` unset nothing changes. Kinds:
//!
//! * `off:<crate>/<src file>:<Rule>`: the checker never reports `<Rule>` (a rule disabled). `<src file>` is the path below the crate's
//!   `src/` that defines the funnel (`amba/check.rs`, `amba/ahb/check.rs`, `tilelink/net.rs`), `<Rule>` the Debug name of the rule
//!   (`*`: any rule, for a call site whose rule is computed).
//! * `off:<src file>:<Rule>@<caller file>:<line>`: only the report made at that source line is dropped (one check site of a rule
//!   that is checked in several places); the line is the one of the `.v(` call (`#[track_caller]` on the funnel).
//! * `lit:<key>:<delta>`: the limit literal named `<key>` (a timeout, a window, a size) is offset by `delta` ([`lit`]).
//!
//! * `census`: no mutation; every report that WOULD be dropped by some `off` target (`<crate>/<file>|<Rule>|<caller file>:<line>`) and every
//!   limit key evaluated (`lit:<key>`) is appended once to the file named by `BUSMUT_CENSUS`. The runner uses it to run a mutant only
//!   through the test binaries that reach its rule / site / limit (a binary that never reports or evaluates it cannot change verdict).
//!
//! The first time a mutation takes effect the file named by `BUSMUT_MARK` is written, so the runner can tell a mutant that never
//! changed anything (the rule or site is not reached by any test) from one that changed a verdict nobody asserts.

use std::panic::Location;
use std::sync::OnceLock;

#[derive(Debug)]
struct Spec {
    kind: String,
    file: String,
    name: String,
    site: Option<String>,
    delta: i64,
}

fn parse() -> Option<Spec> {
    let full = std::env::var("BUSMUT").ok()?;
    let (v, site) = match full.split_once('@') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (full.clone(), None),
    };
    let f: Vec<&str> = v.split(':').collect();
    Some(match f.as_slice() {
        ["off", file, rule] => Spec { kind: "off".into(), file: (*file).into(), name: (*rule).into(), site, delta: 0 },
        ["lit", key, d] => Spec {
            kind: "lit".into(),
            file: String::new(),
            name: (*key).into(),
            site: None,
            delta: d.parse().unwrap_or_else(|_| panic!("bad BUSMUT delta: {full}")),
        },
        ["census"] => Spec { kind: "census".into(), file: String::new(), name: String::new(), site: None, delta: 0 },
        _ => panic!("bad BUSMUT: {full}"),
    })
}

fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker once per process.
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("BUSMUT_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

fn census(line: String) {
    use std::collections::HashSet;
    use std::io::Write;
    use std::sync::Mutex;
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lock().expect("census");
    if seen.insert(line.clone())
        && let Ok(p) = std::env::var("BUSMUT_CENSUS")
        && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p)
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Should the report of `rule` made from `loc` be dropped? `def_file` is `file!()` of the funnel.
pub fn off(def_file: &str, rule: &dyn std::fmt::Debug, loc: &Location<'_>) -> bool {
    let Some(s) = spec() else { return false };
    if s.kind == "census" {
        let (dir, rest) = def_file.rsplit_once("/src/").unwrap_or(("", def_file));
        census(format!("{}/{rest}|{rule:?}|{}:{}", dir.rsplit('/').next().unwrap_or(dir), loc.file(), loc.line()));
        return false;
    }
    if s.kind != "off" {
        return false;
    }
    // `<crate>/<path below src/>`: the same file name exists in several crates (`check.rs`)
    let (krate, rest) = s.file.split_once('/').unwrap_or(("", s.file.as_str()));
    if !def_file.ends_with(&format!("{krate}/src/{rest}")) || (s.name != "*" && format!("{rule:?}") != s.name) {
        return false;
    }
    if let Some(site) = &s.site {
        let at = format!("{}:{}", loc.file(), loc.line());
        if !at.ends_with(site.as_str()) {
            return false;
        }
    }
    hit();
    true
}

/// The limit `v` named `key`, offset by the `lit:<key>:<delta>` mutation when that is the active one (saturating at 0 and `u64::MAX`).
pub fn lim(key: &str, v: u64) -> u64 {
    let d = lit(key);
    if d >= 0 { v.saturating_add(d as u64) } else { v.saturating_sub(d.unsigned_abs()) }
}

/// Offset to add to the limit literal `key`.
pub fn lit(key: &str) -> i64 {
    spec().map_or(0, |s| {
        if s.kind == "census" {
            census(format!("lit:{key}"));
            return 0;
        }
        if s.kind == "lit" && s.name == key {
            hit();
            s.delta
        } else {
            0
        }
    })
}
