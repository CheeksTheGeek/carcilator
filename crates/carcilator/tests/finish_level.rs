// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IEEE 1800-2023 20.2: `$finish(0)` prints nothing (no finish line, no simulation report); level 1
//! prints the location line. `--verilator-compat` keeps Verilator's report for every level.
use std::process::Command;

fn run(native: bool, flags: &[&str]) -> String {
    run_sv(native, flags, "finish_level0.sv")
}

fn run_sv(native: bool, flags: &[&str], sv: &str) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-finlvl-{}-{}-{}-{}",
            native,
            std::process::id(),
            flags.len(),
            sv
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sv = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sv")
        .join(sv);
    let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    c.current_dir(&tmp).env("LC_ALL", "C");
    if native {
        c.env("CARCILATOR_CODEGEN", "native-only");
    } else {
        c.arg("--interp");
    }
    let b = c
        .args([
            "--binary",
            "-Wno-fatal",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
        ])
        .args(flags)
        .arg(&sv)
        .output()
        .unwrap();
    assert!(
        b.status.success(),
        "build: {}",
        String::from_utf8_lossy(&b.stderr)
    );
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let all = String::from_utf8_lossy(&r.stdout).into_owned() + &String::from_utf8_lossy(&r.stderr);
    let _ = std::fs::remove_dir_all(&tmp);
    all
}

#[test]
fn finish_level_zero_prints_nothing() {
    for native in [false, true] {
        let out = run(native, &[]);
        assert_eq!(out, "before\n", "native={native}");
        let compat = run(native, &["--verilator-compat"]);
        assert!(
            compat.contains("Verilog $finish"),
            "native={native}: {compat}"
        );
        assert!(
            compat.contains("S i m u l a t i o n"),
            "native={native}: {compat}"
        );
    }
}

/// 20.10: `$fatal(0, ...)` prints its message and then terminates without the `$finish`
/// diagnostics (no "Verilog $stop" line, no report); level 1 keeps the location line.
#[test]
fn fatal_level_zero_prints_only_the_message() {
    for native in [false, true] {
        let out = run_sv(native, &[], "fatal_level0.sv");
        assert!(out.contains("%Fatal"), "native={native}: {out}");
        assert!(out.contains("level zero"), "native={native}: {out}");
        assert!(!out.contains("Verilog $stop"), "native={native}: {out}");
        assert!(
            !out.contains("S i m u l a t i o n"),
            "native={native}: {out}"
        );
        let one = run_sv(native, &[], "fatal_level1.sv");
        assert!(one.contains("Verilog $stop"), "native={native}: {one}");
    }
}

/// 20.2: level 1 prints the location and the simulation time, level 2 adds the statistics
/// (wall time, speed, cpu time, memory); the same for `$fatal(1|2)`.
#[test]
fn finish_levels_one_and_two_differ_in_statistics() {
    for native in [false, true] {
        let one = run_sv(native, &[], "finish_level1.sv");
        assert!(one.contains("Verilog $finish"), "native={native}: {one}");
        assert!(one.contains("$finish at"), "native={native}: {one}");
        assert!(!one.contains("walltime"), "native={native}: {one}");
        assert!(!one.contains("allocated"), "native={native}: {one}");
        let two = run_sv(native, &[], "finish_level2.sv");
        assert!(two.contains("Verilog $finish"), "native={native}: {two}");
        assert!(two.contains("walltime"), "native={native}: {two}");
        assert!(two.contains("allocated"), "native={native}: {two}");
        // a bare `$finish` is level 1 (20.2); `--verilator-compat` keeps Verilator's full report
        let bare = run_sv(native, &[], "finish_bare.sv");
        assert!(bare.contains("$finish at"), "native={native}: {bare}");
        assert!(!bare.contains("walltime"), "native={native}: {bare}");
        let compat = run_sv(native, &["--verilator-compat"], "finish_bare.sv");
        assert!(compat.contains("walltime"), "native={native}: {compat}");
        let f1 = run_sv(native, &[], "fatal_level1.sv");
        assert!(f1.contains("Verilog $stop"), "native={native}: {f1}");
        assert!(!f1.contains("walltime"), "native={native}: {f1}");
        let f2 = run_sv(native, &[], "fatal_level2.sv");
        assert!(f2.contains("Verilog $stop"), "native={native}: {f2}");
        assert!(f2.contains("walltime"), "native={native}: {f2}");
    }
}
