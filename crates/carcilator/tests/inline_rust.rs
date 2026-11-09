// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--inline-rust`: `$c` / `$cpure` bodies are Rust, run in native generated code through the
//! scoped handle `carcilator_rt::inline::InlineCx` (`docs/rust-api.md`). Every case builds a
//! design with the native generator (no interpreter code in the binary, no hybrid fallback),
//! runs it with a timeout and checks the output. The Rust-text twins of Verilator's `t_c_this`,
//! `t_initial`, `t_leak` (finish from inline code), `t_cpure`, plus a `$c` expression with a
//! width and a `$c` that touches a public variable.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

struct Built {
    log: String,
    out: String,
}

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("carc-inline-rust-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn interpreter_symbols(bin: &Path) -> usize {
    let o = Command::new("nm").arg(bin).output().expect("nm");
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter(|l| l.contains("carc_interp"))
        .count()
}

/// Build `src` as `t.v` natively with `--inline-rust`; `Err` is the build log.
fn build(
    name: &str,
    src: &str,
    extra: &[&str],
    native: bool,
) -> Result<(PathBuf, PathBuf), String> {
    let work = work_dir(name);
    std::fs::write(work.join("t.v"), src).unwrap();
    let out = work.join("obj");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&work);
    if native {
        cmd.env("CARCILATOR_CODEGEN", "native");
    } else {
        cmd.env_remove("CARCILATOR_CODEGEN");
    }
    cmd.args([
        "--binary",
        "--two-state",
        "--build",
        "--inline-rust",
        "--prefix",
        "Vt",
        "-Mdir",
    ])
    .arg(&out)
    .args(extra)
    .arg("t.v");
    let b = cmd.output().expect("run carcilator");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    if !b.status.success() {
        return Err(log);
    }
    assert!(
        !log.contains("using the hybrid"),
        "{name}: fell back to the hybrid generator:\n{log}"
    );
    let exe = out.join("Vt");
    assert_eq!(
        interpreter_symbols(&exe),
        0,
        "{name}: the native binary links interpreter code"
    );
    Ok((work, exe))
}

fn run(name: &str, src: &str, extra: &[&str]) -> Built {
    let (work, exe) = build(name, src, extra, true).unwrap_or_else(|l| panic!("{name}: {l}"));
    let mut child = Command::new(&exe)
        .current_dir(&work)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run model");
    let start = std::time::Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().unwrap();
            panic!("{name}: the model did not stop (60 s)");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let r = child.wait_with_output().unwrap();
    let out = format!(
        "{}{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let _ = std::fs::remove_dir_all(&work);
    Built {
        log: String::new(),
        out,
    }
}

/// Output lines without the simulator's own banner / summary.
fn lines(b: &Built) -> Vec<String> {
    let _ = &b.log;
    b.out
        .lines()
        .filter(|l| !l.starts_with("- ") && !l.starts_with("%Info") && !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `t_c_this`: operands are typed values spliced into the text, in a statement `$c` of a clocked
/// block that is otherwise static.
#[test]
fn statement_operands_in_a_clocked_block() {
    let b = run(
        "this",
        r#"module t;
  reg clk = 0;
  int cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    $c("let xthis = ", clk, "; let thisx = xthis; let xthisx = thisx; cx.print(&format!(\"xthisx={}\\n\", xthisx));");
    cyc <= cyc + 1;
    if (cyc == 2) $finish;
  end
endmodule
"#,
        &[],
    );
    assert_eq!(lines(&b), ["xthisx=1", "xthisx=1", "xthisx=1"], "{}", b.out);
}

/// `t_initial`: an `initial` block that runs Rust and reads the context and the scope; the scope
/// name is the one `%m` prints.
#[test]
fn initial_block_reads_context_and_scope() {
    let b = run(
        "initial",
        r#"module t;
  initial begin
    $c("cx.print(&format!(\"time={}\\n\", cx.time()));");
    $c("cx.print(&format!(\"scope={}\\n\", cx.scope()));");
    $display("scope=%m");
    #7 $c("cx.print(&format!(\"time={}\\n\", cx.time()));");
  end
endmodule
"#,
        &[],
    );
    let l = lines(&b);
    assert_eq!(l.len(), 4, "{}", b.out);
    assert_eq!(l[0], "time=0");
    assert_eq!(l[1], l[2], "$c scope vs %m: {}", b.out);
    assert_eq!(l[3], "time=7");
}

/// `t_leak`: `gotFinish(true)` from inline code ends the run without a `$finish` message.
#[test]
fn finish_from_inline_code() {
    let b = run(
        "leak",
        r#"module t;
  reg clk = 0;
  integer cyc = 1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    $display("cyc=%0d", cyc);
    if (cyc == 2) $c("cx.set_got_finish(true);");
  end
endmodule
"#,
        &[],
    );
    assert_eq!(lines(&b), ["cyc=1", "cyc=2"], "{}", b.out);
    assert!(!b.out.contains("Verilog $finish"), "{}", b.out);
}

/// `$cN(...)` and `$c(...)` expressions: the result is truncated or extended to the width the
/// context gives, 64 bits work, an unsigned operand wraps in its own width, a signed one keeps
/// its sign; the integer-literal form is unchanged.
#[test]
fn expression_with_a_width() {
    let b = run(
        "width",
        r#"module t;
  logic [7:0] x = 8'd200;
  logic [7:0] r8;
  logic [63:0] r64;
  logic [11:0] r12;
  int y = -5;
  int s, d, one;
  initial begin
    r8 = $c8(x, ".wrapping_add(100)");
    r64 = $c64("0xdead_beef_0000_0001u64");
    r12 = $c12("0x1234u32");
    s = $c("40 + 2");
    d = $c(y, " * 2");
    one = $c32("1");
    $display("%0d %h %h %0d %0d %0d", r8, r64, r12, s, d, one);
  end
endmodule
"#,
        &[],
    );
    assert_eq!(lines(&b), ["44 deadbeef00000001 234 42 -10 1"], "{}", b.out);
}

/// `t_cpure`: a pure expression takes no handle, may be a function body and a continuous
/// assignment.
#[test]
fn cpure_expression() {
    let b = run(
        "cpure",
        r#"function int func();
  static int someVar = 12;
  return $cpure(someVar, "+ 6");
endfunction
module t;
  logic [7:0] a = 8'd100;
  wire [7:0] w = $cpure(a, ".wrapping_mul(3)");
  initial begin
    #1;
    $display("%0d %0d", func(), w);
  end
endmodule
"#,
        &[],
    );
    assert_eq!(lines(&b), ["18 44"], "{}", b.out);
}

/// A `$c` that reads and writes a public variable by name: the write wakes the process waiting
/// on it and is visible to SystemVerilog, a missing name reads as `None`, a handle resolved once
/// reads again.
#[test]
fn public_variable_access() {
    let b = run(
        "public",
        r#"module t;
  int v /*verilator public_flat_rw*/ = 7;
  always @(v) if (v != 7) $display("v changed to %0d", v);
  initial begin
    #1 $c("let n = cx.get_u64(\"v\").unwrap(); cx.put_u64(\"v\", n + 5);");
    #1 $display("v=%0d", v);
    $c("cx.print(&format!(\"missing={:?}\\n\", cx.get_u64(\"nope\")));");
    $c("let h = cx.var(\"v\").unwrap(); cx.write_u64(h, 40); let r = cx.read_u64(h).unwrap(); cx.print(&format!(\"again={}\\n\", r));");
    #1 $display("v=%0d", v);
  end
endmodule
"#,
        &[],
    );
    let l = lines(&b);
    assert_eq!(
        l,
        [
            "v changed to 12",
            "v=12",
            "missing=None",
            "again=40",
            "v changed to 40",
            "v=40"
        ],
        "{}",
        b.out
    );
}

/// rustc rejects the text: the diagnostic names the SystemVerilog file and line of the `$c`.
#[test]
fn compile_error_names_the_sv_line() {
    let err = build(
        "err",
        "module t;\n  initial begin\n    $c(\"let x: u32 = \\\"s\\\";\");\n  end\nendmodule\n",
        &[],
        true,
    )
    .expect_err("the text must not compile");
    assert!(
        err.contains("t.v:3: the Rust text of this $c does not compile"),
        "{err}"
    );
}

/// The interpreter does not run Rust text: without the native generator the option is an error.
#[test]
fn needs_the_native_generator() {
    let err = build(
        "nonative",
        "module t;\n  initial $c(\"cx.finish();\");\nendmodule\n",
        &[],
        false,
    )
    .expect_err("must be refused");
    assert!(
        err.contains("--inline-rust needs the native generator"),
        "{err}"
    );
}

/// Without `--inline-rust` nothing changes: the C++ form is still C++ (here only parsed as a
/// literal), so the option is the only switch.
#[test]
fn literal_c_is_unchanged_without_the_option() {
    let work = work_dir("cxx");
    std::fs::write(
        work.join("t.v"),
        "module t;\n  int a;\n  initial begin a = $c32(\"7\"); $display(\"a=%0d\", a); end\nendmodule\n",
    )
    .unwrap();
    let out = work.join("obj");
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&work)
        .env("CARCILATOR_CODEGEN", "native")
        .args([
            "--binary",
            "--two-state",
            "--build",
            "--prefix",
            "Vt",
            "-Mdir",
        ])
        .arg(&out)
        .arg("t.v")
        .output()
        .unwrap();
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    let r = Command::new(out.join("Vt")).output().unwrap();
    assert!(String::from_utf8_lossy(&r.stdout).contains("a=7"));
    let _ = std::fs::remove_dir_all(&work);
}
