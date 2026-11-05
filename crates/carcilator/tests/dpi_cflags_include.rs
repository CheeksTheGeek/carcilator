// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `-CFLAGS -I<rel>`: Verilator runs make in the object directory, so a relative include path in
//! `-CFLAGS` is relative to `-Mdir` (RTLMeter XiangShan: `-CFLAGS -I../cppIncludeFiles`, DPI C++
//! that does `#include "common.h"`).
use std::process::Command;

#[test]
fn relative_cflags_include_is_relative_to_mdir() {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-dpicfl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("inc")).unwrap();
    std::fs::create_dir_all(tmp.join("src")).unwrap();
    std::fs::write(tmp.join("inc/common.h"), "#define SEVEN 7\n").unwrap();
    std::fs::write(
        tmp.join("t.sv"),
        "module t;\n import \"DPI-C\" function int seven();\n \
         initial begin $display(\"s=%0d\", seven()); #1 $finish; end\nendmodule\n",
    )
    .unwrap();
    std::fs::write(
        tmp.join("src/d.cpp"),
        "#include \"svdpi.h\"\n#include \"common.h\"\nextern \"C\" int seven() { return SEVEN; }\n",
    )
    .unwrap();
    // from inside the work dir, `-Mdir obj` and `-I../inc` name `<tmp>/inc` only relative to obj
    std::fs::create_dir_all(tmp.join("w/obj")).unwrap();
    std::fs::rename(tmp.join("inc"), tmp.join("w/inc")).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(tmp.join("w"))
        .env("CARCILATOR_CODEGEN", "native")
        .args([
            "--binary",
            "--build",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "-CFLAGS",
            "-I../inc",
            "../t.sv",
            "../src/d.cpp",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    let r = Command::new(tmp.join("w/obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(out.contains("s=7"), "{out}");
}
