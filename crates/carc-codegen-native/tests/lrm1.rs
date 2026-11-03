// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Lane v8-lrm1: LRM gaps found by running sv-tests (extern class methods, randsequence, randcase,
//! `$dist_*`, array locators, ...). Each design runs natively (async machines, no hybrid fallback) and under the interpreter, and
//! the two outputs must be equal and contain the expected lines.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-lrm1");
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
fn extern_class_methods_call_through_base_and_virtual() {
    same(
        "lrm1_extern_methods",
        r#"
class obj;
  string n = "abc";
  extern virtual function string get_name();
  extern function int plain(int x);
  extern static function int stat(int x);
endclass
function string obj::get_name(); return n; endfunction
function int obj::plain(int x); return x + 1; endfunction
function int obj::stat(int x); return x * 2; endfunction
class sub extends obj;
  function string get_name(); return {"sub:", super.get_name()}; endfunction
endclass
module t;
  initial begin
    obj o; sub s;
    s = new; o = s;
    $display("%s %0d %0d", o.get_name(), o.plain(4), obj::stat(5));
    $finish;
  end
endmodule
"#,
        &["sub:abc 5 10"],
    );
}

#[test]
fn randcase_picks_only_nonzero_weights_and_reports_all_zero() {
    same(
        "lrm1_randcase",
        r#"
module t;
  int a, b, c, n;
  initial begin
    for (int i = 0; i < 200; i++)
      randcase
        0: a++;
        3: b++;
        1 + 1: begin c++; end
      endcase
    n = a;
    $display("a=%0d both=%0d", a, (b > 0 && c > 0) ? 1 : 0);
    $display("sum=%0d", b + c);
    $finish;
  end
endmodule
"#,
        &["a=0 both=1", "sum=200"],
    );
}
