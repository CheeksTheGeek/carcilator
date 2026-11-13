// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A non-`pure` DPI import called from a static combinational unit (LRM 35.5.2: only a `pure`
//! import may be treated as free of side effects; its C side may keep state) counts as a side
//! effect: the unit is event-driven and runs once per value change of what it reads, never with its
//! cluster or on a store of the held value (LRM 9.4.2). The C side increments a static counter.
//! Covers a plain, a `context` and a `pure` import, a call through a function, a continuous
//! assignment, and an array element that only held-value stores touch. Native equals the
//! interpreter; red with `CARC_NO_DPI_SIDEFX=1` (every import pure, the old rule).
use std::process::Command;

const SV: &str = r#"
`timescale 1ns/1ps
import "DPI-C" function int bump_np(input int x);
import "DPI-C" context function int bump_ctx(input int x);
import "DPI-C" function int get_np();
import "DPI-C" pure function int bump_pure(input int x);
module top;
  logic clk = 0;
  int a = 0, s = 0, g = 0, x1 = 0, x2 = 0, rn = 0, rc = 0, rp = 0, rf = 0, ra, rt = 0;
  int t [4];
  always #5 clk = ~clk;
  always @(posedge clk) begin a <= a + 1; s <= s; g <= g ^ 1; t[1] <= t[1]; end
  always_comb x1 = a ^ 32'h5a;
  always_comb x2 = x1 + g;
  function automatic int wrap(int v); return bump_np(v) + 1; endfunction
  always @* rn = bump_np(s);
  always @* rc = bump_ctx(s);
  always @* rp = bump_pure(s);
  always @* rf = wrap(s);
  assign ra = bump_np(s);
  always @* rt = bump_np(t[1]);
  initial begin #1005; $display("%0d %0d %0d %0d %0d %0d %0d %0d", rn, rc, rp, rf, ra, rt, x2, a); $display("calls %0d", get_np()); $finish; end
endmodule
"#;

const C: &str = r#"
static int np, ctx, pure_;
int bump_np(int x) { np++; return x + 1; }
int bump_ctx(int x) { np += 100000; return x + 2; }
int bump_pure(int x) { pure_++; return x + 3; }
int get_np(void) { return np; }
"#;

fn run(native: bool, off: bool, four: bool) -> (String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-dpicomb-{}-{native}-{off}-{four}",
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
    if off {
        cmd.env("CARC_NO_DPI_SIDEFX", "1");
    }
    let mut args = vec![
        "--binary",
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
    if !four {
        args.push("--two-state");
    }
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

fn body(out: &str) -> Vec<&str> {
    out.lines().filter(|l| !l.starts_with("- ")).collect()
}

fn calls(out: &str) -> &str {
    out.lines().find(|l| l.starts_with("calls ")).unwrap_or("")
}

#[test]
fn non_pure_dpi_in_a_static_comb_unit_counts_each_value_change_only() {
    for four in [true, false] {
        let (want, _) = run(false, false, four);
        let (got, log) = run(true, false, four);
        eprintln!("interp: {want}\nnative: {got}");
        assert_eq!(calls(&got), calls(&want), "four {four}: {got}\n{log}");
        assert_eq!(body(&got), body(&want), "four {four}");
        // the old rule: the non-pure units ran once per clock with their cluster
        let (old, _) = run(true, true, four);
        assert_ne!(
            calls(&old),
            calls(&want),
            "CARC_NO_DPI_SIDEFX=1 must restore the old behaviour (four {four}): {old}"
        );
    }
}
