`include "chk.svh"
//@rule 6.22.1-type-match-ops
module r_6_22_1_type_match_ops;
  typedef bit [7:0] byte_t;
  byte_t a; bit [7:0] b; logic [7:0] c; int i; typedef int myint;
  myint m;
  initial `CHK("6.22.1-type-match-ops", type(a) == type(b) && type(i) == type(m) && type(a) != type(c) && type(int) == type(i) && type(a) != type(i))
endmodule
//@rule 6.22.1-type-match-sign
module r_6_22_1_type_match_sign;
  int a; int signed b; int unsigned c; integer d; logic [3:0] e; logic [0:3] f; logic signed [3:0] g;
  initial `CHK("6.22.1-type-match-sign", type(a) == type(b) && type(a) != type(c) && type(a) != type(d) && type(e) != type(f) && type(e) != type(g))
endmodule
//@rule 6.22.2-equivalent-assign
module r_6_22_2_equivalent_assign;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s1_t;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s2_t;
  s1_t x; logic [7:0] v;
  initial begin v = 8'hAB; x = v; `CHK("6.22.2-equivalent-assign", x.a == 4'hA && x.b == 4'hB) end
endmodule
//@rule 6.22.2-unpacked-array-equivalent
module r_6_22_2_unpacked_array_equivalent;
  int a[4]; int b[0:3]; int c[1:4]; int d[3:0];
  initial begin
    foreach (a[i]) a[i] = i; b = a; c = a; d = a;
    `CHK("6.22.2-unpacked-array-equivalent", b[3] == 3 && c[4] == 3 && d[0] == 3 && c[1] == 0 && d[3] == 0)
  end
endmodule
//@rule 6.22.3-assign-compat
module r_6_22_3_assign_compat;
  int i; real r; byte b; logic [3:0] l; string s; bit [15:0] w;
  initial begin
    i = 3.7; r = 5; b = 300; l = 5'b11111; w = "ab";
    `CHK("6.22.3-assign-compat", i == 4 && r == 5.0 && b == 44 && l == 4'hF && w == 16'h6162)
  end
endmodule
//@neg 6.22.3-struct-diff-unpacked
module n; typedef struct { int a; } s1_t; typedef struct { int a; } s2_t; s1_t x; s2_t y; initial x = y; endmodule
//@neg 6.22.3-class-unrelated
module n; class A; endclass class B; endclass A a; B b; initial a = b; endmodule
//@neg 6.22.3-array-size-mismatch
module n; int a[3]; int b[4]; initial a = b; endmodule
//@neg 6.22.3-string-to-real
module n; string s; real r; initial r = s; endmodule
//@rule 6.22.4-cast-compat
module r_6_22_4_cast_compat;
  typedef enum {A, B, C} e_t;
  e_t e; int i; real r; shortint s;
  initial begin
    i = 2; e = e_t'(i); r = real'(i) / 4; s = shortint'(70000);
    `CHK("6.22.4-cast-compat", e == C && r == 0.5 && s == 4464)
  end
endmodule
//@rule 6.22.5-incompat-class-handle-null
module r_6_22_5_class_null;
  class A; endclass
  A a;
  initial `CHK("6.22.5-incompat-class-handle-null", a == null)
endmodule
//@rule 6.22.6-nominal
module r_6_22_6_nominal;
  typedef int T1; typedef T1 T2;
  typedef struct packed { logic [1:0] f; } p1_t;
  T2 a; p1_t p;
  initial `CHK("6.22.6-nominal", type(a) == type(int) && type(p) == type(p1_t) && type(p) != type(logic [1:0]))
endmodule
//@rule 6.23-type-operator
module r_6_23_type_operator;
  logic [5:0] v; real r;
  type(v) w; type(r) r2; type(v + 1'b1) x;
  initial begin
    w = 6'h3F; r2 = 2.5; x = 7'h40;
    `CHK("6.23-type-operator", $bits(w) == 6 && r2 == 2.5 && $bits(x) == 6)
  end
endmodule
//@rule 6.23-type-operator-param
module lrmA_to #(parameter type T = type(logic [2:0])) (output int w); T v; assign w = $bits(v); endmodule
module r_6_23_type_operator_param;
  int w1, w2; logic [9:0] src;
  lrmA_to u1(.w(w1));
  lrmA_to #(type(src)) u2(.w(w2));
  initial begin #1 `CHK("6.23-type-operator-param", w1 == 3 && w2 == 10) end
endmodule
//@rule 6.23-type-operator-in-cast
module r_6_23_type_operator_in_cast;
  logic [3:0] a; logic [7:0] b = 8'hFF;
  initial begin a = type(a)'(b); `CHK("6.23-type-operator-in-cast", a == 4'hF) end
endmodule
//@rule 6.24.1-cast-type
module r_6_24_1_cast_type;
  logic [15:0] a = 16'hFFFF; real r = 3.9; int i; logic [3:0] n;
  initial begin
    i = int'(r); n = 4'(a);
    `CHK("6.24.1-cast-type", i == 4 && n == 4'hF && int'(2.5) == 3 && int'(-2.5) == -3 && real'(3) == 3.0 && shortint'(32'hFFFF_8000) == -32768)
  end
endmodule
//@rule 6.24.1-cast-size
module r_6_24_1_cast_size;
  logic [7:0] a = 8'hAB; logic [11:0] b; logic [3:0] c; logic signed [3:0] sg = 4'sh8;
  initial begin
    b = 12'(a); c = 4'(a);
    `CHK("6.24.1-cast-size", b == 12'h0AB && c == 4'hB && $bits(12'(a)) == 12 && 12'(sg) == 12'hFF8 && $bits(4'(8'hFF)) == 4)
  end
endmodule
//@rule 6.24.1-cast-sign
module r_6_24_1_cast_sign;
  logic [7:0] a = 8'hF0; logic signed [7:0] s = 8'shF0; int ia; int ib;
  initial begin
    ia = signed'(a); ib = unsigned'(s);
    `CHK("6.24.1-cast-sign", ia == -16 && ib == 240 && signed'(4'hF) == -1 && $bits(signed'(a)) == 8 && unsigned'(s) > 0)
  end
endmodule
//@rule 6.24.1-cast-sign-ext
module r_6_24_1_cast_sign_ext;
  logic [7:0] a = 8'hF0; logic [15:0] w;
  initial begin w = signed'(a); `CHK("6.24.1-cast-sign-ext", w == 16'hFFF0) end
endmodule
//@rule 6.24.1-cast-const
module r_6_24_1_cast_const;
  int v = 7;
  initial `CHK("6.24.1-cast-const", const'(v) == 7)
endmodule
//@rule 6.24.1-cast-4to2state
module r_6_24_1_cast_4to2;
  typedef bit [3:0] b4_t;
  logic [3:0] l = 4'b1x0z; bit [3:0] b; 
  initial begin b = bit'(l[3]); `CHK("6.24.1-cast-4to2state", b === 4'b0001 && b4_t'(l) === 4'b1000) end
endmodule
//@rule 6.24.1-cast-struct-packed
module r_6_24_1_cast_struct_packed;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
  s_t s; logic [7:0] v = 8'h5A;
  initial begin s = s_t'(v); `CHK("6.24.1-cast-struct-packed", s.a == 5 && s.b == 4'hA && 8'(s) == 8'h5A) end
endmodule
//@rule 6.24.1-cast-in-expr-ctx
module r_6_24_1_cast_in_expr_ctx;
  logic [7:0] a = 8'hFF, b = 8'h01;
  initial `CHK("6.24.1-cast-in-expr-ctx", (9'(a) + 9'(b)) == 9'h100 && (a + b) == 8'h00 && ((16'(a) << 4) == 16'h0FF0))
endmodule
//@rule 6.24.1-cast-string
module r_6_24_1_cast_string;
  string s; logic [23:0] v = "abc";
  initial begin s = string'(v); `CHK("6.24.1-cast-string", s == "abc" && string'(24'h646566) == "def") end
endmodule
//@rule 6.24.1-cast-real-shortreal
module r_6_24_1_cast_real_shortreal;
  real r = 1.1; shortreal s;
  initial begin s = shortreal'(r); `CHK("6.24.1-cast-real-shortreal", s != r && real'(s) != r && $bits(shortreal'(r)) == 32) end
endmodule
//@rule 6.24.1-cast-real-to-bits
module r_6_24_1_cast_real_to_bits;
  initial `CHK("6.24.1-cast-real-to-bits", $realtobits(1.0) == 64'h3FF0_0000_0000_0000 && $bitstoreal(64'h4000_0000_0000_0000) == 2.0 && $shortrealtobits(1.0) == 32'h3F800000)
endmodule
//@rule 6.24.2-dyn-cast-enum
module r_6_24_2_dyn_cast_enum;
  typedef enum {A, B, C} e_t; e_t e; int ok1, ok2;
  initial begin
    ok1 = $cast(e, 1); ok2 = $cast(e, 7);
    `CHK("6.24.2-dyn-cast-enum", ok1 == 1 && ok2 == 0 && e == B)
  end
endmodule
//@rule 6.24.2-dyn-cast-class
module r_6_24_2_dyn_cast_class;
  class Base; int a; endclass
  class Der extends Base; int b; endclass
  class Other extends Base; endclass
  Base bp; Der dp, d2; Other op; int ok1, ok2, ok3;
  initial begin
    dp = new; dp.b = 5; bp = dp;
    ok1 = $cast(d2, bp); ok2 = $cast(op, bp); ok3 = $cast(bp, dp);
    `CHK("6.24.2-dyn-cast-class", ok1 == 1 && d2.b == 5 && ok2 == 0 && op == null && ok3 == 1)
  end
endmodule
//@rule 6.24.2-dyn-cast-null
module r_6_24_2_dyn_cast_null;
  class Base; endclass class Der extends Base; endclass
  Base bp; Der dp = new; int ok;
  initial begin ok = $cast(dp, bp); `CHK("6.24.2-dyn-cast-null", ok == 1 && dp == null) end
endmodule
//@rule 6.24.2-dyn-cast-task-form
module r_6_24_2_dyn_cast_task;
  typedef enum {A, B, C} e_t; e_t e;
  initial begin $cast(e, 2); `CHK("6.24.2-dyn-cast-task-form", e == C) end
endmodule
//@rule 6.24.2-dyn-cast-enum-from-enum
module r_6_24_2_dyn_cast_enum_enum;
  typedef enum {A, B, C} e1_t; typedef enum {X = 2, Y = 9} e2_t; e1_t a; e2_t b; int ok1, ok2;
  initial begin b = X; ok1 = $cast(a, b); b = Y; ok2 = $cast(a, b); `CHK("6.24.2-dyn-cast-enum-from-enum", ok1 == 1 && a == C && ok2 == 0) end
endmodule
//@rule 6.24.3-bitstream-cast
module r_6_24_3_bitstream_cast;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } p_t;
  typedef struct { byte x; byte y; } u_t; typedef logic [15:0] w_t;
  p_t p; u_t u; logic [7:0] v = 8'h12;
  initial begin
    u = u_t'(16'h3456); 
    `CHK("6.24.3-bitstream-cast", u.x == 8'h34 && u.y == 8'h56 && w_t'(u) == 16'h3456)
  end
endmodule
//@rule 6.24.3-bitstream-cast-array
module r_6_24_3_bitstream_cast_array;
  typedef byte b4_t[4]; b4_t a; int i = 32'h0102_0304;
  initial begin a = b4_t'(i); `CHK("6.24.3-bitstream-cast-array", a[0] == 1 && a[1] == 2 && a[2] == 3 && a[3] == 4 && int'(a) == i) end
endmodule
//@rule 6.24.3-bitstream-cast-dynarray
module r_6_24_3_bitstream_cast_dynarray;
  typedef byte bq_t[];
  bq_t d; int i = 32'h0A0B0C0D;
  initial begin d = bq_t'(i); `CHK("6.24.3-bitstream-cast-dynarray", d.size() == 4 && d[0] == 8'h0A && d[3] == 8'h0D) end
endmodule
//@rule 6.25-param-type-class
module r_6_25_param_type_class;
  class Box #(type T = int); T v; function T get(); return v; endfunction endclass
  Box #(byte) b = new; Box #(string) s = new; Box bi = new;
  initial begin b.v = 8'hFF; s.v = "hi"; bi.v = 5; `CHK("6.25-param-type-class", b.get() == -1 && s.get() == "hi" && bi.get() == 5) end
endmodule
//@rule 6.18-typedef-forward
module r_6_18_typedef_forward;
  typedef struct packed { logic [3:0] a; } s_t;
  typedef s_t s2_t;
  typedef s2_t [1:0] arr_t;
  arr_t v;
  initial begin v = 8'hA5; `CHK("6.18-typedef-forward", $bits(arr_t) == 8 && v[1].a == 4'hA) end
endmodule
//@rule 6.18-typedef-forward-decl
module r_6_18_typedef_forward_decl;
  typedef struct s_fw;
  typedef enum e_fw;
  typedef union u_fw;
  typedef class c_fw;
  typedef struct packed { logic [1:0] f; } s_fw;
  typedef enum logic [1:0] {E0, E1} e_fw;
  typedef union packed { logic [1:0] a; bit [1:0] b; } u_fw;
  class c_fw; int v = 6; endclass
  s_fw s; e_fw e; u_fw u; c_fw c;
  initial begin s.f = 2'b10; e = E1; u.a = 2'b11; c = new; `CHK("6.18-typedef-forward-decl", s.f == 2 && e == E1 && u.b == 3 && c.v == 6) end
endmodule
//@rule 6.18-typedef-local-scope
module r_6_18_typedef_local_scope;
  typedef int t_t;
  initial begin
    typedef byte t2_t;
    t2_t v; t_t w;
    v = 8'hFF; w = 5;
    `CHK("6.18-typedef-local-scope", v == -1 && w == 5)
  end
endmodule
//@rule 6.18-typedef-class-fwd-use
module r_6_18_typedef_class_fwd_use;
  typedef class B;
  class A; B b; endclass
  class B; int v = 3; endclass
  A a;
  initial begin a = new; a.b = new; `CHK("6.18-typedef-class-fwd-use", a.b.v == 3) end
endmodule
//@neg 6.18-typedef-redecl
module n; typedef int t_t; typedef byte t_t; endmodule
//@rule 6.4-singular-aggregate
module r_6_4_singular_aggregate;
  typedef struct { int a; int b; } st_t; st_t s1, s2; int arr1[2], arr2[2];
  initial begin
    s1 = '{1, 2}; s2 = s1; arr1 = '{3, 4}; arr2 = arr1;
    `CHK("6.4-singular-aggregate", s2.a == 1 && s2.b == 2 && arr2[1] == 4 && s1 == s2 && arr1 == arr2)
  end
endmodule
