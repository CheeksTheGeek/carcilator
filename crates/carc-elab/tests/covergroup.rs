// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Covergroups: slang design -> CIR -> interpreter -> runtime coverage database.
//!
//! Each test elaborates a small module, runs it, and checks what the design computes with
//! `get_inst_coverage()` and what `coverage.dat` would record (`CovDb::write_text`).

use carc_elab::{ElabOptions, elaborate_with};
use carc_interp::{ExitStatus, Interp, RtOptions};
use carc_options::options::Options;
use carc_util::Diag;
use carcilator_rt::context::Context;

/// Elaborate `src` with `--coverage`, run it, and return the printed output and the coverage
/// file text.
fn run_sv(src: &str, tag: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("carc-elab-covergroup-{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.sv");
    std::fs::write(&path, src).unwrap();
    let opts = Options::parse(&["--binary".to_string(), path.display().to_string()]).unwrap();
    let mut diag = Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let eo = ElabOptions {
        coverage: true,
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
    let out = String::from_utf8_lossy(i.ctx.captured()).into_owned();
    let dat = i.ctx.cov.write_text();
    let _ = std::fs::remove_dir_all(&dir);
    (out, dat)
}

/// `bins`, array bins, `ignore_bins`, `default` and an automatic cross, with the coverage each
/// sample reaches (IEEE 1800-2023 19.5, 19.11).
#[test]
fn bins_cross_and_coverage() {
    let (out, dat) = run_sv(
        "module t;
  logic [3:0] a; bit b;
  covergroup cg;
    cpa: coverpoint a { bins zero = {0}; bins low[] = {[1:2]}; ignore_bins ig = {15}; bins other = default; }
    cpb: coverpoint b { bins one = {1}; }
    x: cross cpa, cpb;
  endgroup
  cg c = new;
  initial begin
    a = 0; b = 1; c.sample();
    $display(\"%0d\", int'(c.get_inst_coverage()));
    a = 1; c.sample(); a = 2; c.sample(); a = 15; c.sample(); a = 9; c.sample();
    $display(\"%0d\", int'(c.get_inst_coverage()));
    $finish;
  end
endmodule
",
        "bins",
    );
    // After one sample: cpa 1/3 (the default bin is not coverable), cpb 1/1, cross 1/3.
    let lines: Vec<&str> = out.lines().filter(|l| !l.starts_with('-')).collect();
    assert_eq!(lines, ["56", "100"], "{out}");
    // The ignored value counts in its own bin and in no other one; `other` took the 9.
    assert!(dat.contains("\u{1}h\u{2}t.cg.cpa.ig' 1"), "{dat}");
    assert!(dat.contains("\u{1}h\u{2}t.cg.cpa.other' 1"), "{dat}");
    assert!(dat.contains("\u{1}h\u{2}t.cg.cpa.low[1]' 1"), "{dat}");
    assert!(dat.contains("<low[0],one>"), "{dat}");
}

/// A bin bound is a mathematical integer: `[-1:3]` of an unsigned coverpoint holds only 0..3
/// (IEEE 1800-2023 19.5.7), and `$` stands for the domain extreme.
#[test]
fn bounds_are_mathematical() {
    let (out, dat) = run_sv(
        "module t;
  logic [3:0] a;
  covergroup cg;
    coverpoint a { bins lo[] = {[-1:1]}; bins hi = {[14:$]}; }
  endgroup
  cg c = new;
  initial begin
    a = 0; c.sample(); a = 15; c.sample();
    $display(\"%0d\", int'(c.get_inst_coverage()));
    $finish;
  end
endmodule
",
        "bounds",
    );
    // lo[0]=0, lo[1]=1 (no -1 bin), hi: two of three bins are hit.
    assert_eq!(
        out.lines().find(|l| !l.starts_with('-')),
        Some("67"),
        "{out}"
    );
    assert!(!dat.contains("lo[2]"), "{dat}");
}

/// Explicit cross bins select tuples and take them out of the automatic bins.
#[test]
fn cross_bins_select_tuples() {
    let (out, dat) = run_sv(
        "module t;
  logic [1:0] a; logic [1:0] b;
  covergroup cg;
    cpa: coverpoint a { bins v[] = {[0:2]}; }
    cpb: coverpoint b { bins p = {0}; bins q = {1}; }
    x: cross cpa, cpb {
      bins mid = binsof(cpa) intersect {[1:2]} && binsof(cpb.p);
      ignore_bins ig = binsof(cpa) intersect {0};
    }
  endgroup
  cg c = new;
  initial begin
    a = 1; b = 0; c.sample();
    a = 0; b = 1; c.sample();
    $display(\"%0d\", int'(c.get_inst_coverage()));
    $finish;
  end
endmodule
",
        "xbins",
    );
    // cpa 2/3, cpb 2/2, cross: mid + <v[1],q> + <v[2],q> = 3 bins, only mid hit (1/3).
    assert!(out.lines().any(|l| l == "67"), "{out}");
    assert!(dat.contains("\u{1}h\u{2}t.cg.x.mid' 1"), "{dat}");
    assert!(dat.contains("\u{1}h\u{2}t.cg.x.ig' 1"), "{dat}");
    assert!(!dat.contains("<v[1],p>"), "{dat}");
}

/// Options: `option.weight` and `at_least`, set in the declaration and at run time.
#[test]
fn options_weight_and_at_least() {
    let (out, _) = run_sv(
        "module t;
  bit a, b;
  covergroup cg;
    option.at_least = 2;
    cpa: coverpoint a { option.weight = 3; bins one = {1}; }
    cpb: coverpoint b { bins one = {1}; }
  endgroup
  cg c = new;
  initial begin
    a = 1; b = 1; c.sample();
    $display(\"%0d\", int'(c.get_inst_coverage()));
    c.sample();
    $display(\"%0d\", int'(c.get_inst_coverage()));
    c.option.weight = 0;
    $display(\"%0d\", int'(c.get_inst_coverage()));
    $finish;
  end
endmodule
",
        "opts",
    );
    let lines: Vec<&str> = out.lines().filter(|l| !l.starts_with('-')).collect();
    // at_least 2: nothing covered after one sample, everything after two; a zero group weight
    // does not change the average of the items.
    assert_eq!(lines, ["0", "100", "100"], "{out}");
}
