// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A continuous assignment or `always_comb` that reads `a[3]` of an unpacked array is sensitive to
//! that element only (LRM 10.3, 9.2.2.2.1). The event kernel used to watch the whole array: every
//! store to one element woke every reader of the array and, per waiter, cloned the whole array
//! value. OpenTitan's flat model has a 256-reader, 2304-store transposition of this shape (an
//! `aes` lookup network): `hello` stalled in `check_waiter` for over 30 minutes at simulation time
//! 518 565 (the reproducer below with 9 x 256 bits took 296 s, and 0.35 s with element terms).
//! The expected text is Verilator 5.053's; the activation count is what the old watch cost.
use std::process::Command;

const SV: &str = "module t;
  logic [255:0] src [2];
  logic [1:0] dst [256];
  logic [1:0] out [256];
  int sum;
  for (genvar i = 0; i < 2; i++)
    for (genvar j = 0; j < 256; j++)
      assign dst[j][i] = src[i][j];
  for (genvar j = 0; j < 256; j++)
    assign out[j] = dst[j];
  always_comb begin
    sum = 0;
    for (int j = 0; j < 256; j++) sum += int'(out[j]);
  end
  initial begin
    for (int i = 0; i < 2; i++) src[i] = 256'(i + 1);
    #1 $display(\"%0d\", sum);
    for (int n = 0; n < 20; n++) begin
      src[n % 2][n] = ~src[n % 2][n];
      #1 $display(\"%0d %0d\", n, sum);
    end
    $finish;
  end
endmodule
";

const WANT: &str = "3\n0 2\n1 0\n2 1\n3 3\n4 4\n5 6\n6 7\n7 9\n8 10\n9 12\n10 13\n11 15\n12 16\n13 18\n14 19\n15 21\n16 22\n17 24\n18 25\n19 27\n";

fn run(mode: &str, env: &[(&str, &str)]) -> (String, u64) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-aes-{mode}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), SV).unwrap();
    let bin = std::env::var("CARCILATOR_TEST_BIN")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_carcilator").to_string());
    let mut cmd = Command::new(bin);
    cmd.current_dir(&tmp)
        .args(["--binary", "--timing", "-Mdir", "obj"]);
    if mode == "interp" {
        cmd.arg("--interp");
    } else {
        cmd.env("CARCILATOR_CODEGEN", "native-only");
        cmd.env("CARCILATOR_TARGET_DIR", tmp.join("rt"));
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
    let r = Command::new(tmp.join("obj/Vt"))
        .env("CARC_RT_STATS", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    let text = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect();
    let acts = String::from_utf8_lossy(&r.stderr)
        .lines()
        .find(|l| l.starts_with("CARC_RT_STATS threads="))
        .and_then(|l| l.split("activations=").nth(1))
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    (text, acts)
}

#[test]
fn readers_of_one_array_element_do_not_wake_on_other_elements() {
    let (text, _) = run("interp", &[]);
    assert_eq!(text, WANT, "interp");
    for (mode, env) in [
        ("native", vec![]),
        ("native-flat", vec![("CARCILATOR_FORCE_FLATTEN", "1")]),
        ("native-hier", vec![("CARCILATOR_INLINE_HIER", "0")]),
    ] {
        let (text, acts) = run(mode, &env);
        assert_eq!(text, WANT, "{mode}");
        // 512 per-bit assigns, 256 readers, the sum block, the initial block: about 6 500 with
        // element terms, about 17 000 when each store wakes all 256 readers of the array.
        assert!(
            acts > 0 && acts < 10000,
            "{mode}: {acts} thread activations (whole-array sensitivity)"
        );
    }
}
