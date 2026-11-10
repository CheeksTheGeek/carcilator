// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A clocked block whose only effect is a call of a `void` DPI import (Chisel's
//! `if (cond) xs_assert(`__LINE__, $time)`, 326 units of XiangShan mini-chisel3) stays in the
//! static schedule: before, the void result had no local to be declared in
//! (`non-bit value in the static path (other: Void)`) and the unit was forced dynamic. Native equals
//! the interpreter. Red first: with `CARC_NO_VOID_DPI=1` the schedule census reports a forced dynamic unit.
use std::process::Command;

const SV: &str = r#"
import "DPI-C" function void xs_assert(input longint line, input longint unsigned currentTime);
module top;
  logic clk = 0;
  logic [7:0] a = 0, b = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    a <= a + 1;
    b <= b + 3;
  end
  always @(posedge clk) begin
    if (a == 8'd5 && b != 0) begin
      xs_assert(`__LINE__, $time);
    end
  end
  initial #100 $finish;
endmodule
"#;

const C: &str = r#"
#include <stdio.h>
void xs_assert(long long line, unsigned long long t) { printf("assert %lld at %llu\n", line, t); }
"#;

fn run(native: bool, no_void: bool) -> (String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-dpivoid-{}-{native}-{no_void}",
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), SV).unwrap();
    std::fs::write(tmp.join("d.c"), C).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp).env("CARC_NATIVE_LOG", "1");
    if native {
        cmd.env("CARCILATOR_CODEGEN", "native");
    }
    if no_void {
        cmd.env("CARC_NO_VOID_DPI", "1");
    }
    let mut args = vec![
        "--binary",
        "--two-state",
        "--build",
        "--prefix",
        "Vt",
        "-Mdir",
        "obj",
        "t.sv",
        "d.c",
        "--top-module",
        "top",
    ];
    if !native {
        args.push("--interp");
    }
    let b = cmd.args(args).output().unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    assert!(!log.contains("using the hybrid"), "{log}");
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    (out, log)
}

fn asserts(out: &str) -> Vec<&str> {
    out.lines().filter(|l| l.starts_with("assert ")).collect()
}

#[test]
fn void_dpi_call_unit_stays_static_and_matches_the_interpreter() {
    let (want, _) = run(false, false);
    let (got, log) = run(true, false);
    assert_eq!(asserts(&want), ["assert 13 at 55"], "{want}");
    assert_eq!(asserts(&got), asserts(&want), "{got}");
    let last = log
        .lines()
        .rfind(|l| l.contains("schedule has"))
        .unwrap_or("");
    assert!(last.contains(" 0 forced dynamic"), "{log}");
}
