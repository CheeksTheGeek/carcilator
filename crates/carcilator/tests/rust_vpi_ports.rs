// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Rust testbenches that drive a native model through the Rust API only (`ContextRef`,
//! `VerilatedModel`, `carcilator_vpi::sim`), the way Verilator's C++ `main` + VPI library does.
//!
//! Each case under `test_regress_rs/vpi/<case>/` is a Verilator test: `design.v` (the original
//! `t/<test>.v`), `expected.txt` (stdout of the reference Verilator run of the original test,
//! `LC_ALL=C`), and the port `test_regress_rs/t/rsvpi_<case>.rs`. The case is built with
//! `--exe --vpi` and the native generator (no interpreter, no C++ main, no C VPI library) and
//! its output must equal `expected.txt`.
//!
//! The `cases` file lists `<case> <original test> [extra carcilator args...]`.
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_regress_rs/vpi")
}

struct Case {
    name: String,
    test: String,
    args: Vec<String>,
}

fn cases() -> Vec<Case> {
    let text = std::fs::read_to_string(root().join("cases")).expect("test_regress_rs/vpi/cases");
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut w = l.split_whitespace().map(str::to_owned);
            Case {
                name: w.next().unwrap(),
                test: w.next().expect("original test name"),
                args: w.collect(),
            }
        })
        .collect()
}

/// Build and run one case; returns (stdout+stderr of the run, build log).
fn run(c: &Case, work: &Path) -> Result<(String, String), String> {
    let case = root().join(&c.name);
    // The design is compiled as `t/<test>.v` so the `$finish` location reads like the reference's.
    let t = work.join("t");
    std::fs::create_dir_all(&t).unwrap();
    std::fs::copy(case.join("design.v"), t.join(format!("{}.v", c.test))).unwrap();
    let stem = format!("rsvpi_{}", c.name);
    std::fs::write(
        work.join(format!("{stem}.cpp")),
        "// placeholder: the testbench is test_regress_rs/t/{stem}.rs\n",
    )
    .unwrap();
    let out = work.join("obj");
    std::fs::create_dir_all(&out).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(work)
        .env("CARCILATOR_CODEGEN", "native")
        .args([
            "--cc",
            "--exe",
            "--build",
            "--vpi",
            "--no-l2name",
            "--prefix",
            "Vt",
            "-Mdir",
        ])
        .arg(&out)
        .args(&c.args)
        .arg(format!("t/{}.v", c.test))
        .arg(format!("{stem}.cpp"));
    let b = cmd.output().expect("run carcilator");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    if !b.status.success() {
        return Err(format!("{}: build failed:\n{log}", c.name));
    }
    let r = Command::new(out.join("Vt"))
        .current_dir(work)
        .output()
        .expect("run model");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    if !r.status.success() {
        return Err(format!("{}: run failed ({}):\n{text}", c.name, r.status));
    }
    Ok((norm(&text), log))
}

/// Drop the run-time statistics (wall time, speed, memory) that differ between runs, and
/// `VerilatedVpi::dumpCbs` debug lines (`-V{t1,N}- vpi: ...`, internal ids and a sequence
/// counter; the Rust API has no `dumpCbs`), and the `__VforceEn`/`__VforceVal` variables
/// Verilator adds for a `forceable` signal.
fn norm(text: &str) -> String {
    text.lines()
        .filter(|l| {
            !l.starts_with("- Verilator:")
                && !l.starts_with("- S i m")
                && !l.starts_with("-V{")
                // Verilator's own helper variables of a `forceable` signal
                && !l.contains("__Vforce")
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

/// A VCD reduced to what a waveform compare checks: the signal names (leaf, width, type) and,
/// per time, every value change by signal. Id codes, scope names and alias layout differ
/// between writers and are dropped.
fn canon_vcd(text: &str) -> String {
    let mut names: std::collections::HashMap<String, std::collections::BTreeSet<String>> =
        std::collections::HashMap::new();
    let mut out = String::new();
    let mut in_defs = true;
    let mut changes: Vec<String> = Vec::new();
    let flush = |out: &mut String, changes: &mut Vec<String>| {
        changes.sort();
        changes.dedup();
        for c in changes.drain(..) {
            out.push_str(&c);
            out.push('\n');
        }
    };
    for l in text.lines() {
        if in_defs {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w.first() == Some(&"$var") && w.len() >= 6 {
                // $var <type> <width> <id> <name> [range] $end
                names
                    .entry(w[3].to_owned())
                    .or_default()
                    .insert(format!("{} {} {}", w[4], w[1], w[2]));
            } else if w.first() == Some(&"$enddefinitions") {
                in_defs = false;
                let mut all: Vec<String> = names
                    .values()
                    .map(|s| s.iter().cloned().collect::<Vec<_>>().join(" | "))
                    .collect();
                all.sort();
                out.push_str(&all.join("\n"));
                out.push('\n');
            }
            continue;
        }
        if l.is_empty() {
            continue;
        }
        if l.starts_with('#') {
            flush(&mut out, &mut changes);
            out.push_str(l);
            out.push('\n');
            continue;
        }
        // "b0101 id", "r1.5 id", or "1id"
        let (val, id) = if l.starts_with(['b', 'r']) {
            l.split_once(' ').unwrap_or((l, ""))
        } else {
            l.split_at(1)
        };
        let name = names
            .get(id)
            .map(|s| s.iter().cloned().collect::<Vec<_>>().join(" | "))
            .unwrap_or_else(|| format!("?{id}"));
        changes.push(format!("{name} = {val}"));
    }
    flush(&mut out, &mut changes);
    out
}

fn interpreter_symbols(bin: &Path) -> usize {
    let o = Command::new("nm").arg(bin).output().expect("nm");
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter(|l| l.contains("carc_interp"))
        .count()
}

#[test]
fn rust_vpi_ports_match_the_reference_verilator() {
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-rsvpi-{}", std::process::id()));
    let mut bad = Vec::new();
    let all = cases();
    assert!(!all.is_empty());
    for c in &all {
        let work = tmp.join(&c.name);
        std::fs::create_dir_all(&work).unwrap();
        match run(c, &work) {
            Err(e) => bad.push(e),
            Ok((got, log)) => {
                let want = norm(
                    &std::fs::read_to_string(root().join(&c.name).join("expected.txt"))
                        .expect("expected.txt"),
                );
                if got != want {
                    bad.push(format!(
                        "{}: output differs\n--- got ---\n{got}\n--- want ---\n{want}",
                        c.name
                    ));
                }
                // A case that writes a waveform lists the reference's in `expected.vcd`.
                let want_vcd = root().join(&c.name).join("expected.vcd");
                if want_vcd.exists() {
                    let got_vcd = std::fs::read_to_string(work.join("obj/trace.vcd"))
                        .unwrap_or_else(|e| format!("<no trace.vcd: {e}>"));
                    let want_vcd = std::fs::read_to_string(want_vcd).unwrap();
                    if canon_vcd(&got_vcd) != canon_vcd(&want_vcd) {
                        bad.push(format!(
                            "{}: waveform differs\n--- got ---\n{got_vcd}\n--- want ---\n{want_vcd}",
                            c.name
                        ));
                    }
                }
                if log.contains("using the hybrid") {
                    bad.push(format!("{}: fell back to the hybrid generator", c.name));
                }
                let n = interpreter_symbols(&work.join("obj/Vt"));
                if n != 0 {
                    bad.push(format!("{}: binary has {n} interpreter symbols", c.name));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&work);
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
