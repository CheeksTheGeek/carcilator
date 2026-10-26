// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! COMBDLY on a non-blocking assignment whose left-hand side comes from a macro defined in an
//! included header: the raw offset is into the macro expansion buffer, so it must not be used
//! to index the including file (RTLMeter Vortex panicked on a `©` in a license header).
use std::process::Command;

#[test]
fn combdly_lhs_from_header_macro() {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-lint-macro-lhs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("m.vh"), "`define SETQ(v) qqq <= v\n").unwrap();
    // Byte 3 of t.sv is inside a two-byte `©`: the end of `qqq` in the expansion buffer.
    let sv = format!(
        "//{}\n`include \"m.vh\"\nmodule t(input logic [3:0] d, output logic [3:0] q);\n  \
         logic [3:0] qqq;\n  always_comb begin\n    `SETQ(d);\n  end\n  assign q = qqq;\nendmodule\n",
        "©".repeat(40)
    );
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args(["--lint-only", "-Wall", "t.sv"])
        .output()
        .unwrap();
    let err =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(!err.contains("panicked"), "{err}");
    assert!(err.contains("%Warning-COMBDLY: t.sv:6:5:"), "{err}");
}
