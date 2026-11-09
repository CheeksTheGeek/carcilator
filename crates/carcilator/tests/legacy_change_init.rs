// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--legacy-change-init` (Verilator 5.053): the change terms of an `always @(a or b)` fire once at
//! time 0, so NBA-only and display blocks run without any change; the default keeps master's rule
//! (only combinational blocks run at time 0).
use std::process::Command;

const SV: &str = "module t;\n reg [1:0] s;\n reg q;\n always @(s) q <= 1'b1;\n \
    always @(s) $display(\"disp at %0t\", $time);\n \
    initial begin #1 $display(\"q=%b\", q); $finish; end\nendmodule\n";

fn run(extra: &[&str]) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-legacyinit-{}-{}",
            std::process::id(),
            extra.len()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), SV).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .args(["--binary", "--two-state", "--prefix", "Vt", "-Mdir", "obj"])
        .args(extra)
        .arg("t.sv")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

#[test]
fn flag_makes_change_terms_fire_at_time_zero() {
    let on = run(&["--legacy-change-init"]);
    assert!(on.contains("disp at 0") && on.contains("q=1"), "{on}");
    let off = run(&[]);
    assert!(!off.contains("disp at 0") && off.contains("q=0"), "{off}");
}
