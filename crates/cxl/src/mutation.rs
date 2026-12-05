// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; runner `tools/cxl/mutate.sh`).
//!
//! `CXL_MUTATE` names ONE mutant of the rule checkers:
//!
//! * `<RULE-ID>:off`        the rule never reports (its check is deleted)
//! * `<RULE-ID>:on`         every `Reporter::chk` of the rule sees its condition false (the rule reports on every evaluation)
//! * `<RULE-ID>:th:<i>:<d>` threshold number `i` of the rule (the `th(rule, i, value)` call sites) is moved by `d` (+1 or -1)
//! * `<RULE-ID>:skip:<i>`   sub-condition number `i` of the rule (the `skip(rule, i)` call sites: an operand of an `||`, a member of an accepted set) is deleted
//!
//! With `CXL_MUTATE_LIST=<file>` set nothing is mutated and every `th` / `skip` call site reached is appended to the file as `<RULE-ID> th|skip <idx>`.
//! When the mutant is applied the file named by `CXL_MUTATE_MARK` is created, so the runner can tell "survived" from "the mutated spot was never reached".
//! Without the feature every hook is an identity function.

#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn th(_rule: &str, _idx: u32, v: i64) -> i64 {
    v
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn skip(_rule: &str, _idx: u32) -> bool {
    false
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn off(_rule: &str) -> bool {
    false
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn on(_rule: &str) -> bool {
    false
}

/// Is this a build with the hook compiled in?
pub const ENABLED: bool = cfg!(feature = "mutation");

#[cfg(feature = "mutation")]
mod imp {
    use std::collections::HashSet;
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};

    #[derive(Debug)]
    pub enum Mode {
        Off,
        On,
        Th(u32, i64),
        Skip(u32),
    }

    pub fn spec() -> &'static Option<(String, Mode)> {
        static S: OnceLock<Option<(String, Mode)>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("CXL_MUTATE").ok()?;
            let f: Vec<&str> = v.split(':').collect();
            let mode = match f.as_slice() {
                [_, "off"] => Mode::Off,
                [_, "on"] => Mode::On,
                [_, "skip", i] => Mode::Skip(i.parse().expect("CXL_MUTATE index")),
                [_, "th", i, d] => Mode::Th(i.parse().expect("CXL_MUTATE index"), d.parse().expect("CXL_MUTATE delta")),
                _ => panic!("bad CXL_MUTATE {v}"),
            };
            Some((f[0].to_string(), mode))
        })
    }

    pub fn listing() -> bool {
        static L: OnceLock<bool> = OnceLock::new();
        *L.get_or_init(|| std::env::var_os("CXL_MUTATE_LIST").is_some())
    }

    pub fn list(rule: &str, kind: &str, idx: u32) {
        static F: OnceLock<Option<String>> = OnceLock::new();
        static SEEN: OnceLock<Mutex<HashSet<(String, u32, bool)>>> = OnceLock::new();
        let Some(path) = F.get_or_init(|| std::env::var("CXL_MUTATE_LIST").ok()) else { return };
        let seen = SEEN.get_or_init(|| Mutex::new(HashSet::new()));
        if seen.lock().expect("lock").insert((rule.to_string(), idx, kind == "th"))
            && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path)
        {
            // ONE write(2) of the whole line: `writeln!` on a File issues one write per formatted piece, and two processes appending to the same list then interleave their pieces
            // (round 5 saw `CXL-FB13CXL-XF7 th 0`); with O_APPEND a single write of a short line is atomic
            let line = format!("{rule} {kind} {idx}\n");
            let _ = f.write_all(line.as_bytes());
        }
    }

    /// Tell the runner the mutated spot was reached. Written once per process: a hook inside a loop of a 600-step random program would otherwise write the file millions of
    /// times (round 6: the random-program test then ran into the 300 s timeout under a mutant it never could have been killed by).
    pub fn mark() {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if let Ok(p) = std::env::var("CXL_MUTATE_MARK") {
            let _ = std::fs::write(p, b"1");
        }
    }
}

#[cfg(feature = "mutation")]
pub fn th(rule: &str, idx: u32, v: i64) -> i64 {
    if imp::listing() {
        imp::list(rule, "th", idx);
        return v;
    }
    match imp::spec() {
        Some((r, imp::Mode::Th(i, d))) if r == rule && *i == idx => {
            imp::mark();
            v + d
        }
        _ => v,
    }
}

#[cfg(feature = "mutation")]
pub fn skip(rule: &str, idx: u32) -> bool {
    if imp::listing() {
        imp::list(rule, "skip", idx);
        return false;
    }
    match imp::spec() {
        Some((r, imp::Mode::Skip(i))) if r == rule && *i == idx => {
            imp::mark();
            true
        }
        _ => false,
    }
}

#[cfg(feature = "mutation")]
pub fn off(rule: &str) -> bool {
    matches!(imp::spec(), Some((r, imp::Mode::Off)) if r == rule && { imp::mark(); true })
}

#[cfg(feature = "mutation")]
pub fn on(rule: &str) -> bool {
    matches!(imp::spec(), Some((r, imp::Mode::On)) if r == rule && { imp::mark(); true })
}
