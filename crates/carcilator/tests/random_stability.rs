// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Random stability (IEEE 1800-2023 18.14): every process owns an RNG seeded from its identity
//! (static) or its parent's RNG (fork), so an extra draw in one process does not move another's
//! values, and the interpreter and native code draw the same numbers. `--legacy-random-stream`
//! restores Verilator's one global stream.
use std::path::Path;
use std::process::Command;

const SV: &str = "module sub;\n initial begin #3; $display(\"sub %0d %0d\", $urandom, $urandom); end\nendmodule\n\
class K; rand int x; endclass\n\
module t;\n sub s0(); sub s1(); K k; bit ck;\n \
 initial begin : A\n k = new; $display(\"A1 %0d\", $urandom);\n \
  fork begin #1 $display(\"fa %0d\", $urandom); end begin #2 $display(\"fb %0d\", $urandom); end join\n \
  void'(k.randomize()); $display(\"kx %0d\", k.x); $display(\"A2 %0d\", $urandom);\n end\n \
 initial begin #1 EXTRA $display(\"B %0d\", $urandom); end\n \
 always @(posedge ck) $display(\"al %0d\", $urandom);\n \
 initial begin #5 ck = 1; #1 $finish; end\nendmodule\n";

fn work(tag: &str) -> std::path::PathBuf {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-rstab-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    tmp
}

/// Lines of the program's output that are draws (`name value`), from the interpreter or native.
fn run(src: &str, native: bool, extra: &[&str], tag: &str) -> Vec<String> {
    let tmp = work(tag);
    std::fs::write(tmp.join("t.sv"), src).unwrap();
    let bin = env!("CARGO_BIN_EXE_carcilator");
    let out = if native {
        let b = Command::new(bin)
            .current_dir(&tmp)
            .env("CARCILATOR_CODEGEN", "native-only")
            .args(["--binary", "--timing", "--top-module", "t"])
            .args(extra)
            .arg("t.sv")
            .output()
            .unwrap();
        let log =
            String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
        assert!(b.status.success(), "{log}");
        let r = Command::new(Path::new(&tmp).join("obj_dir/Vt"))
            .output()
            .unwrap();
        String::from_utf8_lossy(&r.stdout).into_owned()
    } else {
        let b = Command::new(bin)
            .current_dir(&tmp)
            .args(["--interp-run", "--interp-cwd", ".", "--", "--interp", "-cc"])
            .args(["--binary", "--timing", "--top-module", "t"])
            .args(extra)
            .arg("t.sv")
            .output()
            .unwrap();
        String::from_utf8_lossy(&b.stdout).into_owned()
    };
    let _ = std::fs::remove_dir_all(&tmp);
    out.lines()
        .filter(|l| !l.starts_with('-') && !l.starts_with('%'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn interpreter_and_native_draw_the_same_numbers() {
    let src = SV.replace("EXTRA", "");
    let i = run(&src, false, &[], "i");
    let n = run(&src, true, &[], "n");
    assert!(i.len() >= 9, "{i:?}");
    assert_eq!(i, n);
}

#[test]
fn an_extra_draw_in_another_process_moves_nothing() {
    let base = SV.replace("EXTRA", "");
    let more = SV.replace("EXTRA", "void'($urandom); void'($urandom);");
    for native in [false, true] {
        let a = run(&base, native, &[], "a");
        let b = run(&more, native, &[], "b");
        let keep = |v: &[String]| -> Vec<String> {
            v.iter().filter(|l| !l.starts_with("B ")).cloned().collect()
        };
        assert_eq!(keep(&a), keep(&b), "native={native}");
        assert_ne!(
            a.iter().find(|l| l.starts_with("B ")),
            b.iter().find(|l| l.starts_with("B "))
        );
    }
}

#[test]
fn legacy_random_stream_shares_one_stream() {
    let base = SV.replace("EXTRA", "");
    let more = SV.replace("EXTRA", "void'($urandom); void'($urandom);");
    for native in [false, true] {
        let a = run(&base, native, &["--legacy-random-stream"], "la");
        let b = run(&more, native, &["--legacy-random-stream"], "lb");
        assert_ne!(a, b, "native={native}");
    }
}
