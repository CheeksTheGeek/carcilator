`include "chk.svh"
//@rule 10.3.1-net-decl-assign
module r_10_3_1_net_decl_assign;
  logic a = 0; wire w = a; wire [3:0] v = {4{a}}; wire w2 = ~w;
  initial begin #1 a = 1; #1 `CHK("10.3.1-net-decl-assign", w === 1 && v === 4'hF && w2 === 0) end
endmodule
//@rule 10.3.2-assign
module r_10_3_2_assign;
  logic [3:0] a = 4'h3, b = 4'h4; wire [3:0] s, d; wire c;
  assign s = a + b, d = a - b;
  assign c = &a;
  initial begin #1 `CHK("10.3.2-assign/a", s === 7 && d === 4'hF && c === 0) ; a = 4'hF; #1 `CHK("10.3.2-assign/b", s === 4'h3 && c === 1) end
endmodule
//@rule 10.3.2-assign-concat-lhs
module r_10_3_2_assign_concat_lhs;
  wire [3:0] hi, lo; logic [7:0] v = 8'hA5;
  assign {hi, lo} = v;
  initial begin #1 `CHK("10.3.2-assign-concat-lhs", hi === 4'hA && lo === 4'h5) end
endmodule
//@rule 10.3.2-assign-select-lhs
module r_10_3_2_assign_select_lhs;
  wire [7:0] w; logic [3:0] a = 4'hA, b = 4'h5;
  assign w[7:4] = a; assign w[3:0] = b;
  initial begin #1 `CHK("10.3.2-assign-select-lhs", w === 8'hA5) end
endmodule
//@rule 10.3.2-assign-var-lhs
module r_10_3_2_assign_var_lhs;
  logic [3:0] v; logic [3:0] a = 4'h2;
  assign v = a << 1;
  initial begin #1 `CHK("10.3.2-assign-var-lhs", v === 4) ; a = 4'h3; #1 `CHK("10.3.2-assign-var-lhs/b", v === 6) end
endmodule
//@rule 10.3.2-assign-width-extend
module r_10_3_2_assign_width_extend;
  wire [7:0] w; wire [3:0] n; logic [3:0] a = 4'hF; logic signed [3:0] s = 4'shF; wire [7:0] ws;
  assign w = a; assign n = 8'hAB; assign ws = s;
  initial begin #1 `CHK("10.3.2-assign-width-extend", w === 8'h0F && n === 4'hB && ws === 8'hFF) end
endmodule
//@rule 10.3.3-assign-delay
module r_10_3_3_assign_delay;
  logic a = 0; wire #3 w = a; wire #(2, 5) w2 = a;
  initial begin
    #2 a = 1; #1 `CHK("10.3.3-assign-delay/early", w !== 1 && w2 !== 1) ;
    #3 `CHK("10.3.3-assign-delay/rise", w === 1 && w2 === 1) ;
    #4 a = 0; #1 `CHK("10.3.3-assign-delay/fall-w-pending", w === 1 && w2 === 1) ;
    #3 `CHK("10.3.3-assign-delay/fall-w", w === 0 && w2 === 1) ;
    #2 `CHK("10.3.3-assign-delay/fall-w2", w2 === 0)
  end
endmodule
//@rule 10.3.3-assign-delay-rise-fall
module r_10_3_3_assign_delay_rise_fall;
  logic a = 0; wire w; assign #(2, 5) w = a; logic r1, r2, f1, f2;
  initial begin
    #10 a = 1; #1 r1 = w; #2 r2 = w;
    #7 a = 0; #3 f1 = w; #3 f2 = w;
    `CHK("10.3.3-assign-delay-rise-fall", r1 !== 1 && r2 === 1 && f1 === 1 && f2 === 0)
  end
endmodule
//@rule 10.3.3-assign-delay-inertial
module r_10_3_3_assign_delay_inertial;
  logic a = 0; wire w; assign #5 w = a; int changes = 0;
  always @(w) changes++;
  initial begin #10 changes = 0; a = 1; #2 a = 0; #20 `CHK("10.3.3-assign-delay-inertial", changes == 0) end
endmodule
//@rule 10.3.3-assign-delay-pulse-swallowed
module r_10_3_3_assign_delay_pulse_swallowed;
  logic a = 0; wire w; assign #5 w = a; int ch = 0;
  always @(w) ch++;
  initial begin #10 ch = 0; a = 1; #2 a = 0; #20 `CHK("10.3.3-assign-delay-pulse-swallowed", ch == 0) end
endmodule
//@rule 10.3.3-assign-delay-three
module r_10_3_3_assign_delay_three;
  logic en = 1, a = 1; wire w; assign #(1, 2, 3) w = en ? a : 1'bz; realtime tz;
  initial begin #5 en = 0; #2 `CHK("10.3.3-assign-delay-three/pending", w === 1'b1) ; #2 `CHK("10.3.3-assign-delay-three", w === 1'bz) end
endmodule
//@rule 10.3.4-assign-strength
module r_10_3_4_assign_strength;
  wire w; assign (strong1, weak0) w = 1'b1; assign (weak1, weak0) w = 1'b0;
  wire w2; assign (supply0, supply1) w2 = 1'b1;
  wire w3; assign (strong1, strong0) w3 = 1'b1; assign (strong1, strong0) w3 = 1'b0;
  initial begin #1 `CHK("10.3.4-assign-strength", w === 1'b1 && w2 === 1'b1 && w3 === 1'bx) end
endmodule
//@rule 10.3.4-assign-strength-resolve
module r_10_3_4_assign_strength_resolve;
  wire w; assign (strong1, strong0) w = 1'b1; assign (weak1, weak0) w = 1'b0;
  wire x; assign (strong1, strong0) x = 1'b1; assign (strong1, strong0) x = 1'b0;
  initial begin #1 `CHK("10.3.4-assign-strength-resolve", w === 1 && x === 1'bx) end
endmodule
//@rule 10.4.1-blocking
module r_10_4_1_blocking;
  int a, b, c; logic [3:0] v;
  initial begin a = 1; b = a; c = b + a; v = 4'hF; v[1:0] = 2'b00; `CHK("10.4.1-blocking", b == 1 && c == 2 && v == 4'hC) end
endmodule
//@rule 10.4.1-blocking-multiple-lhs
module r_10_4_1_blocking_multiple_lhs;
  logic [3:0] hi, lo;
  initial begin {hi, lo} = 8'hA5; `CHK("10.4.1-blocking-multiple-lhs", hi == 4'hA && lo == 4'h5) end
endmodule
//@rule 10.4.1-blocking-lhs-eval-order
module r_10_4_1_blocking_lhs_eval_order;
  int m [3]; int i = 0;
  function automatic int nxt(); return ++i; endfunction
  initial begin m[nxt()] = nxt(); `CHK("10.4.1-blocking-lhs-eval-order", (m[1] == 2) || (m[2] == 1)) end
endmodule
//@rule 10.4.1-blocking-assign-in-expr
module r_10_4_1_blocking_assign_in_expr;
  int a, b, c;
  initial begin a = (b = 3) + 1; c = (a > 2) ? (b = 7) : 0; `CHK("10.4.1-blocking-assign-in-expr", a == 4 && b == 7 && c == 7) end
endmodule
//@rule 10.4.2-nonblocking
module r_10_4_2_nonblocking;
  int a = 0, b = 0;
  initial begin a <= 1; b <= a; #1 `CHK("10.4.2-nonblocking", a == 1 && b == 0) end
endmodule
//@rule 10.4.2-nonblocking-delay
module r_10_4_2_nonblocking_delay;
  int a = 0;
  initial begin a <= #3 5; #2 `CHK("10.4.2-nonblocking-delay/a", a == 0) ; #2 `CHK("10.4.2-nonblocking-delay/b", a == 5) end
endmodule
//@rule 10.4.2-nonblocking-concat-lhs
module r_10_4_2_nonblocking_concat_lhs;
  logic [3:0] hi = 0, lo = 0;
  initial begin {hi, lo} <= 8'hA5; #1 `CHK("10.4.2-nonblocking-concat-lhs", hi == 4'hA && lo == 4'h5) end
endmodule
//@rule 10.4.2-nonblocking-swap-arrays
module r_10_4_2_nonblocking_swap_arrays;
  int m [2] = '{1, 2};
  initial begin m[0] <= m[1]; m[1] <= m[0]; #1 `CHK("10.4.2-nonblocking-swap-arrays", m[0] == 2 && m[1] == 1) end
endmodule
//@rule 10.4.2-nonblocking-struct-member
module r_10_4_2_nonblocking_struct_member;
  typedef struct { int a; int b; } s_t; s_t s;
  initial begin s.a <= 1; s.b <= 2; #1 `CHK("10.4.2-nonblocking-struct-member", s.a == 1 && s.b == 2) end
endmodule
//@rule 10.4.2-nonblocking-in-function-task
module r_10_4_2_nonblocking_in_task;
  int a = 0;
  task t; a <= 3; endtask
  initial begin t; `CHK("10.4.2-nonblocking-in-function-task/a", a == 0) ; #1 `CHK("10.4.2-nonblocking-in-function-task/b", a == 3) end
endmodule
//@rule 10.5-variable-decl-assign
module r_10_5_variable_decl_assign;
  int a = 3, b = a + 1; logic [3:0] c = a; static int d = 7; 
  initial begin `CHK("10.5-variable-decl-assign", a == 3 && b == 4 && c == 3 && d == 7) end
endmodule
//@rule 10.5-variable-decl-assign-runs-once
module r_10_5_variable_decl_assign_once;
  int n = 0;
  function automatic int f(); n++; return n; endfunction
  int a = f();
  initial begin #1 `CHK("10.5-variable-decl-assign-runs-once", a == 1 && n == 1) end
endmodule
//@rule 10.5-variable-decl-assign-in-block
module r_10_5_variable_decl_assign_in_block;
  int s = 0;
  initial begin
    for (int i = 0; i < 3; i++) begin automatic int k = i; s += k; end
    `CHK("10.5-variable-decl-assign-in-block", s == 3)
  end
endmodule
//@rule 10.6.1-assign-deassign
module r_10_6_1_assign_deassign;
  logic [3:0] v; logic [3:0] s = 4'h2;
  initial begin
    v = 4'h1; assign v = s; #1 `CHK("10.6.1-assign-deassign/a", v == 2) ;
    s = 4'h5; #1 `CHK("10.6.1-assign-deassign/b", v == 5) ;
    deassign v; s = 4'h7; #1 `CHK("10.6.1-assign-deassign/c", v == 5)
  end
endmodule
//@rule 10.6.1-assign-overrides-proc
module r_10_6_1_assign_overrides_proc;
  logic [3:0] v;
  initial begin v = 0; assign v = 4'h9; v = 4'h1; `CHK("10.6.1-assign-overrides-proc", v == 9) ; deassign v; end
endmodule
//@rule 10.6.2-force
module r_10_6_2_force;
  logic [3:0] v = 1;
  initial begin
    force v = 4'h7; v = 4'h2; `CHK("10.6.2-force/a", v == 7) ;
    release v; `CHK("10.6.2-force/b", v == 7) ; v = 4'h3; `CHK("10.6.2-force/c", v == 3)
  end
endmodule
//@rule 10.6.2-force-net-release
module r_10_6_2_force_net_release;
  logic d = 1; wire w; assign w = d;
  initial begin #1 force w = 1'b0; #1 `CHK("10.6.2-force-net-release/a", w === 0) ; release w; #1 `CHK("10.6.2-force-net-release/b", w === 1) end
endmodule
//@rule 10.6.2-force-expression-reevaluated
module r_10_6_2_force_expression_reevaluated;
  logic [3:0] v, s = 4'h1;
  initial begin force v = s + 1; #1 s = 4'h5; #1 `CHK("10.6.2-force-expression-reevaluated", v == 6) end
endmodule
//@rule 10.6.2-force-bitselect-net
module r_10_6_2_force_bitselect_net;
  wire [3:0] w; assign w = 4'h0;
  initial begin force w[2] = 1'b1; #1 `CHK("10.6.2-force-bitselect-net", w === 4'b0100) end
endmodule
//@rule 10.6.2-force-var-bitselect
module r_10_6_2_force_var_bitselect;
  logic [3:0] v = 4'h0;
  initial begin force v[1] = 1'b1; #1 `CHK("10.6.2-force-var-bitselect", v === 4'b0010) end
endmodule
//@rule 10.6.2-force-release-reg-keeps
module r_10_6_2_force_release_reg_keeps;
  logic [3:0] v = 4'h1;
  initial begin force v = 4'hF; #1 release v; #1 `CHK("10.6.2-force-release-reg-keeps", v == 4'hF) end
endmodule
//@rule 10.6.2-force-always-comb-var
module r_10_6_2_force_always_comb_var;
  logic [3:0] a = 4'h1, y;
  always_comb y = a;
  initial begin #1 force y = 4'hE; #1 a = 4'h2; #1 `CHK("10.6.2-force-always-comb-var/a", y == 4'hE) ; release y; #1 `CHK("10.6.2-force-always-comb-var/b", y == 2 || y == 4'hE) end
endmodule
//@rule 10.7-extension-truncation
module r_10_7_extension_truncation;
  logic [3:0] a; logic [7:0] b; logic signed [3:0] s; logic signed [7:0] t; logic [7:0] u;
  initial begin
    a = 8'hAB; b = 4'hF; s = 4'shF; t = s; u = s; b = 4'hF;
    `CHK("10.7-extension-truncation", a == 4'hB && b == 8'h0F && t == -1 && u == 8'hFF)
  end
endmodule
//@rule 10.7-extension-sign-from-rhs
module r_10_7_extension_sign_from_rhs;
  logic signed [3:0] s = 4'shF; logic [7:0] u; logic signed [7:0] t; logic [3:0] n = 4'hF;
  initial begin u = s; t = n; `CHK("10.7-extension-sign-from-rhs", u == 8'hFF && t == 8'sh0F) end
endmodule
//@rule 10.7-extension-x-z
module r_10_7_extension_x_z;
  logic [3:0] a = 4'bx; logic [3:0] z = 4'bz; logic [7:0] b, c;
  initial begin b = a; c = z; `CHK("10.7-extension-x-z", b === 8'b0000_xxxx && c === 8'b0000_zzzz) end
endmodule
//@rule 10.7-extension-x-z-signed
module r_10_7_extension_x_z_signed;
  logic signed [3:0] a = 4'bx; logic signed [3:0] z = 4'bz; logic [7:0] b, c;
  initial begin b = a; c = z; `CHK("10.7-extension-x-z-signed", b === 8'bxxxx_xxxx && c === 8'bzzzz_zzzz) end
endmodule
//@rule 10.7-extension-real
module r_10_7_extension_real;
  real r; int i; shortreal s; 
  initial begin r = 8'hFF; i = 2.5; s = 3; `CHK("10.7-extension-real", r == 255.0 && i == 3 && s == 3.0) end
endmodule
//@rule 10.8-assignment-like-contexts
module r_10_8_assignment_like_contexts;
  function automatic logic [3:0] f(logic [3:0] x); return x + 8'hF0; endfunction
  logic [3:0] a; logic [7:0] w;
  initial begin a = f(8'hFF); w = f(3); `CHK("10.8-assignment-like-contexts", a == 4'hF && w == 8'h03) end
endmodule
//@rule 10.8-assignment-like-contexts-port
module lrmA_ctxp(input logic [7:0] i, output logic [3:0] o); assign o = i[3:0] + 1; endmodule
module r_10_8_assignment_like_port;
  logic [3:0] n = 4'hF; wire [3:0] o; lrmA_ctxp u(.i(n), .o(o));
  initial begin #1 `CHK("10.8-assignment-like-contexts-port", o === 4'h0) end
endmodule
//@rule 10.8-assignment-like-return
module r_10_8_assignment_like_return;
  function automatic logic [7:0] f(); return 4'hF; endfunction
  function automatic byte g(); return 9'h1FF; endfunction
  initial `CHK("10.8-assignment-like-return", f() == 8'h0F && g() == -1)
endmodule
//@rule 10.8-assignment-like-param
module r_10_8_assignment_like_param;
  parameter logic [3:0] P = 8'hAB; localparam byte Q = 9'h1FF;
  initial `CHK("10.8-assignment-like-param", P == 4'hB && Q == -1)
endmodule
//@rule 10.9.1-array-pattern
module r_10_9_1_array_pattern;
  int a [4]; int b [2][2]; logic [3:0] c [2]; int d [3];
  initial begin
    a = '{0, 1, 2, 3}; b = '{'{1, 2}, '{3, 4}}; c = '{4'hA, 4'hB}; d = '{default: 7};
    `CHK("10.9.1-array-pattern", a[3] == 3 && b[1][1] == 4 && c[1] == 4'hB && d[2] == 7)
  end
endmodule
//@rule 10.9.1-array-pattern-index-keys
module r_10_9_1_array_pattern_index_keys;
  int a [5]; int b [3:5];
  initial begin
    a = '{1: 10, 3: 30, default: -1}; b = '{3: 1, default: 0};
    `CHK("10.9.1-array-pattern-index-keys", a[0] == -1 && a[1] == 10 && a[3] == 30 && a[4] == -1 && b[3] == 1 && b[4] == 0)
  end
endmodule
//@rule 10.9.1-array-pattern-repeat
module r_10_9_1_array_pattern_repeat;
  int a [6]; logic [1:0] b [4];
  initial begin a = '{3{1, 2}}; b = '{4{2'b10}}; `CHK("10.9.1-array-pattern-repeat", a[0] == 1 && a[1] == 2 && a[4] == 1 && a[5] == 2 && b[3] == 2'b10) end
endmodule
//@rule 10.9.1-array-pattern-type-prefix
module r_10_9_1_array_pattern_type_prefix;
  typedef int arr_t [3]; arr_t a;
  initial begin a = arr_t'{4, 5, 6}; `CHK("10.9.1-array-pattern-type-prefix", a[2] == 6) end
endmodule
//@rule 10.9.1-array-pattern-element-type-key
module r_10_9_1_array_pattern_element_type_key;
  int a [3];
  initial begin a = '{int: 3}; `CHK("10.9.1-array-pattern-element-type-key", a[1] == 3) end
endmodule
//@rule 10.9.1-array-pattern-mixed-default
module r_10_9_1_array_pattern_mixed_default;
  int a [4];
  initial begin a = '{0: 1, default: 2}; `CHK("10.9.1-array-pattern-mixed-default", a[0] == 1 && a[3] == 2) end
endmodule
//@rule 10.9.1-packed-array-pattern
module r_10_9_1_packed_array_pattern;
  logic [3:0][1:0] p; bit [1:0] q;
  initial begin p = '{2'b11, 2'b10, 2'b01, 2'b00}; q = '{1'b1, 1'b0}; `CHK("10.9.1-packed-array-pattern", p == 8'b11_10_01_00 && q == 2'b10) end
endmodule
//@rule 10.9.2-struct-pattern
module r_10_9_2_struct_pattern;
  typedef struct { int a; bit [3:0] b; string s; } s_t; s_t x, y, z;
  initial begin
    x = '{1, 4'h2, "x"}; y = '{a: 5, b: 4'h6, s: "y"}; z = '{default: 0};
    `CHK("10.9.2-struct-pattern", x.a == 1 && x.s == "x" && y.b == 6 && z.a == 0 && z.s == "")
  end
endmodule
//@rule 10.9.2-struct-pattern-type-keys
module r_10_9_2_struct_pattern_type_keys;
  typedef struct { int a; int b; byte c; } s_t; s_t x;
  initial begin x = '{int: 1, byte: 2}; `CHK("10.9.2-struct-pattern-type-keys", x.a == 1 && x.b == 1 && x.c == 2) end
endmodule
//@rule 10.9.2-struct-pattern-nested
module r_10_9_2_struct_pattern_nested;
  typedef struct { int a; struct { int b; int c; } n; } s_t; s_t x;
  initial begin x = '{a: 1, n: '{b: 2, c: 3}}; `CHK("10.9.2-struct-pattern-nested", x.n.c == 3 && x.n.b == 2) end
endmodule
//@rule 10.9.2-struct-pattern-in-array
module r_10_9_2_struct_pattern_in_array;
  typedef struct { int a; int b; } s_t; s_t arr [2];
  initial begin arr = '{'{1, 2}, '{3, 4}}; `CHK("10.9.2-struct-pattern-in-array", arr[1].a == 3 && arr[0].b == 2) end
endmodule
//@rule 10.9.2-struct-pattern-type-prefix
module r_10_9_2_struct_pattern_type_prefix;
  typedef struct { int a; int b; } s_t; s_t x;
  initial begin x = s_t'{a: 1, b: 2}; `CHK("10.9.2-struct-pattern-type-prefix", x.b == 2) end
endmodule
//@rule 10.9.2-struct-pattern-expr-contexts
module r_10_9_2_struct_pattern_expr_contexts;
  typedef struct { int a; int b; } s_t;
  function automatic int sum(s_t s); return s.a + s.b; endfunction
  initial `CHK("10.9.2-struct-pattern-expr-contexts", sum('{3, 4}) == 7 && sum(s_t'{a: 1, b: 1}) == 2)
endmodule
//@rule 10.10-unpacked-concat
module r_10_10_unpacked_concat;
  int a [3] = '{1, 2, 3}; int b [2] = '{4, 5}; int c [5]; int q [$]; int d [];
  initial begin
    c = {a, b}; q = {a, 7, b}; d = {a, b};
    `CHK("10.10-unpacked-concat", c[3] == 4 && c[0] == 1 && q.size() == 6 && q[3] == 7 && d.size() == 5 && d[4] == 5)
  end
endmodule
//@rule 10.10.1-unpacked-concat-elements
module r_10_10_1_unpacked_concat_elements;
  int q [$]; int a [] ; string s [$]; 
  initial begin q = {1, 2, 3}; a = {q, 4}; s = {"a", "b"}; `CHK("10.10.1-unpacked-concat-elements", q.size() == 3 && a.size() == 4 && s.size() == 2 && s[1] == "b") end
endmodule
//@rule 10.10.1-unpacked-concat-empty
module r_10_10_1_unpacked_concat_empty;
  int q [$] = '{1}; int d [] = {};
  initial begin q = {}; `CHK("10.10.1-unpacked-concat-empty", q.size() == 0 && d.size() == 0) end
endmodule
//@rule 10.10.2-unpacked-concat-vs-packed
module r_10_10_2_unpacked_concat_vs_packed;
  logic [3:0] v = {2'b10, 2'b01}; int q [$] = {1, 2}; byte bq [$];
  initial begin `CHK("10.10.2-unpacked-concat-vs-packed", v == 4'b1001 && q.size() == 2) end
endmodule
//@rule 10.10.3-unpacked-concat-nesting
module r_10_10_3_unpacked_concat_nesting;
  string S1 = "S1", S2 = "S2"; typedef string T_SQ[$]; T_SQ SQ;
  initial begin
    SQ = '{"element 0", "element 1"};
    SQ = {S1, SQ, {"element 3 is ", S2}};
    `CHK("10.10.3-unpacked-concat-nesting", SQ.size() == 4 && SQ[0] == "S1" && SQ[3] == "element 3 is S2")
  end
endmodule
//@rule 10.10-unpacked-concat-string
module r_10_10_unpacked_concat_string;
  string a [2] = '{"x", "y"}; string q [$];
  initial begin q = {a, "z"}; `CHK("10.10-unpacked-concat-string", q.size() == 3 && q[2] == "z") end
endmodule
//@rule 10.11-net-alias
module r_10_11_net_alias;
  wire [3:0] a, b; logic [3:0] d = 4'h5;
  alias a = b;
  assign a = d;
  initial begin #1 `CHK("10.11-net-alias", b === 4'h5) end
endmodule
//@rule 10.11-net-alias-partial
module r_10_11_net_alias_partial;
  wire [7:0] v; wire [3:0] hi, lo; logic [7:0] d = 8'hA5;
  alias v = {hi, lo};
  assign v = d;
  initial begin #1 `CHK("10.11-net-alias-partial", hi === 4'hA && lo === 4'h5) end
endmodule
//@rule 10.11-net-alias-three
module r_10_11_net_alias_three;
  wire a, b, c; logic d = 1;
  alias a = b = c;
  assign c = d;
  initial begin #1 `CHK("10.11-net-alias-three", a === 1 && b === 1) end
endmodule
