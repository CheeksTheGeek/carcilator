// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IEEE 1800-2023 clause 21.7.1: `$dumpfile`, `$dumpvars`, `$dumpoff`, `$dumpon`, `$dumpall`,
//! `$dumplimit` and `$dumpflush` write a four-state VCD. Every probe under `tests/lrm/21.7` runs
//! in the interpreter and in native generated code with `--four-state`; the file is parsed
//! (`carcilator_trace::vcdparse`), checked against the format rules of 21.7.2, and its canonical
//! text must equal `<probe>.golden`, which is written from the LRM text (identifier codes, `$date`
//! and `$version` are tool-defined, so the comparison is by variable path and content).
use carcilator_trace::vcdparse::{Cmd, parse};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Engine {
    Interp,
    Native,
}

fn probe_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lrm/21.7")
}

/// Run `tests/lrm/21.7/<name>.sv` in a scratch directory; returns the directory.
fn run(name: &str, e: Engine) -> PathBuf {
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-lrmvcd-{name}-{e:?}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sv = probe_dir().join(format!("{name}.sv"));
    std::fs::copy(&sv, tmp.join("t.sv")).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp).args(["--four-state", "-Wno-fatal"]);
    match e {
        Engine::Interp => {
            cmd.args(["--interp", "t.sv"]);
        }
        Engine::Native => {
            cmd.env("CARCILATOR_CODEGEN", "native-only")
                .args(["--binary", "--prefix", "Vt", "-Mdir", "obj", "t.sv"]);
        }
    }
    let b = cmd.output().expect("run carcilator");
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{name} {e:?} failed:\n{log}");
    if e == Engine::Native {
        let r = Command::new(tmp.join("obj/Vt"))
            .current_dir(&tmp)
            .output()
            .expect("run model");
        assert!(r.status.success(), "{name} model failed");
    }
    tmp
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// Parse `file`, require a clean 21.7.2 file, and compare with the golden.
fn check(name: &str, e: Engine, file: &str) {
    let dir = run(name, e);
    let text = read(&dir, file);
    let v = parse(&text);
    let errs = v.validate();
    assert!(errs.is_empty(), "{name} {e:?}: {errs:?}\n{text}");
    // 21.7.2.3: $date and $version (which records the $dumpfile call) lead the file.
    assert!(v.date.is_some(), "{name} {e:?}: no $date");
    assert!(
        v.version
            .as_deref()
            .is_some_and(|s| s.contains("$dumpfile(\"")),
        "{name} {e:?}: {:?}",
        v.version
    );
    let golden = std::fs::read_to_string(probe_dir().join(format!("{name}.golden"))).unwrap();
    assert_eq!(v.canonical(), golden, "{name} {e:?}\n{text}");
    let _ = std::fs::remove_dir_all(dir);
}

macro_rules! probe {
    ($($name:ident),* $(,)?) => {$(
        mod $name {
            use super::*;
            #[test]
            fn interp() {
                check(stringify!($name), Engine::Interp, concat!(stringify!($name), ".vcd"));
            }
            #[test]
            fn native() {
                check(stringify!($name), Engine::Native, concat!(stringify!($name), ".vcd"));
            }
        }
    )*};
}

probe!(
    p_basic,
    p_gen,
    p_lev0,
    p_lev1,
    p_lev2,
    p_levvar,
    p_levtop,
    p_ctl,
    p_late,
    p_multi,
    p_timescale,
    p_event,
    p_vec,
    p_types,
);

#[test]
fn default_file_is_dump_vcd_interp() {
    check("p_default", Engine::Interp, "dump.vcd");
}

#[test]
fn default_file_is_dump_vcd_native() {
    check("p_default", Engine::Native, "dump.vcd");
}

fn no_file(e: Engine) {
    let dir = run("p_nodump", e);
    assert!(!dir.join("p_nodump.vcd").exists(), "{e:?}: a file was made");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dumpfile_alone_dumps_nothing_interp() {
    no_file(Engine::Interp);
}

#[test]
fn dumpfile_alone_dumps_nothing_native() {
    no_file(Engine::Native);
}

fn limit(e: Engine) {
    let dir = run("p_limit", e);
    let text = read(&dir, "p_limit.vcd");
    let v = parse(&text);
    assert!(v.validate().is_empty(), "{:?}", v.validate());
    // The dump reached 400 bytes and stopped with a comment; the 200-step run did not finish it.
    let last = text.rfind("$comment").expect("limit comment");
    assert!(text[last..].to_lowercase().contains("limit"), "{text}");
    assert!(
        (300..=520).contains(&text.len()),
        "size {} not near the limit\n{text}",
        text.len()
    );
    let times: Vec<u64> = v
        .cmds
        .iter()
        .filter_map(|c| if let Cmd::Time(t) = c { Some(*t) } else { None })
        .collect();
    assert!(times.last().is_some_and(|t| *t < 100), "{times:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dumplimit_stops_the_dump_interp() {
    limit(Engine::Interp);
}

#[test]
fn dumplimit_stops_the_dump_native() {
    limit(Engine::Native);
}

fn flush(e: Engine) {
    let dir = run("p_flush", e);
    // The copy made by `$system` right after `$dumpflush` already holds the earlier steps.
    let mid = parse(&read(&dir, "p_flush.mid"));
    let times: Vec<u64> = mid
        .cmds
        .iter()
        .filter_map(|c| if let Cmd::Time(t) = c { Some(*t) } else { None })
        .collect();
    assert_eq!(times, [0, 1, 2], "{e:?}");
    let full = parse(&read(&dir, "p_flush.vcd"));
    assert!(
        full.cmds.iter().any(|c| matches!(c, Cmd::Time(4))),
        "dumping did not go on after $dumpflush"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dumpflush_empties_the_buffer_interp() {
    flush(Engine::Interp);
}

#[test]
fn dumpflush_empties_the_buffer_native() {
    flush(Engine::Native);
}

/// Designs without a golden: the interpreter and native generated code must write the same file
/// (same scopes, variables, value sequence), and it must be a well-formed 21.7.2 file.
fn same_in_both_engines(name: &str) {
    let (i, n) = (run(name, Engine::Interp), run(name, Engine::Native));
    let file = format!("{name}.vcd");
    let (ti, tn) = (read(&i, &file), read(&n, &file));
    let (vi, vn) = (parse(&ti), parse(&tn));
    assert!(
        vi.validate().is_empty(),
        "{name} interp: {:?}",
        vi.validate()
    );
    assert!(
        vn.validate().is_empty(),
        "{name} native: {:?}",
        vn.validate()
    );
    assert!(
        !vi.vars.is_empty() && vi.cmds.len() > 3,
        "{name}: an empty dump\n{ti}"
    );
    assert_eq!(vi.canonical(), vn.canonical(), "{name}: engines differ");
    let _ = std::fs::remove_dir_all(i);
    let _ = std::fs::remove_dir_all(n);
}

#[test]
fn engines_agree_on_a_hierarchy_with_generate_interface_real_event_and_tristate() {
    same_in_both_engines("d_hier");
}

#[test]
fn engines_agree_on_tasks_time_and_signed_values() {
    same_in_both_engines("d_tasks");
}
