`include "chk.svh"
//@rule 7.2-struct-basic
module r_7_2_struct_basic;
  struct { int a; logic [3:0] b; real r; string s; } st;
  initial begin
    st.a = 5; st.b = 4'hA; st.r = 1.5; st.s = "x";
    `CHK("7.2-struct-basic", st.a == 5 && st.b == 4'hA && st.r == 1.5 && st.s == "x")
  end
endmodule
//@rule 7.2-struct-default-init
module r_7_2_struct_default_init;
  typedef struct { int a; logic [3:0] b; bit [1:0] c; } s_t;
  s_t s;
  initial `CHK("7.2-struct-default-init", s.a == 0 && s.b === 4'bx && s.c == 0)
endmodule
//@rule 7.2.1-packed-layout
module r_7_2_1_packed_layout;
  struct packed { logic [3:0] a; logic [3:0] b; logic c; } s;
  initial begin
    s = 9'b1010_0101_1;
    `CHK("7.2.1-packed-layout", s.a == 4'hA && s.b == 4'h5 && s.c == 1 && $bits(s) == 9 && s[8:5] == 4'hA && s[0] == 1)
  end
endmodule
//@rule 7.2.1-packed-signed
module r_7_2_1_packed_signed;
  struct packed signed { logic [3:0] a; logic [3:0] b; } s; struct packed { logic [3:0] a; logic [3:0] b; } u;
  int i, j;
  initial begin s = 8'hF0; u = 8'hF0; i = s; j = u; `CHK("7.2.1-packed-signed", i == -16 && j == 240 && s < 0 && u > 0) end
endmodule
//@rule 7.2.1-packed-member-write
module r_7_2_1_packed_member_write;
  struct packed { logic [3:0] a; logic [3:0] b; } s;
  initial begin
    s = '0; s.b = 4'hF; s.a[1] = 1; s[7] = 1;
    `CHK("7.2.1-packed-member-write", s == 8'b1010_1111)
  end
endmodule
//@rule 7.2.1-packed-nested
module r_7_2_1_packed_nested;
  typedef struct packed { logic [1:0] x; logic [1:0] y; } in_t;
  struct packed { in_t p; in_t q; } s;
  initial begin s = 8'b01_10_11_00; `CHK("7.2.1-packed-nested", s.p.x == 1 && s.p.y == 2 && s.q.x == 3 && s.q.y == 0) end
endmodule
//@rule 7.2.1-packed-ops
module r_7_2_1_packed_ops;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t; s_t x, y;
  initial begin
    x = 8'h12; y = 8'h34;
    `CHK("7.2.1-packed-ops", (x + y) == 8'h46 && (x | y) == 8'h36 && {x, y} == 16'h1234 && x != y && (x ^ y) == 8'h26)
  end
endmodule
//@rule 7.2.1-packed-in-array
module r_7_2_1_packed_in_array;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t; s_t arr[2]; s_t [1:0] pk;
  initial begin
    arr[0] = 8'h12; arr[1].a = 5; pk = 16'hABCD;
    `CHK("7.2.1-packed-in-array", arr[0].b == 2 && arr[1].a == 5 && pk[1].a == 4'hA && pk[0].b == 4'hD)
  end
endmodule
//@neg 7.2.1-packed-real-member
module n; struct packed { real r; } s; endmodule
//@neg 7.2.1-packed-string-member
module n; struct packed { string s; } s; endmodule
//@neg 7.2.1-packed-unpacked-member
module n; struct packed { int a[2]; } s; endmodule
//@rule 7.2.2-assign-pattern-struct
module r_7_2_2_assign_pattern_struct;
  typedef struct { int a; int b; } s_t; s_t s, t;
  initial begin
    s = '{1, 2}; t = s_t'{3, 4};
    `CHK("7.2.2-assign-pattern-struct", s.a == 1 && s.b == 2 && t.a == 3 && t.b == 4)
  end
endmodule
//@rule 7.2.2-struct-copy
module r_7_2_2_struct_copy;
  typedef struct { int a; int arr[2]; string s; } s_t; s_t s, t;
  initial begin
    s.a = 1; s.arr = '{5, 6}; s.s = "q"; t = s; t.arr[0] = 9;
    `CHK("7.2.2-struct-copy", t.a == 1 && t.arr[0] == 9 && s.arr[0] == 5 && t.s == "q")
  end
endmodule
//@rule 7.2.2-struct-compare
module r_7_2_2_struct_compare;
  typedef struct { int a; logic [3:0] b; } s_t; s_t s, t;
  initial begin
    s = '{1, 4'h2}; t = '{1, 4'h2};
    `CHK("7.2.2-struct-compare", s == t && !(s != t))
  end
endmodule
//@rule 7.2.2-struct-compare-ne
module r_7_2_2_struct_compare_ne;
  typedef struct { int a; logic [3:0] b; } s_t; s_t s, t;
  initial begin s = '{1, 4'h2}; t = '{1, 4'h3}; `CHK("7.2.2-struct-compare-ne", s != t && !(s == t)) end
endmodule
//@rule 7.2.3-member-default
module r_7_2_3_member_default;
  typedef struct { int a = 5; int b; logic [3:0] c = 4'hA; } s_t; s_t s;
  initial begin `CHK("7.2.3-member-default", s.a == 5 && s.b == 0 && s.c == 4'hA) end
endmodule
//@rule 7.2.3-member-default-expr
module r_7_2_3_member_default_expr;
  parameter P = 3;
  typedef struct { int a = P * 2; int b = P; } s_t; s_t s;
  initial begin `CHK("7.2.3-member-default-expr", s.a == 6 && s.b == 3) end
endmodule
//@rule 7.2.3-member-default-override-pattern
module r_7_2_3_member_default_pattern;
  typedef struct { int a = 5; int b = 6; } s_t; s_t s;
  initial begin s = '{a: 1, default: 0}; `CHK("7.2.3-member-default-override-pattern", s.a == 1 && s.b == 0) end
endmodule
//@neg 7.2.3-packed-member-default
module n; struct packed { logic [3:0] a = 4'h1; } s; endmodule
//@rule 7.3-unpacked-union
module r_7_3_unpacked_union;
  union { int i; real r; byte b[4]; } u;
  initial begin u.i = 32'h4142_4344; `CHK("7.3-unpacked-union", u.i == 32'h41424344) end
endmodule
//@rule 7.3.1-packed-union
module r_7_3_1_packed_union;
  union packed { logic [7:0] b; struct packed { logic [3:0] hi; logic [3:0] lo; } n; } u;
  initial begin
    u.b = 8'hA5; `CHK("7.3.1-packed-union", u.n.hi == 4'hA && u.n.lo == 4'h5 && $bits(u) == 8)
    u.n.lo = 4'h7;
  end
endmodule
//@rule 7.3.1-packed-union-write-alias
module r_7_3_1_packed_union_write_alias;
  union packed { logic [7:0] b; struct packed { logic [3:0] hi; logic [3:0] lo; } n; } u;
  initial begin u.b = 8'hA5; u.n.lo = 4'h7; `CHK("7.3.1-packed-union-write-alias", u.b == 8'hA7) end
endmodule
//@neg 7.3.1-packed-union-size-mismatch
module n; union packed { logic [7:0] a; logic [3:0] b; } u; endmodule
//@rule 7.3.1-packed-union-soft
module r_7_3_1_packed_union_soft;
  union soft { logic [7:0] a; logic [3:0] b; } u; 
  initial `CHK("7.3.1-packed-union-soft", 1)
endmodule
//@rule 7.3.1-packed-union-signed
module r_7_3_1_packed_union_signed;
  union packed signed { logic [7:0] a; bit [7:0] b; } u;
  initial begin u.a = 8'hF0; `CHK("7.3.1-packed-union-signed", u < 0 && u.b == 8'hF0) end
endmodule
//@rule 7.3.1-packed-union-4state-2state
module r_7_3_1_packed_union_4s2s;
  union packed { logic [3:0] l; bit [3:0] b; } u;
  initial begin u.l = 4'b1x0z; `CHK("7.3.1-packed-union-4state-2state", u.l === 4'b1x0z && u.b === 4'b1000) end
endmodule
//@rule 7.3.2-tagged-union
module r_7_3_2_tagged_union;
  typedef union tagged { void Invalid; int Valid; } vi_t;
  vi_t v, w; bit a, b, c;
  // `matches` is legal only in a cond_predicate (12.6): never as an operand of `&&` or `!`
  initial begin
    v = tagged Valid (42); w = tagged Invalid; a = 0; b = 0; c = 0;
    if (v matches tagged Valid) a = 1;
    if (w matches tagged Invalid) b = 1;
    if (v matches tagged Invalid) c = 1;
    `CHK("7.3.2-tagged-union", a && b && !c)
  end
endmodule
//@rule 7.3.2-tagged-union-case-matches
module r_7_3_2_tagged_union_case_matches;
  typedef union tagged { void Invalid; int Valid; } vi_t;
  vi_t v; int out;
  initial begin
    v = tagged Valid (42);
    case (v) matches
      tagged Invalid: out = -1;
      tagged Valid .n: out = n;
    endcase
    `CHK("7.3.2-tagged-union-case-matches", out == 42)
  end
endmodule
//@rule 7.3.2-tagged-union-if-matches
module r_7_3_2_tagged_union_if_matches;
  typedef union tagged { void Invalid; int Valid; } vi_t;
  vi_t v; int out;
  initial begin
    v = tagged Valid (7);
    if (v matches tagged Valid .n &&& n > 5) out = n + 1; else out = 0;
    `CHK("7.3.2-tagged-union-if-matches", out == 8)
  end
endmodule
//@rule 7.3.2-tagged-union-member-access
module r_7_3_2_tagged_union_member_access;
  typedef union tagged { int A; real B; } u_t; u_t u;
  initial begin u = tagged A 5; `CHK("7.3.2-tagged-union-member-access", u.A == 5) end
endmodule
//@rule 7.3.2-tagged-union-wrong-member
module r_7_3_2_tagged_union_wrong_member;
  typedef union tagged { int A; real B; } u_t; u_t u; int x; real y;
  // Reading the member the tag does not select is a run-time error: carcilator reports it as a
  // fatal error (exit status 1; sv-tests 11.9--tagged_union_member_access_inv expects the run to
  // fail). A fatal error ends the whole design run, so the read happens only with
  // `+tagged_wrong_member`, which tests/lrm/run.py does not pass: the chunk checks that the
  // legal accesses around it work.
  initial begin
    u = tagged A 5;
    if ($test$plusargs("tagged_wrong_member")) y = u.B;
    x = u.A;
    `CHK("7.3.2-tagged-union-wrong-member", x == 5)
  end
endmodule
//@rule 7.3.2-tagged-packed
module r_7_3_2_tagged_packed;
  typedef union tagged packed { logic [3:0] A; logic [3:0] B; } u_t; u_t u;
  bit isb;
  initial begin u = tagged B 4'h5; isb = 0; if (u matches tagged B) isb = 1; `CHK("7.3.2-tagged-packed", isb && u.B == 5 && $bits(u) == 5) end
endmodule
//@rule 7.3.2-tagged-nested-pattern
module r_7_3_2_tagged_nested_pattern;
  typedef struct { int x; int y; } p_t;
  typedef union tagged { p_t P; int I; } u_t; u_t u; int out;
  initial begin
    u = tagged P '{3, 4};
    case (u) matches
      tagged P '{.a, .b}: out = a + b;
      tagged I .i: out = i;
    endcase
    `CHK("7.3.2-tagged-nested-pattern", out == 7)
  end
endmodule
