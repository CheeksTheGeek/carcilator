// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The build-time self-profile of `--binary` (lane v9-selfpgo): the executable is the same with it on and off, a missing
//! `llvm-profdata` falls back to the normal build, and a design with side effects outside the simulation (`$system`,
//! DPI, file output) is built without its training run.
use std::process::Command;

const PLAIN: &str = r#"
module top;
  logic clk = 0;
  logic [15:0] a = 0;
  always #5 clk = ~clk;
  always @(posedge clk) a <= a * 3 + 1;
  initial begin #1000; $display("a=%0d", a); $finish; end
endmodule
"#;

const WITH_SYSTEM: &str = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  integer r;
  initial begin r = $system("true"); #100; $display("done %0d", r); $finish; end
endmodule
"#;

const WITH_DPI: &str = r#"
import "DPI-C" function int hello_dpi(input int x);
module top;
  integer r;
  initial begin r = hello_dpi(3); #10; $display("dpi %0d", r); $finish; end
endmodule
"#;
const DPI_C: &str = "int hello_dpi(int x) { return x + 1; }\n";

const WITH_FILE_ABS: &str = r#"
module top;
  integer fd;
  initial begin fd = $fopen("/tmp/selfprofile_abs_out.txt", "w"); $fwrite(fd, "x\n"); $fclose(fd); $display("file"); $finish; end
endmodule
"#;

const WITH_FILE_DOTDOT: &str = r#"
module top;
  integer fd;
  initial begin fd = $fopen("../selfprofile_dd_out.txt", "w"); $fwrite(fd, "x\n"); $fclose(fd); $display("file"); $finish; end
endmodule
"#;

const WITH_FILE_RUNTIME: &str = r#"
module top;
  integer fd;
  string n;
  initial begin n = "selfprofile_rt_out.txt"; fd = $sformatf("%s", n) == "" ? 0 : $fopen($sformatf("%s", n), "w"); $fwrite(fd, "x\n"); $fclose(fd); $display("file"); $finish; end
endmodule
"#;

const WITH_FILE: &str = r#"
module top;
  integer fd;
  initial begin fd = $fopen("selfprofile_out.txt", "w"); $fwrite(fd, "x\n"); $fclose(fd); $display("file"); $finish; end
endmodule
"#;

/// Build `sv` (plus `c`) with `--binary` under `env`; returns (stderr+stdout of the build, output of the model).
fn build_and_run(tag: &str, sv: &str, c: Option<&str>, env: &[(&str, &str)]) -> (String, String) {
    build_and_run_with(tag, sv, c, env, &[])
}

/// [`build_and_run`] with input `files` (name, contents) in the build and run directory.
fn build_and_run_with(
    tag: &str,
    sv: &str,
    c: Option<&str>,
    env: &[(&str, &str)],
    files: &[(&str, &str)],
) -> (String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-selfpgo-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    for (n, t) in files {
        std::fs::write(tmp.join(n), t).unwrap();
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        // every design is "big enough" here
        .env("CARC_SELF_PROFILE_MIN_BYTES", "1")
        .env("CARC_SELF_PROFILE_SECS", "2");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut args = vec![
        "--binary",
        "--build",
        "--prefix",
        "Vt",
        "-Mdir",
        "obj",
        "t.sv",
        "--top-module",
        "top",
    ];
    if let Some(c) = c {
        std::fs::write(tmp.join("d.c"), c).unwrap();
        args.push("d.c");
    }
    let b = cmd.args(args).output().unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    // a model without a `$finish` runs until it is stopped
    let r = Command::new("timeout")
        .arg("5")
        .arg(tmp.join("obj/Vt"))
        .current_dir(&tmp)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    (log, out)
}

#[test]
fn self_profile_on_off_and_a_missing_profdata_give_the_same_model_output() {
    let (_, off) = build_and_run("off", PLAIN, None, &[("CARC_NO_SELF_PROFILE", "1")]);
    assert!(off.contains("a="), "{off}");
    let (log_on, on) = build_and_run("on", PLAIN, None, &[]);
    assert_eq!(on, off, "{log_on}");
    // with llvm-profdata present the profile build ran, without it the fallback says why
    assert!(
        log_on.contains("self-profile: instrumented build")
            || log_on.contains("self-profile skipped"),
        "{log_on}"
    );
    let (log_missing, miss) = build_and_run(
        "missing",
        PLAIN,
        None,
        &[("CARC_LLVM_PROFDATA", "/nonexistent/llvm-profdata")],
    );
    assert_eq!(miss, off);
    assert!(log_missing.contains("no llvm-profdata"), "{log_missing}");
}

#[test]
fn a_design_with_side_effects_is_built_without_the_training_run() {
    for (tag, sv, c, why) in [
        ("system", WITH_SYSTEM, None, "$system"),
        ("dpi", WITH_DPI, Some(DPI_C), "DPI"),
        ("file", WITH_FILE_ABS, None, "$fopen"),
        ("dotdot", WITH_FILE_DOTDOT, None, "$fopen"),
        ("runtime", WITH_FILE_RUNTIME, None, "$fopen"),
    ] {
        let (log, out) = build_and_run(tag, sv, c, &[]);
        assert!(
            log.contains("self-profile skipped") && log.contains(why),
            "{tag}: {log}"
        );
        assert!(!log.contains("instrumented build"), "{tag}: {log}");
        assert!(!out.is_empty(), "{tag}");
    }
}

const WITH_PLUSARGS: &str = r#"
module top;
  integer n;
  initial begin
    if (!$value$plusargs("n=%d", n)) n = 5;
    #100; $display("n=%0d", n); $finish;
  end
endmodule
"#;

const FOREVER: &str = r#"
module top;
  logic clk = 0;
  logic [15:0] a = 0;
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 1;
endmodule
"#;

fn have_profdata() -> Option<&'static str> {
    const P: &str = "/mnt/bulk/toolchains/llvm-22/bin/llvm-profdata";
    std::path::Path::new(P).is_file().then_some(P)
}

#[test]
fn a_testbench_that_reads_plusargs_needs_the_training_args() {
    let (log, out) = build_and_run("plusargs", WITH_PLUSARGS, None, &[]);
    assert!(
        log.contains("self-profile skipped") && log.contains("--self-profile-args"),
        "{log}"
    );
    assert!(!log.contains("instrumented build"), "{log}");
    assert!(out.contains("n=5"), "{out}");
}

#[test]
fn a_bare_run_that_has_to_be_cut_is_not_used_but_one_with_args_is() {
    let Some(pd) = have_profdata() else { return };
    let (log, _) = build_and_run("forever", FOREVER, None, &[("CARC_LLVM_PROFDATA", pd)]);
    assert!(log.contains("still running"), "{log}");
    let (log, _) = build_and_run(
        "forever-args",
        FOREVER,
        None,
        &[
            ("CARC_LLVM_PROFDATA", pd),
            ("CARC_SELF_PROFILE_ARGS", "+x=1"),
        ],
    );
    assert!(log.contains("self-profile: instrumented build"), "{log}");
}

#[test]
fn a_constant_relative_file_name_is_trained_in_the_scratch_directory() {
    let Some(pd) = have_profdata() else { return };
    let (log, out) = build_and_run(
        "relfile",
        WITH_FILE,
        None,
        &[
            ("CARC_LLVM_PROFDATA", pd),
            ("CARC_SELF_PROFILE_ARGS", "+x=1"),
        ],
    );
    assert!(log.contains("self-profile: instrumented build"), "{log}");
    assert!(out.contains("file"), "{out}");
}

const PLUSARG_NAME: &str = r#"
module top;
  reg [1023:0] sig;
  integer fd = 0;
  initial begin
    if ($value$plusargs("sig=%s", sig)) fd = $fopen(sig, "w");
    #10; $display("plusarg-name"); $finish;
  end
endmodule
"#;

const PLUSARG_NAME_ALSO_ASSIGNED: &str = r#"
module top;
  reg [1023:0] sig;
  integer fd = 0;
  initial begin
    sig = "other.txt";
    if ($value$plusargs("sig=%s", sig)) fd = $fopen(sig, "w");
    #10; $display("plusarg-name"); $finish;
  end
endmodule
"#;

#[test]
fn a_plusarg_file_name_trains_only_when_the_training_args_keep_it_in_the_scratch_directory() {
    let Some(pd) = have_profdata() else { return };
    let pd = ("CARC_LLVM_PROFDATA", pd);
    // the plusarg is absent from the training arguments: the `$fopen` never runs
    let (log, out) = build_and_run(
        "pa-absent",
        PLUSARG_NAME,
        None,
        &[pd, ("CARC_SELF_PROFILE_ARGS", "+other=1")],
    );
    assert!(log.contains("self-profile: instrumented build"), "{log}");
    assert!(out.contains("plusarg-name"), "{out}");
    // present with a relative name: fine
    let (log, _) = build_and_run(
        "pa-rel",
        PLUSARG_NAME,
        None,
        &[pd, ("CARC_SELF_PROFILE_ARGS", "+sig=sub_out.txt")],
    );
    assert!(log.contains("self-profile: instrumented build"), "{log}");
    for (tag, a) in [
        ("pa-abs", "+sig=/abs"),
        ("pa-dd", "+sig=../x"),
        ("pa-empty", "+sig="),
    ] {
        let (log, out) = build_and_run(
            tag,
            PLUSARG_NAME,
            None,
            &[pd, ("CARC_SELF_PROFILE_ARGS", a)],
        );
        assert!(
            log.contains("self-profile skipped") && log.contains("$fopen"),
            "{tag}: {log}"
        );
        assert!(!log.contains("instrumented build"), "{tag}: {log}");
        assert!(out.contains("plusarg-name"), "{tag}: {out}");
    }
    // a variable that is also assigned elsewhere is not provable
    let (log, _) = build_and_run(
        "pa-twice",
        PLUSARG_NAME_ALSO_ASSIGNED,
        None,
        &[pd, ("CARC_SELF_PROFILE_ARGS", "+other=1")],
    );
    assert!(
        log.contains("self-profile skipped") && log.contains("$fopen"),
        "{log}"
    );
    // no training arguments at all: unknown, keep the skip
    let (log, _) = build_and_run("pa-none", PLUSARG_NAME, None, &[pd]);
    assert!(!log.contains("instrumented build"), "{log}");
}

#[test]
fn a_plusarg_name_with_another_conversion_or_that_truncates_into_an_unsafe_path_skips() {
    let Some(pd) = have_profdata() else { return };
    let pd = ("CARC_LLVM_PROFDATA", pd);
    let skipped = |tag: &str, sv: &str, args: &str| {
        let (log, out) = build_and_run(tag, sv, None, &[pd, ("CARC_SELF_PROFILE_ARGS", args)]);
        assert!(
            log.contains("self-profile skipped") && log.contains("$fopen"),
            "{tag}: {log}"
        );
        assert!(!log.contains("instrumented build"), "{tag}: {log}");
        assert!(out.contains("plusarg-name"), "{tag}: {out}");
    };
    // `%d` and `%0s` are not the string the runtime stores for `%s`
    skipped(
        "pa-d",
        &PLUSARG_NAME.replace("sig=%s", "sig=%d"),
        "+other=1",
    );
    skipped(
        "pa-0s",
        &PLUSARG_NAME.replace("sig=%s", "sig=%0s"),
        "+other=1",
    );
    // a 32-bit variable keeps the rightmost 4 bytes: "xx/abc" -> "/abc", "a/../b" -> "../b"
    let narrow = PLUSARG_NAME.replace("[1023:0]", "[31:0]");
    skipped("pa-trunc-abs", &narrow, "+sig=xx/abc");
    skipped("pa-trunc-dd", &narrow, "+sig=a/../b");
    // `++` is read as `+` by the native kernel
    skipped("pa-plusplus", PLUSARG_NAME, "++sig=/abs");
}

const WITH_PROGRAM: &str = r#"
module top;
  logic clk = 0;
  logic [7:0] mem [0:3];
  logic [15:0] acc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    acc <= acc + mem[acc[1:0]];
    if (acc == 16'hffff && $test$plusargs("stop")) $finish;
  end
  initial $readmemh("prog.hex", mem);
endmodule
"#;

#[test]
fn a_bare_run_trains_when_the_input_files_the_testbench_loads_are_present() {
    // no input file: the bare run would show an idle design, so it is skipped
    let (log, _) = build_and_run(
        "noprog",
        WITH_PROGRAM,
        None,
        &[("CARC_SELF_PROFILE_SECS", "1")],
    );
    assert!(
        log.contains("self-profile skipped") && log.contains("--self-profile-args"),
        "{log}"
    );
    let Some(pd) = have_profdata() else { return };
    // the file is there: the bare run executes that program, and a run cut at the budget is still used
    let (log, _) = build_and_run_with(
        "prog",
        WITH_PROGRAM,
        None,
        &[("CARC_LLVM_PROFDATA", pd), ("CARC_SELF_PROFILE_SECS", "1")],
        &[("prog.hex", "1 2 3 4\n")],
    );
    assert!(log.contains("self-profile: instrumented build"), "{log}");
}
