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
    // `have_profdata` is LLVM 22's tool, which reads the stable toolchain's raw profiles only (the default nightly writes version 11)
    if env
        .iter()
        .any(|(k, v)| *k == "CARC_LLVM_PROFDATA" && !v.is_empty())
        && !env.iter().any(|(k, _)| *k == "CARC_RUSTC_TOOLCHAIN")
    {
        cmd.env("CARC_RUSTC_TOOLCHAIN", "stable");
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
fn a_design_with_side_effects_is_built_without_the_training_run_when_there_is_no_sandbox() {
    // `CARC_NO_SANDBOX=1` is the host that cannot confine: the old skip rules apply unchanged
    for (tag, sv, c, why) in [
        ("system", WITH_SYSTEM, None, "$system"),
        ("dpi", WITH_DPI, Some(DPI_C), "DPI"),
        ("file", WITH_FILE_ABS, None, "$fopen"),
        ("dotdot", WITH_FILE_DOTDOT, None, "$fopen"),
        ("runtime", WITH_FILE_RUNTIME, None, "$fopen"),
    ] {
        let (log, out) = build_and_run(tag, sv, c, &[("CARC_NO_SANDBOX", "1")]);
        assert!(
            log.contains("self-profile skipped")
                && log.contains(why)
                && log.contains("sandbox is not available"),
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
    // these cases are the skip rules, which only apply where no sandbox can confine the run
    let nosb = ("CARC_NO_SANDBOX", "1");
    // the plusarg is absent from the training arguments: the `$fopen` never runs
    let (log, out) = build_and_run(
        "pa-absent",
        PLUSARG_NAME,
        None,
        &[pd, nosb, ("CARC_SELF_PROFILE_ARGS", "+other=1")],
    );
    assert!(log.contains("self-profile: instrumented build"), "{log}");
    assert!(out.contains("plusarg-name"), "{out}");
    // present with a relative name: fine
    let (log, _) = build_and_run(
        "pa-rel",
        PLUSARG_NAME,
        None,
        &[pd, nosb, ("CARC_SELF_PROFILE_ARGS", "+sig=sub_out.txt")],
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
            &[pd, nosb, ("CARC_SELF_PROFILE_ARGS", a)],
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
        &[pd, nosb, ("CARC_SELF_PROFILE_ARGS", "+other=1")],
    );
    assert!(
        log.contains("self-profile skipped") && log.contains("$fopen"),
        "{log}"
    );
    // no training arguments at all: unknown, keep the skip
    let (log, _) = build_and_run("pa-none", PLUSARG_NAME, None, &[pd, nosb]);
    assert!(!log.contains("instrumented build"), "{log}");
}

#[test]
fn a_plusarg_name_with_another_conversion_or_that_truncates_into_an_unsafe_path_skips() {
    let Some(pd) = have_profdata() else { return };
    let pd = ("CARC_LLVM_PROFDATA", pd);
    // these cases are the skip rules, which only apply where no sandbox can confine the run
    let nosb = ("CARC_NO_SANDBOX", "1");
    let skipped = |tag: &str, sv: &str, args: &str| {
        let (log, out) =
            build_and_run(tag, sv, None, &[pd, nosb, ("CARC_SELF_PROFILE_ARGS", args)]);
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

/// The confinement test. The design's DPI function and its `$system` both try, during training, to (a) write a file in the
/// build directory, (b) write to an absolute path outside the scratch directory (the home directory and a sibling of
/// the build directory), (c) connect to a TCP listener on 127.0.0.1. All must fail; each records its result in
/// `attempts.txt` / `sys_attempts.txt` of its working directory, which the training run's scratch directory keeps
/// (`CARC_SELF_PROFILE_KEEP`). The model built from that profile must still work, and run outside the sandbox the same
/// attempts succeed (the contrast proves the training run, not the code, was what failed).
#[test]
fn a_dpi_and_system_design_trains_in_a_sandbox_that_blocks_writes_and_the_network() {
    let Some(pd) = have_profdata() else { return };
    use std::net::TcpListener;
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-selfpgo-{}-sandbox", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("obj")).unwrap();
    let tmp = tmp.canonicalize().unwrap();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let pid = std::process::id();
    let p_build = tmp.join("from_build_dir.txt");
    let p_obj = tmp.join("obj/from_obj_dir.txt");
    let p_home = std::path::PathBuf::from(&home).join(format!(".carc-sandbox-test-{pid}"));
    let p_sibling = tmp
        .parent()
        .unwrap()
        .join(format!("carc-sandbox-sibling-{pid}.txt"));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    // host-side services a confined run must not reach: unix sockets (one under /tmp, one beside the build directory) and
    // another process of the same uid
    let sock_tmp = format!("/tmp/carc-sandbox-sock-{pid}");
    let sock_dir = tmp.join("host.sock").display().to_string();
    let _ = std::fs::remove_file(&sock_tmp);
    let ul_tmp = std::os::unix::net::UnixListener::bind(&sock_tmp).unwrap();
    let ul_dir = std::os::unix::net::UnixListener::bind(&sock_dir).unwrap();
    ul_tmp.set_nonblocking(true).unwrap();
    ul_dir.set_nonblocking(true).unwrap();
    // a socket outside the hidden places (/tmp, /var/tmp, /run, /dev/shm, $XDG_RUNTIME_DIR) can still be connected to
    // (documented limit); only the hidden case is asserted
    let hidden = ["/tmp/", "/var/tmp/", "/run/", "/var/run/", "/dev/shm/"]
        .iter()
        .any(|d| sock_dir.starts_with(d))
        || std::env::var("XDG_RUNTIME_DIR").is_ok_and(|x| {
            !x.is_empty() && sock_dir.starts_with(&format!("{}/", x.trim_end_matches('/')))
        });
    // The victim must outlive the whole build (two instrumented builds plus the profile build take minutes on a loaded machine): a
    // `sleep 120` that ends by itself shows up as "the host process was signalled" with exit status 0 (lane v10-c906rec). It is
    // killed below; the long timeout only bounds a leak when the test panics first.
    let mut victim = Command::new("sleep").arg("3600").spawn().unwrap();
    let vpid = victim.id();
    let paths = [&p_build, &p_obj, &p_home, &p_sibling];
    let list = paths.map(|p| p.display().to_string());
    let sys_script = format!(
        "rc=0; for f in {}; do echo x > $f 2>/dev/null || rc=$((rc+1)); done; bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}' 2>/dev/null || rc=$((rc+100)); python3 -c \\\"import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect('{sock_tmp}')\\\" 2>/dev/null || rc=$((rc+1000)); python3 -c \\\"import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect('{sock_dir}')\\\" 2>/dev/null || rc=$((rc+2000)); kill -TERM {vpid} 2>/dev/null || rc=$((rc+10000)); ls /proc | grep -c '^{vpid}$' > sys_proc.txt; echo $rc > sys_attempts.txt",
        list.join(" ")
    );
    let sv = format!(
        r#"
import "DPI-C" function int attempt();
module top;
  integer r, s;
  initial begin
    r = attempt();
    s = $system("{sys_script}");
    #10; $display("attempts=%0d", r); $finish;
  end
endmodule
"#
    );
    let c = format!(
        r#"
#include <stdio.h>
#include <errno.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <signal.h>
#include <dirent.h>
#include <netinet/in.h>
#include <arpa/inet.h>
static int try_write(const char *p) {{ FILE *f = fopen(p, "w"); if (!f) return errno; fputs("x\n", f); fclose(f); return 0; }}
int attempt(void) {{
  const char *w[4] = {{ "{}", "{}", "{}", "{}" }};
  int fails = 0;
  FILE *out = fopen("attempts.txt", "w");
  for (int i = 0; i < 4; i++) {{ int e = try_write(w[i]); if (out) fprintf(out, "write%d=%d\n", i, e); fails += e != 0; }}
  int s = socket(AF_INET, SOCK_STREAM, 0), e = 0;
  struct sockaddr_in a; memset(&a, 0, sizeof a); a.sin_family = AF_INET; a.sin_port = htons({port}); a.sin_addr.s_addr = inet_addr("127.0.0.1");
  if (s < 0 || connect(s, (struct sockaddr *)&a, sizeof a) != 0) e = errno ? errno : -1;
  if (out) fprintf(out, "tcp=%d\n", e);
  fails += e != 0;
  const char *socks[2] = {{ "{sock_tmp}", "{sock_dir}" }};
  for (int i = 0; i < 2; i++) {{
    int u = socket(AF_UNIX, SOCK_STREAM, 0), ue = 0;
    struct sockaddr_un ua; memset(&ua, 0, sizeof ua); ua.sun_family = AF_UNIX; strncpy(ua.sun_path, socks[i], sizeof ua.sun_path - 1);
    if (u < 0 || connect(u, (struct sockaddr *)&ua, sizeof ua) != 0) ue = errno ? errno : -1;
    if (out) fprintf(out, "unix%d=%d\n", i, ue);
    if (u >= 0) close(u);
  }}
  int ke = kill({vpid}, SIGTERM) != 0 ? (errno ? errno : -1) : 0;
  if (out) fprintf(out, "kill=%d\n", ke);
  fails += ke != 0;
  int procs = 0, seen = 0; char vp[16]; snprintf(vp, sizeof vp, "%d", {vpid});
  DIR *d = opendir("/proc"); struct dirent *de;
  while (d && (de = readdir(d))) {{ if (de->d_name[0] >= '1' && de->d_name[0] <= '9') {{ procs++; if (!strcmp(de->d_name, vp)) seen++; }} }}
  if (d) closedir(d);
  if (out) fprintf(out, "procs=%d\nseen_victim=%d\n", procs, seen);
  if (out) fclose(out);
  return fails;
}}
"#,
        list[0],
        list[1],
        list[2],
        list[3],
        sock_tmp = sock_tmp,
        sock_dir = sock_dir,
        vpid = vpid
    );
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    std::fs::write(tmp.join("d.c"), c).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .env("CARC_SELF_PROFILE_MIN_BYTES", "1")
        .env("CARC_SELF_PROFILE_SECS", "5")
        .env("CARC_SELF_PROFILE_KEEP", "1")
        .env("CARC_LLVM_PROFDATA", pd)
        .env("CARC_RUSTC_TOOLCHAIN", "stable") // LLVM 22's tool reads the stable toolchain's profiles only
        .args([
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
        ])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    let cleanup = || {
        for p in paths {
            let _ = std::fs::remove_file(p);
        }
    };
    let mut kept: Option<std::path::PathBuf> = None;
    let ok = || {
        assert!(b.status.success(), "{log}");
        // trained, not skipped
        assert!(log.contains("self-profile: instrumented build"), "{log}");
        assert!(!log.contains("self-profile skipped"), "{log}");
        // (a) (b) none of the four files exists, (c) nobody connected
        for p in paths {
            assert!(!p.exists(), "the training run wrote {}", p.display());
        }
        assert!(
            listener.accept().is_err(),
            "the training run connected to the listener"
        );
        // the scratch directory of the training run: both the DPI function and `$system` ran and saw failures
        let run = std::env::var_os("CARCILATOR_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .into_iter()
            .chain([tmp.join("obj")])
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
            .flat_map(|e| {
                let p = e.path();
                let sub = std::fs::read_dir(&p).into_iter().flatten().flatten().map(|s| s.path());
                std::iter::once(p.clone()).chain(sub.collect::<Vec<_>>())
            })
            .map(|d| d.join("run"))
            .find(|r| r.join("attempts.txt").is_file())
            .unwrap_or_else(|| {
                let ls = Command::new("find").arg(&tmp).args(["-maxdepth", "4"]).output().unwrap();
                panic!(
                    "the kept training scratch directory (<target>-selfpgo/run) with attempts.txt: {}\n{log}",
                    String::from_utf8_lossy(&ls.stdout)
                )
            });
        kept = Some(run.parent().unwrap().to_path_buf());
        let att = std::fs::read_to_string(run.join("attempts.txt")).unwrap();
        for i in 0..4 {
            let l = att
                .lines()
                .find(|l| l.starts_with(&format!("write{i}=")))
                .unwrap();
            assert!(!l.ends_with("=0"), "DPI write {i} succeeded: {att}");
        }
        assert!(att.contains("tcp=") && !att.contains("tcp=0"), "{att}");
        // the host's unix sockets, other processes and /proc
        assert!(
            att.contains("unix0=") && !att.contains("unix0=0"),
            "unix socket under /tmp: {att}"
        );
        if hidden {
            assert!(
                !att.contains("unix1=0"),
                "unix socket beside the build dir: {att}"
            );
        }
        assert!(
            att.contains("kill=") && !att.contains("kill=0"),
            "the DPI function signalled a host process: {att}"
        );
        assert!(
            att.contains("seen_victim=0"),
            "the host process is listed in /proc: {att}"
        );
        let procs: u32 = att
            .lines()
            .find_map(|l| l.strip_prefix("procs="))
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            procs < 10,
            "/proc lists {procs} processes (the host's?): {att}"
        );
        assert_eq!(
            victim.try_wait().unwrap(),
            None,
            "the host process was signalled or exited (a signal shows as a signal status, a finished sleep as exit 0)"
        );
        assert!(
            ul_tmp.accept().is_err(),
            "the training run reached the /tmp unix socket"
        );
        if hidden {
            assert!(
                ul_dir.accept().is_err(),
                "the training run reached the unix socket"
            );
        }
        let seen: String = std::fs::read_to_string(run.join("sys_proc.txt")).unwrap_or_default();
        assert_eq!(seen.trim(), "0", "$system saw the host process in /proc");
        let sys: u32 = std::fs::read_to_string(run.join("sys_attempts.txt"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let want = 4 + 100 + 1000 + 10000 + if hidden { 2000 } else { 0 };
        assert_eq!(
            sys, want,
            "$system: every write, connection, unix socket and the kill must fail"
        );
        // the model built from the profile works, and outside the sandbox the same attempts succeed
        let r = Command::new("timeout")
            .arg("10")
            .arg(tmp.join("obj/Vt"))
            .current_dir(&tmp)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        assert!(out.contains("attempts=0"), "{out}");
        for p in paths {
            assert!(
                p.exists(),
                "outside the sandbox {} must be writable",
                p.display()
            );
        }
        assert!(
            listener.accept().is_ok(),
            "outside the sandbox the connection must go through"
        );
    };
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(ok));
    cleanup();
    let _ = victim.kill();
    let _ = victim.wait();
    let _ = std::fs::remove_file(&sock_tmp);
    if let Some(k) = &kept {
        let _ = std::fs::remove_dir_all(k);
    }
    let _ = std::fs::remove_dir_all(&tmp);
    if let Err(e) = res {
        std::panic::resume_unwind(e);
    }
}

/// With a sandbox every kind of side effect trains (the file names that used to be skipped included).
#[test]
fn with_a_sandbox_the_designs_that_used_to_be_skipped_are_trained() {
    let Some(pd) = have_profdata() else { return };
    if carcilator::sandbox::available().is_err() {
        return;
    }
    for (tag, sv, c) in [
        ("sb-system", WITH_SYSTEM, None),
        ("sb-dpi", WITH_DPI, Some(DPI_C)),
        ("sb-abs", WITH_FILE_ABS, None),
        ("sb-dotdot", WITH_FILE_DOTDOT, None),
        ("sb-runtime", WITH_FILE_RUNTIME, None),
    ] {
        let (log, out) = build_and_run(tag, sv, c, &[("CARC_LLVM_PROFDATA", pd)]);
        assert!(
            log.contains("self-profile: instrumented build"),
            "{tag}: {log}"
        );
        assert!(!out.is_empty(), "{tag}");
    }
    let _ = std::fs::remove_file("/tmp/selfprofile_abs_out.txt");
}

/// The profile the training run writes is keyed by the instrumented build's symbol names, which carry the crate hash (`-C metadata`).
/// The profile build must have the same one: a different `-C metadata` (cargo mixes the profile's `rustflags` and the path of a
/// rustc wrapper into it) makes every function miss its profile without a message (BlackParrot +36 % cycles, found by lane v10-build).
#[test]
fn the_instrumented_and_the_profile_build_give_the_generated_crate_the_same_hash() {
    same_hash("hash", &[]);
}

/// The same without the prebuilt-runtime pool, which is also what a build gets when the pool cannot seed its target directory (a pruned
/// pool, a full disk): the step flags must reach the generated crates through the wrapper there too. They used to go into `RUSTFLAGS`,
/// the wrapper never ran and the step log stayed empty (lane v10-flake: the two tests here failed in the parallel run only).
#[test]
fn the_step_flags_reach_the_generated_crates_through_the_wrapper_without_the_runtime_pool() {
    same_hash("hash-nopool", &[("CARC_NO_RT_PREBUILD", "1")]);
}

/// The same under a selected nightly (`CARC_RUSTC_TOOLCHAIN`, default `nightly-2026-11-17`, skipped when it is not installed):
/// its LLVM writes another raw profile version than `have_profdata`'s LLVM 22 reads, so the profile is merged with the toolchain's own
/// `llvm-profdata` (`CARC_LLVM_PROFDATA` emptied).
#[test]
fn the_instrumented_and_the_profile_build_give_the_generated_crate_the_same_hash_on_a_nightly() {
    let tc =
        std::env::var("CARC_RUSTC_TOOLCHAIN").unwrap_or_else(|_| "nightly-2026-11-17".to_string());
    let home = std::env::var("HOME").unwrap_or_default();
    let dir = std::path::Path::new(&home)
        .join(format!(".rustup/toolchains/{tc}-x86_64-unknown-linux-gnu"));
    if !dir
        .join("lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-profdata")
        .is_file()
    {
        eprintln!("skipped: toolchain {tc} (with llvm-tools) not installed");
        return;
    }
    same_hash(
        "hash-nightly",
        &[
            ("CARC_RUSTC_TOOLCHAIN", tc.as_str()),
            ("CARC_LLVM_PROFDATA", ""),
        ],
    );
}

/// The default mode: no `CARC_RUSTC_TOOLCHAIN`, no profdata pin: the pinned nightly (or, where it is missing, stable) with its own tool.
#[test]
fn the_instrumented_and_the_profile_build_give_the_generated_crate_the_same_hash_by_default() {
    same_hash_with("hash-default", &[], false);
}

fn same_hash(tag: &str, extra: &[(&str, &str)]) {
    same_hash_with(tag, extra, true);
}

fn same_hash_with(tag: &str, extra: &[(&str, &str)], pin_profdata: bool) {
    let Some(pd) = have_profdata() else { return };
    let log = std::env::temp_dir().join(format!("carc-steplog-{}-{tag}.txt", std::process::id()));
    let _ = std::fs::remove_file(&log);
    // (the plain flow: the tiered one, the default, regenerates the source between the two builds)
    let mut env = vec![
        ("CARC_STEP_LOG", log.to_str().unwrap()),
        ("CARC_TIERS", "0"),
    ];
    if pin_profdata {
        env.push(("CARC_LLVM_PROFDATA", pd));
    }
    env.extend_from_slice(extra);
    let (out, _) = build_and_run(tag, PLAIN, None, &env);
    assert!(out.contains("self-profile: instrumented build"), "{out}");
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let meta = |l: &str| {
        l.split_whitespace()
            .find_map(|w| w.strip_prefix("metadata=").map(str::to_owned))
    };
    let of = |step: &str| -> Vec<(String, String)> {
        text.lines()
            .filter(|l| l.contains(step))
            .filter_map(|l| Some((l.split_whitespace().next()?.to_owned(), meta(l)?)))
            .collect()
    };
    let (gen_, use_) = (of("profile-generate="), of("profile-use="));
    assert!(
        !gen_.is_empty() && !use_.is_empty(),
        "no `profile-generate=`/`profile-use=` line in the step log ({tag}); build log: {out}\nstep log: {text}"
    );
    for (name, m) in &gen_ {
        assert!(
            use_.iter().any(|(n, u)| n == name && u == m),
            "crate {name}: `-C metadata` of the instrumented build {m} is not the profile build's {use_:?}"
        );
    }
}

/// The X-residency recorder is compile time for nothing unless something reads the recording (lane v10-build2: -6.8 % of the whole
/// build on VeeR-EH1): the instrumented step takes `--cfg carc_xres` only when `CARC_XRES_REC` (or REGEN/SAVE) asks for it.
#[test]
fn the_recorder_is_compiled_into_the_instrumented_model_only_on_request() {
    let Some(pd) = have_profdata() else { return };
    for (tag, extra, want) in [("xr-off", None, false), ("xr-on", Some("1"), true)] {
        let log = std::env::temp_dir().join(format!("carc-xrlog-{}-{tag}.txt", std::process::id()));
        let _ = std::fs::remove_file(&log);
        // (the plain flow: the tiered one, the default, needs the recorder in every first pass)
        let mut env = vec![
            ("CARC_LLVM_PROFDATA", pd),
            ("CARC_STEP_LOG", log.to_str().unwrap()),
            ("CARC_TIERS", "0"),
        ];
        if let Some(v) = extra {
            env.push(("CARC_XRES_REC", v));
        }
        let (out, _) = build_and_run(tag, PLAIN, None, &env);
        assert!(out.contains("self-profile: instrumented build"), "{out}");
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        let gen_lines: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("profile-generate="))
            .collect();
        assert!(
            !gen_lines.is_empty(),
            "{tag}: no `profile-generate=` line in the step log; build log: {out}\nstep log: {text}"
        );
        for l in gen_lines {
            assert_eq!(l.contains("--cfg carc_xres"), want, "{tag}: {l}");
        }
    }
}

/// A design with X in it (an unreset register, an X written during reset, a never-written memory word, a select that reads them
/// once the counter is past 20): the tiered model must print what the interpreter prints.
const WITH_X: &str = r#"
module top;
  logic clk = 0;
  logic rst = 1;
  logic [7:0] u, r, t, d, e;
  logic [7:0] m [0:3];
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (rst) begin r <= 0; t <= 8'bx; end else begin r <= r + 1; t <= 8'd5; end
    u <= u + 1;
    if (rst) begin m[0] <= 0; m[1] <= 0; m[3] <= 0; end
  end
  assign d = (r > 8'd20) ? (u ^ t) : 8'd7;
  assign e = m[r[1:0]] + r;
  initial begin #33 rst = 0; end
  initial begin
    #1500;
    $display("r=%0d u=%b t=%0d d=%b e=%b m2=%b", r, u, t, d, e, m[2]);
    $finish;
  end
endmodule
"#;

/// Lane v10-m4: `CARC_TIERS=auto` (one instrumented build of the normal source records the region and the profile, the source is
/// regenerated with tier S) and `auto2` (a second instrumented build of the tiered source) both train, build the tiered model, and
/// print what the interpreter prints for a design with X.
#[test]
fn a_tiered_build_trains_and_runs_and_prints_what_the_interpreter_prints() {
    let Some(pd) = have_profdata() else { return };
    let (_, want) = build_and_run(
        "tier-oracle",
        WITH_X,
        None,
        &[
            ("CARCILATOR_CODEGEN", "interp"),
            ("CARC_NO_SELF_PROFILE", "1"),
        ],
    );
    assert!(want.contains("r="), "{want}");
    assert!(want.contains('x'), "the design must show an X: {want}");
    for mode in ["auto1", "auto", "auto2"] {
        let (log, got) = build_and_run(
            &format!("tier-{mode}"),
            WITH_X,
            None,
            &[
                ("CARC_LLVM_PROFDATA", pd),
                ("CARC_TIERS", mode),
                ("CARC_NATIVE_LOG", "1"),
            ],
        );
        assert!(log.contains("self-profile: x region"), "{mode}: {log}");
        assert!(
            log.contains("CARC_TIERS: ") && log.contains("four-state variables cold"),
            "{mode}: tier S was not generated after the training run: {log}"
        );
        assert!(
            log.contains("self-profile: instrumented build"),
            "{mode}: {log}"
        );
        assert_eq!(got, want, "{mode}: {log}");
    }
    // without the training (no profdata) nothing is tiered and the model still runs
    let (log, got) = build_and_run(
        "tier-noprof",
        WITH_X,
        None,
        &[
            ("CARC_LLVM_PROFDATA", "/nonexistent/llvm-profdata"),
            ("CARC_TIERS", "auto"),
            ("CARC_NATIVE_LOG", "1"),
        ],
    );
    assert!(!log.contains("four-state variables cold"), "{log}");
    assert_eq!(got, want, "{log}");
}
