`include "chk.svh"
//@rule 6.19-enum-default
module r_6_19_enum_default;
  enum {A, B, C} e;
  typedef enum {X0, X1 = 5, X2, X3 = 10, X4} t_t;
  t_t t;
  initial begin
    e = C; t = X2;
    `CHK("6.19-enum-default", A == 0 && B == 1 && C == 2 && e == 2 && X1 == 5 && X2 == 6 && X3 == 10 && X4 == 11 && t == 6 && $bits(e) == 32)
  end
endmodule
//@rule 6.19-enum-base
module r_6_19_enum_base;
  typedef enum bit [1:0] {P, Q, R} e2_t;
  typedef enum logic [3:0] {L0 = 4'h0, LX = 4'bx, LZ = 4'bz} e4_t;
  typedef enum byte {B0 = -1, B1} eb_t;
  e2_t a; e4_t b; eb_t c;
  initial begin
    a = R; b = LX; c = B0;
    `CHK("6.19-enum-base", $bits(a) == 2 && $bits(b) == 4 && b === 4'bx && c == -1 && B1 == 0 && a == 2'd2)
  end
endmodule
//@neg 6.19-enum-dup-value
module n; enum {A = 1, B = 1} e; endmodule
//@neg 6.19-enum-dup-auto
module n; enum {A = 1, B = 0, C} e; endmodule
//@neg 6.19-enum-value-too-wide
module n; enum bit [1:0] {A = 4} e; endmodule
//@neg 6.19-enum-x-no-4state
module n; enum bit [1:0] {A = 2'bx} e; endmodule
//@neg 6.19-enum-auto-after-x
module n; enum logic [1:0] {A = 2'bx, B} e; endmodule
//@neg 6.19-enum-unsized-literal-width
module n; enum bit [1:0] {A = 3'd1} e; endmodule
//@rule 6.19.2-enum-ranges
module r_6_19_2_enum_ranges;
  typedef enum {R[3], S[2:3], T[4:2], U[1] = 20} r_t;
  initial begin
    `CHK("6.19.2-enum-ranges", R0 == 0 && R1 == 1 && R2 == 2 && S2 == 3 && S3 == 4 && T4 == 5 && T3 == 6 && T2 == 7 && U0 == 20)
  end
endmodule
//@rule 6.19.2-enum-ranges-val
module r_6_19_2_enum_ranges_val;
  typedef enum {A[3] = 5, B} r_t;
  initial `CHK("6.19.2-enum-ranges-val", A0 == 5 && A1 == 6 && A2 == 7 && B == 8)
endmodule
//@rule 6.19.3-enum-assign
module r_6_19_3_enum_assign;
  typedef enum {A, B, C} e_t;
  e_t e; int i;
  initial begin
    e = B; i = e; e = e_t'(2); i = i + e;
    `CHK("6.19.3-enum-assign", i == 3 && e == C)
  end
endmodule
//@neg 6.19.3-enum-int-assign
module n; typedef enum {A, B} e_t; e_t e; initial e = 1; endmodule
//@neg 6.19.3-enum-diff-type-assign
module n; typedef enum {A, B} e1_t; typedef enum {C, D} e2_t; e1_t e; e2_t f; initial e = f; endmodule
//@rule 6.19.3-enum-cast-out-of-range
module r_6_19_3_enum_cast_oor;
  typedef enum bit [1:0] {A, B} e_t;
  e_t e; int ok;
  initial begin e = e_t'(3); `CHK("6.19.3-enum-cast-out-of-range", e == 3 && e.name() == "") end
endmodule
//@rule 6.19.4-enum-numeric
module r_6_19_4_enum_numeric;
  typedef enum {A, B, C} e_t;
  e_t e; int i; e_t f;
  initial begin
    e = C; i = e + 1; f = e_t'(e - 1);
    `CHK("6.19.4-enum-numeric", i == 3 && f == B && (e > B))
  end
endmodule
//@rule 6.19.4-enum-numeric-signed
module r_6_19_4_enum_numeric_signed;
  typedef enum {A = -1, B} e_t; typedef enum bit [3:0] {U = 4'hF} u_t;
  e_t e; u_t u;
  initial begin e = A; u = U; `CHK("6.19.4-enum-numeric-signed", e < 0 && u > 0 && $signed(e) == -1) end
endmodule
//@rule 6.19.4-enum-in-case-concat
module r_6_19_4_enum_in_case_concat;
  typedef enum bit [1:0] {A, B, C} e_t; e_t e; logic [3:0] v;
  initial begin
    e = B; v = {e, e_t'(C)};
    case (e) A: v = 0; B: v = v + 1; default: v = 0; endcase
    `CHK("6.19.4-enum-in-case-concat", v == 4'b0110 + 1 && {e, 2'b01} == 4'b0101)
  end
endmodule
//@rule 6.19.5.1-first
module r_6_19_5_1_first_last;
  typedef enum {A = 3, B = 5, C = 9} e_t; e_t e;
  initial begin
    e = B; `CHK("6.19.5.1-first", e.first == A && e.first() == A)
  end
endmodule
//@rule 6.19.5.2-last
module r_6_19_5_2_last;
  typedef enum {A = 3, B = 5, C = 9} e_t; e_t e;
  initial begin e = B; `CHK("6.19.5.2-last", e.last() == C && e.last == C) end
endmodule
//@rule 6.19.5.3-next
module r_6_19_5_2_next;
  typedef enum {A = 3, B = 5, C = 9} e_t; e_t e, f, g, h;
  initial begin
    e = A; f = e.next(); g = e.next(2); h = e.next(5);
    `CHK("6.19.5.3-next", f == B && g == C && h == C)
  end
endmodule
//@rule 6.19.5.3-next-wrap
module r_6_19_5_2_next_wrap;
  typedef enum {A = 3, B = 5, C = 9} e_t; e_t e, f, g;
  initial begin
    e = C; f = e.next(); g = e.next(4);
    `CHK("6.19.5.3-next-wrap", f == A && g == A)
  end
endmodule
//@rule 6.19.5.3-next-zero
module r_6_19_5_2_next_zero;
  typedef enum {A, B, C} e_t; e_t e, f;
  initial begin e = B; f = e.next(0); `CHK("6.19.5.3-next-zero", f == B) end
endmodule
//@rule 6.19.5.3-next-invalid
module r_6_19_5_2_next_invalid;
  typedef enum {A = 1, B = 3} e_t; e_t e, f;
  initial begin e = e_t'(2); f = e.next(); `CHK("6.19.5.3-next-invalid", f == e_t'(0) && f.name() == "") end
endmodule
//@rule 6.19.5.4-prev
module r_6_19_5_3_prev;
  typedef enum {A = 3, B = 5, C = 9} e_t; e_t e, f, g, h;
  initial begin
    e = C; f = e.prev(); g = e.prev(2); h = A; h = h.prev();
    `CHK("6.19.5.4-prev", f == B && g == A && h == C)
  end
endmodule
//@rule 6.19.5.4-prev-wrap-n
module r_6_19_5_3_prev_wrap_n;
  typedef enum {A, B, C} e_t; e_t e, f;
  initial begin e = A; f = e.prev(4); `CHK("6.19.5.4-prev-wrap-n", f == C) end
endmodule
//@rule 6.19.5.5-num
module r_6_19_5_4_num;
  typedef enum {A, B, C, D} e_t; e_t e;
  initial `CHK("6.19.5.5-num", e.num() == 4 && e.num == 4)
endmodule
//@rule 6.19.5.6-name
module r_6_19_5_5_name;
  typedef enum {RED, GREEN, BLUE} e_t; e_t e; string s;
  initial begin
    e = GREEN; s = e.name(); 
    `CHK("6.19.5.6-name", s == "GREEN" && e.name == "GREEN" && RED.name() == "RED")
  end
endmodule
//@rule 6.19.5.6-name-invalid
module r_6_19_5_5_name_invalid;
  typedef enum bit [2:0] {RED, GREEN} e_t; e_t e;
  initial begin e = e_t'(5); `CHK("6.19.5.6-name-invalid", e.name() == "") end
endmodule
//@rule 6.19.5-method-static-enum
module r_6_19_5_method_static;
  typedef enum {A, B, C} e_t;
  initial `CHK("6.19.5-method-static-enum", e_t::A == 0 && e_t::C.name() == "C")
endmodule
//@rule 6.19-enum-scope-pkg-like
module r_6_19_enum_scope_like;
  typedef enum {A, B} e1_t;
  initial begin
    e1_t x; x = B;
    `CHK("6.19-enum-scope-pkg-like", e1_t::B == x && x.next() == A)
  end
endmodule
//@rule 6.19-enum-as-array-index
module r_6_19_enum_array_index;
  typedef enum {A, B, C} e_t; int m[e_t]; int a[3];
  initial begin m[A] = 1; m[C] = 3; a[B] = 7; `CHK("6.19-enum-as-array-index", m[A] == 1 && m[C] == 3 && a[B] == 7 && m.size() == 2) end
endmodule
//@rule 6.19-enum-compare-ops
module r_6_19_enum_compare_ops;
  typedef enum {A, B, C} e_t; e_t a, b;
  initial begin a = A; b = C; `CHK("6.19-enum-compare-ops", a < b && a != b && a == A && (a inside {A, B}) && !(b inside {A, B})) end
endmodule
//@rule 6.19-enum-init-decl
module r_6_19_enum_init_decl;
  typedef enum {A, B, C} e_t;
  e_t e = C;
  e_t d;
  initial `CHK("6.19-enum-init-decl", e == C && d == A)
endmodule
//@rule 6.19-enum-wildcard-eq
module r_6_19_enum_wildcard_eq;
  typedef enum logic [1:0] {A, B, C} e_t; e_t e;
  initial begin e = B; `CHK("6.19-enum-wildcard-eq", e ==? 2'b0? && e !=? 2'b1?) end
endmodule
