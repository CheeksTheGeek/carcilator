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

/// t_vpi_lib_name: the `--exe` file is a one-line wrapper that `#include`s the test's C++ by
/// absolute path; the `main` is in the included file.
#[test]
fn main_behind_an_include_wrapper_is_a_main() {
    let tmp = scratch("wrapper");
    let real = tmp.join("real.cpp");
    std::fs::write(&real, "int main(int, char**) { return 0; }\n").unwrap();
    std::fs::write(
        tmp.join("obj_vlt/t/Vt__main.cpp"),
        format!("#include \"{}\"\n", real.display()),
    )
    .unwrap();
    let o = run(&tmp, "../obj_vlt/t/Vt__main.cpp");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let mk = tmp.join("obj_vlt/t/Vt.mk").exists();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(o.status.success(), "{err}");
    assert!(mk, "stub Vt.mk: {err}");
}

/// `--exe` files without any `main` and no generated driver main: nothing can be built.
#[test]
fn exe_without_any_main_fails_loudly() {
    let tmp = scratch("nomain");
    std::fs::write(
        tmp.join("obj_vlt/t/lib.cpp"),
        "int helper() { return 1; }\n",
    )
    .unwrap();
    let o = run(&tmp, "../obj_vlt/t/lib.cpp");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(!o.status.success(), "silent success building nothing");
    assert!(err.contains("main"), "{err}");
}

/// t_dpi_arg_*_unpack: a comment saying "imported" before an `import "DPI-C"` made the header
/// writer emit `extern void =();`.
#[test]
fn dpi_header_has_no_bogus_prototype() {
    let tmp = scratch("dpihdr");
    std::fs::write(
        tmp.join("obj_vlt/t/t.v"),
        "module t;\n  //====\n  // Invoke all imported functions\n  //====\n\n  import \"DPI-C\" context function void chk();\n  initial begin chk(); $finish; end\nendmodule\n",
    )
    .unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args([
            "--prefix",
            "Vt",
            "-cc",
            "-Mdir",
            "obj_vlt/t",
            "--dpi-hdr-only",
            "obj_vlt/t/t.v",
        ])
        .output()
        .unwrap();
    let hdr = std::fs::read_to_string(tmp.join("obj_vlt/t/Vt__Dpi.h")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(hdr.contains("extern void chk();"), "{hdr}");
    assert!(!hdr.contains("="), "{hdr}");
}

/// `--interp -cc --exe --main` (t_class_nested, t_mailbox_notiming, ...): Verilator generates the
/// main, the driver then runs `make ... <prefix>` which includes `<prefix>.mk`. The interpreter
/// wrote the launcher but not the stub makefile, so `make` died with "Vt.mk: No such file".
#[test]
fn interp_exe_main_writes_the_stub_makefile() {
    let tmp = scratch("interpmain");
    let o = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args([
            "--interp",
            "--prefix",
            "Vt",
            "-cc",
            "-Mdir",
            "obj_vlt/t",
            "--exe",
            "--main",
            "obj_vlt/t/t.v",
        ])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let (mk, exe) = (
        tmp.join("obj_vlt/t/Vt.mk").exists(),
        tmp.join("obj_vlt/t/Vt").exists(),
    );
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(o.status.success(), "{err}");
    assert!(exe, "launcher missing");
    assert!(mk, "stub Vt.mk for the driver's make step");
}

/// t_sys_readmem_bad_*: `$readmem` errors are `VL_FATAL` (print, `Aborting...`, `exit(1)`): the
/// statements after the call never run. The interpreter used to let the rest of the process run
/// on to `$finish`.
#[test]
fn interp_readmem_error_aborts_at_once() {
    let tmp = scratch("readmem");
    std::fs::write(tmp.join("m.mem"), "@0\n01\n@5\n02\n").unwrap();
    std::fs::write(
        tmp.join("t.sv"),
        "module t;\n  reg [7:0] m [0:1];\n  initial begin\n    $readmemh(\"m.mem\", m);\n    $write(\"AFTER\\n\");\n    $finish;\n  end\nendmodule\n",
    )
    .unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args([
            "--interp",
            "--binary",
            "--verilator-compat", // Verilator's fatal; the LRM run drops the word and goes on (21.4)
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "t.sv",
        ])
        .output()
        .unwrap();
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    let r = Command::new(tmp.join("obj/Vt"))
        .current_dir(&tmp)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned() + &String::from_utf8_lossy(&r.stderr);
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(r.status.code(), Some(1), "{out}");
    assert!(
        out.contains("beyond bounds of array\nAborting...\n"),
        "{out}"
    );
    assert!(!out.contains("AFTER"), "{out}");
}

/// LRM 21.3.1: a file descriptor with bit 31 set names one stream: `32'h8000_0001` is stdout and
/// `32'h8000_0002` stderr (t_display_mcd). The interpreter dropped writes to them.
#[test]
fn interp_fwrite_to_standard_stream_descriptors() {
    let tmp = scratch("fdstd");
    std::fs::write(
        tmp.join("t.sv"),
        "module t;\n  initial begin\n    $fwrite(32'h8000_0001, \"To stdout\\n\");\n    $fwrite(32'h8000_0002, \"To stderr\\n\");\n    $finish;\n  end\nendmodule\n",
    )
    .unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args([
            "--interp", "--binary", "--prefix", "Vt", "-Mdir", "obj", "t.sv",
        ])
        .output()
        .unwrap();
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    let r = Command::new(tmp.join("obj/Vt"))
        .current_dir(&tmp)
        .output()
        .unwrap();
    let (out, err) = (
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    );
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(out.contains("To stdout\n"), "stdout: {out}");
    assert!(err.contains("To stderr\n"), "stderr: {err}");
}

/// t_tri_array: a design error must be reported as itself even though the driver's `--exe` main
/// was never generated (the error stops Verilator before it writes one).
#[test]
fn design_error_wins_over_missing_exe_file() {
    let tmp = scratch("errwins");
    std::fs::write(
        tmp.join("obj_vlt/t/t.v"),
        "module Pad(inout pad, input ena, input data);\n  assign pad = ena ? data : 1'bz;\nendmodule\nmodule t(input clk);\n  tri pad[3:0];\n  wire [3:0] d = 4'h5, e = 4'h3;\n  for (genvar g = 0; g < 4; ++g) begin : gp\n    Pad p1(.pad(pad[g]), .ena(e[g]), .data(d[g]));\n    Pad p0(.pad(pad[g]), .ena(!e[g]), .data(!d[g]));\n  end\nendmodule\n",
    )
    .unwrap();
    let o = run(&tmp, "../obj_vlt/t/missing__main.cpp");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(!o.status.success(), "{err}");
    assert!(err.contains("UNSUPPORTED"), "{err}");
    assert!(!err.contains("--exe file"), "{err}");
}
