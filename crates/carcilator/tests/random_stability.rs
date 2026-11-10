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

const SEED_BASE: &str = include_str!("../../../tests/lrm/rand/seed_order_18_14_1.sv");
const SEED_ALT: &str = include_str!("../../../tests/lrm/rand/seed_order_18_14_1.alt.sv");

fn draws(v: Vec<String>) -> Vec<String> {
    let mut d: Vec<String> = v.into_iter().filter(|l| l.starts_with("D ")).collect();
    d.sort();
    d
}

/// 18.14.1: a static process and a static-initializer object take the next value of the
/// initialization RNG of their instance, in declaration order: inserting blank and comment lines,
/// and appending a process, an object and an instance, moves no earlier draw (interpreter and
/// native code), and both engines draw the same numbers.
#[test]
fn creation_order_not_source_position_seeds_static_processes() {
    let mut per_engine = Vec::new();
    for native in [false, true] {
        let a = draws(run(SEED_BASE, native, &[], "sa"));
        let b = draws(run(SEED_ALT, native, &[], "sb"));
        assert!(a.len() >= 10, "{a:?}");
        for l in &a {
            assert!(b.contains(l), "native={native}: `{l}` moved by the edits");
        }
        assert!(b.len() > a.len(), "the appended code draws: {b:?}");
        per_engine.push((a, b));
    }
    assert_eq!(per_engine[0], per_engine[1], "interpreter equals native");
}

/// Instances of one module do not draw the same numbers (each has its own initialization RNG).
#[test]
fn instances_have_their_own_initialization_rng() {
    let a = draws(run(SEED_BASE, false, &[], "ia"));
    let sub = |n: &str| {
        a.iter()
            .find(|l| l.starts_with(&format!("D sub {n} ")))
            .cloned()
            .unwrap()
    };
    assert_ne!(
        sub("t.s0").split_once("t.s0").unwrap().1,
        sub("t.s1").split_once("t.s1").unwrap().1
    );
}

/// A process the native optimiser removes (an `always_comb` whose result nothing reads) keeps
/// its place in the creation order: the interpreter, which runs it, and native code, which does
/// not, draw the same numbers.
#[test]
fn a_process_removed_by_the_optimiser_keeps_the_keys_of_the_others() {
    let src = "module t;\n logic u, w;\n always_comb u = w;\n \
 initial begin #1 $display(\"A %0d\", $urandom); end\n \
 initial begin #2 $display(\"B %0d\", $urandom); end\nendmodule\n";
    let i = run(src, false, &[], "di");
    let n = run(src, true, &[], "dn");
    assert!(
        i.iter()
            .filter(|l| l.starts_with("A ") || l.starts_with("B "))
            .count()
            == 2,
        "{i:?}"
    );
    assert_eq!(i, n);
}

/// `--legacy-random-stream` reaches a native model run by the generated `-cc --exe --main` driver: its steps run
/// on the driver's shared context, which has to take the stream mode from the model (it did not: the model drew
/// from its per-process RNG, so `t_runflag_seed`, `t_x_rand_stability_trace` and `..._add_trace` failed natively).
/// The numbers are Verilator's (`t_runflag_seed`: `$random` under `+verilator+seed+5` / `+6`).
#[test]
fn legacy_random_stream_reaches_a_native_model_run_by_the_driver_main() {
    let tmp = work("drv");
    std::fs::write(
        tmp.join("t.sv"),
        "module t;\n initial begin automatic integer r = $random; $display(\"r=%h\", r); $finish; end\nendmodule\n",
    )
    .unwrap();
    std::fs::create_dir(tmp.join("obj")).unwrap();
    let bin = env!("CARGO_BIN_EXE_carcilator");
    let build = |legacy: bool, dir: &str| {
        let mut c = Command::new(bin);
        c.current_dir(&tmp)
            .env("CARCILATOR_CODEGEN", "native-only")
            .args([
                "--cc", "--exe", "--build", "--main", "--timing", "-Mdir", dir,
            ]);
        if legacy {
            c.arg("--legacy-random-stream");
        }
        let b = c.arg("t.sv").output().unwrap();
        let log =
            String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
        assert!(b.status.success(), "{log}");
    };
    let draw = |dir: &str, seed: u32| -> String {
        let r = Command::new(tmp.join(dir).join("Vt"))
            .arg(format!("+verilator+seed+{seed}"))
            .output()
            .unwrap();
        String::from_utf8_lossy(&r.stdout)
            .lines()
            .find(|l| l.starts_with("r="))
            .unwrap_or_default()
            .to_owned()
    };
    build(true, "obj");
    assert_eq!(draw("obj", 5), "r=2e564fe1");
    assert_eq!(draw("obj", 6), "r=3dca891b");
    std::fs::create_dir(tmp.join("obj2")).unwrap();
    build(false, "obj2");
    assert_ne!(
        draw("obj2", 5),
        "r=2e564fe1",
        "the LRM default is per-process"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
