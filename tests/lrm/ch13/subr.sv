`include "chk.svh"
//@rule 13.3-task
module r_13_3_task;
  int r;
  task add(input int a, b, output int s); s = a + b; endtask
  task noargs; r = 5; endtask
  task automatic delayed(input int d, output int o); #d o = d; endtask
  int s, o;
  initial begin add(1, 2, s); noargs; delayed(3, o); `CHK("13.3-task", s == 3 && r == 5 && o == 3 && $time == 3) end
endmodule
//@rule 13.3-task-endtask-label
module r_13_3_task_endtask_label;
  int r;
  task t(); r = 1; endtask : t
  function int f(); return 2; endfunction : f
  initial begin t(); `CHK("13.3-task-endtask-label", r == 1 && f() == 2) end
endmodule
//@rule 13.3.1-static-task
module r_13_3_1_static_task;
  task t(output int o); int c = 0; c++; o = c; endtask
  task automatic u(output int o); int c = 0; c++; o = c; endtask
  int a, b, c, d;
  initial begin t(a); t(b); u(c); u(d); `CHK("13.3.1-static-task", a == 1 && b == 2 && c == 1 && d == 1) end
endmodule
//@rule 13.3.2-task-concurrency-automatic
module r_13_3_2_task_concurrency_automatic;
  int r [3];
  task automatic t(input int i); int local_v = i * 10; #(3 - i); r[i] = local_v; endtask
  initial begin fork t(0); t(1); t(2); join `CHK("13.3.2-task-concurrency-automatic", r[0] == 0 && r[1] == 10 && r[2] == 20) end
endmodule
//@rule 13.3.2-task-concurrency-static-shared
module r_13_3_2_task_concurrency_static_shared;
  int last;
  task t(input int i); int v; v = i; #(3 - i); last = v; endtask
  initial begin fork t(0); t(1); join `CHK("13.3.2-task-concurrency-static-shared", last == 1) end
endmodule
//@rule 13.4-function
module r_13_4_function;
  function int sq(int x); return x * x; endfunction
  function int old_style(input int x); old_style = x + 1; endfunction
  function automatic logic [3:0] four(); return 4'hF; endfunction
  function void v(); endfunction
  function int noargs; return 7; endfunction
  initial `CHK("13.4-function", sq(4) == 16 && old_style(2) == 3 && four() == 4'hF && noargs() == 7)
endmodule
//@rule 13.4-function-no-timing
module r_13_4_function_no_timing;
  int r;
  function int f(); r = 1; return r; endfunction
  initial begin r = f(); `CHK("13.4-function-no-timing", r == 1 && $time == 0) end
endmodule
//@neg 13.4-function-with-delay
module n; function int f(); #1 return 1; endfunction endmodule
//@neg 13.4-function-with-event-control
module n; logic c; function int f(); @(posedge c) return 1; endfunction endmodule
//@neg 13.4-function-calls-task
module n; task t; endtask function int f(); t(); return 1; endfunction endmodule
//@rule 13.4-function-nonvoid-call-as-statement
// legal with a warning (13.4); the warning is IGNOREDRETURN, not an error
module r_13_4_function_nonvoid_call_as_statement;
  int a;
  function int f(output int o); o = 4; return 1; endfunction
  initial begin void'(f(a)); `CHK("13.4-function-nonvoid-call-as-statement", a == 4) end
endmodule
//@rule 13.4.1-return-values
module r_13_4_1_return_values;
  function int f1(int x); f1 = x; endfunction
  function int f2(int x); return x + 1; endfunction
  function int f3(int x); f3 = 1; return x + 2; endfunction
  function int f4(int x); if (x) return 5; endfunction
  function int f5(int x); f5 = 9; if (x) return 5; endfunction
  function logic [3:0] f6(); endfunction
  function automatic int f7(); endfunction
  initial `CHK("13.4.1-return-values", f1(3) == 3 && f2(3) == 4 && f3(3) == 5 && f4(1) == 5 && f4(0) == 0 && f5(0) == 9 && f6() === 4'bx)
endmodule
//@rule 13.4.1-return-values-uninit-int
module r_13_4_1_return_values_uninit_int;
  function int f(); endfunction
  function integer g(); endfunction
  initial `CHK("13.4.1-return-values-uninit-int", f() == 0 && g() === 32'bx)
endmodule
//@rule 13.4.1-void-function
module r_13_4_1_void_function;
  int n = 0;
  function void inc(int d); n += d; endfunction
  initial begin inc(2); inc(3); `CHK("13.4.1-void-function", n == 5) end
endmodule
//@rule 13.4.1-void-cast-call
module r_13_4_1_void_cast_call;
  int n = 0;
  function int inc(); n++; return n; endfunction
  initial begin void'(inc()); void'(inc()); `CHK("13.4.1-void-cast-call", n == 2) end
endmodule
//@rule 13.4.1-return-struct-array
module r_13_4_1_return_struct_array;
  typedef struct { int a; int b; } s_t; typedef int arr_t [3];
  function s_t mk(int x); s_t s; s.a = x; s.b = x + 1; return s; endfunction
  function arr_t ma(); arr_t a; a = '{7, 8, 9}; return a; endfunction
  s_t s; arr_t a;
  initial begin s = mk(3); a = ma(); `CHK("13.4.1-return-struct-array", s.a == 3 && s.b == 4 && a[2] == 9 && mk(5).b == 6 && ma()[1] == 8) end
endmodule
//@rule 13.4.1-return-implicit-type
module r_13_4_1_return_implicit_type;
  function [3:0] f(); return 5; endfunction
  function logic signed [3:0] g(); return -1; endfunction
  function f3; return 1; endfunction
  initial `CHK("13.4.1-return-implicit-type", $bits(f()) == 4 && g() < 0 && $bits(f3()) == 1)
endmodule
//@rule 13.4.2-static-function
module r_13_4_2_static_function;
  function int cnt(); static int c = 0; c++; return c; endfunction
  function automatic int cnt2(); static int c = 0; c++; return c; endfunction
  function automatic int cnt3(); int c = 0; c++; return c; endfunction
  initial `CHK("13.4.2-static-function", cnt() == 1 && cnt() == 2 && cnt2() == 1 && cnt2() == 2 && cnt3() == 1 && cnt3() == 1)
endmodule
//@rule 13.4.2-automatic-function-recursion
module r_13_4_2_automatic_function_recursion;
  function automatic int fib(int n); return n < 2 ? n : fib(n - 1) + fib(n - 2); endfunction
  initial `CHK("13.4.2-automatic-function-recursion", fib(10) == 55)
endmodule
//@rule 13.4.3-constant-function
module r_13_4_3_constant_function;
  function automatic int clog(int v); int r = 0; for (int x = v - 1; x > 0; x >>= 1) r++; return r; endfunction
  localparam int W = clog(100);
  logic [W-1:0] bus;
  function automatic int fact(int n); return n <= 1 ? 1 : n * fact(n - 1); endfunction
  localparam int F = fact(5);
  initial `CHK("13.4.3-constant-function", W == 7 && $bits(bus) == 7 && F == 120)
endmodule
//@rule 13.4.3-constant-function-with-params
module r_13_4_3_constant_function_with_params;
  parameter N = 4;
  function automatic int dbl(int x); return x * 2 + N; endfunction
  localparam int K = dbl(3);
  initial `CHK("13.4.3-constant-function-with-params", K == 10)
endmodule
//@neg 13.4.3-constant-function-calls-nonconst
module n; int g = 1; function int f(); return g; endfunction localparam int K = f(); endmodule
//@rule 13.4.3-constant-function-forward-local
module r_13_4_3_constant_function_local_state;
  function automatic int sum(int n); int s = 0; for (int i = 1; i <= n; i++) s += i; return s; endfunction
  localparam int S = sum(10);
  initial `CHK("13.4.3-constant-function-forward-local", S == 55)
endmodule
//@rule 13.4.4-background-process
module r_13_4_4_background_process;
  int hit = 0;
  function void spawn(); fork #5 hit = 1; join_none endfunction
  initial begin spawn(); `CHK("13.4.4-background-process/a", hit == 0 && $time == 0) ; #6 `CHK("13.4.4-background-process/b", hit == 1) end
endmodule
//@rule 13.5-call-args-eval
module r_13_5_call_args_eval;
  int n = 0, log_ [$];
  function automatic int a(); log_.push_back(1); return 1; endfunction
  function automatic int b(); log_.push_back(2); return 2; endfunction
  function automatic int f(int x, int y); return x * 10 + y; endfunction
  int r;
  initial begin r = f(a(), b()); `CHK("13.5-call-args-eval", r == 12 && log_.size() == 2 && log_[0] == 1 && log_[1] == 2) end
endmodule
//@rule 13.5-arg-direction-kinds
module r_13_5_arg_direction_kinds;
  task automatic t(input int i, output int o, inout int io, ref int r); o = i + 1; io = io + 1; r = r + 1; endtask
  int a, b = 5, c = 7;
  initial begin t(1, a, b, c); `CHK("13.5-arg-direction-kinds", a == 2 && b == 6 && c == 8) end
endmodule
//@rule 13.5-arg-default-direction-input
module r_13_5_arg_default_direction_input;
  function int f(int a, b); return a - b; endfunction
  function int g(output int a, input int b); a = b; return 0; endfunction
  int x;
  initial begin void'(g(x, 5)); `CHK("13.5-arg-default-direction-input", f(5, 3) == 2 && x == 5) end
endmodule
//@rule 13.5-arg-direction-sticky
module r_13_5_arg_direction_sticky;
  task t(output int a, b, input int c, d); a = c; b = d; endtask
  int x, y;
  initial begin t(x, y, 3, 4); `CHK("13.5-arg-direction-sticky", x == 3 && y == 4) end
endmodule
//@rule 13.5.1-pass-by-value
module r_13_5_1_pass_by_value;
  function automatic int f(int a [3], logic [3:0] v, string s); a[0] = 99; v = 4'h0; s = "z"; return a[0]; endfunction
  int arr [3] = '{1, 2, 3}; logic [3:0] v = 4'hF; string s = "abc"; int r;
  initial begin r = f(arr, v, s); `CHK("13.5.1-pass-by-value", r == 99 && arr[0] == 1 && v == 4'hF && s == "abc") end
endmodule
//@rule 13.5.1-input-width-conversion-values
module r_13_5_1_input_width_conversion_values;
  function automatic int ua(logic [3:0] a); return a; endfunction
  function automatic int sb(logic signed [3:0] b); return b; endfunction
  function automatic int cb(byte c); return c; endfunction
  function automatic int dr(real d); return d; endfunction
  initial `CHK("13.5.1-input-width-conversion-values", ua(8'hFF) == 15 && sb(8'hFF) == -1 && cb(9'h1FF) == -1 && dr(5) == 5)
endmodule
//@rule 13.5.2-pass-by-ref
module r_13_5_2_pass_by_ref;
  function automatic void swap(ref int a, ref int b); int t = a; a = b; b = t; endfunction
  function automatic int sum(ref int a [4]); int s = 0; foreach (a[i]) s += a[i]; a[0] = 100; return s; endfunction
  task automatic bump(ref int x); x++; #1 x++; endtask
  int x = 1, y = 2; int arr [4] = '{1, 2, 3, 4}; int c = 0; int s;
  initial begin swap(x, y); s = sum(arr); fork bump(c); join_none #0.5 `CHK("13.5.2-pass-by-ref/a", x == 2 && y == 1 && s == 10 && arr[0] == 100 && c == 1) ; #1 `CHK("13.5.2-pass-by-ref/b", c == 2) end
endmodule
//@rule 13.5.2-const-ref
module r_13_5_2_const_ref;
  function automatic int total(const ref int a []); int s = 0; foreach (a[i]) s += a[i]; return s; endfunction
  int d [] = '{1, 2, 3};
  initial `CHK("13.5.2-const-ref", total(d) == 6)
endmodule
//@neg 13.5.2-const-ref-write
module n; function automatic void f(const ref int a); a = 1; endfunction endmodule
//@neg 13.5.2-ref-in-static
module n; function void f(ref int a); endfunction endmodule
//@neg 13.5.2-ref-nonvariable-actual
module n; function automatic void f(ref int a); endfunction wire w; initial f(w); endmodule
//@rule 13.5.2-ref-sees-changes
module r_13_5_2_ref_sees_changes;
  int v = 1; int seen;
  task automatic t(ref int r); #2 seen = r; endtask
  initial begin fork t(v); join_none #1 v = 7; #2 `CHK("13.5.2-ref-sees-changes", seen == 7) end
endmodule
//@rule 13.5.2-ref-class-prop-and-elem
module r_13_5_2_ref_class_prop_and_elem;
  class C; int p = 1; endclass
  function automatic void inc(ref int x); x++; endfunction
  C c = new; int arr [2] = '{5, 6}; int q [$] = '{1, 2};
  initial begin inc(c.p); inc(arr[1]); inc(q[0]); `CHK("13.5.2-ref-class-prop-and-elem", c.p == 2 && arr[1] == 7 && q[0] == 2) end
endmodule
//@rule 13.5.3-default-values
module r_13_5_3_default_values;
  function int f(int a, int b = 10, int c = 2); return a + b + c; endfunction
  function int g(int a = 1); return a; endfunction
  task t(output int o, input int d = 5); o = d; endtask
  int o;
  initial begin t(o); `CHK("13.5.3-default-values", f(1) == 1 + 10 + 2 && f(1, 2) == 1 + 2 + 2 && f(1, 2, 3) == 6 && g() == 1 && g(4) == 4 && o == 5) end
endmodule
//@rule 13.5.3-default-values-skipped-positional
module r_13_5_3_default_values_skipped_positional;
  function int f(int a = 1, int b = 2, int c = 3); return a * 100 + b * 10 + c; endfunction
  initial `CHK("13.5.3-default-values-skipped-positional", f() == 123 && f(9) == 923 && f(, 8) == 183 && f(,, 7) == 127 && f(9,, 7) == 927)
endmodule
//@rule 13.5.3-default-values-eval-per-call
module r_13_5_3_default_values_eval_per_call;
  int n = 0;
  function int nxt(); return ++n; endfunction
  function int f(int a = nxt()); return a; endfunction
  initial `CHK("13.5.3-default-values-eval-per-call", f() == 1 && f() == 2 && f(10) == 10 && f() == 3)
endmodule
//@rule 13.5.3-default-values-scope
module r_13_5_3_default_values_scope;
  int g = 5;
  function int f(int a = g); return a; endfunction
  initial begin int g = 99; `CHK("13.5.3-default-values-scope", f() == 5) end
endmodule
//@neg 13.5.3-default-values-missing-arg
module n; function int f(int a, int b = 1); return a; endfunction int x = f(); endmodule
//@rule 13.5.4-named-args
module r_13_5_4_named_args;
  function int f(int a, int b = 2, int c = 3); return a * 100 + b * 10 + c; endfunction
  task t(input int i, output int o); o = i * 2; endtask
  int o;
  initial begin t(.o(o), .i(4)); `CHK("13.5.4-named-args", f(.a(1)) == 123 && f(.c(9), .a(1)) == 129 && f(1, .c(5)) == 125 && f(.b(7), .a(2)) == 273 && o == 8) end
endmodule
//@neg 13.5.4-named-args-unknown
module n; function int f(int a); return a; endfunction int x = f(.zz(1)); endmodule
//@neg 13.5.4-named-then-positional
module n; function int f(int a, int b); return a; endfunction int x = f(.a(1), 2); endmodule
//@neg 13.5.4-named-duplicate
module n; function int f(int a, int b); return a; endfunction int x = f(.a(1), .a(2)); endmodule
//@rule 13.5.4-named-args-empty-uses-default
module r_13_5_4_named_args_empty_uses_default;
  function int f(int a = 5, int b = 6); return a * 10 + b; endfunction
  initial `CHK("13.5.4-named-args-empty-uses-default", f(.a(), .b(7)) == 57 && f(.a(2), .b()) == 26)
endmodule
//@rule 13.5.5-optional-arg-list
module r_13_5_5_optional_arg_list;
  class K;
    function int f(); return 1; endfunction
    function int g(int a = 4); return a; endfunction
  endclass
  int cnt = 0;
  function void vf(); cnt++; endfunction
  task t; cnt++; endtask
  task t2(int a = 1); cnt += a; endtask
  K k = new; int x, y;
  initial begin x = k.f; y = k.g; vf; t; t2; `CHK("13.5.5-optional-arg-list", x == 1 && y == 4 && cnt == 3) end
endmodule
//@rule 13.6-import-dpi-pure-context
module r_13_6_import_dpi_ctx;
  import "DPI-C" pure function real sin(real x);
  import "DPI-C" function int abs(int x);
  initial `CHK("13.6-import-dpi-pure-context", sin(0.0) == 0.0 && abs(-3) == 3)
endmodule
//@rule 13.7-names
module r_13_7_names;
  function int f(int x); return x; endfunction
  task t(output int o); o = 1; endtask
  int o;
  initial begin t(o); `CHK("13.7-names", f(3) == 3 && r_13_7_names.f(4) == 4 && o == 1) end
endmodule
//@rule 13.7-names-hier-task-call
module lrmA_hn2; int v = 0; task set(int x); v = x; endtask function int get(); return v; endfunction endmodule
module r_13_7_names_hier_task_call;
  lrmA_hn2 u();
  initial begin u.set(7); `CHK("13.7-names-hier-task-call", u.get() == 7 && u.v == 7) end
endmodule
//@rule 13.7-names-same-in-different-scopes
module lrmA_hn3; function int f(); return 3; endfunction endmodule
module r_13_7_names_same;
  function int f(); return 1; endfunction
  lrmA_hn3 u();
  initial `CHK("13.7-names-same-in-different-scopes", f() == 1 && u.f() == 3)
endmodule
//@rule 13.8-parameterized-subroutine
module r_13_8_parameterized_subroutine;
  class U #(int W = 4); static function logic [W-1:0] ones(); return '1; endfunction static function int w(); return W; endfunction endclass
  initial `CHK("13.8-parameterized-subroutine", U#(8)::ones() == 8'hFF && U#(3)::w() == 3 && U#()::w() == 4 && $bits(U#(5)::ones()) == 5)
endmodule
//@rule 13.8-parameterized-subroutine-pkg
package lrmA_ppk; class Cv #(type T = int); static function T inc(T x); return x + 1; endfunction endclass endpackage
module r_13_8_parameterized_subroutine_pkg;
  import lrmA_ppk::*;
  initial `CHK("13.8-parameterized-subroutine-pkg", Cv#(byte)::inc(8'd127) == -128 && Cv#()::inc(1) == 2)
endmodule
//@rule 13.2-subroutine-in-generate
module r_13_2_subroutine_in_generate;
  for (genvar i = 0; i < 2; i++) begin : g
    function int f(); return i + 1; endfunction
  end
  initial `CHK("13.2-subroutine-in-generate", g[0].f() == 1 && g[1].f() == 2)
endmodule
//@rule 13.2-subroutine-local-decl-init
module r_13_2_subroutine_local_decl_init;
  function automatic int f(int x); int a = x * 2; int b = a + 1; return b; endfunction
  initial `CHK("13.2-subroutine-local-decl-init", f(3) == 7)
endmodule
//@rule 13.2-subroutine-nested-call-recursion-task
module r_13_2_subroutine_nested_call_recursion_task;
  int log_ [$];
  task automatic rec(int n); log_.push_back(n); if (n > 0) rec(n - 1); endtask
  initial begin rec(3); `CHK("13.2-subroutine-nested-call-recursion-task", log_.size() == 4 && log_[0] == 3 && log_[3] == 0) end
endmodule
//@rule 13.2-subroutine-output-aliasing
module r_13_2_subroutine_output_aliasing;
  task t(input int a, output int o1, output int o2); o1 = a + 1; o2 = o1 + 1; endtask
  int x, y;
  initial begin t(1, x, y); `CHK("13.2-subroutine-output-aliasing", x == 2 && y == 3) end
endmodule
//@rule 13.3-task-output-written-at-return
module r_13_3_task_output_written_at_return;
  int g = 0; int seen;
  task t(output int o); o = 5; #2; endtask
  initial begin fork t(g); join_none #1 seen = g; #2 `CHK("13.3-task-output-written-at-return", seen == 0 && g == 5) end
endmodule
//@rule 13.3-task-inout-copy
module r_13_3_task_inout_copy;
  int g = 1; int seen;
  task t(inout int io); io = 5; #2; endtask
  initial begin fork t(g); join_none #1 seen = g; #2 `CHK("13.3-task-inout-copy", seen == 1 && g == 5) end
endmodule
//@rule 13.5-function-arg-evaluated-once
module r_13_5_function_arg_evaluated_once;
  int n = 0;
  function automatic int cnt(); n++; return n; endfunction
  function automatic int dbl(int x); return x + x; endfunction
  initial `CHK("13.5-function-arg-evaluated-once", dbl(cnt()) == 2 && n == 1)
endmodule
//@rule 13.5-function-call-as-statement-ignore
module r_13_5_function_call_as_statement_ignore;
  int n = 0;
  function int f(); n++; return 1; endfunction
  initial begin f(); `CHK("13.5-function-call-as-statement-ignore", n == 1) end
endmodule
//@rule 13.5-function-output-arg
module r_13_5_function_output_arg;
  function automatic int f(input int a, output int b, inout int c); b = a * 2; c += 1; return a; endfunction
  int b, c = 4, r;
  initial begin r = f(3, b, c); `CHK("13.5-function-output-arg", r == 3 && b == 6 && c == 5) end
endmodule
