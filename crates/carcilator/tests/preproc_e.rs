// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `-P -E`: the preprocessed text goes to stdout, the design is not elaborated (sv-tests
//! 22.5.1 macros with empty arguments, 22.11 unknown pragmas, 22.5.1 redefining a directive).
use std::process::Command;

fn run_e(name: &str, src: &str) -> (i32, String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-preproc-e-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args(["-P", "-E", "t.sv"])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn macro_with_empty_actual_argument_expands() {
    let (rc, out, err) = run_e(
        "empty-arg",
        "`define MACRO1(a=5,b=\"B\",c) initial $display(a,,b,,c);\nmodule top ();\n`MACRO1 ( 1 , , 3 )\nendmodule\n",
    );
    assert_eq!(rc, 0, "{err}");
    assert!(out.contains("initial $display(1,,\"B\",,3);"), "{out}");
    assert!(out.contains("module top ();"), "{out}");
}

#[test]
fn unknown_pragma_is_accepted() {
    let (rc, out, err) = run_e(
        "pragma",
        "`pragma pragma_name \"pragma_value\"\nmodule top; endmodule\n",
    );
    assert_eq!(rc, 0, "{err}");
    assert!(out.contains("module top; endmodule"), "{out}");
}

#[test]
fn redefining_a_directive_is_an_error() {
    let (rc, _out, err) = run_e(
        "redef",
        "`define define \"illegal\"\nmodule top; endmodule\n",
    );
    assert_eq!(rc, 1, "{err}");
}

#[test]
fn preprocessing_does_not_elaborate() {
    // The undeclared identifier is an elaboration error, not a preprocessing one.
    let (rc, out, err) = run_e("noelab", "module top; assign x = y; endmodule\n");
    assert_eq!(rc, 0, "{err}");
    assert!(out.contains("assign x = y;"), "{out}");
}

#[test]
fn preproczero_warning_still_fails_e() {
    // `ifdef ( ZERO )` with ZERO defined as 0: Verilator's PREPROCZERO, fatal as a warning.
    let (rc, _out, err) = run_e(
        "pzero",
        "`define ZERO 0\n`ifdef ( ZERO )\n`endif\nmodule top; endmodule\n",
    );
    assert_eq!(rc, 1, "{err}");
    assert!(err.contains("PREPROCZERO"), "{err}");
}

#[test]
fn directive_only_file_prints_nothing_and_leading_blank_lines_are_dropped() {
    let (rc, out, err) = run_e("empty", "// comment\n`define X 1\n\n");
    assert_eq!(rc, 0, "{err}");
    assert_eq!(out, "", "{err}");
    let (rc, out, err) = run_e("lead", "`define X 1\n\nmodule top; endmodule\n");
    assert_eq!(rc, 0, "{err}");
    assert!(out.starts_with("module top; endmodule"), "{out:?}");
}
