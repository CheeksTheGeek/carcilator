// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI import inputs read straight from design variables (a string and a bit-vector variable of the
//! instance struct) build natively: the wrapper takes `&mut World`, so the place reads must not stay
//! borrowed across the call (Vortex tb.sv `mem_load`/`mem_check`: E0502 in the generated crate).
use std::process::Command;

#[test]
fn input_args_read_from_variables_build_natively() {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-dpiinplace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(
        tmp.join("t.sv"),
        "module t;\n import \"DPI-C\" function int chk(input string f, input bit v, input int a);\n \
         string name; bit verb; int n;\n \
         initial begin name = \"init.bin\"; verb = 1'b1; n = 6; $display(\"r=%0d\", chk(name, verb, n)); \
         #1 $finish; end\nendmodule\n",
    )
    .unwrap();
    std::fs::write(
        tmp.join("d.c"),
        "#include \"svdpi.h\"\nint chk(const char *f, svBit v, int a) { return f[0] == 'i' ? a * 7 + v : -1; }\n",
    )
    .unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .args([
            "--binary", "--build", "--prefix", "Vt", "-Mdir", "obj", "t.sv", "d.c",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    assert!(!log.contains("using the hybrid"), "{log}");
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(out.contains("r=43"), "{out}");
}
