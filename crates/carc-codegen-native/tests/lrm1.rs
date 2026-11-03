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
fn randcase_picks_only_nonzero_weights() {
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

#[test]
fn dist_functions_follow_verilated_probdist_and_update_the_seed() {
    // Reference values from the reference Verilator's verilated_probdist.cpp (seed 1234).
    same(
        "lrm1_dist",
        r#"
module t;
  integer s;
  initial begin
    s = 1234; $display("uniform %0d seed=%0d", $dist_uniform(s, 0, 100), s);
    s = 1234; $display("uniform2 %0d", $dist_uniform(s, -50, 50));
    s = 1234; $display("normal %0d seed=%0d", $dist_normal(s, 0, 100), s);
    s = 1234; $display("exp %0d", $dist_exponential(s, 100));
    s = 1234; $display("poisson %0d seed=%0d", $dist_poisson(s, 10), s);
    s = 1234; $display("chi %0d", $dist_chi_square(s, 5));
    s = 1234; $display("t %0d", $dist_t(s, 5));
    s = 1234; $display("erlang %0d seed=%0d", $dist_erlang(s, 3, 100), s);
    $finish;
  end
endmodule
"#,
        &[
            "uniform 2 seed=85231147",
            "uniform2 -48",
            "normal -10 seed=-1570070672",
            "exp 392",
            "poisson 6 seed=1711925773",
            "chi 8",
            "t 0",
            "erlang 223 seed=418012337",
        ],
    );
}

#[test]
fn countbits_counts_each_control_value() {
    same(
        "lrm1_countbits",
        r#"
module t;
  logic [31:0] val = 32'h70008421;
  logic [7:0] u = 8'b1x0z1xz0;
  initial begin
    $display("a=%0d b=%0d c=%0d d=%0d e=%0d", $countbits(val, '1), $countbits(val, '0),
             $countbits(val, '0, '1), $countbits(val, 'x, 'z), $countbits(val, 1'b1));
    $display("f=%0d g=%0d h=%0d i=%0d", $countbits(u, 'x), $countbits(u, 'z), $countbits(u, 'x, 'z), $countbits(u, '1, '0));
    $finish;
  end
endmodule
"#,
        // Two-state, as in Verilator: x and z literals read as 0.
        &["a=7 b=25 c=32 d=0 e=7", "f=0 g=0 h=0 i=8"],
    );
}

#[test]
fn monitoroff_silences_monitor_and_monitoron_resumes_it() {
    same(
        "lrm1_monitoronoff",
        r#"
module t;
  int a;
  initial begin
    $monitor("a=%0d", a);
    #1 a = 1;
    #1 $monitoroff;
    #1 a = 2;
    #1 a = 3;
    #1 $monitoron;
    #1 a = 4;
    #1 $finish;
  end
endmodule
"#,
        &["a=0", "a=1", "a=3", "a=4"],
    );
}

#[test]
fn ungetc_pushes_back_a_character_for_fgetc() {
    same(
        "lrm1_ungetc",
        r#"
module t;
  int fd, r, c;
  initial begin
    fd = $fopen("lrm1_unget.tmp", "w");
    r = $ungetc(123, fd);
    c = $fgetc(fd);
    $display("r=%0d c=%0d", r, c);
    $fclose(fd);
    $finish;
  end
endmodule
"#,
        &["r=0 c=123"],
    );
}

#[test]
fn ferror_reports_the_most_recent_file_error_and_its_text() {
    same(
        "lrm1_ferror",
        r#"
module t;
  int fd, errno;
  string str;
  initial begin
    fd = $fopen("lrm1_ferror.tmp", "w");
    errno = $ferror(fd, str);
    $display("%0d [%s]", errno, str);
    fd = $fopen("/nonexistent-dir/x", "r");
    errno = $ferror(fd, str);
    $display("%0d [%s] fd=%0d", errno, str, fd);
    $finish;
  end
endmodule
"#,
        &["0 [Success]", "2 [No such file or directory] fd=0"],
    );
}

#[test]
fn fread_into_a_scalar_reads_big_endian_bytes() {
    same(
        "lrm1_fread",
        r#"
module t;
  int fd, n, c;
  logic [11:0] w;
  initial begin
    fd = $fopen("lrm1_fread.tmp", "w");
    $fwrite(fd, "ABCDEF");
    $fclose(fd);
    fd = $fopen("lrm1_fread.tmp", "r");
    n = $fread(c, fd);
    $display("n=%0d c=%h", n, c);
    n = $fread(w, fd);
    $display("n=%0d w=%h", n, w);
    n = $fread(c, fd);
    $display("n=%0d eof=%0d", n, $feof(fd));
    $fclose(fd);
    $finish;
  end
endmodule
"#,
        &["n=4 c=41424344", "n=2 w=546", "n=0 eof=1"],
    );
}

#[test]
fn dumpports_family_accepts_a_string_variable_file_name() {
    same(
        "lrm1_dumpports",
        r#"
module top;
  integer i;
  string fname = "lrm1_out.vcd";
  initial begin
    $dumpports(top, fname);
    $dumpportslimit(1024 * 1024, fname);
    i = 1;
    #100 i = 2;
    #200 $dumpportsoff(fname);
    i = 3;
    #800 $dumpportson(fname);
    i = 4;
    #100 $dumpportsflush(fname);
    i = 5;
    #300 $dumpportsall(fname);
    i = 6;
    $display("i=%0d", i);
    $finish;
  end
endmodule
"#,
        &["i=6"],
    );
}

#[test]
fn array_locator_methods_with_clause() {
    same(
        "lrm1_locators",
        r#"
module t;
  string s[] = '{ "hello", "sad", "hello", "world" };
  string qs[$];
  int arr[] = '{ 0, 1, 3, 3 };
  int q[$], qi[$];
  int m[string];
  int th;
  initial begin
    qs = s.find with (item == "sad");
    $display("find %0d %s", qs.size, qs[0]);
    qi = s.find_first_index with (item == "hello");
    $display("ffi %0d %0d", qi.size, qi[0]);
    qi = s.find_last_index with (item == "hello");
    $display("fli %0d %0d", qi.size, qi[0]);
    q = arr.find with (item == item.index);
    $display("idx %0d %0d %0d %0d", q.size, q[0], q[1], q[2]);
    th = 2;
    q = arr.find_first with (item > th);
    $display("cap %0d %0d", q.size, q[0]);
    m["a"] = 5; m["b"] = 7; m["c"] = 9;
    qi.delete();
    q = m.find with (item > 6);
    $display("assoc %0d %0d", q.size, q[0]);
    $display("sum %0d", arr.sum with (item * 2));
    $finish;
  end
endmodule
"#,
        &[
            "find 1 sad",
            "ffi 1 0",
            "fli 1 2",
            "idx 3 0 1 3",
            "cap 1 3",
            "assoc 2 7",
            "sum 14",
        ],
    );
}

#[test]
fn unpacked_slices_equality_and_queue_slices() {
    same(
        "lrm1_slices",
        r#"
module t;
  bit arr_a [7:0];
  bit arr_b [7:0];
  bit arr_c [7:0];
  int q[$:5];
  int r[$];
  parameter integer c = 3;
  initial begin
    arr_a = '{1, 1, 1, 1, 0, 0, 0, 0};
    arr_b = '{0, 0, 0, 0, 1, 1, 1, 1};
    arr_c = arr_a;
    $display("eq %0d %0d %0d", arr_a == arr_c, arr_a != arr_c, arr_a == arr_b);
    $display("seq %0d %0d", arr_a[7:4] == arr_b[3:0], arr_a[7:4] != arr_b[3:0]);
    arr_b = '{0, 0, 0, 0, 0, 0, 0, 0};
    arr_c = '{1, 1, 1, 1, 1, 1, 1, 1};
    arr_b[5:3] = arr_c[2:0];
    $display("%b%b%b%b_%b%b%b%b", arr_b[7], arr_b[6], arr_b[5], arr_b[4], arr_b[3], arr_b[2], arr_b[1], arr_b[0]);
    arr_b = '{0, 0, 0, 0, 0, 0, 0, 0};
    arr_b[4+:c] = arr_c[1+:c];
    $display("%b%b%b%b_%b%b%b%b", arr_b[7], arr_b[6], arr_b[5], arr_b[4], arr_b[3], arr_b[2], arr_b[1], arr_b[0]);
    for (int i = 0; i < 6; i++) q.push_back(i);
    r = q[2:4];  $display("q24 %0d %0d", r.size, r[0]);
    r = q[4:2];  $display("q42 %0d", r.size);
    r = q[-2:2]; $display("qm2 %0d", r.size);
    r = q[2:10]; $display("q210 %0d", r.size);
    q = q[1:$];  $display("qd %0d %0d", q.size, q[0]);
    q = {q[0:1], 10, q[2:$]};  $display("qi %0d %0d %0d", q.size, q[2], q[4]);
    $finish;
  end
endmodule
"#,
        &[
            "eq 1 0 0",
            "seq 1 0",
            "0011_1000",
            "0111_0000",
            "q24 3 2",
            "q42 0",
            "qm2 3",
            "q210 4",
            "qd 5 1",
            "qi 6 10 4",
        ],
    );
}

#[test]
fn unpacked_struct_member_defaults_apply_to_the_variable() {
    same(
        "lrm1_structdef",
        r#"
module t;
  parameter c = 4'h5;
  struct {
    bit [3:0] lo = c;
    bit [3:0] hi;
    int n = 7;
  } p1;
  initial begin
    p1.hi = 4'ha;
    $display("hi=%h lo=%h n=%0d", p1.hi, p1.lo, p1.n);
    $finish;
  end
endmodule
"#,
        &["hi=a lo=5 n=7"],
    );
}

#[test]
fn unpacked_union_of_vectors_shares_storage() {
    same(
        "lrm1_union",
        r#"
module t;
  union {
    bit [7:0] v1;
    bit [3:0] v2;
  } un;
  initial begin
    un.v1 = 8'd140;
    $display("v1=%0d v2=%0d", un.v1, un.v2);
    un.v2 = 4'd3;
    $display("v1=%0d v2=%0d", un.v1, un.v2);
    $finish;
  end
endmodule
"#,
        &["v1=140 v2=12", "v1=131 v2=3"],
    );
}

#[test]
fn class_parameter_read_through_a_handle() {
    same(
        "lrm1_classparam",
        r#"
module t;
  class test_cls #(parameter a = 12);
  endclass
  test_cls #(34) test_obj;
  test_cls other;
  initial begin
    test_obj = new;
    other = new;
    $display("a=%0d b=%0d", test_obj.a, other.a);
    $finish;
  end
endmodule
"#,
        &["a=34 b=12"],
    );
}

#[test]
fn associative_array_keyed_pattern_literal() {
    same(
        "lrm1_assocpat",
        r#"
module t;
  string words [int] = '{1: "one", 5: "five"};
  int m [string];
  initial begin
    m = '{"a": 1, "b": 2};
    $display("%0d %s %s %0d %0d", words.size, words[1], words[5], m["a"] + m["b"], m.size);
    $finish;
  end
endmodule
"#,
        &["2 one five 3 2"],
    );
}

#[test]
fn assoc_exists_is_an_int_not_a_sign_extended_bit() {
    same(
        "lrm1_exists",
        r#"
module t;
  int m [string];
  initial begin
    m["a"] = 1;
    $display("e=%0d n=%0d t=%0d", m.exists("a"), m.exists("b"), m.exists("a") + m.exists("a"));
    $finish;
  end
endmodule
"#,
        &["e=1 n=0 t=2"],
    );
}

#[test]
fn realtobits_and_bitstoreal_round_trip() {
    same(
        "lrm1_realbits",
        r#"
module t;
  real r = 1.5;
  logic [63:0] b;
  initial begin
    b = $realtobits(r);
    $display("%h", b);
    $display("%f", $bitstoreal(b));
    $display("%f", $bitstoreal(64'h4000000000000000));
    $finish;
  end
endmodule
"#,
        &["3ff8000000000000", "1.500000", "2.000000"],
    );
}

#[test]
fn randcase_with_all_zero_weights_reports_an_error_and_continues() {
    same(
        "lrm1_randcase0",
        r#"
module t;
  int z = 0;
  initial begin
    randcase
      z: $display("never");
      0: $display("never");
    endcase
    $display("after");
    $finish;
  end
endmodule
"#,
        &["All randcase items had 0 weights", "after"],
    );
}

/// 18.17: sequential productions, code blocks (`statement_block_body`), weights (a weight of 0 is
/// never picked, and a single rule with weight 0 is skipped), and production arguments.
#[test]
fn randsequence_sequence_weights_and_arguments() {
    same(
        "lrm1_randseq_basic",
        r#"
function int F();
  int x;
  randsequence (main)
    main : first second done;
    first : { x = x + 1; };
    second : add(10) add(20);
    done : { x = x + 3; };
    void add(int y) : { x = x + y; };
  endsequence
  return x;
endfunction
module t;
  int a, b, s;
  initial begin
    $display("seq=%0d", F());
    for (int i = 0; i < 100; i++)
      randsequence (w)
        w : p := 0 | q := 3 | r := 1;
        p : { a = a + 1000; };
        q : { b = b + 1; };
        r : { s = s + 1; };
      endsequence
    $display("zero=%0d both=%0d total=%0d", a, (b > 0 && s > 0) ? 1 : 0, b + s);
    randsequence (one)
      one : skipped := 0;
      skipped : { $display("never"); };
    endsequence
    $display("after");
    $finish;
  end
endmodule
"#,
        &["seq=34", "zero=0 both=1 total=100", "after"],
    );
}

/// 18.17.2-18.17.4: `if`/`else`, `case` and `repeat` productions.
#[test]
fn randsequence_if_case_repeat() {
    same(
        "lrm1_randseq_ctl",
        r#"
module t;
  int x, sel;
  function automatic int run(int c);
    int r;
    sel = c;
    randsequence (main)
      main : pick rep;
      pick : case (sel)
               2 : two;
               0, 1 : one;
               default : other;
             endcase;
      one : { r = r + 1; };
      two : { r = r + 20; };
      other : { r = r + 300; };
      rep : if (sel > 1) rep3 else rep0;
      rep3 : repeat (sel + 1) inc;
      rep0 : { r = r + 5000; };
      inc : { r = r + 1000; };
    endsequence
    return r;
  endfunction
  initial begin
    $display("c0=%0d c1=%0d c2=%0d c5=%0d", run(0), run(1), run(2), run(5));
    $finish;
  end
endmodule
"#,
        &["c0=5001 c1=5001 c2=3020 c5=6300"],
    );
}

/// 18.17.6: `return` leaves the production, `break` leaves the whole randsequence (also from a
/// nested production), and a `break` of a loop inside a code block still breaks that loop.
#[test]
fn randsequence_return_and_break() {
    same(
        "lrm1_randseq_abort",
        r#"
module t;
  int x, y, z;
  initial begin
    randsequence (main)
      main : first second third;
      first : { x = x + 20; };
      second : { if (x == 20) return; x = x + 1000; } deep;
      third : { x = x + 5; };
      deep : { x = x + 10000; };
    endsequence
    randsequence (main)
      main : a b c;
      a : { y = y + 1; };
      b : mid;
      mid : { y = y + 10; break; };
      c : { y = y + 100; };
    endsequence
    randsequence (main)
      main : k;
      k : { for (int i = 0; i < 10; i++) begin if (i == 3) break; z = z + 1; end z = z + 100; };
    endsequence
    $display("x=%0d y=%0d z=%0d", x, y, z);
    $finish;
  end
endmodule
"#,
        &["x=25 y=11 z=103"],
    );
}

/// 18.17.5: `rand join` runs every listed production's steps exactly once, each production's own
/// steps in order, and the interleaving varies (the same under native and the interpreter).
#[test]
fn randsequence_rand_join_keeps_each_order() {
    same(
        "lrm1_randseq_join",
        r#"
module t;
  string s;
  int bad, mixed;
  initial begin
    for (int i = 0; i < 40; i++) begin
      s = "";
      randsequence (main)
        main : rand join (0.5) lx ly lz;
        lx : a b c;
        ly : d e;
        lz : f;
        a : { s = {s, "a"}; };
        b : { s = {s, "b"}; };
        c : { s = {s, "c"}; };
        d : { s = {s, "d"}; };
        e : { s = {s, "e"}; };
        f : { s = {s, "f"}; };
      endsequence
      if (s.len() != 6) bad++;
      if (s.substr(0, 0) != "a" || s.substr(5, 5) != "c") mixed++;
      begin
        int pa, pb, pc, pd, pe;
        for (int k = 0; k < 6; k++) begin
          begin
            if (s[k] == "a") pa = k;
            if (s[k] == "b") pb = k;
            if (s[k] == "c") pc = k;
            if (s[k] == "d") pd = k;
            if (s[k] == "e") pe = k;
          end
        end
        if (!(pa < pb && pb < pc && pd < pe)) bad++;
      end
    end
    $display("bad=%0d varied=%0d", bad, mixed > 0 ? 1 : 0);
    $finish;
  end
endmodule
"#,
        &["bad=0 varied=1"],
    );
}

/// 18.17.3: a multi-expression case item before the last one picks its own production
/// (BR-randseq-2: slang before b7f0424fe paired items with the wrong production).
#[test]
fn randsequence_case_multi_expression_item_before_last() {
    same(
        "lrm1_randseq_case_multi",
        r#"
module t;
  int r, sel;
  initial begin
    for (sel = 0; sel < 5; sel++) begin
      r = 0;
      randsequence (main)
        main : case (sel)
                 0, 1 : a;
                 3 : b;
                 2 : c;
                 default : d;
               endcase;
        a : { r = 1; };
        b : { r = 2; };
        c : { r = 3; };
        d : { r = 4; };
      endsequence
      $display("sel=%0d r=%0d", sel, r);
    end
    $finish;
  end
endmodule
"#,
        &[
            "sel=0 r=1",
            "sel=1 r=1",
            "sel=2 r=3",
            "sel=3 r=2",
            "sel=4 r=4",
        ],
    );
}
