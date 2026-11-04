// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$finish` inside a fork branch (Verilator `AstFinishFork`): the branch ends without its
//! `done()`, so a parent waiting in `join`/`join_any` is never resumed and a
//! `forever fork ... join_any` stops after the finish instead of printing for ever
//! (`t_fork_finish`). The loop here has a bound that prints `BAD`.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-forkfin");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        "--timing".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

fn check(name: &str, src: &str, want_in_out: &str) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.contains(want_in_out) && !want.1.contains("BAD"),
        "{name}: interpreter output: {}",
        want.1
    );
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
}

#[test]
fn finish_in_a_join_any_branch_stops_the_forever_loop() {
    check(
        "ff_any",
        r#"
module t;
  int n = 0;
  initial begin
    forever begin
      fork
        begin
          n++;
          if (n == 3) begin $display("fin n=%0d", n); $finish; end
          wait (n > 0);
        end
      join_any
      if (n > 20) begin $display("BAD n=%0d", n); $finish; end
    end
  end
endmodule
"#,
        "fin n=3",
    );
}

#[test]
fn finish_in_a_join_branch_does_not_resume_the_parent() {
    check(
        "ff_join",
        r#"
module t;
  int n = 0;
  initial begin
    fork
      begin $display("fin"); $finish; end
      begin n++; end
    join
    $display("BAD after join n=%0d", n);
  end
endmodule
"#,
        "fin",
    );
}
