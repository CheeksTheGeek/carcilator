// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--legacy-change-init` (Verilator 5.053): the change terms of an `always @(a or b)` fire once at
//! time 0, so NBA-only and display blocks run without any change; the default keeps master's rule
//! (only combinational blocks run at time 0).
use std::process::Command;

const SV: &str = "module t;\n reg [1:0] s;\n reg q;\n always @(s) q <= 1'b1;\n \
    always @(s) $display(\"disp at %0t\", $time);\n \
    initial begin #1 $display(\"q=%b\", q); $finish; end\nendmodule\n";

static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn run(extra: &[&str]) -> String {
    run_src(SV, extra)
}

fn run_src(sv: &str, extra: &[&str]) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-legacyinit-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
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

/// A process a real change already woke at time 0 is not fired a second time by the initialisation fire: Verilator
/// evaluates both in its first act iteration, one run (`t_unroll_delay`).
#[test]
fn a_change_at_time_zero_and_the_initialisation_fire_are_one_run() {
    let sv = "module t;\n integer i;\n always @(i) $display(\"B %0d\", i);\n \
        initial begin i = 1; #1 $finish; end\nendmodule\n";
    for extra in [&[][..], &["--legacy-change-init"][..]] {
        let out = run_src(sv, extra);
        assert_eq!(out.matches("B 1").count(), 1, "{extra:?}: {out}");
    }
}

/// An event is a trigger, not a value that changes: a concurrent assertion clocked by a named event does not start an
/// attempt at initialisation (`t_assert_pre`).
#[test]
fn an_assertion_clocked_by_an_event_is_not_fired_at_initialisation() {
    let sv = "module t;\n bit clk = 0; bit toggle = 0; int n = 0; int m = 0;\n always #5 clk = ~clk;\n \
        assert property (@(posedge clk) not toggle) n++;\n event e;\n assert property (@(e) not toggle) m++;\n \
        initial begin #12 ->e; #3 $display(\"n=%0d m=%0d\", n, m); $finish; end\nendmodule\n";
    for extra in [&[][..], &["--legacy-change-init"][..]] {
        let out = run_src(sv, extra);
        assert!(out.contains("n=1 m=1"), "{extra:?}: {out}");
    }
}
