// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--lib-create` end to end: the library crate builds with cargo (through the stub makefile's
//! `--carc-lib-build`), exports the DPI C ABI of Verilator's protected library, and a C program
//! linked with `lib<name>.a` drives the model through it (create, combo_update, seq_update,
//! final). Needs `cc`, `make` and the offline cargo registry, as every native build does.

use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let base = std::env::var_os("CARC_TEST_TMP")
        .or_else(|| std::env::var_os("TMPDIR"))
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let d = base.join(format!("carc-libcreate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().expect("spawn");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{cmd:?} failed:\n{text}");
    text
}

fn carcilator() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    c.env("CARCILATOR_CODEGEN", "native-only");
    if let Some(t) = std::env::var_os("CARCILATOR_TARGET_DIR") {
        c.env("CARCILATOR_TARGET_DIR", t);
    }
    c
}

const DESIGN: &str = "module cnt(input clk, input [7:0] inc, output reg [7:0] q, output [7:0] dbl);
  always @(posedge clk) q <= q + inc;
  assign dbl = inc << 1;
endmodule
";

const DRIVER: &str = r#"
#include <stdio.h>
#include <stdint.h>
typedef struct { uint32_t aval, bval; } svLogicVecVal;
extern void cnt_protectlib_check_hash(int);
extern void* cnt_protectlib_create(const char*);
extern long long cnt_protectlib_combo_update(void*, const svLogicVecVal* inc, svLogicVecVal* q, svLogicVecVal* dbl);
extern long long cnt_protectlib_seq_update(void*, unsigned char clk, svLogicVecVal* q, svLogicVecVal* dbl);
extern void cnt_protectlib_final(void*);
int main(void) {
    void* h = cnt_protectlib_create("top.u");
    svLogicVecVal inc = {3, 0}, q = {0xff, 0}, dbl = {0xff, 0};
    long long s0 = cnt_protectlib_combo_update(h, &inc, &q, &dbl);
    printf("combo q=%u dbl=%u\n", q.aval, dbl.aval);
    long long s1 = cnt_protectlib_seq_update(h, 0, &q, &dbl);
    long long s2 = cnt_protectlib_seq_update(h, 1, &q, &dbl);
    printf("seq q=%u dbl=%u\n", q.aval, dbl.aval);
    cnt_protectlib_final(h);
    printf("seqnums %lld %lld %lld\n", s0, s1, s2);
    return 0;
}
"#;

#[test]
fn library_builds_and_serves_the_dpi_c_abi() {
    let dir = scratch("abi");
    let mdir = dir.join("obj");
    std::fs::write(dir.join("cnt.sv"), DESIGN).expect("design");
    run(carcilator().current_dir(&dir).args([
        "-cc",
        "--two-state",
        "--prefix",
        "Vcnt",
        "-Mdir",
        "obj",
        "--lib-create",
        "cnt",
        "cnt.sv",
    ]));
    // Verilation alone writes the wrapper and the stub makefile, not the library.
    let wrapper = std::fs::read_to_string(mdir.join("cnt.sv")).expect("wrapper");
    assert!(wrapper.contains("module cnt ("), "{wrapper}");
    assert!(wrapper.contains("cnt_protectlib_seq_update"), "{wrapper}");
    assert!(!mdir.join("libcnt.a").exists());
    // `make` builds it: cargo behind the makefile.
    run(Command::new("make")
        .args(["-C"])
        .arg(&mdir)
        .args(["-f", "Vcnt.mk", "libcnt.a"]));
    for f in ["libcnt.a", "libcnt.so", "libcnt.rlib"] {
        assert!(mdir.join(f).exists(), "{f} missing");
    }
    // The shared object exports the six functions of the protected-library ABI.
    let nm = run(Command::new("nm").arg("-D").arg(mdir.join("libcnt.so")));
    for f in [
        "check_hash",
        "create",
        "combo_update",
        "seq_update",
        "combo_ignore",
        "final",
    ] {
        assert!(
            nm.contains(&format!("cnt_protectlib_{f}")),
            "{f} not exported:\n{nm}"
        );
    }
    // A C program drives the model: combinational outputs at once, registered ones at the edge.
    std::fs::write(dir.join("drive.c"), DRIVER).expect("driver");
    let exe = dir.join("drive");
    run(Command::new("cc")
        .arg(dir.join("drive.c"))
        .arg(mdir.join("libcnt.a"))
        .args(["-lpthread", "-ldl", "-lm", "-o"])
        .arg(&exe));
    let out = run(&mut Command::new(&exe));
    assert!(out.contains("combo q=0 dbl=6"), "{out}");
    assert!(out.contains("seq q=3 dbl=6"), "{out}");
    // Sequence numbers grow with every call, so the wrapper can pick the newer result.
    assert!(out.contains("seqnums 0 1 2"), "{out}");
    let _ = std::fs::remove_dir_all(Path::new(&dir));
}

/// `%m` prints instance names: a plain library shows the inner instance's name, a protected one
/// only its keyed hash (`--protect-lib` implies `--protect-ids`), and the wrapper carries the hash
/// that ties it to the library.
#[test]
fn protect_lib_hashes_inner_names_and_checks_the_wrapper_hash() {
    let design = "module inner; initial $display(\"scope=%m\"); endmodule
module cnt(input clk, input [7:0] inc, output reg [7:0] q, output [7:0] dbl);
  inner u_inner_secret ();
  always @(posedge clk) q <= q + inc;
  assign dbl = inc << 1;
endmodule
";
    let mut shown = Vec::new();
    for (tag, flags) in [
        ("plain", vec!["--lib-create", "cnt"]),
        (
            "protected",
            vec!["--protect-lib", "cnt", "--protect-key", "secret-key"],
        ),
    ] {
        let dir = scratch(tag);
        let mdir = dir.join("obj");
        std::fs::write(dir.join("cnt.sv"), design).expect("design");
        let mut args = vec![
            "-cc",
            "--two-state",
            "--prefix",
            "Vcnt",
            "-Mdir",
            "obj",
            "--build",
            "--top-module",
            "cnt",
        ];
        args.extend(flags);
        args.push("cnt.sv");
        run(carcilator().current_dir(&dir).args(args));
        let wrapper = std::fs::read_to_string(mdir.join("cnt.sv")).expect("wrapper");
        assert!(
            wrapper.contains("localparam int protectlib_hash__V"),
            "{wrapper}"
        );
        assert!(
            wrapper.contains("cnt_protectlib_check_hash(protectlib_hash__V)"),
            "{wrapper}"
        );
        std::fs::write(dir.join("drive.c"), DRIVER).expect("driver");
        let exe = dir.join("drive");
        run(Command::new("cc")
            .arg(dir.join("drive.c"))
            .arg(mdir.join("libcnt.a"))
            .args(["-lpthread", "-ldl", "-lm", "-o"])
            .arg(&exe));
        shown.push(run(&mut Command::new(&exe)));
        let _ = std::fs::remove_dir_all(&dir);
    }
    let (plain, protected) = (&shown[0], &shown[1]);
    assert!(plain.contains("scope=top.u.u_inner_secret"), "{plain}");
    assert!(protected.contains("scope=top.u.PS"), "{protected}");
    assert!(!protected.contains("u_inner_secret"), "{protected}");
}

#[test]
fn inout_and_unpacked_ports_are_refused_with_a_clear_error() {
    let dir = scratch("refuse");
    std::fs::write(
        dir.join("io.sv"),
        "module io(inout wire z, output logic [1:0] a [2]); assign a[0] = 0; assign a[1] = 1; endmodule\n",
    )
    .expect("design");
    let out = carcilator()
        .current_dir(&dir)
        .args(["-cc", "-Mdir", "obj", "--lib-create", "io", "io.sv"])
        .output()
        .expect("spawn");
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("%Error-UNSUPPORTED") && text.contains("--lib-create"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The rlib half of the library: the generated crate is a Cargo dependency, and `V<top>` is the
/// model type a Rust main instantiates in its own context, with no DPI and no wrapper involved.
#[test]
fn rust_main_drives_the_library_crate_as_a_dependency() {
    let dir = scratch("rustapi");
    std::fs::write(dir.join("cnt.sv"), DESIGN).expect("design");
    run(carcilator().current_dir(&dir).args([
        "-cc",
        "--two-state",
        "--prefix",
        "Vcnt",
        "-Mdir",
        "obj",
        "--lib-create",
        "cnt",
        "--build",
        "cnt.sv",
    ]));
    assert!(dir.join("obj/libcnt.rlib").exists());
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let rt = manifest_dir.join("../carcilator-rt");
    let krate = std::fs::canonicalize(dir.join("obj/.Vcnt_rsn/c/n_top")).expect("lib crate");
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("src")).expect("app dir");
    std::fs::write(
        app.join("Cargo.toml"),
        format!(
            "[package]\nname = \"app\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n\n[dependencies]\ncarcilator-rt = {{ path = {:?} }}\ncnt = {{ package = \"n_top\", path = {:?} }}\n",
            std::fs::canonicalize(&rt).expect("rt").display().to_string(),
            krate.display().to_string()
        ),
    )
    .expect("app manifest");
    std::fs::write(
        app.join("src/main.rs"),
        r#"use carcilator_rt::model::{ContextRef, PortAccess, VerilatedModel};
fn main() {
    let ctx = ContextRef::new();
    let mut m = cnt::Vcnt::with_name(&ctx, "top.u");
    m.port_mut("inc").unwrap()[0] = 5;
    m.port_mut("clk").unwrap()[0] = 0;
    m.eval();
    assert_eq!(m.port("dbl").unwrap()[0], 10);
    m.port_mut("clk").unwrap()[0] = 1;
    m.eval();
    println!("q={} dbl={}", m.port("q").unwrap()[0], m.port("dbl").unwrap()[0]);
}
"#,
    )
    .expect("app main");
    if let Ok(lock) = std::fs::read(manifest_dir.join("../../Cargo.lock")) {
        std::fs::write(app.join("Cargo.lock"), lock).expect("lock");
    }
    let mut cargo = Command::new("cargo");
    cargo
        .args([
            "run",
            "--release",
            "--offline",
            "--quiet",
            "--manifest-path",
        ])
        .arg(app.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", dir.join("app-target"));
    let out = run(&mut cargo);
    assert!(out.contains("q=5 dbl=10"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// t_multitop_inst_name_*: a library with no ports and no static unit (only an `initial`) has no
/// static partition to plan; the `V<top>` class the C ABI wraps must still be generated (the
/// build used to die with "cannot find type ContextRef / Vsub").
#[test]
fn portless_initial_only_library_still_gets_its_model() {
    let dir = scratch("portless");
    let mdir = dir.join("obj");
    std::fs::write(
        dir.join("sub.sv"),
        "module sub;\n  initial $display(\"In '%m'\");\nendmodule\n",
    )
    .expect("design");
    run(carcilator().current_dir(&dir).args([
        "-cc",
        "--prefix",
        "Vlib_sub",
        "-Mdir",
        "obj",
        "--lib-create",
        "sub",
        "--top-module",
        "sub",
        "sub.sv",
    ]));
    run(Command::new("make")
        .args(["-C"])
        .arg(&mdir)
        .args(["-f", "Vlib_sub.mk", "libsub.a"]));
    assert!(mdir.join("libsub.a").exists(), "libsub.a missing");
    let _ = std::fs::remove_dir_all(Path::new(&dir));
}
