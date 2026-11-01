// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Code coverage points: slang design -> CIR with `PT_HIT` calls -> interpreter -> `coverage.dat`.
//!
//! The expected records are what the reference Verilator writes for the same source
//! (`V3Coverage.cpp`, `verilated_cov.cpp`): key order `f l n t page o S h`, `combineHier` for
//! the instances of a module, a point per branch leg, and a pair of counters per toggle bit.

use carc_elab::{CodeCov, ElabOptions, elaborate_with};
use carc_interp::{ExitStatus, Interp, RtOptions};
use carc_options::options::Options;
use carc_util::Diag;
use carcilator_rt::context::Context;

fn run_sv(src: &str, tag: &str, cov: CodeCov) -> String {
    let dir = std::env::temp_dir().join(format!("carc-elab-codecov-{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.sv");
    std::fs::write(&path, src).unwrap();
    let opts = Options::parse(&["--binary".to_string(), path.display().to_string()]).unwrap();
    let mut diag = Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let eo = ElabOptions {
        code_cov: cov,
        ..ElabOptions::default()
    };
    let d = elaborate_with(&sd, &mut diag, eo);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut i = Interp::new(&d, RtOptions::default(), Context::for_test());
    let st = i.run();
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    let dat = i.ctx.cov.write_text();
    let _ = std::fs::remove_dir_all(&dir);
    dat
}

fn all() -> CodeCov {
    CodeCov {
        line: true,
        branch: true,
        toggle: true,
        max_width: 256,
        expr_max: 32,
        ..CodeCov::default()
    }
}

/// An `initial` block is one `block` point over its lines, counted when it ends.
#[test]
fn procedure_block_point() {
    let dat = run_sv(
        "module t;\n  initial begin\n    $write(\"x\\n\");\n    $finish;\n  end\nendmodule\n",
        "block",
        CodeCov {
            line: true,
            ..all()
        },
    );
    assert!(
        dat.contains(
            "\u{1}t\u{2}line\u{1}page\u{2}v_line/t\u{1}o\u{2}block\u{1}S\u{2}2-4\u{1}h\u{2}t' 1"
        ),
        "{dat}"
    );
}

/// An `if` with an `else` is a branch pair (`if` at the statement's column, `else` one past it);
/// a leg that never ran keeps a zero count.
#[test]
fn if_else_branch_pair() {
    let dat = run_sv(
        "module t;\n  int a = 1;\n  initial begin\n    if (a == 1) a = 2;\n    else a = 3;\n    $finish;\n  end\nendmodule\n",
        "ifelse",
        CodeCov {
            branch: true,
            ..CodeCov::default()
        },
    );
    assert!(
        dat.contains("\u{1}o\u{2}if\u{1}S\u{2}4\u{1}h\u{2}t' 1"),
        "{dat}"
    );
    assert!(
        dat.contains("\u{1}o\u{2}else\u{1}S\u{2}5\u{1}h\u{2}t' 0"),
        "{dat}"
    );
}

/// Two instances of one module collapse to one record with the sum of the counts and a `*` in
/// the hierarchy.
#[test]
fn instances_combine() {
    let dat = run_sv(
        "module sub;\n  initial begin end\nendmodule\nmodule t;\n  sub a1();\n  sub a2();\n  initial #1 $finish;\nendmodule\n",
        "inst",
        CodeCov {
            line: true,
            ..CodeCov::default()
        },
    );
    assert!(dat.contains("\u{1}h\u{2}t.a*' 2"), "{dat}");
}

/// A toggle point per bit and direction, counted by the new value of the bit.
#[test]
fn toggle_bits() {
    let dat = run_sv(
        "module t;\n  logic [1:0] a;\n  initial begin\n    #1 a = 2'b01;\n    #1 a = 2'b11;\n    #1 a = 2'b10;\n    $finish;\n  end\nendmodule\n",
        "tog",
        CodeCov {
            toggle: true,
            max_width: 256,
            ..CodeCov::default()
        },
    );
    let n = |c: &str| {
        dat.lines()
            .find(|l| l.contains(c))
            .and_then(|l| l.rsplit(' ').next())
            .unwrap_or("?")
            .to_string()
    };
    assert_eq!(n("a[0]:0->1"), "1", "{dat}");
    assert_eq!(n("a[0]:1->0"), "1", "{dat}");
    assert_eq!(n("a[1]:0->1"), "1", "{dat}");
    assert_eq!(n("a[1]:1->0"), "0", "{dat}");
}

/// FSM coverage: a clocked `case` on an enum register gives a state point per enum item and an
/// arc point per transition, counted per instance (`V3FsmDetect.cpp`: the initial state counts
/// once, an entry into a state counts when the value changes, a self hold counts nothing).
#[test]
fn fsm_state_and_arc_points_per_instance() {
    let dat = run_sv(
        "module fsm(input logic clk, input logic go);\n\
         \x20 typedef enum logic [1:0] {A, B, C} st_t;\n\
         \x20 st_t s = A;\n\
         \x20 always @(posedge clk) begin\n\
         \x20   case (s)\n\
         \x20     A: s <= go ? B : A;\n\
         \x20     B: s <= C;\n\
         \x20     C: s <= A;\n\
         \x20     default: s <= A;\n\
         \x20   endcase\n\
         \x20 end\n\
         endmodule\n\
         module t;\n\
         \x20 logic clk = 0;\n\
         \x20 always #5 clk = ~clk;\n\
         \x20 fsm u1(.clk(clk), .go(1'b1));\n\
         \x20 fsm u2(.clk(clk), .go(1'b0));\n\
         \x20 initial #44 $finish;\n\
         endmodule\n",
        "fsm",
        CodeCov {
            fsm: true,
            fsm_max_arcs: 4096,
            ..CodeCov::default()
        },
    );
    let arc = |inst: &str, from: &str, to: &str, n: u32| {
        format!(
            "\u{1}o\u{2}t.{inst}.s::{from}->{to}\u{1}Fv\u{2}t.{inst}.s\u{1}Ff\u{2}{from}\u{1}Ft\u{2}{to}\u{1}h\u{2}t.{inst}' {n}"
        )
    };
    let state = |inst: &str, s: &str, n: u32| {
        format!(
            "\u{1}o\u{2}t.{inst}.s::{s}\u{1}Fv\u{2}t.{inst}.s\u{1}Ft\u{2}{s}\u{1}h\u{2}t.{inst}' {n}"
        )
    };
    // u1 goes A->B->C->A->B on the four edges before 44; u2 holds A.
    for (inst, from, to, n) in [
        ("u1", "A", "B", 2),
        ("u1", "B", "C", 1),
        ("u1", "C", "A", 1),
        ("u2", "A", "B", 0),
    ] {
        let want = arc(inst, from, to, n);
        assert!(dat.contains(&want), "missing {want:?} in {dat}");
    }
    for (inst, s, n) in [
        ("u1", "A", 2),
        ("u1", "B", 2),
        ("u1", "C", 1),
        ("u2", "A", 1),
        ("u2", "B", 0),
    ] {
        let want = state(inst, s, n);
        assert!(dat.contains(&want), "missing {want:?} in {dat}");
    }
    // The page is the module, not the instance.
    assert!(dat.contains("page\u{2}v_fsm_arc/fsm"), "{dat}");
}
