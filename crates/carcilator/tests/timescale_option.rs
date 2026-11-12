// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--timescale` gives a module without `timescale` its unit and precision, `--timescale-override`
//! replaces every module's (V3Options.cpp:1878-1898, V3LinkLevel.cpp:132). Caliptra's RTLMeter
//! flags `--timescale 1ns/100ps`; ignoring it printed `%0t` of `$time` 100 times too large.
use std::process::Command;

fn run(tag: &str, flags: &[&str], sv: &str) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-ts-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args(["--interp", "--binary", "--timing", "-Mdir", "obj"])
        .args(flags)
        .arg("t.sv")
        .output()
        .unwrap();
    assert!(
        b.status.success(),
        "{}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    String::from_utf8_lossy(&r.stdout).into_owned()
}

const PLAIN: &str = "module t;
  initial begin
    #5 $display(\"%0t %0d %0d\", $time, $time, $stime);
    $printtimescale;
    #1 $finish;
  end
endmodule
";

#[test]
fn timescale_is_the_default_of_a_module_without_one() {
    let out = run("def", &["--timescale", "1ns/100ps"], PLAIN);
    assert!(
        out.starts_with("50 5 5\nTime scale of (t) is 1ns / 100ps\n"),
        "{out}"
    );
    let out = run("none", &[], PLAIN);
    assert!(
        out.starts_with("5 5 5\nTime scale of (t) is 1ps / 1ps\n"),
        "{out}"
    );
}

#[test]
fn timescale_does_not_replace_an_explicit_timescale() {
    let sv = format!("`timescale 1us/1ns\n{PLAIN}");
    let out = run("keep", &["--timescale", "1ns/100ps"], &sv);
    assert!(
        out.starts_with("5000 5 5\nTime scale of (t) is 1us / 1ns\n"),
        "{out}"
    );
}

#[test]
fn timescale_override_replaces_an_explicit_timescale() {
    let sv = format!("`timescale 1us/1ns\n{PLAIN}");
    let out = run("ovr", &["--timescale-override", "1ns/100ps"], &sv);
    assert!(
        out.starts_with("50 5 5\nTime scale of (t) is 1ns / 100ps\n"),
        "{out}"
    );
}

/// `$printtimescale` names the module, not the instance path (`V3LinkParse.cpp:1049`), and the
/// precision is the design's finest: the t_flag_timescale expectation.
#[test]
fn printtimescale_prints_the_module_name() {
    let sv = "module t; sub s(); initial begin $write(\"t: \"); $printtimescale; s.pts(); $finish; end endmodule
`timescale 1s / 1s
module sub; task pts; $write(\"sub: \"); $printtimescale; endtask endmodule
";
    let out = run("pts", &["--timescale", "1ms/1us", "-Wno-TIMESCALEMOD"], sv);
    assert!(
        out.starts_with("t: Time scale of (t) is 1ms / 1us\nsub: Time scale of (sub) is 1s / 1s\n"),
        "{out}"
    );
}

/// `--verilator-compat` (`--no-lrm-sysio`) keeps Verilator's `$printtimescale` layout: no
/// parentheses, and the design's finest precision (`V3LinkParse.cpp:1049`).
#[test]
fn printtimescale_verilator_layout_under_compat() {
    let sv = "module t; sub s(); initial begin $write(\"t: \"); $printtimescale; s.pts(); $finish; end endmodule
`timescale 1s / 1s
module sub; task pts; $write(\"sub: \"); $printtimescale; endtask endmodule
";
    let out = run(
        "ptsc",
        &[
            "--verilator-compat",
            "--timescale",
            "1ms/1us",
            "-Wno-TIMESCALEMOD",
        ],
        sv,
    );
    assert!(
        out.starts_with("t: Time scale of t is 1ms / 1us\nsub: Time scale of sub is 1s / 1us\n"),
        "{out}"
    );
}
