// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$dumpfile` / `$dumpvars` in native generated code (`CARCILATOR_CODEGEN=native-only`): the
//! first `$dumpvars` opens the model-internal dumper on the `$dumpfile` name, which writes the
//! waveform at the end of every eval; without `--trace` it prints Verilator's `-Info` line; with
//! no `$dumpfile` before it, its warning (t_trace_timing1, t_trace_flag_off,
//! t_trace_dumporder_bad).
use std::path::PathBuf;
use std::process::Command;

const DESIGN: &str = r#"
module t;
  logic clk = 0;
  logic [3:0] cnt = 0;
  always #5 clk = ~clk;
  always @(posedge clk) cnt <= cnt + 1;
  initial begin
    $dumpfile("wave.vcd");
    $dumpvars;
    #22;
    $write("*-* All Finished *-*\n");
    $finish;
  end
endmodule
"#;

/// Build `sv` with `flags` and run it in a scratch directory; `(stdout+stderr, directory)`.
fn run(tag: &str, sv: &str, flags: &[&str]) -> (String, PathBuf) {
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-dumpvars-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native-only")
        .args(["--binary", "--prefix", "Vt", "-Mdir", "obj"])
        .args(flags)
        .arg("t.sv");
    let b = cmd.output().expect("run carcilator");
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "build failed:\n{log}");
    let r = Command::new(tmp.join("obj/Vt"))
        .current_dir(&tmp)
        .output()
        .expect("run model");
    let text =
        String::from_utf8_lossy(&r.stdout).into_owned() + &String::from_utf8_lossy(&r.stderr);
    (text, tmp)
}

#[test]
fn dumpvars_writes_the_waveform() {
    let (out, dir) = run("vcd", DESIGN, &["--trace-vcd"]);
    assert!(out.contains("*-* All Finished *-*"), "{out}");
    let vcd = std::fs::read_to_string(dir.join("wave.vcd")).expect("wave.vcd written");
    // A `--binary` main names the model "": no wrapper scope above the top module.
    assert!(vcd.contains(" $scope module t $end"), "{vcd}");
    assert!(!vcd.contains("$scope module TOP"), "{vcd}");
    assert!(vcd.contains(" cnt [3:0] $end"), "{vcd}");
    // The clock toggles every 5 ticks and the file ends at the `$finish` time step (22).
    for t in ["#0", "#5", "#10", "#15", "#20"] {
        assert!(vcd.lines().any(|l| l == t), "missing {t}:\n{vcd}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dumpvars_selects_the_trace_format() {
    let (_, dir) = run("fst", DESIGN, &["--trace-fst"]);
    let head = std::fs::read(dir.join("wave.vcd")).expect("wave.vcd written");
    // FST is binary: no VCD text header.
    assert!(!head.starts_with(b"$version"), "an FST file was expected");
    assert!(!head.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dumpvars_without_trace_prints_info() {
    let (out, dir) = run("notrace", DESIGN, &["--no-dump-lrm"]);
    assert!(
        out.contains("-Info: t.sv:6: $dumpvar ignored, as Verilated without --trace")
            || out.contains("$dumpvar ignored, as Verilated without --trace"),
        "{out}"
    );
    assert!(!dir.join("wave.vcd").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dumpvars_before_dumpfile_warns() {
    let sv = "module t; initial begin $dumpvars; $display(\"ok\"); $finish; end endmodule\n";
    let (out, dir) = run("nofile", sv, &["--trace-vcd"]);
    assert!(
        out.contains("%Warning: $dumpvar ignored as not preceded by $dumpfile"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
