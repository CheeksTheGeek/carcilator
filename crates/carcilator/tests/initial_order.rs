// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Order of the `initial` blocks of one time step. The LRM leaves it unspecified; Verilator runs
//! every untimed `initial` (`_eval_initial`) before any timed one (the coroutines of
//! `Vtiming__<n>`), and within each group in its inlining order (`Design::vl_order`). Caliptra's
//! `$urandom` draws only match Verilator's when the blocks start in that order.
//!
//! Reference output (Verilator 5.053) of `HIER` is the `HIER_WANT` below. Each case runs on the
//! interpreter, on the native kernel, and with the hierarchy flattened by the native generator.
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

/// One module: the untimed block starts first although it is declared second.
#[test]
fn untimed_initial_runs_before_a_timed_one() {
    let sv = "module t;
  initial begin $display(\"timed\"); #1 $finish; end
  initial $display(\"untimed\");
endmodule
";
    all_modes("one", sv, "untimed\ntimed\n");
}

/// A hierarchy: all untimed blocks first (in the inlining order), then all timed ones.
#[test]
fn untimed_blocks_of_every_instance_precede_the_timed_ones() {
    let sv = "module c(input int id);
  initial begin $display(\"c%0d timed\", id); #1; end
  initial $display(\"c%0d untimed\", id);
endmodule
module t;
  c c1(1);
  initial begin $display(\"t timed\"); #1 $finish; end
  initial $display(\"t untimed\");
  c c2(2);
endmodule
";
    all_modes(
        "hier",
        sv,
        "t untimed\nc2 untimed\nc1 untimed\nt timed\nc2 timed\nc1 timed\n",
    );
}

/// A task that waits makes its caller a timed block (Verilator: the process is a coroutine).
#[test]
fn a_block_calling_a_waiting_task_is_timed() {
    let sv = "module t;
  task automatic wait1; #1; endtask
  task automatic quiet; $display(\"quiet\"); endtask
  initial begin $display(\"calls waiting\"); wait1(); $finish; end
  initial begin $display(\"calls quiet\"); quiet(); end
endmodule
";
    all_modes("task", sv, "calls quiet\nquiet\ncalls waiting\n");
}
