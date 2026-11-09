// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The regression driver's `--exe ../obj_vlt/<t>/V<t>__main.cpp` form, for a test whose top file also
//! lives in the object directory (`test.top_filename = test.obj_dir + "/x.v"`): the main is not
//! found relative to the cwd, nor to `-Mdir`, nor to the source's directory. Carcilator used to
//! treat that as "no harness to build", exit 0 and write no `V<t>.mk`, so the driver's `make`
//! died with "Vt.mk: No such file". A command that builds nothing must also say so.
use carcilator_rt::driver_main::DriverMain;
use std::process::{Command, Output};

fn scratch(tag: &str) -> std::path::PathBuf {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-exemain-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("obj_vlt/t")).unwrap();
    std::fs::write(
        tmp.join("obj_vlt/t/t.v"),
        "module t; initial begin $write(\"hi\\n\"); $finish; end endmodule\n",
    )
    .unwrap();
    tmp
}

fn driver_main() -> String {
    DriverMain {
        time_multiplier: 1,
        sim_time: 1100,
        threads: 1,
        debug: false,
        rand_reset: None,
        prefix: "Vt".into(),
        top_name: "top".into(),
        fastclk: false,
        clk: false,
        timing_loop: false,
        trace: None,
        savable: None,
        coverage: None,
        benchmark: false,
        step: 1,
    }
    .render()
}

/// `-cc --exe <main>` under the native generator; the check file avoids a full build.
fn run(tmp: &std::path::Path, main: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .env("CARCILATOR_NATIVE_CHECK", tmp.join("check.tsv"))
        .args(["--prefix", "Vt", "-cc", "-Mdir", "obj_vlt/t", "--exe", main])
        .arg("obj_vlt/t/t.v")
        .output()
        .unwrap()
}

#[test]
fn main_in_object_dir_found_through_dotdot_path() {
    let tmp = scratch("found");
    std::fs::write(tmp.join("obj_vlt/t/Vt__main.cpp"), driver_main()).unwrap();
    let o = run(&tmp, "../obj_vlt/t/Vt__main.cpp");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let mk = tmp.join("obj_vlt/t/Vt.mk").exists();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(o.status.success(), "{err}");
    assert!(mk, "stub Vt.mk for the driver's make step: {err}");
}

#[test]
fn missing_exe_file_fails_loudly() {
    let tmp = scratch("missing");
    let o = run(&tmp, "../obj_vlt/t/nothing__main.cpp");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(!o.status.success(), "silent success building nothing");
    assert!(err.contains("nothing__main.cpp"), "{err}");
}
