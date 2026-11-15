// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A left-deep chain of binary operators (`a ^ b ^ c ^ ...`, 850 links in an NVDLA `assign`)
//! was lowered by recursion, one `expr`/`expr_inner`/`binary` frame group per link, and overflowed
//! the 2 MiB stack of an elaboration worker (rc=134, `fatal runtime error: stack overflow`).
//! `expr_spine` lowers such a chain with a loop; the model must still equal the interpreter.
mod common;
use common::*;
use std::path::PathBuf;

fn elab(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("spine");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    d
}

fn chain(n: usize, ops: &[&str]) -> String {
    let mut e = String::from("v");
    for i in 0..n {
        e.push_str(&format!(" {} (v >> {})", ops[i % ops.len()], i % 7));
    }
    e
}

/// 3 000 links: overflows the 2 MiB test-thread stack (about 850 links; slang itself recurses per link and gives out near 7 000 on that stack) before the change.
#[test]
fn a_three_thousand_link_chain_elaborates() {
    let d = elab(
        "deep",
        &format!(
            "module top;\n  reg [15:0] v = 16'h1234;\n  wire [15:0] w = {};\n  initial begin #1 $display(\"%h\", w); $finish; end\nendmodule\n",
            chain(3_000, &["^"])
        ),
    );
    drop(d);
}

/// 300 links of mixed operators, a `&&` chain with a lazy right operand, a wildcard link in the
/// middle (it lowers its operands as wildcards, so it ends a spine): native == interpreter.
#[test]
fn mixed_chains_match_the_interpreter() {
    let src = format!(
        r#"module top;
  reg [15:0] v = 16'h1234;
  function automatic bit tick(input bit b); return b; endfunction
  wire [15:0] w = {a};
  wire [15:0] x = {b};
  wire y = {l};
  wire z = ({c}) === 16'h0;
  initial begin
    #1 $display("%h %h %b %b", w, x, y, z);
    v = 16'hbeef; #1 $display("%h %h %b %b", w, x, y, z);
    $finish;
  end
endmodule
"#,
        a = chain(300, &["^"]),
        b = chain(300, &["+", "-", "|", "&"]),
        c = chain(120, &["^"]),
        l = {
            let mut s = String::from("(v != 0)");
            for i in 0..200 {
                s.push_str(&format!(" && tick(v[{}] | 1'b1)", i % 16));
            }
            s
        },
    );
    let d = elab("mixed", &src);
    rust_equals_interp(&d, "spine_mixed");
}
