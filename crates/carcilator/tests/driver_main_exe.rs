// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `carcilator --interp --exe <driver-generated main>`: the C++ is never compiled; the launcher
//! runs the equivalent built-in main (`carcilator_rt::driver_main`).
use carcilator_rt::driver_main::DriverMain;
use std::process::Command;

fn main_text(clk: bool, timing: bool) -> String {
    DriverMain {
        time_multiplier: 1,
        sim_time: 1100,
        threads: 1,
        debug: false,
        rand_reset: None,
        prefix: "Vt".into(),
        top_name: "top".into(),
        fastclk: false,
        clk,
        timing_loop: timing,
        trace: None,
        savable: None,
        coverage: None,
        benchmark: false,
        step: 1,
    }
    .render()
}

fn run(tag: &str, text: &str, sv: &str) -> (i32, String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-drvmain-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let obj = tmp.join("obj");
    std::fs::create_dir_all(&obj).unwrap();
    std::fs::write(tmp.join("main.cpp"), text).unwrap();
    let sv = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sv")
        .join(sv);
    let bin = env!("CARGO_BIN_EXE_carcilator");
    let b = Command::new(bin)
        .current_dir(&tmp)
        .args([
            "--interp",
            "--exe",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
        ])
        .arg(&sv)
        .arg("../main.cpp")
        .output()
        .unwrap();
    assert!(
        b.status.success(),
        "build: {}",
        String::from_utf8_lossy(&b.stderr)
    );
    assert!(
        obj.join("Vt.mk").exists(),
        "stub makefile for the driver's make step"
    );
    let r = Command::new(obj.join("Vt"))
        .current_dir(&tmp)
        .output()
        .unwrap();
    let out = (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    );
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

#[test]
fn clocked_main_runs_and_names_the_instance_top() {
    let (code, out, err) = run("clk", &main_text(true, false), "drv_top.sv");
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("[10] top.t n=0\n"), "{out}");
    assert!(out.contains("n=2\n"), "{out}");
    assert!(out.contains("Verilog $finish"), "{out}");
    assert!(out.contains("final n=3"), "{out}");
}

#[test]
fn timeout_without_finish_is_fatal() {
    let (code, out, err) = run("timeout", &main_text(false, false), "drv_top.sv");
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        format!("{out}{err}").contains("Timeout; never got a $finish"),
        "{out}{err}"
    );
}

#[test]
fn hand_written_cpp_stays_unsupported() {
    let tmp = std::env::temp_dir().join(format!("carc-drvmain-hand-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("h.cpp"), "int main() { return 0; }\n").unwrap();
    let sv = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sv/drv_top.sv");
    let r = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args(["--interp", "--exe", "-Mdir", "obj"])
        .arg(&sv)
        .arg("h.cpp")
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&r.stderr).contains("cannot run a C++ harness"));
    let _ = std::fs::remove_dir_all(&tmp);
}
