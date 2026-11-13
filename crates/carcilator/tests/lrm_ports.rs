// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IEEE 1800-2023 clause 21.7.3: `$dumpports`, `$dumpportsoff`, `$dumpportson`, `$dumpportsall`,
//! `$dumpportslimit` and `$dumpportsflush` write an extended VCD of the ports of the named
//! instances. Every probe under `tests/lrm/21.7/q_*.sv` runs in the interpreter and in native
//! generated code with `--four-state`; the file, minus its tool-defined `$date` and `$version`
//! sections, must equal `<probe>.golden`, which is written from the LRM text (the example of
//! 21.7.4.4, Syntax 21-27 to 21-29 and the state character tables of 21.7.4.3.1).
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

fn run(name: &str, e: Engine) -> PathBuf {
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-lrmports-{name}-{e:?}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::copy(probe_dir().join(format!("{name}.sv")), tmp.join("t.sv")).unwrap();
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

/// The file without its `$date` and `$version` sections.
fn normalized(text: &str) -> String {
    let mut out = String::new();
    let mut skip = false;
    for l in text.lines() {
        if l == "$date" || l == "$version" {
            skip = true;
        }
        if !skip {
            out.push_str(l);
            out.push('\n');
        }
        if skip && l == "$end" {
            skip = false;
        }
    }
    out
}

fn check(name: &str, e: Engine, file: &str) {
    let dir = run(name, e);
    let text = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|x| panic!("{file}: {x}"));
    // 21.7.4.1: the version section records the $dumpports call
    assert!(
        text.contains("$dumpports("),
        "{name} {e:?}: no call in $version\n{text}"
    );
    assert!(
        text.starts_with("$date\n"),
        "{name} {e:?}: no $date\n{text}"
    );
    let golden = std::fs::read_to_string(probe_dir().join(format!("{name}.golden"))).unwrap();
    assert_eq!(normalized(&text), golden, "{name} {e:?}\n{text}");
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

probe!(q_basic, q_ctl, q_multi);

#[test]
fn default_scope_and_file_interp() {
    check("q_default", Engine::Interp, "dumpports.vcd");
}

#[test]
fn default_scope_and_file_native() {
    check("q_default", Engine::Native, "dumpports.vcd");
}

fn limit(e: Engine) {
    let dir = run("q_limit", e);
    let text = std::fs::read_to_string(dir.join("q_limit.vcd")).unwrap();
    let last = text.rfind("$comment").expect("limit comment");
    assert!(
        text[last..].to_lowercase().contains("limit"),
        "{e:?}\n{text}"
    );
    assert!(
        text.len() <= 400 + 60,
        "{e:?}: {} bytes\n{text}",
        text.len()
    );
    // the 20 toggles did not all get in
    assert!(!text.contains("\n#20\n"), "{e:?}\n{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn portslimit_stops_the_dump_interp() {
    limit(Engine::Interp);
}

#[test]
fn portslimit_stops_the_dump_native() {
    limit(Engine::Native);
}

fn both(e: Engine) {
    let dir = run("q_both", e);
    let ports = std::fs::read_to_string(dir.join("q_both_ports.vcd")).unwrap();
    assert!(
        ports.contains("$var port 1 <0 a $end") && ports.contains("$vcdclose #4 $end"),
        "{ports}"
    );
    let vars = std::fs::read_to_string(dir.join("q_both_vars.vcd")).unwrap();
    assert!(
        vars.contains("$var wire 1") || vars.contains("$var reg 1"),
        "{vars}"
    );
    assert!(!vars.contains("$var port"), "{vars}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dumpvars_and_dumpports_together_interp() {
    both(Engine::Interp);
}

#[test]
fn dumpvars_and_dumpports_together_native() {
    both(Engine::Native);
}
