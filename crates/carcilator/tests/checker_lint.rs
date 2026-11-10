// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IEEE 1800-2023 17.2 and 17.7.1 rules on checker declarations that hold whether or not the
//! checker is instantiated (slang only checks instantiated bodies, and not these).
use std::process::Command;

fn lint(name: &str, src: &str) -> (bool, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-chk-lint-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args(["--lint-only", "t.sv"])
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    let _ = std::fs::remove_dir_all(&tmp);
    (out.status.success(), text)
}

fn rejected(name: &str, src: &str, msg: &str) {
    let (ok, text) = lint(name, src);
    assert!(!ok, "{name}: accepted\n{text}");
    assert!(text.contains(msg), "{name}: {text}");
}

#[test]
fn illegal_checker_assignments_are_errors() {
    rejected(
        "ff-blocking",
        "checker c(logic a, event clk); bit z; always_ff @clk z = a; endchecker\nmodule t; endmodule\n",
        "only nonblocking assignments",
    );
    rejected(
        "input-formal",
        "checker c(logic a, event clk); always_ff @clk a <= 1; endchecker\nmodule t; endmodule\n",
        "input checker formal argument 'a'",
    );
    rejected(
        "free-comb",
        "checker c(logic a, b); rand bit y; always_comb y = a & b; endchecker\nmodule t; endmodule\n",
        "free checker variable 'y'",
    );
    rejected(
        "free-assign",
        "checker c(logic a, b); rand bit x; assign x = a & b; endchecker\nmodule t; endmodule\n",
        "free checker variable 'x'",
    );
    rejected(
        "hier-assign",
        "checker c(logic a); bit v; endchecker\nmodule t; bit x; c u(x); always @(x) u.v = 1; endmodule\n",
        "hierarchical name",
    );
}

#[test]
fn legal_checker_assignments_are_accepted() {
    let (ok, text) = lint(
        "legal",
        "checker c(logic a, b, event clk, output bit q);\n\
           rand bit z; bit w;\n\
           always_ff @clk begin z <= a & b; w <= a; end\n\
           always_comb q = a | b;\n\
         endchecker\n\
         module t; bit x, y, qq, clk; c u(x, y, posedge clk, qq); endmodule\n",
    );
    assert!(ok, "{text}");
}
