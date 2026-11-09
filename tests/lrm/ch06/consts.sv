`include "chk.svh"
//@rule 6.20.2-param-default
module r_6_20_2_param_default;
  parameter P = 5; parameter [7:0] Q = 8'hFF; parameter signed [3:0] S = 4'hF; parameter real R = 1.5; parameter string STR = "ab";
  initial `CHK("6.20.2-param-default", P == 5 && $bits(P) == 32 && Q == 255 && S < 0 && R == 1.5 && STR == "ab")
endmodule
//@rule 6.20.2-param-untyped-width
module r_6_20_2_param_untyped_width;
  parameter A = 8'hFF; parameter B = 1'b1; parameter C = 3.5; parameter D = "abc";
  initial `CHK("6.20.2-param-untyped-width", $bits(A) == 8 && $bits(B) == 1 && C == 3.5 && $bits(D) == 24)
endmodule
//@rule 6.20.2-param-range-conv
module r_6_20_2_param_range_conv;
  parameter [3:0] P = 8'hFF; parameter integer I = 2.6; parameter [7:0] N = -1;
  initial `CHK("6.20.2-param-range-conv", P == 4'hF && I == 3 && N == 255)
endmodule
//@rule 6.20.2-param-expr
module r_6_20_2_param_expr;
  parameter A = 3; parameter B = A * 2 + 1; localparam C = $clog2(B);
  logic [B-1:0] v;
  initial `CHK("6.20.2-param-expr", B == 7 && C == 3 && $bits(v) == 7)
endmodule
//@rule 6.20.2-param-override-inst
module lrmA_pm #(parameter int W = 4, parameter logic [7:0] V = 8'h1) (output int w, output logic [7:0] v);
  assign w = W; assign v = V;
endmodule
module r_6_20_2_param_override_inst;
  int w1, w2, w3; logic [7:0] v1, v2, v3;
  lrmA_pm u1(.w(w1), .v(v1));
  lrmA_pm #(8) u2(.w(w2), .v(v2));
  lrmA_pm #(.V(8'hAB), .W(12)) u3(.w(w3), .v(v3));
  initial begin #1 `CHK("6.20.2-param-override-inst", w1 == 4 && v1 == 1 && w2 == 8 && v2 == 1 && w3 == 12 && v3 == 8'hAB) end
endmodule
//@rule 6.20.2-defparam
module lrmA_dp #(parameter int W = 4) (output int w); assign w = W; endmodule
module r_6_20_2_defparam;
  int w1;
  lrmA_dp u1(.w(w1));
  defparam u1.W = 9;
  initial begin #1 `CHK("6.20.2-defparam", w1 == 9) end
endmodule
//@rule 6.20.2-param-port-list-order
module lrmA_pl #(int A = 1, int B = A + 1, int C = B * 2) (output int c); assign c = C; endmodule
module r_6_20_2_param_port_list_order;
  int c1, c2;
  lrmA_pl u1(.c(c1));
  lrmA_pl #(.A(5)) u2(.c(c2));
  initial begin #1 `CHK("6.20.2-param-port-list-order", c1 == 4 && c2 == 12) end
endmodule
//@rule 6.20.3-type-param
module lrmA_tp #(parameter type T = int, parameter T V = 0) (output T o); assign o = V; endmodule
module r_6_20_3_type_param;
  byte o1; logic [11:0] o2;
  lrmA_tp #(byte, 8'shFF) u1(.o(o1));
  lrmA_tp #(.T(logic [11:0]), .V(12'hABC)) u2(.o(o2));
  initial begin #1 `CHK("6.20.3-type-param", o1 == -1 && o2 == 12'hABC) end
endmodule
//@rule 6.20.3-type-param-default
module r_6_20_3_type_param_default;
  parameter type T = shortint;
  T v;
  initial `CHK("6.20.3-type-param-default", $bits(v) == 16)
endmodule
//@rule 6.20.4-localparam
module lrmA_lp #(parameter int A = 2) (output int o); localparam int B = A * 3; assign o = B; endmodule
module r_6_20_4_localparam;
  int o1;
  lrmA_lp #(5) u(.o(o1));
  initial begin #1 `CHK("6.20.4-localparam", o1 == 15) end
endmodule
//@neg 6.20.4-localparam-override
module sub #(localparam int B = 1) (); endmodule
module n; sub #(2) u(); endmodule
//@neg 6.20.4-localparam-defparam
module sub; localparam int B = 1; endmodule
module n; sub u(); defparam u.B = 2; endmodule
//@neg 6.20.4-localparam-assign
module n; localparam int B = 1; initial B = 2; endmodule
//@rule 6.20.4-localparam-in-body-type
module r_6_20_4_localparam_type;
  localparam type T = logic [5:0]; localparam T V = 6'h3F;
  initial `CHK("6.20.4-localparam-in-body-type", $bits(V) == 6 && V == 63)
endmodule
//@rule 6.20.5-specparam
module r_6_20_5_specparam;
  specparam SP = 7;
  int v;
  initial begin v = SP + 1; `CHK("6.20.5-specparam", SP == 7 && v == 8) end
endmodule
//@rule 6.20.6-const
module r_6_20_6_const;
  const int C = 5; const logic [3:0] D = 4'hA; const string S = "x";
  int a;
  initial begin a = C + D; `CHK("6.20.6-const", a == 15 && S == "x") end
endmodule
//@neg 6.20.6-const-assign
module n; const int C = 5; initial C = 6; endmodule
//@neg 6.20.6-const-no-init
module n; const int C; endmodule
//@rule 6.20.6-const-nonconst-init
module r_6_20_6_const_nonconst_init;
  int x = 3; const int C = x + 1;
  initial begin x = 10; `CHK("6.20.6-const-nonconst-init", C == 4) end
endmodule
//@rule 6.20-const-func-param
module r_6_20_const_func_param;
  function automatic int sq(int x); return x * x; endfunction
  parameter P = sq(5);
  localparam Q = $bits(P) + P;
  initial `CHK("6.20-const-func-param", P == 25 && Q == 57)
endmodule
//@rule 6.20-param-array
module r_6_20_param_array;
  parameter int ARR [3] = '{10, 20, 30};
  parameter int M [2][2] = '{'{1, 2}, '{3, 4}};
  initial `CHK("6.20-param-array", ARR[1] == 20 && ARR[2] == 30 && M[1][0] == 3)
endmodule
//@rule 6.20-param-struct
module r_6_20_param_struct;
  typedef struct { int a; logic [3:0] b; } s_t;
  parameter s_t P = '{a: 5, b: 4'hA};
  initial `CHK("6.20-param-struct", P.a == 5 && P.b == 4'hA)
endmodule
//@rule 6.20-param-unbounded
module lrmA_ub #(parameter int N = $) (output int o); assign o = 1; endmodule
module r_6_20_param_unbounded;
  int o1;
  lrmA_ub #(5) u(.o(o1));
  initial begin #1 `CHK("6.20-param-unbounded", o1 == 1) end
endmodule
//@rule 6.20-param-in-class
module r_6_20_param_in_class;
  class C #(int W = 3, type T = bit [W-1:0]); T v; endclass
  C #(5) c5 = new; C c3 = new;
  initial `CHK("6.20-param-in-class", $bits(c5.v) == 5 && $bits(c3.v) == 3)
endmodule
//@rule 6.20-param-genvar-gen
module r_6_20_param_gen;
  parameter N = 3;
  genvar i; int s;
  generate for (i = 0; i < N; i++) begin : g
    localparam int K = i * 2;
  end endgenerate
  initial `CHK("6.20-param-genvar-gen", g[0].K == 0 && g[2].K == 4)
endmodule
