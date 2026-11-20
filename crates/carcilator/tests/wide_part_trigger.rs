// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `always @(dout[W-2:0] or m[W-2:0] or byp)` over a four-state variable `m` of more than 64 bits (NVDLA's `nv_ram_*` banks:
//! `muxed_Di_w0[287:0]` of a 289-bit latch). The native generator refused a level term on a part of a wide two-plane
//! variable ("trigger on a part of a four-state variable"): each round of the static plan dropped one bank, so NVDLA at the LRM
//! default replanned once per RAM instance and hit the 5400 s build timeout. The sample of such a term is now the value plane of
//! the bits with their unknown plane above. The native model must equal the interpreter, with X and Z in the selected part, and
//! the plan must not fail on the term.
use std::process::Command;

fn sv(w: u32) -> String {
    format!(
        "module ram(input [{w1}:0] di, input s, input byp, input [{w2}:0] dout, output reg [{w2}:0] q);
  reg [{w1}:0] m;
  always @(s or di)
    case (s)
      1'b0: m = di;
      1'b1: m = {{{w}{{1'b0}}}};
      default: m = {{{w}{{1'bx}}}};
    endcase
  always @(dout[{w2}:0] or m[{w2}:0] or byp)
    q[{w2}:0] = byp ? m[{w2}:0] : dout;
endmodule
module top;
  reg [{w1}:0] di;
  reg [{w2}:0] dout;
  reg s, byp;
  wire [{w2}:0] q;
  ram u (.di(di), .s(s), .byp(byp), .dout(dout), .q(q));
  initial begin
    di = {{{w}{{1'b1}}}}; dout = {{{w1}{{1'b0}}}}; s = 0; byp = 1;
    #1 $display(\"%h\", q);
    byp = 0; #1 $display(\"%h\", q);
    byp = 1; s = 1; #1 $display(\"%h\", q);
    s = 1'bx; #1 $display(\"%h\", q);
    di[{mid}] = 1'bx; s = 0; #1 $display(\"%h\", q);
    byp = 0; dout[7] = 1'bz; #1 $display(\"%h\", q);
    dout[{mid}] = 1'bx; #1 $display(\"%h\", q);
    byp = 1; di[{w2}] = 1'bz; #1 $display(\"%h\", q);
    $finish;
  end
endmodule
",
        w1 = w - 1,
        w2 = w - 2,
        mid = w / 2
    )
}

fn run(w: u32, interp: bool) -> (String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-wpt-{w}-{interp}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), sv(w)).unwrap();
    let bin = std::env::var("CARCILATOR_TEST_BIN")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_carcilator").to_string());
    let mut cmd = Command::new(bin);
    cmd.current_dir(&tmp).args([
        "--binary",
        "--timing",
        "--main",
        "--top-module",
        "top",
        "-Mdir",
        "obj",
        "--no-self-profile",
    ]);
    if interp {
        cmd.arg("--interp");
    } else {
        cmd.env("CARCILATOR_CODEGEN", "native-only");
        cmd.env("CARCILATOR_TARGET_DIR", tmp.join("rt"));
        cmd.env("CARC_NATIVE_LOG", "1");
    }
    let b = cmd.arg("t.sv").output().unwrap();
    let log = String::from_utf8_lossy(&b.stderr).to_string();
    assert!(b.status.success(), "{log}");
    let r = Command::new(tmp.join("obj/Vtop")).output().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    let text = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect();
    (text, log)
}

#[test]
fn wide_part_level_term_is_native_and_equals_interp() {
    for w in [100, 129, 289] {
        let (want, _) = run(w, true);
        assert_eq!(want.lines().count(), 8, "{want}");
        let (got, log) = run(w, false);
        assert!(
            !log.contains("trigger on a part of a four-state"),
            "W={w}: {log}"
        );
        assert!(
            !log.contains("wide four-state value stored to a place"),
            "W={w}: {log}"
        );
        assert_eq!(got, want, "W={w}");
    }
}
