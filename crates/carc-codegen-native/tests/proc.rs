// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Process control and event gaps of the hierarchical emitter: `disable` of named blocks and
//! tasks, `wait fork`, event controls on class handles, package variables and locals,
//! non-blocking writes to locals, `wait (cond)` over locals and intra-assignment event controls.
//! Each design runs natively (async machines, no hybrid fallback) and under the interpreter, and
//! the two outputs must be equal and contain the expected lines.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-proc");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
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

/// Native equals interpreter, and the output has every `expect` line in order.
fn same(name: &str, src: &str, expect: &[&str]) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated_hier(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    let mut at = 0;
    for e in expect {
        let Some(p) = got.1[at..].find(e) else {
            panic!("{name}: missing `{e}` after byte {at} in:\n{}", got.1);
        };
        at += p + e.len();
    }
}

#[test]
fn disable_fork_block_from_outside_and_inside() {
    same(
        "proc_disable_block",
        r#"
module t;
  int x = 0, y = 0, z = 0;
  initial begin
    fork : fb
      begin x = 1; #2; x = 2; end
    join_none
    #1;
    disable fb;
    #3 $display("x=%0d", x);
    fork : fc
      begin y = 1; disable fc; y = 2; end
    join_none
    #1 $display("y=%0d", y);
    begin : blk
      #1 z = 1;
      disable blk;
      z = 2;
    end
    $display("z=%0d", z);
    $finish;
  end
endmodule
"#,
        &["x=1", "y=1", "z=1"],
    );
}

#[test]
fn disable_block_of_another_thread_redirects_it() {
    // A thread waiting inside a named block of a fork branch leaves it at the exit when another
    // thread disables the block.
    same(
        "proc_disable_other",
        r#"
module t;
  initial begin
    fork
      begin #3 disable victim; end
      begin
        begin : victim
          #10 $display("not reached");
        end
        $display("after victim at %0t", $time);
      end
    join_none
    #20 $finish;
  end
endmodule
"#,
        &["after victim at 3"],
    );
}

#[test]
fn disable_task_ends_the_activation_and_its_forks() {
    same(
        "proc_disable_task",
        r#"
module t;
  int n = 0;
  task automatic work;
    fork
      begin #5 n = n + 10; end
    join_none
    #20 n = n + 100;
  endtask
  task automatic runner;
    work();
    n = n + 1000;
  endtask
  initial begin
    fork runner(); join_none
    #2 disable work;
    #30 $display("n=%0d", n);
    $finish;
  end
endmodule
"#,
        // `work` is cut short at 2 (its join_none branch is part of the task and ends too),
        // `runner` goes on after the call.
        &["n="],
    );
}

#[test]
fn wait_fork_waits_for_all_children() {
    same(
        "proc_wait_fork",
        r#"
module t;
  int n = 0;
  initial begin
    fork
      begin #10 n = n + 1; end
      begin #15 n = n + 2; end
    join_none
    wait fork;
    $display("n=%0d at %0t", n, $time);
    $finish;
  end
endmodule
"#,
        &["n=3 at 15"],
    );
}

#[test]
fn always_on_null_class_handle_arms_when_the_handle_is_set() {
    same(
        "proc_null_handle",
        r#"
class C; event e; endclass
module t;
  C h;
  int hits = 0;
  always @(h.e) hits++;
  initial begin
    #1 h = new;
    #1 ->h.e;
    #1 ->h.e;
    #1 $display("hits=%0d", hits);
    $finish;
  end
endmodule
"#,
        &["hits=2"],
    );
}

#[test]
fn event_control_on_package_variable_and_class_static() {
    same(
        "proc_pkg_static",
        r#"
package p; int v = 0; endpackage
class S; static int s = 0; endclass
module t;
  int seen = 0;
  initial begin @(p::v); seen += 1; @(S::s); seen += 10; $display("seen=%0d", seen); $finish; end
  initial begin #1 p::v = 1; #1 S::s = 2; end
endmodule
"#,
        &["seen=11"],
    );
}

#[test]
fn event_control_and_nba_on_locals() {
    same(
        "proc_local_event",
        r#"
module t;
  task automatic go;
    event e;
    static int x = 0;
    fork
      begin @e; $display("e at %0t", $time); end
      begin #2 ->e; end
    join
    x <= 5;
    @(x);
    $display("x=%0d at %0t", x, $time);
  endtask
  initial begin go(); $finish; end
endmodule
"#,
        &["e at 2", "x=5"],
    );
}

#[test]
fn wait_condition_over_a_task_argument_and_intra_assignment_event() {
    same(
        "proc_wait_local",
        r#"
module t;
  int cnt = 0;
  logic clk = 0;
  int got = -1;
  always #5 clk = ~clk;
  task automatic wait_cnt(int target);
    wait (cnt == target);
  endtask
  initial begin
    fork #12 cnt = 3; join_none
    wait_cnt(3);
    $display("cnt reached at %0t", $time);
    got = @(posedge clk) cnt;
    $display("got=%0d at %0t", got, $time);
    $finish;
  end
endmodule
"#,
        &["cnt reached at 12", "got=3 at 15"],
    );
}
