// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `always_comb` excludes only the expressions it also writes, by longest static prefix (LRM
//! 9.2.2.2.1): a block that writes `v[1]` still wakes when `v[0]` changes. OpenTitan's
//! `prim_arbiter_fixed` is a tree of such blocks over one `req_tree` vector; with the whole vector
//! excluded its `valid_o` never followed the requests (`kmac_app` stayed idle, the boot ROM check
//! never finished, `hello` printed nothing). Each case runs on the interpreter, on the native
//! kernel, with the hierarchy flattened, and on the hierarchical event kernel; the expected text
//! is Verilator 5.053's.
use std::process::Command;

fn run(tag: &str, mode: &str, env: &[(&str, &str)], sv: &str) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-io-{tag}-{mode}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp)
        .args(["--binary", "--timing", "-Mdir", "obj"]);
    if mode == "interp" {
        cmd.arg("--interp");
    } else {
        cmd.env("CARCILATOR_CODEGEN", "native-only");
        let tgt = tmp.join("rt");
        cmd.env("CARCILATOR_TARGET_DIR", tgt);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let b = cmd.arg("t.sv").output().unwrap();
    assert!(
        b.status.success(),
        "{}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect()
}

fn all_modes(tag: &str, sv: &str, want: &str) {
    for (mode, env) in [
        ("interp", vec![]),
        ("native", vec![]),
        ("native-flat", vec![("CARCILATOR_FORCE_FLATTEN", "1")]),
        ("native-hier", vec![("CARCILATOR_INLINE_HIER", "0")]),
    ] {
        let got = run(tag, mode, &env, sv);
        assert_eq!(got, want, "{tag} / {mode}");
    }
}

/// Bits of one vector: the second block writes `v[1]` and reads `v[0]`, which the first writes.
#[test]
fn always_comb_stays_sensitive_to_other_bits_of_a_variable_it_writes() {
    let sv = "module t;
  logic in = 0;
  logic [2:0] v;
  always_comb v[0] = in;
  always_comb v[1] = v[0];
  always_comb v[2] = v[1];
  initial begin
    #1 $display(\"%b\", v);
    in = 1; #1 $display(\"%b\", v);
    in = 0; #1 $display(\"%b\", v);
    $finish;
  end
endmodule
";
    all_modes("bits", sv, "000\n111\n000\n");
}

/// A tree over packed-array elements in a child module (the arbiter's shape).
#[test]
fn tree_of_always_comb_blocks_over_one_packed_array() {
    let sv = "module tree(input logic [1:0] req, output logic valid);
  logic [2:0] rt;
  always_comb rt[1] = req[0];
  always_comb rt[2] = req[1];
  always_comb begin
    rt[0] = rt[1] | rt[2];
  end
  assign valid = rt[0];
endmodule
module t;
  logic [1:0] req = 0;
  logic valid;
  tree u(.req, .valid);
  initial begin
    #1 $display(\"%b\", valid);
    req = 2; #1 $display(\"%b\", valid);
    req = 0; #1 $display(\"%b\", valid);
    req = 1; #1 $display(\"%b\", valid);
    $finish;
  end
endmodule
";
    all_modes("tree", sv, "0\n1\n0\n1\n");
}
