// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A DPI import with a `ref` argument (t_compiler_include_dpi) is built natively, with no hybrid
//! fallback, and the C function's write through the pointer reaches the SV variable.
use std::process::Command;

#[test]
fn ref_argument_is_written_back_natively() {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-dpiref-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(
        tmp.join("t.sv"),
        "module t;\n import \"DPI-C\" function void setit(input int a, ref int o);\n int x;\n \
         initial begin x = 1; setit(5, x); $display(\"x=%0d\", x); #1 $finish; end\nendmodule\n",
    )
    .unwrap();
    std::fs::write(
        tmp.join("d.c"),
        "#include \"svdpi.h\"\nvoid setit(int a, int *o) { *o = a * 7; }\n",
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
    assert!(out.contains("x=35"), "{out}");
}
