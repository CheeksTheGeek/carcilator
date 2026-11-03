// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Elaboration tests: slang design -> CIR.
//!
//! * `golden_*`: the printed CIR of each of the eight designs in `carc-emit/tests/designs` equals
//!   `tests/golden/<name>.cir` (`UPDATE_GOLDENS=1` rewrites them; review the diff), the design
//!   passes `verify()`, and running it in the interpreter reproduces `tests/golden/<name>.out`,
//!   which `regen_ref.sh` captured from the reference Verilator.
//! * the named tests below exercise one feature each.

use carc_elab::{ElabOptions, elaborate, elaborate_with};
use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
use carc_options::options::Options;
use carc_util::Diag;
use carcilator_rt::context::Context;
use std::path::{Path, PathBuf};

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn design_path(name: &str) -> PathBuf {
    let m = manifest();
    let p = m.join("tests/fixtures").join(format!("{name}.sv"));
    if p.exists() {
        p
    } else {
        m.join("../carc-emit/tests/designs")
            .join(format!("{name}.sv"))
    }
}

/// Compile `path` with slang through the shared front end.
fn slang(path: &Path) -> sv_lang::Design {
    let opts = Options::parse(&["--binary".to_string(), path.display().to_string()]).expect("opts");
    let mut diag = Diag::new_buffered();
    let d = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    d
}

fn elab(name: &str) -> (carc_ir::Design, Diag) {
    let mut diag = Diag::new_buffered();
    let sd = slang(&design_path(name));
    let d = elaborate(&sd, &mut diag);
    (d, diag)
}

fn elab_ok(name: &str) -> carc_ir::Design {
    let (d, mut diag) = elab(name);
    assert_eq!(diag.error_count(), 0, "{name}: {}", diag.take_output());
    if let Err(e) = carc_ir::verify(&d) {
        panic!("{name}: verify failed: {e:?}\n{}", carc_ir::print(&d));
    }
    d
}

/// Run in the interpreter; output normalised like `regen_ref.sh`.
fn run(name: &str, d: &carc_ir::Design) -> (ExitStatus, String) {
    run_with(name, d, XInitial::Zero)
}

fn run_with(name: &str, d: &carc_ir::Design, x_initial: XInitial) -> (ExitStatus, String) {
    let opts = RtOptions {
        x_initial,
        wake_verilator_order: true,
        ..RtOptions::default()
    };
    let mut i = Interp::new(d, opts, Context::for_test());
    let st = i.run();
    let dir = format!("{}/", design_path(name).parent().unwrap().display());
    let text = String::from_utf8_lossy(i.ctx.captured())
        .lines()
        .filter(|l| !l.starts_with("- S i m u l a t i o n") && !l.starts_with("- Verilator: "))
        .map(|l| format!("{}\n", l.replace(&dir, "")))
        .collect::<String>();
    (st, text)
}

fn read_golden(file: &str) -> String {
    std::fs::read_to_string(manifest().join("tests/golden").join(file))
        .unwrap_or_else(|e| panic!("missing golden {file}: {e} (UPDATE_GOLDENS=1 to create)"))
}

fn check_golden(name: &str) {
    let d = elab_ok(name);
    let printed = carc_ir::print(&d);
    let gold = manifest().join("tests/golden").join(format!("{name}.cir"));
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::write(&gold, &printed).unwrap();
    } else {
        assert_eq!(
            printed,
            read_golden(&format!("{name}.cir")),
            "{name}.cir differs"
        );
    }
    let (st, out) = run(name, &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{name}: {st:?}"
    );
    assert_eq!(out, read_golden(&format!("{name}.out")), "{name}: output");
}

#[test]
fn golden_xstate_two_state() {
    let d = elab_ok("xstate_two_state");
    assert!(
        carc_ir::print(&d).contains("two-state"),
        "definition not marked two-state"
    );
    let (st, out) = run("xstate_two_state", &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert_eq!(out, read_golden("xstate_two_state.out"));
}

#[test]
fn golden_case_item_unknown() {
    let d = elab_ok("case_item_unknown");
    let (st, out) = run("case_item_unknown", &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert_eq!(out, read_golden("case_item_unknown.out"));
}

#[test]
fn golden_hier_per_instance() {
    let d = elab_ok("hier_per_instance");
    let (st, out) = run("hier_per_instance", &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert_eq!(out, read_golden("hier_per_instance.out"));
}

#[test]
fn golden_hier_call() {
    let d = elab_ok("hier_call");
    let (st, out) = run("hier_call", &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert_eq!(out, read_golden("hier_call.out"));
}

#[test]
fn golden_assert_immediate() {
    let d = elab_ok("assert_immediate");
    let (st, out) = run("assert_immediate", &d);
    assert!(matches!(st, ExitStatus::Stop), "{st:?}");
    assert_eq!(out, read_golden("assert_immediate.out"));
}

#[test]
fn golden_time_literal_default() {
    let d = elab_ok("time_literal_default");
    let (_, out) = run("time_literal_default", &d);
    assert_eq!(out, read_golden("time_literal_default.out"));
}

#[test]
fn golden_vif_single() {
    let d = elab_ok("vif_single");
    let (_, out) = run("vif_single", &d);
    assert_eq!(out, read_golden("vif_single.out"));
}

#[test]
fn golden_let_decl() {
    let d = elab_ok("let_decl");
    let (_, out) = run("let_decl", &d);
    assert_eq!(out, read_golden("let_decl.out"));
}

#[test]
fn golden_vif_points_to() {
    let d = elab_ok("vif_points_to");
    let (_, out) = run("vif_points_to", &d);
    assert_eq!(out, read_golden("vif_points_to.out"));
}

/// A casez `?` has Z bits but no tri-state meaning: it must not switch the design to four-state
/// nets (the static native schedule cannot carry those).
#[test]
fn casez_wildcard_keeps_two_state_nets() {
    let d = elab_ok("casez_wildcard_two_state");
    for def in d.defs.iter() {
        for v in def.vars.iter() {
            assert!(
                d.types.bits_info(v.ty).is_none_or(|i| !i.four_state),
                "{}: four-state",
                v.name
            );
        }
    }
    let (_, out) = run("casez_wildcard_two_state", &d);
    assert!(out.contains("r=2"), "{out}");
}

/// One Z pad among many unrelated nets: only the pad, what drives it and what it feeds keep
/// four-state types; every other net stays two-state. The counts are printed and asserted both
/// ways (a gate that matches nothing proves nothing).
#[test]
fn tristate_selective_nets() {
    let d = elab_ok("tristate_selective");
    let mut four: Vec<String> = Vec::new();
    let mut two: Vec<String> = Vec::new();
    for def in d.defs.iter() {
        for v in def.vars.iter() {
            if !matches!(
                v.kind,
                carc_ir::VarKind::Net { .. } | carc_ir::VarKind::Port { .. }
            ) {
                continue;
            }
            let is4 = d.types.bits_info(v.ty).is_some_and(|i| i.four_state);
            if is4 {
                four.push(v.name.as_str().to_string());
            } else {
                two.push(v.name.as_str().to_string());
            }
        }
    }
    four.sort();
    two.sort();
    eprintln!("four-state: {four:?}\ntwo-state: {two:?}");
    for n in ["pad", "seen", "seen2"] {
        assert!(
            four.iter().any(|x| x == n),
            "{n} must be four-state: {four:?}"
        );
    }
    for n in ["u0", "u1", "u2", "u3", "u4", "u5"] {
        assert!(
            two.iter().any(|x| x == n),
            "{n} must stay two-state: {two:?}"
        );
    }
    assert!(four.len() <= 6, "too many four-state nets: {four:?}");
    assert!(two.len() >= 6, "too few two-state nets: {two:?}");
    let (st, out) = run("tristate_selective", &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert!(out.contains("en=1 seen=a seen2=b"), "{out}");
    assert!(out.contains("en=0 seen="), "{out}");
}

#[test]
fn tristate_single_driver() {
    let d = elab_ok("tristate_single_driver");
    let (st, out) = run("tristate_single_driver", &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert_eq!(out, read_golden("tristate_single_driver.out"));
}

/// `--four-state`: the same design gives the LRM's four-state answers (Verilator cannot produce
/// these, so the expected text is derived from IEEE 1800-2023 clauses 11.4.5, 11.4.6, 12.5, 12.6).
/// Net resolution needs four-state nets even in the two-state default: a `tri1` net driven with
/// Z shows its pull-up, and a bus with two enable-gated drivers shows the enabled one.
#[test]
fn tristate_pull_and_bus() {
    for n in ["tristate_pull", "tristate_bus"] {
        let d = elab_ok(n);
        let (st, out) = run(n, &d);
        assert!(
            matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
            "{st:?}"
        );
        assert_eq!(out, read_golden(&format!("{n}.out")), "{n}");
    }
}

/// Interface ports with modports, a definition shared by two instances connected to different
/// interface instances, and hierarchical reads and writes through the interface.
#[test]
fn iface_basic() {
    let d = elab_ok("iface_basic");
    let (st, out) = run("iface_basic", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("iface_basic.out"));
    assert!(out.contains("link1=4 link2=9"), "{out}");
}

/// Modport ports named by an expression (`input .a(sig_a)`) read and write the interface member.
#[test]
fn iface_modport_expr() {
    let d = elab_ok("iface_modport_expr");
    let (st, out) = run("iface_modport_expr", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("iface_modport_expr.out"));
    assert!(out.contains("All Finished"), "{out}");
}

/// One module definition instantiated with interfaces of different parameters must not share a
/// CIR definition (the interface member widths differ).
#[test]
fn iface_port_generic_width() {
    let d = elab_ok("iface_port_generic_width");
    let (st, out) = run("iface_port_generic_width", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("iface_port_generic_width.out"));
    assert!(out.contains("All Finished"), "{out}");
}

/// Unpacked-array parameters become aggregate constants (storage order from the left bound).
#[test]
fn param_array_const() {
    let d = elab_ok("param_array_const");
    let (st, out) = run("param_array_const", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("param_array_const.out"));
    assert!(out.contains("up=10 20 30"), "{out}");
}

/// A two-dimensional array of interfaces connected to an array interface port.
#[test]
fn iface_array_port() {
    let d = elab_ok("iface_array_port");
    let (st, out) = run("iface_array_port", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("iface_array_port.out"));
    assert!(out.contains("All Finished"), "{out}");
}

/// `fork` with `join`, `join_any` and `join_none` resumes the parent at the right time.
#[test]
fn fork_join_kinds() {
    let d = elab_ok("fork_join");
    let (st, out) = run("fork_join", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("fork_join.out"));
    assert!(out.contains("after join_any"), "{out}");
}

/// Recursive static tasks and functions keep per-call arguments (Verilator behaviour).
#[test]
fn recursive_static() {
    let d = elab_ok("recursive_static");
    let (st, out) = run("recursive_static", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("recursive_static.out"));
    assert!(out.contains("f1=120 f2=720"), "{out}");
}

/// Case items with calls are evaluated lazily, in order.
#[test]
fn case_impure() {
    let d = elab_ok("case_impure");
    let (st, out) = run("case_impure", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("case_impure.out"));
    assert!(out.contains("10 1\n20 3\n30 3"), "{out}");
}

/// Case operands are extended by the common type's signedness.
#[test]
fn case_signed_width() {
    let d = elab_ok("case_signed_width");
    let (st, out) = run("case_signed_width", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("case_signed_width.out"));
    assert!(out.starts_with("B1\nA2\nB3\nA4"), "{out}");
}

/// `disable` of an enclosing named block or the current task is a jump.
#[test]
fn disable_block() {
    let d = elab_ok("disable_block");
    let (st, out) = run("disable_block", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("disable_block.out"));
    assert!(
        out.contains("tk reached 1") && !out.contains("not reached"),
        "{out}"
    );
}

/// `->` and `->>` trigger events.
#[test]
fn event_trigger() {
    let d = elab_ok("event_trigger");
    let (st, out) = run("event_trigger", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("event_trigger.out"));
    assert!(out.contains("e at 3 n=2"), "{out}");
}

/// The lazy (impure item) case path sizes operands like the eager one.
#[test]
fn case_lazy_signed() {
    let d = elab_ok("case_lazy_signed");
    let (st, out) = run("case_lazy_signed", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("case_lazy_signed.out"));
    assert!(out.starts_with("B\nA2"), "{out}");
}

#[test]
fn xstate_four_state_follows_lrm() {
    let mut diag = Diag::new_buffered();
    let sd = slang(&design_path("xstate_two_state"));
    let eo = ElabOptions {
        four_state: true,
        ..ElabOptions::default()
    };
    let d = elaborate_with(&sd, &mut diag, eo);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_ir::verify(&d).expect("verify");
    let (st, out) = run_with("xstate_two_state", &d, XInitial::X);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert_eq!(
        out,
        "u=x01x v=xxxx\nuninit=xxxx wi=zzzz\nisunk=1\neq3=1 ne3=0\neq=x\nweq=x wne=x\n\
         casez hit\ncasex miss-or-hit\ncase x miss\nif x false\ntern=xxxx\ndiv=x mod=x\n\
         r=xxxx\ninside=1\n"
    );
}

#[test]
fn golden_counter() {
    check_golden("counter");
}
#[test]
fn golden_alu() {
    check_golden("alu");
}
#[test]
fn golden_wide_shift() {
    check_golden("wide_shift");
}
#[test]
fn golden_hier() {
    check_golden("hier");
}
#[test]
fn golden_arrays_nba() {
    check_golden("arrays_nba");
}
#[test]
fn golden_pipeline3() {
    check_golden("pipeline3");
}
#[test]
fn golden_fsm() {
    check_golden("fsm");
}
#[test]
fn golden_display_all() {
    check_golden("display_all");
}

/// `reg_w #(8)` twice and `#(16)` once: two unique bodies, four instances (top included).
#[test]
fn param_instances_two_defs() {
    let d = elab_ok("param_instances_two_defs");
    assert_eq!(
        d.defs.len(),
        3,
        "top + reg_w#8 + reg_w#16:\n{}",
        carc_ir::print(&d)
    );
    assert_eq!(d.insts.len(), 4);
    assert_eq!(d.tops.len(), 1);
    let (st, out) = run("param_instances_two_defs", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("param_instances_two_defs.out"));
    assert!(out.starts_with("a5 beef\n"), "{out}");
}

/// Functions, tasks (inout), compound assignment, ++/--, every loop form.
#[test]
fn functions_and_loops() {
    let d = elab_ok("functions_and_loops");
    assert!(
        d.defs.iter().any(|def| def.funcs.len() >= 3),
        "fact, add3, bump"
    );
    let (st, out) = run("functions_and_loops", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("functions_and_loops.out"));
}

/// `#`, `@(edge)`, `@(a or b)`, `always #5`, with the same `t=` values as Verilator.
#[test]
fn delays_and_events() {
    let d = elab_ok("delays_and_events");
    let (st, out) = run("delays_and_events", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("delays_and_events.out"));
}

/// A construct we do not handle gives `%Error-UNSUPPORTED` at its real line, never a panic.
#[test]
fn unsupported_has_location() {
    let (d, mut diag) = elab("unsupported");
    assert!(diag.error_count() >= 1, "expected an error");
    let text = diag.take_output();
    assert!(text.contains("%Error-UNSUPPORTED"), "{text}");
    assert!(text.contains("unsupported.sv:4:"), "{text}");
    drop(d);
}

/// Serial and parallel elaboration are byte-identical, and so are two parallel runs.
#[test]
fn parallel_is_deterministic() {
    for name in [
        "hier",
        "pipeline3",
        "param_instances_two_defs",
        "functions_and_loops",
    ] {
        let sd = slang(&design_path(name));
        let go = |parallel| {
            let mut diag = Diag::new_buffered();
            let d = elaborate_with(
                &sd,
                &mut diag,
                ElabOptions {
                    parallel,
                    ..ElabOptions::default()
                },
            );
            assert_eq!(diag.error_count(), 0);
            format!("{}\n{:?}", carc_ir::print(&d), d.files)
        };
        let s = go(false);
        assert_eq!(s, go(true), "{name}: serial vs parallel");
        assert_eq!(go(true), go(true), "{name}: parallel twice");
    }
}

/// Debug aid: `DUMP=name cargo test -p carc-elab dump -- --ignored --nocapture` prints the CIR.
#[test]
#[ignore]
fn dump() {
    if let Some(n) = std::env::var_os("DUMP") {
        let (d, mut diag) = elab(n.to_str().unwrap());
        println!("{}", diag.take_output());
        println!("{}", carc_ir::print(&d));
    }
}

/// Package variables, functions and tasks, imports, package-to-package calls and `$unit` items.
#[test]
fn package_basic() {
    let d = elab_ok("package_basic");
    let (st, out) = run("package_basic", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("package_basic.out"));
    assert!(out.contains("combo 14"), "{out}");
}

/// Unpacked structs and unions, dynamic arrays, queues, associative arrays, `foreach`,
/// assignment patterns and the container methods.
#[test]
fn aggregates() {
    let d = elab_ok("aggregates");
    let (st, out) = run("aggregates", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("aggregates.out"));
    assert!(out.contains("total 300"), "{out}");
}

/// Multi-dimensional `foreach` with `break`/`continue`, descending ranges, queue
/// concatenation, reduction and ordering methods, aggregate `?:`, aggregate-valued calls.
#[test]
fn aggregates2() {
    let d = elab_ok("aggregates2");
    let (st, out) = run("aggregates2", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("aggregates2.out"));
}

/// `$displayb/h/o`, `$writeb/h`, and the `.triggered` event property.
#[test]
fn radix_event() {
    let d = elab_ok("radix_event");
    let (st, out) = run("radix_event", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("radix_event.out"));
}

/// Streaming concatenation of integral operands (`>>` and `<<` with slice sizes).
#[test]
fn streaming() {
    let d = elab_ok("streaming");
    let (st, out) = run("streaming", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("streaming.out"));
}

/// `force`/`release` on a variable and a net, and procedural `assign`/`deassign`.
#[test]
fn force_release() {
    let d = elab_ok("force_release");
    let (st, out) = run("force_release", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("force_release.out"));
}

/// `ref` and `inout` ports connected to whole variables alias the parent's storage.
#[test]
fn ports_ref_inout() {
    let d = elab_ok("ports_ref_inout");
    let (st, out) = run("ports_ref_inout", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("ports_ref_inout.out"));
}

/// `assign #d` and `wire #d w = ...` delay the update (transport) like Verilator's `--timing`.
#[test]
fn net_delay() {
    let d = elab_ok("net_delay");
    let (st, out) = run("net_delay", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("net_delay.out"));
}

/// Classes: fields, constructors (implicit and explicit `super.new`), property initialisers,
/// virtual dispatch, `super.f()`, static properties and methods, package classes, handle compares.
#[test]
fn classes() {
    let d = elab_ok("classes");
    let (st, out) = run("classes", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("classes.out"));
}

/// Abstract classes (`pure virtual`), `$cast` downcasts, handles as conditions, parameterised classes.
#[test]
fn classes2() {
    let d = elab_ok("classes2");
    let (st, out) = run("classes2", &d);
    assert_eq!(st, ExitStatus::Finish);
    assert_eq!(out, read_golden("classes2.out"));
}

/// `'{default: '{default: 0}}` over a large array is one fill loop, not one write per element
/// (Caliptra's 65536-entry RAM was 1.3 M generated lines), and still fills every element.
#[test]
fn large_default_pattern_is_a_fill_loop() {
    let d = elab_ok("fill_pattern");
    let printed = carc_ir::print(&d);
    let writes = printed.matches("write[blocking] loc").count();
    assert!(
        writes < 16,
        "{writes} element writes: not a loop\n{printed}"
    );
    let (st, out) = run("fill_pattern", &d);
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    assert_eq!(out.lines().next(), Some("0 119 5 5 -6"), "{out}");
}
