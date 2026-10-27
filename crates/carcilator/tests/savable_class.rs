// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--savable` with a class `new` is Verilator's "Unsupported: --savable with dynamic new"
//! (t_savable_class_bad); without a `new` it is accepted.
use std::process::Command;

fn run(tag: &str, sv: &str) -> (i32, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-savable-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args(["--cc", "--savable", "--Mdir", "obj", "t.sv"])
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    let _ = std::fs::remove_dir_all(&tmp);
    (out.status.code().unwrap_or(-1), text)
}

#[test]
fn savable_rejects_dynamic_new() {
    let (code, text) = run(
        "new",
        "class C; int a; endclass\nmodule t; C c; initial c = new; endmodule\n",
    );
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("%Error-UNSUPPORTED: Unsupported: --savable with dynamic new"),
        "{text}"
    );
}

#[test]
fn savable_accepts_plain_design() {
    let (code, text) = run("plain", "module t; initial $display(\"x\"); endmodule\n");
    assert_eq!(code, 0, "{text}");
}
