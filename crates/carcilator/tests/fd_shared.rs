// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! One descriptor table for the whole native model (LRM 21.3.1): a file opened by an `initial` block (event-driven code) and
//! written by a statically scheduled `always` block, closed by a `final` block, holds what was written. The model used to keep the
//! event kernel's descriptors and static code's in two tables, so the writes went to a descriptor static code did not know (0
//! bytes; reported by the carc-models session).
use std::process::Command;

const SV: &str = "module t; reg clk=0; always #5 clk=~clk; integer fd; integer n=0;\n\
    initial fd=$fopen(\"out_a.txt\",\"w\"); final $fclose(fd);\n\
    always @(negedge clk) begin $fwrite(fd,\"O %0t %0d\\n\",$time,n); n=n+1; if (n==5) $finish; end endmodule\n";

fn run(extra: &[&str]) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-fdshared-{}-{}",
            std::process::id(),
            extra.len()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), SV).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .env("CARC_NO_SELF_PROFILE", "1")
        .args([
            "--binary",
            "--build",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
        ])
        .args(extra)
        .arg("t.sv")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    let r = Command::new("timeout")
        .arg("30")
        .arg(tmp.join("obj/Vt"))
        .current_dir(&tmp)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let out = std::fs::read_to_string(tmp.join("out_a.txt")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

#[test]
fn a_file_opened_by_an_initial_block_holds_what_a_static_block_wrote() {
    let want = "O 10 0\nO 20 1\nO 30 2\nO 40 3\nO 50 4\n";
    assert_eq!(run(&[]), want, "four-state");
    assert_eq!(run(&["--two-state"]), want, "two-state");
}
