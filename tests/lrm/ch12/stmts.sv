`include "chk.svh"
//@rule 12.4-if-else
module r_12_4_if_else;
  int a = 5, r;
  initial begin
    if (a > 3) r = 1; else r = 2;
    `CHK("12.4-if-else/a", r == 1)
    if (a < 3) r = 1; else if (a < 6) r = 2; else r = 3;
    `CHK("12.4-if-else/b", r == 2)
  end
endmodule
//@rule 12.4-if-x-z-false
module r_12_4_if_x_z_false;
  logic c = 1'bx, z = 1'bz; logic [3:0] v = 4'b00x0, w = 4'b01x0; int r = 0;
  initial begin
    if (c) r = r + 1; else r = r + 10;
    if (z) r = r + 100; else r = r + 1000;
    if (v) r = r + 10000; else r = r + 100000;
    if (w) r = r + 1000000;
    `CHK("12.4-if-x-z-false", r == 10 + 1000 + 100000 + 1000000)
  end
endmodule
//@rule 12.4-if-dangling-else
module r_12_4_if_dangling_else;
  int r = 0, a = 1, b = 0;
  initial begin
    if (a) if (b) r = 1; else r = 2;
    `CHK("12.4-if-dangling-else", r == 2)
  end
endmodule
//@rule 12.4-if-real-string-cond
module r_12_4_if_real_string_cond;
  real r = 0.5, z = 0.0; int n = 0; 
  initial begin if (r) n++; if (z) n += 10; if (!z) n += 100; `CHK("12.4-if-real-string-cond", n == 101) end
endmodule
//@rule 12.4-if-condition-expr-bool
module r_12_4_if_condition_expr_bool;
  int n = 0; logic [3:0] a = 4'd2;
  initial begin if (a == 2 && a != 3) n++; if (a) n++; if (!a) n += 10; if (a == 4'bx) n += 100; `CHK("12.4-if-condition-expr-bool", n == 2) end
endmodule
//@rule 12.4.1-unique-if
module r_12_4_1_unique_if;
  int a = 2, r = 0;
  initial begin unique if (a == 1) r = 1; else if (a == 2) r = 2; else r = 3; `CHK("12.4.1-unique-if", r == 2) end
endmodule
//@rule 12.4.1-priority-if
module r_12_4_1_priority_if;
  int a = 2, r = 0;
  initial begin priority if (a >= 1) r = 1; else if (a >= 2) r = 2; `CHK("12.4.1-priority-if", r == 1) end
endmodule
//@rule 12.4.2.1-unique-if-violation-multiple
module r_12_4_2_1_unique_if_violation_multiple;
  int a = 2, r = 0;
  initial begin unique if (a == 2) r = 1; else if (a > 1) r = 2; `CHK("12.4.2.1-unique-if-violation-multiple", r == 1) end
endmodule
//@rule 12.4.2.1-unique-if-violation-warning
module r_12_4_2_1_unique_if_violation_warning;
  int a = 2;
  initial begin
    unique if (a == 2) $display("%s 12.4.2.1-unique-if-violation-warning/hit", "PASS"); else if (a > 1) $display("FAIL 12.4.2.1-unique-if-violation-warning/second-branch-ran");
  end
endmodule
//@rule 12.4.2.2-unique-if-no-match
module r_12_4_2_2_unique_if_no_match;
  int a = 9, r = 0;
  initial begin unique0 if (a == 1) r = 1; else if (a == 2) r = 2; `CHK("12.4.2.2-unique-if-no-match", r == 0) end
endmodule
//@rule 12.4.2.2-unique-if-implicit-else-vio
module r_12_4_2_2_unique_if_implicit_else_vio;
  int a = 9, r = 0;
  initial begin unique if (a == 1) r = 1; else if (a == 2) r = 2; `CHK("12.4.2.2-unique-if-implicit-else-vio", r == 0) end
endmodule
//@rule 12.5-case
module r_12_5_case;
  int a = 2, r; logic [1:0] b = 2'b10; string s = "y";
  initial begin
    case (a) 1: r = 1; 2, 3: r = 2; default: r = 9; endcase
    `CHK("12.5-case/a", r == 2)
    case (b) 2'b00: r = 0; 2'b10: r = 3; endcase
    `CHK("12.5-case/b", r == 3)
    case (s) "x": r = 4; "y": r = 5; default: r = 6; endcase
    `CHK("12.5-case/c", r == 5)
    case (a) 7: r = 7; default: r = 8; endcase
    `CHK("12.5-case/d", r == 8)
  end
endmodule
//@rule 12.5-case-first-match
module r_12_5_case_first_match;
  int a = 2, r;
  initial begin case (a) 2: r = 1; 2: r = 2; default: r = 3; endcase `CHK("12.5-case-first-match", r == 1) end
endmodule
//@rule 12.5-case-default-position
module r_12_5_case_default_position;
  int a = 2, r;
  initial begin case (a) default: r = 9; 1: r = 1; 2: r = 2; endcase `CHK("12.5-case-default-position", r == 2) end
endmodule
//@rule 12.5-case-x-z-exact
module r_12_5_case_x_z_exact;
  logic [1:0] v = 2'bx0; int r = 0;
  initial begin
    case (v) 2'b00: r = 1; 2'bx0: r = 2; 2'b10: r = 3; default: r = 4; endcase
    `CHK("12.5-case-x-z-exact", r == 2)
  end
endmodule
//@rule 12.5-case-x-no-match-2
module r_12_5_case_x_no_match_2;
  logic [1:0] v = 2'bx0; int r = 0;
  initial begin case (v) 2'b00: r = 1; 2'b10: r = 3; default: r = 4; endcase `CHK("12.5-case-x-no-match-2", r == 4) end
endmodule
//@rule 12.5-case-width-extend
module r_12_5_case_width_extend;
  logic [3:0] v = 4'b0101; int r = 0; logic signed [3:0] s = -1;
  initial begin
    case (v) 3'b101: r = 1; 4'b0101: r = 2; default: r = 3; endcase
    `CHK("12.5-case-width-extend/a", r == 1)
    case (s) 8'hFF: r = 10; 8'h0F: r = 20; default: r = 30; endcase
    `CHK("12.5-case-width-extend/b", r == 20)
  end
endmodule
//@rule 12.5-case-width-extend-unsigned
module r_12_5_case_width_extend_unsigned;
  logic [3:0] v = 4'b0101; int r = 0;
  initial begin case (v) 8'b0000_0101: r = 1; default: r = 2; endcase `CHK("12.5-case-width-extend-unsigned", r == 1) end
endmodule
//@rule 12.5-case-expr-eval-once
module r_12_5_case_expr_eval_once;
  int n = 0, r;
  function automatic int f(); n++; return 2; endfunction
  initial begin case (f()) 1: r = 1; 2: r = 2; 3: r = 3; endcase `CHK("12.5-case-expr-eval-once", n == 1 && r == 2) end
endmodule
//@rule 12.5-case-item-eval-order
module r_12_5_case_item_eval_order;
  int n = 0, r;
  function automatic int f(int v); n++; return v; endfunction
  initial begin case (2) f(1): r = 1; f(2): r = 2; f(3): r = 3; endcase `CHK("12.5-case-item-eval-order", n == 2 && r == 2) end
endmodule
//@rule 12.5-casez
module r_12_5_casez;
  logic [3:0] v = 4'b1x10; int r = 0;
  initial begin
    casez (4'b1010) 4'b1??0: r = 1; default: r = 2; endcase
    `CHK("12.5-casez/a", r == 1)
    casez (4'b10z0) 4'b1010: r = 3; 4'b1000: r = 4; default: r = 5; endcase
    `CHK("12.5-casez/b", r == 3)
    casez (v) 4'b1010: r = 6; default: r = 7; endcase
    `CHK("12.5-casez/c", r == 7)
  end
endmodule
//@rule 12.5-casez-x-not-wild
module r_12_5_casez_x_not_wild;
  logic [3:0] v = 4'b1x10; int r = 0;
  initial begin casez (v) 4'b1x10: r = 1; 4'b1010: r = 2; default: r = 3; endcase `CHK("12.5-casez-x-not-wild", r == 1) end
endmodule
//@rule 12.5-casex
module r_12_5_casex;
  logic [3:0] v = 4'b1x10; int r = 0;
  initial begin
    casex (v) 4'b1010: r = 1; default: r = 2; endcase
    `CHK("12.5-casex/a", r == 1)
    casex (4'b1010) 4'b1x?0: r = 3; default: r = 4; endcase
    `CHK("12.5-casex/b", r == 3)
    casex (4'b1010) 4'b0xxx: r = 5; default: r = 6; endcase
    `CHK("12.5-casex/c", r == 6)
  end
endmodule
//@rule 12.5.1-case-do-not-care
module r_12_5_1_case_do_not_care;
  logic [3:0] a = 4'b1010; int r;
  initial begin
    casez (a) 4'b1???: r = 1; 4'b0???: r = 2; endcase
    `CHK("12.5.1-case-do-not-care", r == 1)
  end
endmodule
//@rule 12.5.2-constant-case
module r_12_5_2_constant_case;
  int r = 0; parameter P = 3;
  initial begin
    case (1'b1) (P == 2): r = 1; (P == 3): r = 2; default: r = 3; endcase
    `CHK("12.5.2-constant-case", r == 2)
  end
endmodule
//@rule 12.5.2-case-true-idiom-priority
module r_12_5_2_case_true_idiom_priority;
  logic [3:0] v = 4'b0110; int r;
  initial begin case (1'b1) v[3]: r = 3; v[2]: r = 2; v[1]: r = 1; default: r = 0; endcase `CHK("12.5.2-case-true-idiom-priority", r == 2) end
endmodule
//@rule 12.5.3-unique-case
module r_12_5_3_unique_case;
  int a = 2, r = 0;
  initial begin unique case (a) 1: r = 1; 2: r = 2; 3: r = 3; endcase `CHK("12.5.3-unique-case", r == 2) end
endmodule
//@rule 12.5.3-priority-case
module r_12_5_3_priority_case;
  int a = 2, r = 0;
  initial begin priority case (a) 2: r = 1; 2: r = 2; endcase `CHK("12.5.3-priority-case", r == 1) end
endmodule
//@rule 12.5.3-unique0-case
module r_12_5_3_unique0_case;
  int a = 9, r = 0;
  initial begin unique0 case (a) 1: r = 1; 2: r = 2; endcase `CHK("12.5.3-unique0-case", r == 0) end
endmodule
//@rule 12.5.3-unique-case-overlap-first
module r_12_5_3_unique_case_overlap_first;
  logic [1:0] a = 2'b11; int r = 0;
  initial begin unique casez (a) 2'b1?: r = 1; 2'b?1: r = 2; endcase `CHK("12.5.3-unique-case-overlap-first", r == 1) end
endmodule
//@rule 12.5.3.1-unique-case-violation
module r_12_5_3_1_unique_case_violation;
  int a = 5;
  initial begin
    unique case (a) 1: ; 2: ; endcase
    $display("PASS 12.5.3.1-unique-case-violation");
  end
endmodule
//@rule 12.5.3.2-case-violation-priority-no-match
module r_12_5_3_2_case_violation_priority_no_match;
  int a = 5;
  initial begin
    priority case (a) 1: ; 2: ; endcase
    $display("PASS 12.5.3.2-case-violation-priority-no-match");
  end
endmodule
//@rule 12.5.3.2-unique-case-with-xz
module r_12_5_3_2_unique_case_with_xz;
  logic [1:0] a = 2'bx1; int r = 0;
  initial begin unique case (a) 2'b00: r = 1; 2'b11: r = 2; default: r = 3; endcase `CHK("12.5.3.2-unique-case-with-xz", r == 3) end
endmodule
//@rule 12.5.4-case-inside
module r_12_5_4_case_inside;
  int a = 5, r; logic [3:0] b = 4'b1010;
  initial begin
    case (a) inside [1:3]: r = 1; [4:6]: r = 2; default: r = 3; endcase
    `CHK("12.5.4-case-inside/a", r == 2)
    case (b) inside 4'b1?10: r = 10; default: r = 11; endcase
    `CHK("12.5.4-case-inside/b", r == 10)
    case (a) inside 1, 5, 7: r = 20; default: r = 21; endcase
    `CHK("12.5.4-case-inside/c", r == 20)
  end
endmodule
//@rule 12.5.4-case-inside-unique
module r_12_5_4_case_inside_unique;
  int a = 5, r;
  initial begin unique case (a) inside [1:3]: r = 1; [4:6]: r = 2; endcase `CHK("12.5.4-case-inside-unique", r == 2) end
endmodule
//@rule 12.5.4-case-inside-x
module r_12_5_4_case_inside_x;
  logic [3:0] a = 4'b1x10; int r;
  initial begin case (a) inside 4'b1010: r = 1; 4'b1?10: r = 2; default: r = 3; endcase `CHK("12.5.4-case-inside-x", r == 2) end
endmodule
//@rule 12.5.4-case-inside-array-and-queue
module r_12_5_4_case_inside_array_and_queue;
  int q [$] = '{1, 3, 5}; int a = 3, r;
  initial begin case (a) inside q: r = 1; default: r = 2; endcase `CHK("12.5.4-case-inside-array-and-queue", r == 1) end
endmodule
//@rule 12.6.1-pattern-case
module r_12_6_1_pattern_case;
  typedef union tagged { int I; bit [3:0] B; void N; } u_t; u_t u; int r;
  initial begin
    u = tagged I 7;
    case (u) matches tagged I .v &&& v > 5: r = v; tagged B .b: r = -1; tagged N: r = -2; default: r = -3; endcase
    `CHK("12.6.1-pattern-case", r == 7)
  end
endmodule
//@rule 12.6.1-pattern-case-constant-pattern
module r_12_6_1_pattern_case_constant_pattern;
  int x = 3, r;
  initial begin
    case (x) matches 1: r = 1; 3: r = 3; .*: r = 9; endcase
    `CHK("12.6.1-pattern-case-constant-pattern", r == 3)
  end
endmodule
//@rule 12.6.1-pattern-case-struct-pattern
module r_12_6_1_pattern_case_struct_pattern;
  typedef struct { int a; int b; } s_t; s_t s; int r;
  initial begin
    s = '{1, 2};
    case (s) matches '{1, .y}: r = y; '{.*, .*}: r = 0; endcase
    `CHK("12.6.1-pattern-case-struct-pattern", r == 2)
  end
endmodule
//@rule 12.6.2-pattern-if
module r_12_6_2_pattern_if;
  typedef union tagged { int I; void N; } u_t; u_t u; int r;
  initial begin
    u = tagged I 4;
    if (u matches tagged I .v) r = v + 1; else r = 0;
    `CHK("12.6.2-pattern-if", r == 5)
  end
endmodule
//@rule 12.6.2-pattern-if-and-and-and
module r_12_6_2_pattern_if_and_and_and;
  typedef union tagged { int I; void N; } u_t; u_t u; int r = 0;
  initial begin
    u = tagged I 4;
    if (u matches tagged I .v &&& v > 10) r = 1; else if (u matches tagged I .w &&& w == 4) r = 2;
    `CHK("12.6.2-pattern-if-and-and-and", r == 2)
  end
endmodule
//@rule 12.6.3-pattern-cond-op
module r_12_6_3_pattern_cond_op;
  typedef union tagged { int I; void N; } u_t; u_t u; int r;
  initial begin u = tagged I 4; r = u matches tagged I .v ? v * 2 : -1; `CHK("12.6.3-pattern-cond-op", r == 8) end
endmodule
//@rule 12.7.1-for
module r_12_7_1_for;
  int s = 0, i;
  initial begin
    for (i = 0; i < 5; i = i + 1) s += i;
    `CHK("12.7.1-for/a", s == 10 && i == 5)
    s = 0; for (int j = 0, k = 10; j < k; j++, k--) s++;
    `CHK("12.7.1-for/b", s == 5)
    s = 0; for (;;) begin s++; if (s == 3) break; end
    `CHK("12.7.1-for/c", s == 3)
  end
endmodule
//@rule 12.7.1-for-decl-scope
module r_12_7_1_for_decl_scope;
  int i = 100, s = 0;
  initial begin for (int i = 0; i < 3; i++) s += i; `CHK("12.7.1-for-decl-scope", s == 3 && i == 100) end
endmodule
//@rule 12.7.1-for-multiple-init-types
module r_12_7_1_for_multiple_init_types;
  int s = 0;
  initial begin for (int i = 0, j = 5; i < j; i++) s += 1; for (int a = 0; a < 2; a++) for (int b = 0; b < 2; b++) s += 10; `CHK("12.7.1-for-multiple-init-types", s == 45) end
endmodule
//@rule 12.7.1-for-var-modified-in-body
module r_12_7_1_for_var_modified_in_body;
  int n = 0;
  initial begin for (int i = 0; i < 10; i++) begin n++; i += 2; end `CHK("12.7.1-for-var-modified-in-body", n == 4) end
endmodule
//@rule 12.7.1-for-closure-per-iteration
module r_12_7_1_for_closure_per_iteration;
  int r [3];
  initial begin
    for (int i = 0; i < 3; i++) fork automatic int k = i; begin #1 r[k] = k * 10; end join_none
    #2 `CHK("12.7.1-for-closure-per-iteration", r[0] == 0 && r[1] == 10 && r[2] == 20)
  end
endmodule
//@rule 12.7.2-repeat
module r_12_7_2_repeat;
  int n = 0, c = 3; logic [3:0] x = 4'bx; int m = 0; int neg = -2;
  initial begin
    repeat (4) n++; repeat (c) n += 10; repeat (x) m++; repeat (neg) m += 100; repeat (0) m += 1000;
    `CHK("12.7.2-repeat", n == 34 && m == 0)
  end
endmodule
//@rule 12.7.2-repeat-expr-eval-once
module r_12_7_2_repeat_expr_eval_once;
  int n = 0, c = 0;
  function automatic int f(); c++; return 3; endfunction
  initial begin repeat (f()) n++; `CHK("12.7.2-repeat-expr-eval-once", n == 3 && c == 1) end
endmodule
//@rule 12.7.3-foreach
module r_12_7_3_foreach;
  int a [4] = '{1, 2, 3, 4}; int m [2][3]; int s = 0, cnt = 0; int d [] = '{5, 6}; int q [$] = '{7, 8, 9};
  initial begin
    foreach (a[i]) s += a[i];
    foreach (m[i, j]) begin m[i][j] = i * 10 + j; cnt++; end
    foreach (d[i]) s += d[i];
    foreach (q[i]) s += q[i];
    `CHK("12.7.3-foreach", s == 10 + 11 + 24 && cnt == 6 && m[1][2] == 12)
  end
endmodule
//@rule 12.7.3-foreach-order-ascending-descending
module r_12_7_3_foreach_order;
  int a [3:0]; int b [0:3]; string oa, ob;
  initial begin
    foreach (a[i]) oa = {oa, $sformatf("%0d", i)};
    foreach (b[i]) ob = {ob, $sformatf("%0d", i)};
    `CHK("12.7.3-foreach-order-ascending-descending", oa == "3210" && ob == "0123")
  end
endmodule
//@rule 12.7.3-foreach-skip-dim
module r_12_7_3_foreach_skip_dim;
  int m [2][3]; int cnt = 0, sj = 0;
  initial begin
    foreach (m[, j]) begin cnt++; sj += j; end
    `CHK("12.7.3-foreach-skip-dim", cnt == 6 && sj == 2 * (0 + 1 + 2))
  end
endmodule
//@rule 12.7.3-foreach-packed
module r_12_7_3_foreach_packed;
  logic [3:0][7:0] p; int n = 0; int m [2] = '{0, 0}; int cnt = 0;
  initial begin foreach (p[i]) n += i; foreach (p[i, j]) cnt++; `CHK("12.7.3-foreach-packed", n == 6 && cnt == 32) end
endmodule
//@rule 12.7.3-foreach-assoc
module r_12_7_3_foreach_assoc;
  int a [string]; int n = 0; string ks;
  initial begin a["b"] = 1; a["a"] = 2; foreach (a[k]) begin n += a[k]; ks = {ks, k}; end `CHK("12.7.3-foreach-assoc", n == 3 && ks == "ab") end
endmodule
//@rule 12.7.3-foreach-index-readonly-scope
module r_12_7_3_foreach_index_scope;
  int a [3] = '{1, 2, 3}; int i = 99; int s = 0;
  initial begin foreach (a[i]) s += i; `CHK("12.7.3-foreach-index-readonly-scope", s == 3 && i == 99) end
endmodule
//@rule 12.7.3-foreach-modify-elements
module r_12_7_3_foreach_modify_elements;
  int a [3] = '{1, 2, 3};
  initial begin foreach (a[i]) a[i] *= 2; `CHK("12.7.3-foreach-modify-elements", a[0] == 2 && a[2] == 6) end
endmodule
//@rule 12.7.3-foreach-multidim-dynamic
module r_12_7_3_foreach_multidim_dynamic;
  int d [][] ; int cnt = 0;
  initial begin d = new[2]; d[0] = new[1]; d[1] = new[3]; foreach (d[i, j]) cnt++; `CHK("12.7.3-foreach-multidim-dynamic", cnt == 4) end
endmodule
//@rule 12.7.3-foreach-string-chars
module r_12_7_3_foreach_string;
  string s = "abc"; int n = 0;
  initial begin foreach (s[i]) n += s[i]; `CHK("12.7.3-foreach-string-chars", n == "a" + "b" + "c") end
endmodule
//@rule 12.7.4-while
module r_12_7_4_while;
  int n = 0, i = 0; logic [3:0] x = 4'bx;
  initial begin while (i < 5) begin n += i; i++; end while (x) n += 1000; while (0) n += 5000; `CHK("12.7.4-while", n == 10 && i == 5) end
endmodule
//@rule 12.7.5-do-while
module r_12_7_5_do_while;
  int n = 0, i = 10;
  initial begin do begin n++; i++; end while (i < 5); `CHK("12.7.5-do-while/a", n == 1) ; n = 0; i = 0; do n += i++; while (i < 4); `CHK("12.7.5-do-while/b", n == 6) end
endmodule
//@rule 12.7.6-forever
module r_12_7_6_forever;
  int n = 0;
  initial begin forever begin #1 n++; if (n == 4) break; end `CHK("12.7.6-forever", n == 4 && $time == 4) end
endmodule
//@rule 12.8-break-continue
module r_12_8_break_continue;
  int s = 0;
  initial begin
    for (int i = 0; i < 10; i++) begin if (i == 2) continue; if (i == 5) break; s += i; end
    `CHK("12.8-break-continue/a", s == 0 + 1 + 3 + 4)
    s = 0; for (int i = 0; i < 3; i++) for (int j = 0; j < 3; j++) begin if (j == 1) break; s += 10 * i + j; end
    `CHK("12.8-break-continue/b", s == 0 + 10 + 20)
    s = 0; foreach (s[i]) ; 
  end
endmodule
//@rule 12.8-break-continue-loops
module r_12_8_break_continue_loops;
  int n = 0, i = 0;
  initial begin
    while (1) begin i++; if (i < 3) continue; n = i; if (i > 5) break; end
    do begin i++; if (i == 9) break; end while (i < 100);
    repeat (10) begin n++; if (n == 12) break; end
    forever begin n++; if (n > 15) break; end
    `CHK("12.8-break-continue-loops", n == 16 && i == 9)
  end
endmodule
//@rule 12.8-return
module r_12_8_return;
  function automatic int f(int x); if (x > 2) return 10; for (int i = 0; i < 5; i++) if (i == x) return i * 2; return -1; endfunction
  task automatic t(output int o); o = 1; return; o = 2; endtask
  int o;
  initial begin t(o); `CHK("12.8-return", f(5) == 10 && f(1) == 2 && f(2) == 4 && o == 1) end
endmodule
//@rule 12.8-return-void
module r_12_8_return_void;
  int n = 0;
  function void f(int x); if (x) return; n = 1; endfunction
  initial begin f(1); `CHK("12.8-return-void/a", n == 0) ; f(0); `CHK("12.8-return-void/b", n == 1) end
endmodule
//@neg 12.8-break-outside-loop
module n; initial break; endmodule
//@neg 12.8-continue-outside-loop
module n; initial continue; endmodule
//@neg 12.8-return-value-in-task
module n; task t; return 1; endtask endmodule
//@rule 12.8-break-in-fork
module r_12_8_break_in_fork;
  int n = 0;
  initial begin for (int i = 0; i < 3; i++) begin n++; if (i == 1) break; end `CHK("12.8-break-in-fork", n == 2) end
endmodule
//@rule 12.8-break-in-disable-block
module r_12_8_break_in_disable_block;
  int n = 0;
  initial begin
    begin : outer
      for (int i = 0; i < 3; i++) begin : body
        for (int j = 0; j < 3; j++) begin : inner
          if (j == 1) disable outer;
          n++;
        end
      end
    end
    `CHK("12.8-break-in-disable-block", n == 1)
  end
endmodule
//@rule 12.3-syntax-null-statement
module r_12_3_syntax_null_statement;
  int a = 0;
  initial begin ; ; a = 1; ; if (a) ; else a = 2; `CHK("12.3-syntax-null-statement", a == 1) end
endmodule
//@rule 12.3-syntax-block-decls
module r_12_3_syntax_block_decls;
  int r, rs;
  // A block variable with an initializer is static unless declared automatic (6.8, 6.21): a static
  // one is initialized once, before time 0, so `c` sees the initial value of `b` (0), not the
  // `b = a + 1` assignment executed later; an automatic one is initialized on entering its block.
  initial begin
    automatic int a = 1; automatic int b;
    int sa = 1; int sb;
    b = a + 1; sb = sa + 1;
    begin automatic int c = b + 1; r = c; end
    begin int sc = sb + 1; rs = sc; end
    `CHK("12.3-syntax-block-decls", r == 3 && rs == 1)
  end
endmodule
//@rule 12.3-syntax-statement-in-begin-end-labels
module r_12_3_syntax_labels;
  int a = 0;
  initial begin : main
    a = 1;
    begin : sub a = a + 1; end : sub
    `CHK("12.3-syntax-statement-in-begin-end-labels", a == 2)
  end : main
endmodule
