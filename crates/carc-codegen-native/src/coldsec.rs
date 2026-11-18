// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The cold generated functions in a section of their own (lane v9-xfoot).
//!
//! A four-state design's text is 11 MB; the code that runs in every evaluation is about 1 MB of it, the cluster functions (`dc<N>`,
//! the dirty walk `dw<N>`, the clocked group runners). The guarded slow sequences `dc<N>_x` (3.1 MB of text) and the four-state
//! bodies `u<d>_<u>_s` (2.8 MB) run only where an unknown bit is present, which is a few percent of the cluster runs and none at all
//! for most clusters after reset; by default the linker keeps them where the compiler put them, between the cluster functions of the
//! crate's code generation units, so the hot lines are spread over 12 MB and a fetch of a rarely used line (7 % of the instruction
//! fetches, every one a miss to the L3: `ic_cache_fill_sys`) sits among the hot ones. In a section of their own (`.carc_cold`, an
//! orphan section the linker places after `.text`) the hot code is contiguous and dense: 4 to 7 % fewer cycles on VeeR-EL2 at the LRM
//! default (docs/spikes/v9-xfoot.md). Nothing changes in what runs.
//!
//! The rule is static (the names of the functions, not a profile). Big designs only (the text is under a megabyte otherwise), ELF
//! targets only. `CARC_NO_COLD_SECTION=1` leaves it out; `CARC_COLD_SECTION_MIN=<bytes>` sets the size of generated source from which
//! it applies (default [`MIN_BYTES`]).

/// Generated source size from which the cold functions get their own section.
pub(crate) const MIN_BYTES: usize = 4 << 20;

/// The attribute line.
const ATTR: &str = "#[unsafe(link_section = \".carc_cold\")]";

/// Is the rule on for a design of `src_len` bytes of generated source?
pub(crate) fn enabled(src_len: usize) -> bool {
    let min: usize = std::env::var("CARC_COLD_SECTION_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(MIN_BYTES);
    cfg!(target_os = "linux")
        && src_len >= min
        && std::env::var_os("CARC_NO_COLD_SECTION").is_none()
}

/// `CARC_NO_COLD_STARTUP=1` keeps the run-once functions where the compiler put them.
fn startup_off() -> bool {
    std::env::var_os("CARC_NO_COLD_STARTUP").is_some()
}

/// A function that runs once at time 0 and never again: the settle of the static network (`static_settle`, `setchunk_<n>`,
/// `setcchunk_<n>`, `setloop<n>`, `setsnap<n>`), the constant storage initialisers (`winit_<n>`, `wi<i>_init_<j>`), the
/// variable initialisers (`init<n>`) and `start`. v8-cold sizes them at 15-25 % of the generated source of a big design.
fn is_startup_fn(name: &str, digits: impl Fn(&str) -> bool) -> bool {
    if name == "static_settle" || name == "start" {
        return true;
    }
    for p in [
        "setchunk_",
        "setcchunk_",
        "setloop",
        "setsnap",
        "winit_",
        "init",
    ] {
        if let Some(n) = name.strip_prefix(p) {
            return digits(n);
        }
    }
    if let Some(n) = name.strip_prefix("wi")
        && let Some((i, j)) = n.split_once("_init_")
    {
        return digits(i) && digits(j);
    }
    false
}

/// The name of the function whose head is `line` (`fn <name>(`, after `pub`/`pub(crate)`/`unsafe`), if it is one.
fn fn_name(line: &str) -> Option<&str> {
    let l = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub "))
        .unwrap_or(line);
    let l = l.strip_prefix("unsafe ").unwrap_or(l);
    l.strip_prefix("fn ")?.split('(').next()
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Is `name` a guarded slow sequence `dc<N>_x` or a four-state body `u<d>_<u>_s`? These are the functions that run only where
/// an unknown bit is present; whether that is "rarely" is a property of the run, which a profile knows ([`unmark_workspace`]).
fn is_slow_name(name: &str) -> bool {
    if let Some(n) = name.strip_prefix("dc").and_then(|n| n.strip_suffix("_x")) {
        return all_digits(n);
    }
    if let Some(n) = name.strip_prefix('u').and_then(|n| n.strip_suffix("_s"))
        && let Some((d, u)) = n.split_once('_')
    {
        return all_digits(d) && all_digits(u);
    }
    false
}

/// Is `line` the head of a function that is cold by name: `dc<N>_x` (guarded slow sequence) or `u<d>_<u>_s` (four-state body)?
fn is_cold_fn(line: &str) -> bool {
    let Some(name) = fn_name(line) else {
        return false;
    };
    if !startup_off() && is_startup_fn(name, all_digits) {
        return true;
    }
    is_slow_name(name)
}

/// `src` with the section attribute before every cold function (after the function's other attributes, on the line of its head).
pub(crate) fn mark(src: &str) -> String {
    let mut out = String::with_capacity(src.len() + src.len() / 64);
    for line in src.split_inclusive('\n') {
        if is_cold_fn(line) {
            out.push_str(ATTR);
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

/// `src` without any section attribute of this module. `None` when it has none.
pub(crate) fn unmark(src: &str) -> Option<String> {
    if !src.contains(ATTR) {
        return None;
    }
    let mut out = String::with_capacity(src.len());
    for line in src.split_inclusive('\n') {
        if line.trim_end() != ATTR {
            out.push_str(line);
        }
    }
    Some(out)
}

/// Profile-guided builds: take the cold functions of the generated `.rs` files under `root` out of the `.carc_cold` section, so that
/// the profile (hot or cold, call-graph order) places every function: the by-name rule of this module puts the slow functions that do
/// run (10-12 % of the instructions of BlackParrot) among the code that never does, in no particular order. Returns the files that
/// changed, for [`remark_files`].
pub(crate) fn unmark_workspace(
    root: &std::path::Path,
    skip: &[std::path::PathBuf],
) -> Vec<std::path::PathBuf> {
    fn walk(dir: &std::path::Path, skip: &[std::path::PathBuf], out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if e.file_name() != "target" && !skip.contains(&p) {
                    walk(&p, skip, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs")
                && let Ok(src) = std::fs::read_to_string(&p)
                && let Some(new) = unmark(&src)
                && std::fs::write(&p, new).is_ok()
            {
                out.push(p);
            }
        }
    }
    let mut changed = Vec::new();
    walk(root, skip, &mut changed);
    changed
}

/// Put the attribute back into the files [`unmark_workspace`] changed.
pub(crate) fn remark_files(files: &[std::path::PathBuf]) {
    for p in files {
        if let Ok(src) = std::fs::read_to_string(p) {
            let _ = std::fs::write(p, mark(&src));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_slow_sequences_and_four_state_bodies_are_marked() {
        let src = "#[inline(never)]\nfn dc5_x(s: &mut D0) -> u8 { 1 }\nfn dc5(s: &mut D0) {}\n\
                   pub fn u0_12_s(s: &mut D0) {\n}\npub fn u0_12_f(s: &mut D0) {\n}\nfn u0_12(s: &mut D0) {}\n\
                   pub(crate) fn dc17_x(s: &mut D0) {}\nfn dcx_x() {}\nfn u1_s() {}\n";
        let out = mark(src);
        assert_eq!(out.matches(ATTR).count(), 3, "{out}");
        for f in ["fn dc5_x(", "pub fn u0_12_s(", "pub(crate) fn dc17_x("] {
            assert!(out.contains(&format!("{ATTR}\n{f}")), "{f} is not marked");
        }
        assert!(
            !out.contains(&format!("{ATTR}\nfn dc5("))
                && !out.contains(&format!("{ATTR}\npub fn u0_12_f"))
        );
        // every other line is untouched
        assert_eq!(out.replace(&format!("{ATTR}\n"), ""), src);
    }

    #[test]
    fn the_run_once_functions_are_marked() {
        let src = "#[inline(never)]\npub(crate) fn setchunk_3(s: &mut D0, k: &mut Kernel<World>) {\n}\n\
                   #[inline(never)]\npub(crate) unsafe fn winit_0(p: *mut World) {\n}\n\
                   pub(crate) fn wi2_init_17(p: *mut WI2) {\n}\npub(crate) fn static_settle(w: &mut World) {\n}\n\
                   pub(crate) fn init5(w: &mut World) {\n}\npub(crate) fn start(w: &mut World) {\n}\n\
                   fn setchunk_x() {}\nfn initial_blocks() {}\nfn startle() {}\nfn icochunk_0() {}\nfn dc5() {}\n";
        let out = mark(src);
        assert_eq!(out.matches(ATTR).count(), 6, "{out}");
        for f in [
            "fn setchunk_3(",
            "unsafe fn winit_0(",
            "fn wi2_init_17(",
            "fn static_settle(",
            "fn init5(",
            "fn start(",
        ] {
            assert!(
                out.contains(&format!("{ATTR}\n"))
                    && out
                        .lines()
                        .zip(out.lines().skip(1))
                        .any(|(a, b)| a == ATTR && b.contains(f)),
                "{f}"
            );
        }
    }

    #[test]
    fn unmarking_removes_every_attribute_and_marking_restores_it() {
        let src = "#[inline(never)]\nfn dc5_x(s: &mut D0) -> u8 { 1 }\nfn dc5(s: &mut D0) {}\n\
                   pub fn u0_12_s(s: &mut D0) {\n}\npub(crate) fn setchunk_3(s: &mut D0) {\n}\nfn u0_12(s: &mut D0) {}\n";
        let marked = mark(src);
        assert_eq!(marked.matches(ATTR).count(), 3, "{marked}");
        assert_eq!(unmark(&marked).as_deref(), Some(src));
        assert!(unmark(src).is_none());
        assert_eq!(mark(&unmark(&marked).unwrap()), marked);
    }

    #[test]
    fn a_workspace_is_unmarked_in_place_and_restored() {
        let root = std::env::temp_dir().join(format!("carc-coldsec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("c/n_top/src")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        let src = mark("fn dc1_x() {}\nfn setchunk_1() {}\nfn dc1() {}\n");
        let f = root.join("c/n_top/src/lib.rs");
        std::fs::write(&f, &src).unwrap();
        let ignored = root.join("target/x.rs");
        std::fs::write(&ignored, &src).unwrap();
        std::fs::write(root.join("c/n_top/src/other.rs"), "fn dc2() {}\n").unwrap();
        let changed = unmark_workspace(&root, &[]);
        assert_eq!(changed, vec![f.clone()]);
        assert_eq!(
            std::fs::read_to_string(&f).unwrap().matches(ATTR).count(),
            0
        );
        assert_eq!(std::fs::read_to_string(&ignored).unwrap(), src);
        remark_files(&changed);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), src);
        let _ = std::fs::remove_dir_all(&root);
    }
}
