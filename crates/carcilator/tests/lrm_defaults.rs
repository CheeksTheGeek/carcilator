// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Lane v8-lrmdef: plain runs follow IEEE 1800-2023, `--verilator-compat` selects Verilator's
//! behaviour (docs/divergences.md, "LRM default and `--verilator-compat`"). Every row is built in the
//! interpreter (`--interp`) and in pure native code (`CARCILATOR_CODEGEN=native-only`).
use std::process::Command;

static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Build `tests/sv/<file>` with `flags`, run it: (stdout+stderr of the run without `- ` report
/// lines, exit status).
fn run(file: &str, native: bool, flags: &[&str]) -> (String, i32) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-lrmdef-{}-{}-{}",
            native,
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sv = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sv")
        .join(file);
    let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    c.current_dir(&tmp).env("LC_ALL", "C");
    if native {
        c.env("CARCILATOR_CODEGEN", "native-only");
    } else {
        c.arg("--interp");
    }
    let b = c
        .args([
            "--binary",
            "--timing",
            "-Wno-fatal",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
        ])
        .args(flags)
        .arg(&sv)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&b.stderr).into_owned();
    assert!(b.status.success(), "build: {text}");
    assert!(
        !text.contains("using the hybrid"),
        "native codegen fell back: {text}"
    );
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let all = String::from_utf8_lossy(&r.stdout).into_owned() + &String::from_utf8_lossy(&r.stderr);
    let out: String = all
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect();
    let _ = std::fs::remove_dir_all(&tmp);
    (out, r.status.code().unwrap_or(-1))
}

/// Both engines print exactly `want` and exit with `rc`.
fn check(file: &str, flags: &[&str], want: &str, rc: i32) {
    for native in [false, true] {
        let (out, code) = run(file, native, flags);
        let who = if native { "native" } else { "interp" };
        assert_eq!(out, want, "{who} {file} {flags:?}");
        assert_eq!(code, rc, "{who} rc {file} {flags:?}");
    }
}

/// LRM 6.3, 6.8: four-state variables start as X, an undriven net is Z.
#[test]
fn four_state_values_are_the_default() {
    check("lrm_def_four_state.sv", &[], "a=xxxx w=z i=0 b=0\n", 0);
    check(
        "lrm_def_four_state.sv",
        &["--four-state"],
        "a=xxxx w=z i=0 b=0\n",
        0,
    );
    check(
        "lrm_def_four_state.sv",
        &["--fourstate"],
        "a=xxxx w=z i=0 b=0\n",
        0,
    );
}

#[test]
fn two_state_and_compat_select_verilators_values() {
    let two = "a=0000 w=0 i=0 b=0\n";
    check("lrm_def_four_state.sv", &["--two-state"], two, 0);
    check("lrm_def_four_state.sv", &["--no-fourstate"], two, 0);
    check("lrm_def_four_state.sv", &["--verilator-compat"], two, 0);
    // an explicit option beats `--verilator-compat`, whatever the order
    check(
        "lrm_def_four_state.sv",
        &["--verilator-compat", "--four-state"],
        "a=xxxx w=z i=0 b=0\n",
        0,
    );
    check(
        "lrm_def_four_state.sv",
        &["--four-state", "--verilator-compat"],
        "a=xxxx w=z i=0 b=0\n",
        0,
    );
}

const ASSERT_CONTINUES: &str = "[0] %Error: lrm_def_assert_continues.sv:4: Assertion failed in t: 'assert' failed.\n\
[0] %Error: lrm_def_assert_continues.sv:5: Assertion failed in t: 'assert' failed.\n\
after\n\
[1] %Error: lrm_def_assert_continues.sv:11: Assertion failed in t: 'assert' failed.\n\
[3] %Error: lrm_def_assert_continues.sv:11: Assertion failed in t: 'assert' failed.\n\
[5] %Error: lrm_def_assert_continues.sv:11: Assertion failed in t: 'assert' failed.\n\
[7] %Error: lrm_def_assert_continues.sv:11: Assertion failed in t: 'assert' failed.\n\
[9] %Error: lrm_def_assert_continues.sv:11: Assertion failed in t: 'assert' failed.\n\
end\n\
[10] %Error: lrm_def_assert_continues.sv:8: Assertion failed in t: explicit\n";

/// LRM 16.3, 16.14.1, 20.10: a failed assertion without an else reports `$error`; simulation continues
/// (immediate, deferred and concurrent), and so does a plain `$error` call.
#[test]
fn failed_assertion_reports_and_continues_by_default() {
    check("lrm_def_assert_continues.sv", &[], ASSERT_CONTINUES, 0);
    check(
        "lrm_def_assert_continues.sv",
        &["--no-stop-fail"],
        ASSERT_CONTINUES,
        0,
    );
}

#[test]
fn failed_assertion_stops_with_compat_or_stop_fail() {
    let stops = "[0] %Error: lrm_def_assert_continues.sv:4: Assertion failed in t: 'assert' failed.\n\
%Error: lrm_def_assert_continues.sv:4: Verilog $stop\nAborting...\n";
    for flags in [&["--verilator-compat"][..], &["--stop-fail"]] {
        for native in [false, true] {
            let (out, code) = run("lrm_def_assert_continues.sv", native, flags);
            // the `$stop` line carries the path of the source file; compare from its name on
            let out: String = out
                .lines()
                .map(|l| match l.find("lrm_def_assert_continues.sv") {
                    Some(i) if l.starts_with("%Error: /") => format!("%Error: {}\n", &l[i..]),
                    _ => format!("{l}\n"),
                })
                .collect();
            assert_eq!(out, stops, "native={native} {flags:?}");
            assert_eq!(code, 1, "native={native} {flags:?}");
        }
    }
    // an explicit `--no-stop-fail` beats `--verilator-compat`
    check(
        "lrm_def_assert_continues.sv",
        &["--verilator-compat", "--no-stop-fail"],
        ASSERT_CONTINUES,
        0,
    );
}

const COVER_HITS: &str = "cover hit\ncp hit\ncp hit\ncp hit\n";

/// LRM 16.14.3: the pass action of a cover directive runs (immediate cover, `cover property`).
#[test]
fn cover_pass_actions_run_by_default() {
    check("lrm_def_cover_actions.sv", &[], COVER_HITS, 0);
}

#[test]
fn cover_pass_actions_are_dropped_in_compat_unless_coverage_user() {
    check("lrm_def_cover_actions.sv", &["--verilator-compat"], "", 0);
    check(
        "lrm_def_cover_actions.sv",
        &["--verilator-compat", "--coverage-user"],
        COVER_HITS,
        0,
    );
    check(
        "lrm_def_cover_actions.sv",
        &["--verilator-compat", "--cover-actions"],
        COVER_HITS,
        0,
    );
    check("lrm_def_cover_actions.sv", &["--no-cover-actions"], "", 0);
}

/// LRM 28.12: two strong drivers of opposite value give X; Verilator's two-state domain reads 1.
#[test]
fn equal_strength_conflict_is_x_by_default_and_one_in_compat() {
    check("lrm_def_equal_strength.sv", &[], "w=x\n", 0);
    check(
        "lrm_def_equal_strength.sv",
        &["--verilator-compat"],
        "w=1\n",
        0,
    );
}

/// LRM 23.3.3: an `inout` port of packed-struct type is connected; Verilator #4925 drops it.
#[test]
fn packed_struct_inout_is_connected_by_default_and_dropped_in_compat() {
    check("lrm_def_packed_inout.sv", &[], "10\n", 0);
    check(
        "lrm_def_packed_inout.sv",
        &["--verilator-compat"],
        "00\n",
        0,
    );
    check(
        "lrm_def_packed_inout.sv",
        &["--legacy-packed-inout"],
        "zz\n",
        0,
    );
    check(
        "lrm_def_packed_inout.sv",
        &["--legacy-packed-inout", "--two-state"],
        "00\n",
        0,
    );
}

/// LRM 18.14: every process draws from its own RNG; Verilator draws every process from one global stream.
/// `--verilator-compat` implies `--legacy-random-stream`, and each can be set back on its own.
#[test]
fn random_streams_are_per_process_by_default_and_global_in_compat() {
    for native in [false, true] {
        let f = "lrm_def_random.sv";
        let lrm = run(f, native, &[]);
        let compat = run(f, native, &["--verilator-compat"]);
        let legacy = run(f, native, &["--legacy-random-stream"]);
        assert_ne!(
            lrm.0, compat.0,
            "native={native}: compat draws the global stream"
        );
        assert_eq!(compat, legacy, "native={native}");
        assert_eq!(
            run(
                f,
                native,
                &["--verilator-compat", "--no-legacy-random-stream"]
            ),
            lrm,
            "native={native}"
        );
    }
}

/// LRM 16.14.1: a concurrent assertion's action block runs in the Reactive region, after the NBA update of its
/// clock edge, so it reads the counter already incremented. Verilator runs it in the Active region.
#[test]
fn assertion_actions_run_in_the_reactive_region_by_default_and_the_active_region_in_compat() {
    check("lrm_def_assert_region.sv", &[], "n=1\nn=2\nn=3\nn=4\n", 0);
    check(
        "lrm_def_assert_region.sv",
        &["--verilator-compat"],
        "n=0\nn=1\nn=2\nn=3\n",
        0,
    );
    check(
        "lrm_def_assert_region.sv",
        &["--legacy-assertions"],
        "n=0\nn=1\nn=2\nn=3\n",
        0,
    );
    check(
        "lrm_def_assert_region.sv",
        &["--verilator-compat", "--no-legacy-assertions"],
        "n=1\nn=2\nn=3\nn=4\n",
        0,
    );
}

/// LRM 21.7.1: `$dumpfile`/`$dumpvars` write a VCD without any `--trace*` option; Verilator ignores them.
#[test]
fn dump_tasks_write_a_vcd_by_default_and_are_ignored_in_compat() {
    for native in [false, true] {
        let wrote = |flags: &[&str]| {
            let tmp = std::env::var_os("TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join(format!(
                    "carc-lrmdef-dump-{}-{}-{}",
                    native,
                    std::process::id(),
                    SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                ));
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).unwrap();
            let sv =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sv/lrm_def_dump.sv");
            let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
            c.current_dir(&tmp).env("LC_ALL", "C");
            if native {
                c.env("CARCILATOR_CODEGEN", "native-only");
            } else {
                c.arg("--interp");
            }
            let b = c
                .args([
                    "--binary",
                    "--timing",
                    "-Wno-fatal",
                    "--prefix",
                    "Vt",
                    "-Mdir",
                    "obj",
                    "--top-module",
                    "t",
                ])
                .args(flags)
                .arg(&sv)
                .output()
                .unwrap();
            assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
            let r = Command::new(tmp.join("obj/Vt"))
                .current_dir(&tmp)
                .output()
                .unwrap();
            assert!(r.status.success());
            let w = tmp.join("lrm_def_dump.vcd").exists();
            let _ = std::fs::remove_dir_all(&tmp);
            w
        };
        assert!(
            wrote(&[]),
            "native={native}: the LRM default writes the VCD"
        );
        assert!(!wrote(&["--verilator-compat"]), "native={native}");
        assert!(!wrote(&["--no-dump-lrm"]), "native={native}");
        assert!(
            wrote(&["--verilator-compat", "--dump-lrm"]),
            "native={native}"
        );
    }
}

/// Integration v67 regressions (lane v8-v67asm): a parameterized and a nested class type in a procedural local, a
/// `static` variable of a named block reached through its hierarchical name, from another module and from its own
/// process (9.3.4, 6.21; v8-fkern2's separate rule for the latter is superseded by the promotion of block statics), and a sequential UDP, an edge-triggered flop that `--comb-nba-blocking` (implied by
/// `--verilator-compat`) must not turn into a blocking write.
#[test]
fn v67_merge_regressions() {
    check("v67_param_class_local.sv", &[], "param=7 nested=5\n", 0);
    check("v67_block_static_hier.sv", &[], "local=13\nstatic=3\n", 0);
    for native in [false, true] {
        let plain = run("v67_udp_seq_comb_nba.sv", native, &[]);
        let compat = run("v67_udp_seq_comb_nba.sv", native, &["--verilator-compat"]);
        assert_eq!(plain, compat, "native={native}");
        assert!(
            plain.0.starts_with("cycle=0 q=1\ncycle=1 q=1\n"),
            "{}",
            plain.0
        );
    }
}

/// Lane v10-lrma: a `ref` argument of a static subroutine (13.5.2) and a constant function that
/// reads a non-local variable (13.4.3) are errors by default and accepted in compat.
#[test]
fn static_ref_argument_and_nonlocal_constant_function_are_errors_by_default() {
    let dir = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-lrmdef-diag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases = [
        (
            "ref.sv",
            "module t; function void f(ref int a); endfunction endmodule\n",
        ),
        (
            "cf.sv",
            "module t; int v = 1; function automatic int g(); return v; endfunction localparam int P = g(); endmodule\n",
        ),
    ];
    for (name, src) in cases {
        let f = dir.join(name);
        std::fs::write(&f, src).unwrap();
        for (flags, ok) in [(&[][..], false), (&["--verilator-compat"][..], true)] {
            let r = Command::new(env!("CARGO_BIN_EXE_carcilator"))
                .args(["--lint-only", "--top-module", "t"])
                .args(flags)
                .arg(&f)
                .output()
                .unwrap();
            assert_eq!(r.status.success(), ok, "{name} {flags:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lane v10-lrmb: rules slang reports (or the elaborator checks) that Verilator accepts are errors
/// by default and accepted with `--verilator-compat`: a keyed struct pattern that leaves a member
/// uncovered (10.9.2), a variable on an inout port (23.3.3), an unsized constant in a
/// concatenation (11.4.12) and `===` on a real (11.3.1). An unknown `pragma` is ignored (22.11).
/// (A value used before its declaration stays accepted: see docs/spikes/v10-lrmb.md.)
#[test]
fn lrm_round2_front_errors_by_default() {
    let dir = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-lrmdef-r2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // (name, source, default is an error, compat is accepted)
    let cases = [
        (
            "pat.sv",
            "module t; typedef struct { int a; int b; } s_t; s_t s = '{a: 1}; endmodule\n",
            true,
            true,
        ),
        (
            "inout.sv",
            "module m(inout a); endmodule\nmodule t; logic v; m u(v); endmodule\n",
            true,
            true,
        ),
        (
            "concat.sv",
            "module t; logic [7:0] r = {1, 2}; endmodule\n",
            true,
            false,
        ),
        (
            // LRM 5.7.1: an unbased unsized literal is 1 bit wide in a self-determined context, so it
            // is legal in a concatenation (OpenPiton csr_regfile.sv: `{'0, '0, 1'b0}`)
            "concat_unbased.sv",
            "module t; logic [2:0] r = {'0, '1, 1'b0}; endmodule\n",
            false,
            true,
        ),
        (
            "pragma.sv",
            "`pragma unknown_pragma_zz foo\nmodule t; endmodule\n",
            false,
            false,
        ),
    ];
    for (name, src, err, compat_ok) in cases {
        let f = dir.join(name);
        std::fs::write(&f, src).unwrap();
        for (flags, rejected) in [(&[][..], err), (&["--verilator-compat"][..], !compat_ok)] {
            let r = Command::new(env!("CARGO_BIN_EXE_carcilator"))
                .args(["--lint-only", "--top-module", "t"])
                .args(flags)
                .arg(&f)
                .output()
                .unwrap();
            assert_eq!(!r.status.success(), rejected, "{name} {flags:?}");
        }
    }
    // `===` on a real is found while lowering, so it needs a compile
    let f = dir.join("realeq.sv");
    std::fs::write(
        &f,
        "module t; real a = 1.0; logic b = (a === 1.0); endmodule\n",
    )
    .unwrap();
    let r = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .args(["--interp", "--binary", "--top-module", "t", "-Mdir"])
        .arg(dir.join("obj"))
        .arg(&f)
        .output()
        .unwrap();
    assert!(!r.status.success(), "real === must be rejected");
    let _ = std::fs::remove_dir_all(&dir);
}
