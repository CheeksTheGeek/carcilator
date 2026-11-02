// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The `%Error-UNSUPPORTED` diagnostics of V3Tristate (`carc_elab::tricheck`): text, positions,
//! the instance note and the second location, as the reference Verilator prints them
//! (`t_tri_pull_bad`, `t_tri_pull2_bad`, `t_pull_bitsel_conflict_bad`, `t_strength_2_uneq_assign`,
//! `t_tri_compass_bad`, `t_tri_hier_ref_unsup`).

use carc_elab::{ElabOptions, elaborate_with};
use carc_options::options::Options;
use carc_util::Diag;

/// The diagnostics text of elaborating `src`.
fn diags(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("carc-elab-tri-{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.sv");
    std::fs::write(&path, src).unwrap();
    let opts = Options::parse(&["--binary".to_string(), path.display().to_string()]).unwrap();
    let mut diag = Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let _ = elaborate_with(&sd, &mut diag, ElabOptions::default());
    let out = diag.take_output();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn conflicting_pulls_in_one_module_and_across_a_port() {
    let one = diags(
        "module t;\n  wire a;\n  pullup p1 (a);\n  pulldown p2 (a);\nendmodule\n",
        "pull1",
    );
    assert!(
        one.contains("Unsupported: Conflicting pull directions."),
        "{one}"
    );
    assert!(
        one.contains("t.sv:4:12:"),
        "the later pull is the error: {one}"
    );
    assert!(
        one.contains("t.sv:3:10: ... Location of conflicting pull."),
        "{one}"
    );
    assert!(one.contains("... note: In instance 't'"), "{one}");
    // the child's pull reaches the parent first: the parent's own pull is the error
    let two = diags(
        "module t;\n  wire a;\n  pullup p1 (a);\n  c u (a);\nendmodule\nmodule c (inout a);\n  pulldown p2 (a);\nendmodule\n",
        "pull2",
    );
    assert!(two.contains("t.sv:3:10:"), "{two}");
    assert!(
        two.contains("t.sv:7:12: ... Location of conflicting pull."),
        "{two}"
    );
}

#[test]
fn bit_pull_conflict_names_the_net() {
    let out = diags(
        "module pu (output wire o);\n  pullup p (o);\nendmodule\nmodule pd (output wire o);\n  pulldown p (o);\nendmodule\nmodule t (output wire [3:0] bus);\n  pu a (.o(bus[2]));\n  pd b (.o(bus[2]));\nendmodule\n",
        "bit",
    );
    assert!(
        out.contains("Conflicting pullup/pulldown direction on bit 2 of 'bus'"),
        "{out}"
    );
}

#[test]
fn unequal_strength_unless_resolved_statically_or_alone() {
    let bad = diags(
        "module t (input clk);\n  wire [5:0] a;\n  assign (weak0, strong1) a = clk ? 'z : '0;\n  assign (strong0, pull1) a = 6'b110001;\nendmodule\n",
        "uneq",
    );
    assert_eq!(
        bad.matches("Unable to resolve unequal strength specifier")
            .count(),
        2,
        "{bad}"
    );
    // the strongest constant removes the weaker assignment; the survivor is alone
    let ok = diags(
        "module t;\n  wire a;\n  assign (weak0, weak1) a = 1;\n  assign (strong0, weak1) a = 0;\nendmodule\n",
        "uneq_ok",
    );
    assert!(!ok.contains("unequal strength"), "{ok}");
}

#[test]
fn z_compared_input_and_hierarchical_tri_driver() {
    let io = diags(
        "module t (input i, output o);\n  sub s (i, o);\nendmodule\nmodule sub (input i, output o);\n  assign o = (i === 1'bz) ? 1'b0 : i;\nendmodule\n",
        "compass",
    );
    assert!(
        io.contains("Unsupported: tristate in top-level IO: '__pinNumber1'"),
        "{io}"
    );
    let hier = diags(
        "module sub (input e);\n  tri [7:0] bus;\n  assign bus = e ? 8'hAA : 8'hzz;\nendmodule\nmodule t;\n  logic e, h;\n  sub u (e);\n  assign u.bus = h ? 8'hBB : 8'hzz;\nendmodule\n",
        "hier",
    );
    assert!(
        hier.contains("hierarchical driver of non-interface tri signal: 'bus'"),
        "{hier}"
    );
    assert!(
        hier.contains("(in graph; not converted): VAR 'bus'"),
        "{hier}"
    );
    assert!(hier.contains("In instance 't.u'"), "{hier}");
}
