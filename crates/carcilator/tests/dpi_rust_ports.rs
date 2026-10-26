// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Every case of `test_regress_rs/dpi/` (a design, a C DPI file and its Rust DPI port) is built
//! three ways: native code with the C file, native code with the Rust module, and the
//! interpreter with the C file. The three outputs must be identical, the native builds must not
//! fall back to the hybrid generator, and the native binaries must contain no interpreter code.
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_regress_rs/dpi")
}

/// Build and run one configuration; returns the output without the timing lines, plus the build log.
fn run(
    case: &Path,
    work: &Path,
    tag: &str,
    interp: bool,
    dpi: &str,
) -> Result<(String, String), String> {
    let out = work.join(format!("o_{tag}"));
    std::fs::create_dir_all(&out).unwrap();
    let bin = env!("CARGO_BIN_EXE_carcilator");
    let mut cmd = Command::new(bin);
    cmd.current_dir(work);
    if !interp {
        cmd.env("CARCILATOR_CODEGEN", "native");
        cmd.env(
            "CARC_SCHED_DPI_REPORT",
            work.join(format!("sched_{tag}.txt")),
        );
    }
    if case.join("driver").exists() {
        cmd.args(["--cc", "--exe", "--build"]);
    } else {
        cmd.args(["--binary", "--build"]);
    }
    cmd.args(["--prefix", "Vt", "-Mdir"]).arg(&out);
    if interp {
        cmd.arg("--interp");
    }
    if let Ok(top) = std::fs::read_to_string(case.join("top")) {
        cmd.args(["--top-module", top.trim()]);
    }
    cmd.arg(case.join("design.v"));
    if case.join("driver").exists() {
        cmd.arg(root().join("driver_clk_main.cpp"));
    }
    cmd.arg(case.join(dpi));
    let b = cmd.output().expect("run carcilator");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    if !b.status.success() {
        return Err(format!("{tag} build of {case:?} failed:\n{log}"));
    }
    let r = Command::new(out.join("Vt")).output().expect("run model");
    if !r.status.success() {
        return Err(format!("{tag} run of {case:?} failed"));
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let text = text
        .lines()
        .filter(|l| !l.starts_with("- Verilator") && !l.starts_with("- S i m"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok((text, log))
}

fn interpreter_symbols(bin: &Path) -> Option<usize> {
    let o = Command::new("nm").arg(bin).output().ok()?;
    Some(
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter(|l| l.contains("carc_interp"))
            .count(),
    )
}

#[test]
fn rust_dpi_ports_match_c_native_and_interp() {
    let mut cases: Vec<PathBuf> = std::fs::read_dir(root())
        .expect("test_regress_rs/dpi")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("dpi.rs").exists())
        .collect();
    cases.sort();
    assert!(cases.len() >= 18, "expected at least 18 ports");
    let tmp = std::env::temp_dir().join(format!("carc-dpi-ports-{}", std::process::id()));
    let mut bad = Vec::new();
    for case in &cases {
        let name = case.file_name().unwrap().to_string_lossy().to_string();
        let work = tmp.join(&name);
        std::fs::create_dir_all(&work).unwrap();
        let runs = (|| {
            Ok::<_, String>((
                run(case, &work, "nc", false, "dpi.c")?,
                run(case, &work, "nr", false, "dpi.rs")?,
                run(case, &work, "ic", true, "dpi.c")?,
            ))
        })();
        let ((nc, nc_log), (nr, nr_log), (ic, _)) = match runs {
            Ok(r) => r,
            Err(e) => {
                bad.push(format!("{name}: {e}"));
                let _ = std::fs::remove_dir_all(&work);
                continue;
            }
        };
        if nc != ic || nr != ic {
            bad.push(format!(
                "{name}: outputs differ\n--c--\n{nc}\n--rs--\n{nr}\n--interp--\n{ic}"
            ));
        }
        for (t, l) in [("c", &nc_log), ("rs", &nr_log)] {
            if l.contains("using the hybrid") {
                bad.push(format!(
                    "{name}: native-{t} fell back to the hybrid generator:\n{l}"
                ));
            }
        }
        // A case with a `static` file lists what the schedule report must contain.
        if let Ok(want) = std::fs::read_to_string(case.join("static")) {
            for t in ["nc", "nr"] {
                let rep = std::fs::read_to_string(work.join(format!("sched_{t}.txt")))
                    .unwrap_or_default();
                if !rep.contains(want.trim()) || !rep.contains("calling=") {
                    bad.push(format!(
                        "{name}: {t} schedule report lacks `{}`: {rep}",
                        want.trim()
                    ));
                }
            }
        }
        for t in ["nc", "nr"] {
            let n = interpreter_symbols(&work.join(format!("o_{t}/Vt")));
            if n.is_some_and(|n| n != 0) {
                bad.push(format!(
                    "{name}: {t} binary has interpreter symbols ({n:?})"
                ));
            }
        }
        let _ = std::fs::remove_dir_all(&work);
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
