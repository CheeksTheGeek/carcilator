`include "chk.svh"
//@rule 11.2.1-constant-expr
module r_11_2_1_constant_expr;
  localparam int A = 3 * 4 + 1; localparam int B = $clog2(A); localparam real R = 1.5 * 2; localparam bit [7:0] C = 8'(A) << 1;
  logic [A-1:0] v; logic [B:0] w; localparam string S = "ab"; localparam int L = S.len();
  initial `CHK("11.2.1-constant-expr", $bits(v) == 13 && $bits(w) == 5 && R == 3.0 && C == 26 && L == 2)
endmodule
//@rule 11.2.1-constant-expr-sysfunc
module r_11_2_1_constant_expr_sysfunc;
  localparam int A = $bits(logic [9:0]); localparam int B = $size(int'(0)); localparam int C = $unsigned(-1) > 0; localparam int D = $countones(8'hF0); localparam int E = $onehot(4'b0100);
  localparam real F = $sqrt(16.0); localparam int G = $clog2(1); localparam int H = $ln(1.0) == 0;
  initial `CHK("11.2.1-constant-expr-sysfunc", A == 10 && B == 32 && C == 1 && D == 4 && E == 1 && F == 4.0 && G == 0 && H == 1)
endmodule
//@rule 11.2.2-aggregate-expr
module r_11_2_2_aggregate_expr;
  typedef struct { int a; int b; } s_t; s_t x, y; int arr1 [2], arr2 [2]; bit eq1, eq2;
  initial begin
    x = '{1, 2}; y = x; arr1 = '{1, 2}; arr2 = arr1;
    eq1 = (x == y); eq2 = (arr1 == arr2);
    `CHK("11.2.2-aggregate-expr", eq1 && eq2 && (x != s_t'{1, 3}))
  end
endmodule
//@rule 11.3.1-real-operands
module r_11_3_1_real_operands;
  real a = 2.0, b = 3.0;
  initial `CHK("11.3.1-real-operands", a + b == 5.0 && a - b == -1.0 && a * b == 6.0 && b / a == 1.5 && a ** b == 8.0 && (a < b) && (a != b) && !(a == b) && (a && b) && (a || 0.0) && !(0.0 || 0.0) && -a == -2.0 && +a == 2.0 && (a ? 1 : 0) && (a == 2) && (a <= 2.0) && (a >= 2.0) && ((a > b) ? 0 : 1))
endmodule
//@rule 11.3.1-real-ops-unary-incr
module r_11_3_1_real_ops_unary_incr;
  real a = 1.5;
  initial begin a++; a += 2; a *= 2; a -= 1; a /= 2; `CHK("11.3.1-real-ops-unary-incr", a == 4.0) end
endmodule
//@neg 11.3.1-real-bitwise
module n; real a = 1.0; real b = a ~^ 2.0; endmodule
//@neg 11.3.1-real-shift
module n; real a = 1.0; real b = a << 1; endmodule
//@neg 11.3.1-real-reduction
module n; real a = 1.0; int b = &a; endmodule
//@neg 11.3.1-real-case-equality
module n; real a = 1.0; logic b = (a === 1.0); endmodule
//@rule 11.3.1-real-mixed
module r_11_3_1_real_mixed;
  real r; int i = 3; logic [3:0] u = 4'd7;
  initial begin r = i / 2.0; `CHK("11.3.1-real-mixed", r == 1.5 && i / 2 == 1 && (u + 0.5) == 7.5 && (i == 3.0) && (u > 6.5)) end
endmodule
//@rule 11.3.1-real-pow
module r_11_3_1_real_pow;
  real a = 2.0, b = 0.5, c = -2.0;
  initial `CHK("11.3.1-real-pow", a ** 10 == 1024.0 && a ** -1 == 0.5 && 4.0 ** b == 2.0 && c ** 2 == 4.0 && 2 ** 3.0 == 8.0)
endmodule
//@rule 11.3.2-unary-stacked
module r_11_3_2_unary_stacked;
  int i = 5, x, y, z, w;
  initial begin x = !(!i); y = -(-i); z = ~(~i); w = -(+i); `CHK("11.3.2-unary-stacked", x == 1 && y == 5 && z == 5 && w == -5) end
endmodule
//@neg 11.3.2-unary-stacked-unparenthesized
module n; int i = 5; int x = !!i; endmodule
//@rule 11.3.2-precedence
module r_11_3_2_precedence;
  initial `CHK("11.3.2-precedence", (1 + 2 * 3 == 7) && (2 ** 3 ** 2 == 64) && (8 >> 1 + 1 == 2) && (!1 + 1 == 1) && (-2 ** 2 == 4) && (10 - 2 - 3 == 5) && (1 ? 2 : 3 ? 4 : 5) == 2 && (0 ? 2 : 0 ? 4 : 5) == 5 && (1 < 2 == 1) && (4 / 2 * 3 == 6) && (7 % 4 * 2 == 6) && ((1 && 0 || 1) == 1) && (~0 & 1 == 1))
endmodule
//@rule 11.3.2-precedence-bitwise-vs-compare
module r_11_3_2_precedence_bitwise_vs_compare;
  logic [3:0] a = 4'b1100;
  initial `CHK("11.3.2-precedence-bitwise-vs-compare", ((a & 4'b0100 == 4'b0100) === (a & (4'b0100 == 4'b0100))) && ((a ^ 4'b1 | 4'b10) == 4'b1111) && (a | 4'b1 ^ 4'b1) === 4'b1100 && ((a & 4'b0100) == 4'b0100))
endmodule
//@rule 11.3.2-precedence-shift-arith
module r_11_3_2_precedence_shift_arith;
  initial `CHK("11.3.2-precedence-shift-arith", (1 << 2 + 1) == 8 && (16 >> 1 * 2) == 4 && (3 + 1 << 1) == 8)
endmodule
//@rule 11.3.2-precedence-unary-binary
module r_11_3_2_precedence_unary_binary;
  logic [3:0] a = 4'b0101;
  initial `CHK("11.3.2-precedence-unary-binary", (~a & 4'hF) == 4'b1010 && (&a === 1'b0) && (|a === 1'b1) && (-a + a == 0) && ((^a) === 1'b0) && !a == 0 && (~&a === 1'b1))
endmodule
//@rule 11.3.2-assoc-conditional-right
module r_11_3_2_assoc_conditional_right;
  int a = 1, b = 0, c;
  initial begin c = a ? 10 : b ? 20 : 30; `CHK("11.3.2-assoc-conditional-right", c == 10) end
endmodule
//@rule 11.3.2-implication-equivalence
module r_11_3_2_implication_equivalence;
  logic a = 1, b = 0;
  initial `CHK("11.3.2-implication-equivalence", ((a -> b) === 1'b0) && ((b -> a) === 1'b1) && ((a <-> b) === 1'b0) && ((a <-> a) === 1'b1) && ((b -> b -> b) === 1'b0 || (b -> b -> b) === 1'b1))
endmodule
//@rule 11.3.2-implication-right-assoc
module r_11_3_2_implication_right_assoc;
  logic a = 1, b = 1, c = 0;
  initial `CHK("11.3.2-implication-right-assoc", ((a -> b -> c) === (a -> (b -> c))) && ((a -> b -> c) === 1'b0))
endmodule
//@rule 11.3.3-integer-literals
module r_11_3_3_integer_literals;
  logic [7:0] a = 8'h80; int i;
  initial begin i = -1; `CHK("11.3.3-integer-literals", (a == 128) && (i < 0) && (-1 > 0 ? 0 : 1) && ('1 == -1 ? 1 : 0) && (4'hF > 0) && (32'hFFFFFFFF > 0) && (-32'sd1 < 0)) end
endmodule
//@rule 11.3.3-integer-literals-width
module r_11_3_3_integer_literals_width;
  initial `CHK("11.3.3-integer-literals-width", $bits(5) == 32 && $bits('hFF) == 32 && $bits(8'd5) == 8 && $bits(1'b1) == 1 && $bits(-1) == 32 && $bits(1 + 8'd1) == 32 && $bits(4'd1 + 8'd1) == 8)
endmodule
//@rule 11.3.4-4state-logic
module r_11_3_4_4state_logic;
  logic [3:0] a = 4'b1x0z, b = 4'b1010;
  initial `CHK("11.3.4-4state-logic", ((a & b) === 4'b1000) && (a + 4'd1) === 4'bxxxx && (a == 4'b1x0z) === 1'bx && (a == b) === 1'b0 && (a === a) && ((a | 4'b0001) === 4'b1x01) && (~a === 4'b0x1x))
endmodule
//@rule 11.3.4-4state-and-or-tables
module r_11_3_4_4state_and_or_tables;
  logic [3:0] a = 4'b0011, b = 4'b01xz, ax = 4'b0x1z;
  initial `CHK("11.3.4-4state-and-or-tables", ((4'b0011 & 4'b01xz) === 4'b00xx) && ((4'b0011 | 4'b01xz) === 4'b0111) && ((4'b0011 ^ 4'b01xz) === 4'b01xx) && ((4'b0011 ~^ 4'b01xz) === 4'b10xx) && (~4'b01xz === 4'b10xx) && (4'b0000 & 4'bxxxx) === 4'b0000 && (4'b1111 | 4'bxxxx) === 4'b1111)
endmodule
//@rule 11.3.4-2state-bit
module r_11_3_4_2state_bit;
  bit [3:0] a = 4'b1010; bit [3:0] b; logic [3:0] l = 4'b1x1z;
  initial begin b = l; `CHK("11.3.4-2state-bit", b === 4'b1010 && (a & b) === 4'b1010 && (a + b) === 4'b0100) end
endmodule
//@rule 11.3.5-short-circuit
module r_11_3_5_short_circuit;
  int n = 0;
  function automatic bit f(bit r); n++; return r; endfunction
  bit a, b, c, d;
  initial begin
    a = f(0) && f(1); b = f(1) || f(0); c = f(1) ? f(1) : f(0); d = f(0) -> f(1);
    `CHK("11.3.5-short-circuit", n == 1 + 1 + 2 + 1 && a == 0 && b == 1 && c == 1 && d == 1)
  end
endmodule
//@rule 11.3.5-short-circuit-cond-op-x
module r_11_3_5_short_circuit_cond_op_x;
  int n = 0;
  function automatic logic [3:0] f(logic [3:0] v); n++; return v; endfunction
  logic c = 1'bx; logic [3:0] r;
  initial begin r = c ? f(4'b1100) : f(4'b1010); `CHK("11.3.5-short-circuit-cond-op-x", n == 2 && r === 4'b1xx0) end
endmodule
//@rule 11.3.5-short-circuit-logical-and-x
module r_11_3_5_short_circuit_logical_and_x;
  logic a = 1'bx, b = 1'b0, c = 1'b1;
  initial `CHK("11.3.5-short-circuit-logical-and-x", ((a && b) === 1'b0) && ((a && c) === 1'bx) && ((a || c) === 1'b1) && ((a || b) === 1'bx))
endmodule
//@rule 11.3.5-short-circuit-side-effects-and-lazy
module r_11_3_5_short_circuit_and_lazy;
  int i = 0, n = 0;
  initial begin if (i > 0 && (n++ > 0)) ; if (i == 0 || (n++ > 0)) ; `CHK("11.3.5-short-circuit-side-effects-and-lazy", n == 0) end
endmodule
//@rule 11.3.6-assignment-in-expression
module r_11_3_6_assignment_in_expression;
  int a, b, c; int arr [3] = '{0, 0, 0};
  initial begin
    a = 1;
    if ((b = a + 1) == 2) c = 1;
    while ((a = a + 1) < 4) ;
    arr[(b = 2)] = 7;
    `CHK("11.3.6-assignment-in-expression", c == 1 && b == 2 && a == 4 && arr[2] == 7)
  end
endmodule
//@rule 11.3.6-assignment-in-expression-types
module r_11_3_6_assignment_in_expression_types;
  logic [3:0] n; logic [7:0] w; int r;
  initial begin r = (n = 8'hFF); `CHK("11.3.6-assignment-in-expression-types", n == 4'hF && r == 15) end
endmodule
//@rule 11.3.6-compound-assign-value
module r_11_3_6_compound_assign_value;
  int a = 5, r;
  initial begin r = (a += 3); `CHK("11.3.6-compound-assign-value", r == 8 && a == 8) end
endmodule
//@rule 11.4.1-assign-ops
module r_11_4_1_assign_ops;
  int a;
  initial begin
    a = 10; a += 5; `CHK("11.4.1-assign-ops/+=", a == 15);
    a -= 3; `CHK("11.4.1-assign-ops/-=", a == 12);
    a *= 2; `CHK("11.4.1-assign-ops/*=", a == 24);
    a /= 5; `CHK("11.4.1-assign-ops//=", a == 4);
    a %= 3; `CHK("11.4.1-assign-ops/%=", a == 1);
    a = 12; a &= 10; `CHK("11.4.1-assign-ops/&=", a == 8);
    a |= 3; `CHK("11.4.1-assign-ops/|=", a == 11);
    a ^= 5; `CHK("11.4.1-assign-ops/^=", a == 14);
    a <<= 2; `CHK("11.4.1-assign-ops/<<=", a == 56);
    a >>= 3; `CHK("11.4.1-assign-ops/>>=", a == 7);
    a = -16; a >>>= 2; `CHK("11.4.1-assign-ops/>>>=", a == -4);
    a = 1; a <<<= 3; `CHK("11.4.1-assign-ops/<<<=", a == 8);
  end
endmodule
//@rule 11.4.1-assign-ops-lhs-once
module r_11_4_1_assign_ops_lhs_once;
  int i = 0; int arr [3] = '{1, 2, 3};
  function automatic int nxt(); return i++; endfunction
  initial begin arr[nxt()] += 10; `CHK("11.4.1-assign-ops-lhs-once", i == 1 && arr[0] == 11 && arr[1] == 2) end
endmodule
//@rule 11.4.1-assign-ops-width
module r_11_4_1_assign_ops_width;
  logic [3:0] a = 4'hF; logic [7:0] b = 8'h01;
  initial begin a += 4'h1; b += 8'hFF; `CHK("11.4.1-assign-ops-width", a == 0 && b == 0) end
endmodule
//@rule 11.4.1-assign-ops-context-width
module r_11_4_1_assign_ops_context_width;
  logic [3:0] a = 4'hF; logic [7:0] b = 8'h00;
  initial begin b += a + a; a = 4'h8; a <<= 1; `CHK("11.4.1-assign-ops-context-width", b == 8'h1E && a == 0) end
endmodule
//@rule 11.4.1-assign-ops-signed
module r_11_4_1_assign_ops_signed;
  logic signed [7:0] s = -8; logic [7:0] u = 8'hF8;
  initial begin s >>>= 1; u >>>= 1; `CHK("11.4.1-assign-ops-signed", s == -4 && u == 8'h7C) end
endmodule
//@rule 11.4.2-incr-decr
module r_11_4_2_incr_decr;
  int i = 5, a, b, c, d;
  initial begin
    a = i++; b = i; c = ++i; d = i--;
    `CHK("11.4.2-incr-decr", a == 5 && b == 6 && c == 7 && d == 7 && i == 6 && (--i) == 5 && (i++ + i) == 5 + 6)
  end
endmodule
//@rule 11.4.2-incr-decr-types
module r_11_4_2_incr_decr_types;
  logic [3:0] a = 4'hF; byte b = 127; real r = 1.5; bit [1:0] c = 2'b11;
  initial begin a++; b++; r++; c++; `CHK("11.4.2-incr-decr-types", a == 0 && b == -128 && r == 2.5 && c == 0) end
endmodule
//@rule 11.4.2-incr-decr-element
module r_11_4_2_incr_decr_element;
  int arr [3] = '{1, 2, 3}; int i = 0; int q [$] = '{5}; typedef struct { int x; } s_t; s_t s;
  initial begin arr[i++]++; --arr[2]; q[0]++; s.x++; `CHK("11.4.2-incr-decr-element", arr[0] == 2 && i == 1 && arr[2] == 2 && q[0] == 6 && s.x == 1) end
endmodule
//@rule 11.4.2-incr-decr-4state-x
module r_11_4_2_incr_decr_4state_x;
  logic [3:0] a = 4'bx; integer n = 'x;
  initial begin a++; n--; `CHK("11.4.2-incr-decr-4state-x", a === 4'bx && n === 32'bx) end
endmodule
//@rule 11.4.2-incr-decr-in-loop-for
module r_11_4_2_incr_decr_in_loop_for;
  int s = 0;
  initial begin for (int i = 0; i < 5; i++) s += i; for (int j = 4; j > 0; j--) s += j; `CHK("11.4.2-incr-decr-in-loop-for", s == 10 + 10) end
endmodule
//@rule 11.4.3-arithmetic
module r_11_4_3_arithmetic;
  initial `CHK("11.4.3-arithmetic", (7 + 3 == 10) && (7 - 3 == 4) && (7 * 3 == 21) && (7 / 3 == 2) && (7 % 3 == 1) && (2 ** 4 == 16) && (-7 / 2 == -3) && (-7 % 3 == -1) && (7 % -3 == 1) && (-7 % -3 == -1) && (7 / -2 == -3))
endmodule
//@rule 11.4.3-div-by-zero
module r_11_4_3_div_by_zero;
  logic [3:0] a = 4'd5, z = 4'd0; int i = 7, zi = 0; real r = 1.0, zr = 0.0;
  initial `CHK("11.4.3-div-by-zero", (a / z) === 4'bx && (a % z) === 4'bx && (i / zi) === 32'bx && (i % zi) === 32'bx && !(r / zr == 1.0))
endmodule
//@rule 11.4.3-div-by-zero-2state
module r_11_4_3_div_by_zero_2state;
  bit [3:0] a = 5, z = 0; int r;
  initial begin r = a / z; `CHK("11.4.3-div-by-zero-2state", r == 0) end
endmodule
//@rule 11.4.3-power-int
module r_11_4_3_power_int;
  integer i = 2, z = 0;
  initial `CHK("11.4.3-power-int", (2 ** 0 == 1) && (0 ** 0 == 1) && (0 ** 2 == 0) && (i ** -1 == 0) && ((-2) ** 3 == -8) && ((-2) ** 2 == 4) && ((1) ** -5 == 1) && ((-1) ** -3 == -1) && ((-1) ** -2 == 1) && (3 ** 2 ** 2 == 81) && ((z ** -1) === 32'bx))
endmodule
//@rule 11.4.3-power-int-x
module r_11_4_3_power_int_x;
  logic [3:0] a = 4'bx;
  initial `CHK("11.4.3-power-int-x", (a ** 2) === 4'bx && (2 ** a) === 32'bx)
endmodule
//@rule 11.4.3-unary-arith
module r_11_4_3_unary_arith;
  logic [3:0] a = 4'd5; logic signed [3:0] s = 4'sd5; int i = 5;
  initial `CHK("11.4.3-unary-arith", (-a) == 4'd11 && (+a) == 5 && (-s) == -5 && (-i) == -5 && (-4'sd7) == -7)
endmodule
//@rule 11.4.3-arith-x
module r_11_4_3_arith_x;
  logic [3:0] a = 4'b1x01, b = 4'd1;
  initial `CHK("11.4.3-arith-x", ((a + b) === 4'bxxxx) && ((a * b) === 4'bxxxx) && ((a - b) === 4'bxxxx) && ((-a) === 4'bxxxx) && ((a / b) === 4'bxxxx))
endmodule
//@rule 11.4.3-arith-overflow-wrap
module r_11_4_3_arith_overflow_wrap;
  logic [3:0] a = 4'hF; logic signed [3:0] s = 4'sh7; byte b = 127;
  initial `CHK("11.4.3-arith-overflow-wrap", (a + 1) == 16 && (4'(a + 1) == 0) && (s + 1) == 8 && (4'(s + 4'sd1) == -8) && ((b + 1) == 128) && (byte'(b + 1) == -128))
endmodule
//@rule 11.4.3.1-arith-expr-mixed-sign-unsigned
module r_11_4_3_1_arith_expr_mixed_sign_unsigned;
  logic [3:0] u = 4'h1; logic signed [3:0] s = 4'shF; logic [7:0] r;
  initial begin r = u + s; `CHK("11.4.3.1-arith-expr-mixed-sign-unsigned", r == 8'h10) end
endmodule
//@rule 11.4.3.1-arith-expr-signed-signed
module r_11_4_3_1_arith_expr_signed_signed;
  logic signed [3:0] a = 4'shF; logic signed [3:0] b = 4'sh1; logic signed [7:0] r;
  initial begin r = a + b; `CHK("11.4.3.1-arith-expr-signed-signed", r == 0) end
endmodule
//@rule 11.4.3.1-arith-expr-context-width
module r_11_4_3_1_arith_expr_context_width;
  logic [3:0] a = 4'hF, b = 4'hF; logic [4:0] w; logic [3:0] n;
  initial begin w = a + b; n = a + b; `CHK("11.4.3.1-arith-expr-context-width", w == 5'h1E && n == 4'hE && (a + b) == 4'hE && ((a + b) >> 1) == 4'h7 && (({1'b0, a} + b) >> 1) == 5'hF) end
endmodule
//@rule 11.4.4-relational
module r_11_4_4_relational;
  logic [3:0] a = 4'd3, b = 4'd5, x = 4'bx;
  initial `CHK("11.4.4-relational", (a < b) && (a <= b) && !(a > b) && !(a >= b) && (a <= a) && ((a < x) === 1'bx) && ((x >= a) === 1'bx) && ((a > b) === 1'b0))
endmodule
//@rule 11.4.4-relational-signed-mix
module r_11_4_4_relational_signed_mix;
  logic signed [3:0] s = -1; logic [3:0] u = 4'd1; int i = -1;
  initial `CHK("11.4.4-relational-signed-mix", !(s < u) && (s < 0) && (i < 0))
endmodule
//@rule 11.4.4-relational-signed-mix-unsigned-op
module r_11_4_4_relational_signed_mix_u;
  logic signed [3:0] s = -1; logic [3:0] u = 4'd1; 
  initial `CHK("11.4.4-relational-signed-mix-unsigned-op", (s > u) && !(s < u))
endmodule
//@rule 11.4.4-relational-width-ext
module r_11_4_4_relational_width_ext;
  logic [3:0] a = 4'hF; logic [7:0] b = 8'h0F; logic signed [3:0] s = -1; logic signed [7:0] t = -1;
  initial `CHK("11.4.4-relational-width-ext", (a == b) && (a <= b) && (s == t) && (s <= t) && !(s < t))
endmodule
//@rule 11.4.5-equality
module r_11_4_5_equality;
  logic [3:0] a = 4'b1x0z, b = 4'b1x0z, c = 4'b1010, x = 4'bx;
  initial `CHK("11.4.5-equality", (a === b) && !(a !== b) && (a !== c) && ((a == b) === 1'bx) && ((a != b) === 1'bx) && ((c == 4'b1010) === 1'b1) && ((a == 4'b0xxx) === 1'b0) && ((x === 4'bx) === 1'b1) && ((a != 4'b0000) === 1'b1))
endmodule
//@rule 11.4.5-equality-mismatched-size
module r_11_4_5_equality_mismatched_size;
  logic [3:0] a = 4'b0101; logic [7:0] b = 8'b0000_0101; logic [7:0] bx = 8'bx000_0101; logic signed [3:0] s = 4'sb1111;
  initial `CHK("11.4.5-equality-mismatched-size", (a == b) && (a === b) && (a !== bx) && ((a == bx) === 1'bx) && (s == 8'h0F) && !(s == 8'hFF))
endmodule
//@rule 11.4.5-equality-case-xz-extension
module r_11_4_5_equality_case_xz_extension;
  logic [3:0] a = 4'bx; logic [7:0] b = 8'bxxxx_xxxx; logic [7:0] c = 8'b0000_xxxx;
  initial `CHK("11.4.5-equality-case-xz-extension", (a === c) && !(a === b))
endmodule
//@rule 11.4.5-equality-strings
module r_11_4_5_equality_strings;
  string a = "abc", b = "abc", c = "abd"; logic [23:0] v = "abc";
  initial `CHK("11.4.5-equality-strings", (a == b) && (a != c) && (a === b) && (a !== c) && ("abc" == a))
endmodule
//@rule 11.4.5-equality-real
module r_11_4_5_equality_real;
  real a = 1.0; int i = 1;
  initial `CHK("11.4.5-equality-real", (a == i) && (a != 2) && (a == 1.0) && !(a != 1.0))
endmodule
//@rule 11.4.5-equality-unpacked-aggregates
module r_11_4_5_equality_unpacked_aggregates;
  int a [3] = '{1, 2, 3}, b [3] = '{1, 2, 3}, c [3] = '{1, 2, 4};
  initial `CHK("11.4.5-equality-unpacked-aggregates", (a == b) && (a != c) && (a === b) && (a !== c))
endmodule
//@rule 11.4.5-equality-class-handles
module r_11_4_5_equality_class_handles;
  class C; endclass C a, b, c;
  initial begin a = new; b = a; `CHK("11.4.5-equality-class-handles", (a == b) && (a != c) && (a === b) && (c === null) && (c == null)) end
endmodule
//@rule 11.4.5-equality-enum-int
module r_11_4_5_equality_enum_int;
  typedef enum {A, B} e_t; e_t e = B;
  initial `CHK("11.4.5-equality-enum-int", (e == 1) && (e == B) && (e != A) && (1 == e))
endmodule
//@rule 11.4.6-wildcard-eq
module r_11_4_6_wildcard_eq;
  logic [3:0] a = 4'b1010, ax = 4'b10xz;
  initial `CHK("11.4.6-wildcard-eq", (a ==? 4'b10x0) && (a ==? 4'b1??0) && !(a ==? 4'b0xxx) && (a !=? 4'b0xxx) && ((ax ==? 4'b1010) === 1'bx) && ((ax ==? 4'b10xz) === 1'b1) && ((ax ==? 4'b11xx) === 1'b0) && ((a ==? 4'bzzzz) === 1'b1))
endmodule
//@rule 11.4.6-wildcard-eq-rhs-only
module r_11_4_6_wildcard_eq_rhs_only;
  logic [3:0] lhs = 4'b10x0;
  initial `CHK("11.4.6-wildcard-eq-rhs-only", ((lhs ==? 4'b1010) === 1'bx) && ((4'b1010 ==? lhs) === 1'b1) && ((lhs !=? 4'b1010) === 1'bx))
endmodule
//@rule 11.4.6-wildcard-eq-width
module r_11_4_6_wildcard_eq_width;
  logic [3:0] a = 4'b1010; logic [7:0] w = 8'b0000_1010;
  initial `CHK("11.4.6-wildcard-eq-width", (a ==? 8'b0000_1xxx) && (w ==? 4'b1010) && !(a ==? 8'b1000_1xxx))
endmodule
//@rule 11.4.7-logical
module r_11_4_7_logical;
  logic [3:0] z = 0, nz = 4'b0100, x = 4'bx, xz = 4'bx1;
  initial `CHK("11.4.7-logical", (!z === 1'b1) && (!nz === 1'b0) && (!x === 1'bx) && ((nz && nz) === 1'b1) && ((z || z) === 1'b0) && ((xz && nz) === 1'b1) && ((x && z) === 1'b0) && ((x || nz) === 1'b1) && ((x || z) === 1'bx))
endmodule
//@rule 11.4.7-logical-real-string
module r_11_4_7_logical_real_string;
  real r = 0.5; string s = "a";
  initial `CHK("11.4.7-logical-real-string", (!r === 1'b0) && (r && 1) && !(0.0 || 0) )
endmodule
//@rule 11.4.7-logical-implication
module r_11_4_7_logical_implication;
  logic [3:0] a = 4'b0100, z = 0;
  initial `CHK("11.4.7-logical-implication", ((a -> z) === 1'b0) && ((z -> a) === 1'b1) && ((a <-> a) === 1'b1) && ((a <-> z) === 1'b0))
endmodule
//@rule 11.4.8-bitwise
module r_11_4_8_bitwise;
  logic [3:0] a = 4'b1100, b = 4'b1010;
  initial `CHK("11.4.8-bitwise", (~a === 4'b0011) && ((a & b) === 4'b1000) && ((a | b) === 4'b1110) && ((a ^ b) === 4'b0110) && ((a ~^ b) === 4'b1001) && ((a ^~ b) === 4'b1001))
endmodule
//@rule 11.4.8-bitwise-width-sign
module r_11_4_8_bitwise_width_sign;
  logic [3:0] a = 4'b1100; logic [7:0] b = 8'b0000_1010; logic signed [3:0] s = 4'sb1100; logic [7:0] r;
  initial begin r = a & b; `CHK("11.4.8-bitwise-width-sign/a", r == 8'b0000_1000) ; r = s | 8'b0; `CHK("11.4.8-bitwise-width-sign/b", r == 8'b0000_1100) ; r = ~a; `CHK("11.4.8-bitwise-width-sign/c", r == 8'b1111_0011) end
endmodule
//@rule 11.4.9-reduction
module r_11_4_9_reduction;
  logic [3:0] a = 4'b1101, e = 4'b1111, z = 0, x = 4'b1x01, y = 4'b0x01;
  initial `CHK("11.4.9-reduction", (&a === 1'b0) && (&e === 1'b1) && (|a === 1'b1) && (|z === 1'b0) && (^a === 1'b1) && (~&a === 1'b1) && (~|z === 1'b1) && (~^a === 1'b0) && (^~a === 1'b0) && (&x === 1'b0) && (|x === 1'b1) && (^x === 1'bx) && (&y === 1'b0) && (|y === 1'b1) && (^y === 1'bx))
endmodule
//@rule 11.4.9-reduction-x-cases
module r_11_4_9_reduction_x_cases;
  logic [3:0] a = 4'b11x1, b = 4'b00x0;
  initial `CHK("11.4.9-reduction-x-cases", (&a === 1'bx) && (|a === 1'b1) && (|b === 1'bx) && (&b === 1'b0) && (~&a === 1'bx) && (~|a === 1'b0))
endmodule
//@rule 11.4.9-reduction-1bit
module r_11_4_9_reduction_1bit;
  logic a = 1'b1;
  initial `CHK("11.4.9-reduction-1bit", (&a === 1'b1) && (|a === 1'b1) && (^a === 1'b1) && (~^a === 1'b0))
endmodule
//@rule 11.4.10-shift
module r_11_4_10_shift;
  logic [7:0] u = 8'b1001_0110; logic signed [7:0] s = 8'sb1001_0110;
  initial `CHK("11.4.10-shift", ((u << 2) === 8'b0101_1000) && ((u >> 2) === 8'b0010_0101) && ((u >>> 2) === 8'b0010_0101) && ((s >>> 2) === 8'sb1110_0101) && ((s >> 2) === 8'b0010_0101) && ((s <<< 2) === 8'b0101_1000) && ((u <<< 2) === 8'b0101_1000))
endmodule
//@rule 11.4.10-shift-amount
module r_11_4_10_shift_amount;
  logic [7:0] u = 8'hFF; logic signed [7:0] s = 8'sh80; int big = 100; logic [3:0] xs = 4'bx; int neg = -1; logic signed [3:0] sh = -1;
  logic [7:0] a1, a2, a3, a4, a5, a6, a7;
  initial begin
    a1 = u << 8; a2 = u >> big; a3 = s >>> big; a4 = u << xs; a5 = u >> 0; a6 = u << sh; a7 = u >> neg;
    `CHK("11.4.10-shift-amount", a1 === 8'h00 && a2 === 8'h00 && a3 === 8'hFF && a4 === 8'bx && a5 === 8'hFF && a6 === 8'h00 && a7 === 8'h00)
  end
endmodule
//@rule 11.4.10-shift-amount-unsigned-always
module r_11_4_10_shift_amount_unsigned_always;
  logic [7:0] u = 8'h10; logic signed [3:0] sh = -1;
  initial `CHK("11.4.10-shift-amount-unsigned-always", (u >> sh) === 8'h00 && (u << sh) === 8'h00)
endmodule
//@rule 11.4.10-shift-context-width
module r_11_4_10_shift_context_width;
  logic [3:0] a = 4'b1000; logic [7:0] r; logic [7:0] w = 8'b0000_1000;
  initial begin r = a << 1; `CHK("11.4.10-shift-context-width", r == 8'b0001_0000 && (a << 1) == 4'b0000 && ((a << 1) + 8'd0) == 8'b0001_0000 && (w << 1) == 8'b0001_0000 && (a >> 1) == 4'b0100) end
endmodule
//@rule 11.4.10-shift-signed-expression-context
module r_11_4_10_shift_signed_expression_context;
  logic signed [3:0] s = 4'sb1000; logic signed [7:0] r; int i = -8;
  initial begin r = s >>> 1; `CHK("11.4.10-shift-signed-expression-context", r == -4 && (i >>> 1) == -4 && (i >> 1) > 0) end
endmodule
//@rule 11.4.11-conditional
module r_11_4_11_conditional;
  logic c = 1, z = 0, x = 1'bx; logic [3:0] a = 4'b1100, b = 4'b1010; int i;
  initial begin
    `CHK("11.4.11-conditional", ((c ? a : b) === 4'b1100) && ((z ? a : b) === 4'b1010) && ((x ? a : b) === 4'b1xx0) && ((x ? 4'bx : 4'bz) === 4'bx))
  end
endmodule
//@rule 11.4.11-conditional-x-z-merge
module r_11_4_11_conditional_x_z_merge;
  logic x = 1'bx; logic [3:0] a = 4'b10z1, b = 4'b10x0;
  initial `CHK("11.4.11-conditional-x-z-merge", ((x ? a : b) === 4'b10xx) && ((x ? 4'b1111 : 4'b1111) === 4'b1111) && ((x ? 4'b0000 : 4'b1111) === 4'bxxxx))
endmodule
//@rule 11.4.11-conditional-types
module r_11_4_11_conditional_types;
  logic c = 1; logic signed [3:0] s = -1; logic [3:0] u = 4'hF; logic [7:0] r; real rl = 1.5; int i = 2; real rr;
  initial begin
    r = c ? s : 8'h00; rr = c ? rl : i;
    `CHK("11.4.11-conditional-types", r == 8'h0F && rr == 1.5 && (c ? 1.5 : 2) == 1.5 && (!c ? 1.5 : 2) == 2.0 && (!c ? 1 : 2.5) == 2.5)
  end
endmodule
//@rule 11.4.11-conditional-signed-both
module r_11_4_11_conditional_signed_both;
  logic signed [3:0] s = -1; logic signed [3:0] t = 1; logic c = 1; logic signed [7:0] r;
  initial begin r = c ? s : t; `CHK("11.4.11-conditional-signed-both", r == -1) end
endmodule
//@rule 11.4.11-conditional-lazy
module r_11_4_11_conditional_lazy;
  int n = 0;
  function automatic int f(int v); n++; return v; endfunction
  int r;
  initial begin r = 1 ? f(1) : f(2); r = 0 ? f(3) : f(4); `CHK("11.4.11-conditional-lazy", n == 2 && r == 4) end
endmodule
//@rule 11.4.11-conditional-nested-lhs-class
module r_11_4_11_conditional_class;
  class C; int v; endclass C a, b, r;
  initial begin a = new; b = new; a.v = 1; b.v = 2; r = 1 ? a : b; `CHK("11.4.11-conditional-nested-lhs-class", r.v == 1) end
endmodule
//@rule 11.4.11-conditional-string
module r_11_4_11_conditional_string;
  string a = "x", b = "y"; string r; bit c = 0;
  initial begin r = c ? a : b; `CHK("11.4.11-conditional-string", r == "y") end
endmodule
//@rule 11.4.11-conditional-width-context
module r_11_4_11_conditional_width_context;
  logic c = 1; logic [3:0] a = 4'hF; logic [7:0] b = 8'hFF; logic [7:0] r;
  initial begin r = c ? a + a : b; `CHK("11.4.11-conditional-width-context", r == 8'h1E) end
endmodule
//@rule 11.4.12-concatenation
module r_11_4_12_concatenation;
  logic [3:0] a = 4'hA, b = 4'h5; logic [7:0] r; logic c = 1;
  initial begin r = {a, b}; `CHK("11.4.12-concatenation", r == 8'hA5 && {a, b, c} == 9'h14B && {a[3:2], b[1:0]} == 4'b1001 && $bits({a, 3'b0}) == 7 && {4'b1, 4'b1} == 8'h11) end
endmodule
//@rule 11.4.12-concatenation-lhs
module r_11_4_12_concatenation_lhs;
  logic [3:0] a, b; logic c;
  initial begin {a, b} = 8'hA5; `CHK("11.4.12-concatenation-lhs/a", a == 4'hA && b == 4'h5) ; {c, a} = 5'b1_0101; `CHK("11.4.12-concatenation-lhs/b", c == 1 && a == 4'h5) ; {a, b} = 9'h1FF; `CHK("11.4.12-concatenation-lhs/c", a == 4'hF && b == 4'hF) end
endmodule
//@rule 11.4.12-concatenation-unsized-illegal
module r_11_4_12_concatenation_sized;
  logic [7:0] r;
  initial begin r = {4'd1, 4'd2}; `CHK("11.4.12-concatenation-unsized-illegal", r == 8'h12) end
endmodule
//@neg 11.4.12-concatenation-unsized
module n; logic [7:0] r = {1, 2}; logic [7:0] q = {'1, 4'b0}; endmodule
//@rule 11.4.12-concatenation-single
module r_11_4_12_concatenation_single;
  logic [3:0] a = 4'hA; logic [7:0] r;
  initial begin r = {a}; `CHK("11.4.12-concatenation-single", r == 8'h0A) end
endmodule
//@rule 11.4.12-concatenation-unsigned
module r_11_4_12_concatenation_unsigned;
  logic signed [3:0] s = -1; logic [7:0] r; logic signed [7:0] t;
  initial begin r = {s}; t = {s}; `CHK("11.4.12-concatenation-unsigned", r == 8'h0F && t == 8'h0F && {s} > 0) end
endmodule
//@rule 11.4.12-concatenation-select
module r_11_4_12_concatenation_select;
  logic [3:0] a = 4'b1001, b = 4'b0110;
  initial `CHK("11.4.12-concatenation-select", ({a, b} >> 4) == 8'b0000_1001)
endmodule
//@rule 11.4.12.1-replication-values
module r_11_4_12_1_replication_values;
  logic [3:0] a = 4'hA; logic c = 1;
  initial `CHK("11.4.12.1-replication-values", ({2{a}} == 8'hAA) && ({3{c}} == 3'b111) && ({2{a, c}} == 10'b10101_10101) && ({1{a}} == 4'hA) && ($bits({4{a}}) == 16))
endmodule
//@rule 11.4.12.1-replication-zero
module r_11_4_12_1_replication_zero;
  logic [3:0] a = 4'hA; logic [7:0] r;
  initial begin r = {a, {0{a}}}; `CHK("11.4.12.1-replication-zero", r == 8'h0A) end
endmodule
//@neg 11.4.12.1-replication-nonconst
module n; int k = 2; logic [3:0] a; logic [7:0] r = {k{a}}; endmodule
//@neg 11.4.12.1-replication-zero-alone
module n; logic [3:0] a; logic [7:0] r = {0{a}}; endmodule
//@neg 11.4.12.1-replication-negative
module n; logic [3:0] a; logic [7:0] r = {-1{a}}; endmodule
//@rule 11.4.12.1-replication-4state-count
module r_11_4_12_1_replication_const_param;
  parameter N = 3; logic [1:0] a = 2'b10; logic [5:0] r;
  initial begin r = {N{a}}; `CHK("11.4.12.1-replication-4state-count", r == 6'b10_10_10) end
endmodule
//@rule 11.4.12.2-string-concat
module r_11_4_12_2_string_concat;
  string a = "ab", b = "cd", r; logic [15:0] v = "xy";
  initial begin r = {a, b}; `CHK("11.4.12.2-string-concat", r == "abcd" && {a, "-", b} == "ab-cd" && {2{a}} == "abab" && {a, v} == "abxy" && {"", a} == "ab") end
endmodule
//@rule 11.4.12.2-string-concat-lhs-mixed
module r_11_4_12_2_string_concat_lhs_mixed;
  string r; logic [7:0] c = "Z"; byte b = 65;
  initial begin r = {c, "q"}; `CHK("11.4.12.2-string-concat-lhs-mixed", r == "Zq" && string'({b, c}) == "AZ") end
endmodule
//@rule 11.4.12.2-string-replication
module r_11_4_12_2_string_replication;
  string a = "xy", r; int n = 3;
  initial begin r = {n{a}}; `CHK("11.4.12.2-string-replication", r == "xyxyxy" && {0{a}} == "") end
endmodule
//@rule 11.4.13-inside
module r_11_4_13_inside;
  int a = 5; logic [3:0] b = 4'b1010, c = 4'b1x10; int arr [3] = '{1, 5, 9};
  initial `CHK("11.4.13-inside", (a inside {1, 5, 7}) && !(a inside {1, 2}) && (a inside {[3:6]}) && !(a inside {[6:9]}) && (a inside {arr}) && (b inside {4'b1?10}) && (b inside {4'b10?0, 4'b0000}) && !(4 inside {arr}) && (c inside {4'b1x10}))
endmodule
//@rule 11.4.13-inside-x-z
module r_11_4_13_inside_x_z;
  logic [3:0] a = 4'b1x10, b = 4'b1010;
  initial `CHK("11.4.13-inside-x-z", ((a inside {4'b1010}) === 1'bx) && ((b inside {4'b1x10}) === 1'b1) && ((b inside {4'b1?10}) === 1'b1) && ((a inside {4'b1010, 4'b1x10}) === 1'b1))
endmodule
//@rule 11.4.13-inside-wildcard-lhs-x
module r_11_4_13_inside_wildcard_lhs_x;
  logic [3:0] a = 4'b1x10;
  initial `CHK("11.4.13-inside-wildcard-lhs-x", (a inside {4'b1?10}) === 1'b1)
endmodule
//@rule 11.4.13-inside-ranges
module r_11_4_13_inside_ranges;
  int a = 5; int lo = 2, hi = 8; real r = 2.5;
  initial `CHK("11.4.13-inside-ranges", (a inside {[lo:hi]}) && !(a inside {[hi:lo]}) && (a inside {[5:5]}) && (a inside {[$:5]}) && (a inside {[5:$]}) && (r inside {[2:3]}) && !(r inside {[3:4]}))
endmodule
//@rule 11.4.13-inside-unpacked-array-elements
module r_11_4_13_inside_unpacked_array_elements;
  int q [$] = '{3, 4}; int a = 4; string s = "x"; string sq [] = '{"a", "x"};
  initial `CHK("11.4.13-inside-unpacked-array-elements", (a inside {q}) && !(5 inside {q}) && (s inside {sq}) && (a inside {1, q}) && !(a inside {1, 2}))
endmodule
//@rule 11.4.13-inside-types-width
module r_11_4_13_inside_types_width;
  logic [3:0] a = 4'hF; logic [7:0] b = 8'h0F; logic signed [3:0] s = -1;
  initial `CHK("11.4.13-inside-types-width", (a inside {b}) && (b inside {a}) && (s inside {8'h0F}) && !(s inside {8'hFF}) && (s inside {-1}))
endmodule
//@rule 11.4.14-streaming
module r_11_4_14_streaming;
  logic [7:0] a = 8'b1100_1010; logic [7:0] r; logic [15:0] w = 16'hABCD; logic [15:0] r16;
  initial begin
    r = {<<{a}}; `CHK("11.4.14-streaming/bit-rev", r == 8'b0101_0011)
    r16 = {<<8{w}}; `CHK("11.4.14-streaming/byte-rev", r16 == 16'hCDAB)
    r16 = {>>8{w}}; `CHK("11.4.14-streaming/left-right", r16 == 16'hABCD)
    r = {<<4{a}}; `CHK("11.4.14-streaming/nibble-rev", r == 8'b1010_1100)
  end
endmodule
//@rule 11.4.14-streaming-lhs
module r_11_4_14_streaming_lhs;
  logic [7:0] a; logic [7:0] b = 8'b1100_1010; logic [15:0] w; logic [15:0] v = 16'hABCD;
  initial begin {<<{a}} = b; {<<8{w}} = v; `CHK("11.4.14-streaming-lhs", a == 8'b0101_0011 && w == 16'hCDAB) end
endmodule
//@rule 11.4.14.1-streaming-concat
module r_11_4_14_1_streaming_concat;
  logic [3:0] a = 4'hA, b = 4'h5; logic [7:0] r;
  initial begin r = {>>{a, b}}; `CHK("11.4.14.1-streaming-concat/a", r == 8'hA5) ; r = {<<4{a, b}}; `CHK("11.4.14.1-streaming-concat/b", r == 8'h5A) ; r = {<<{a, b}}; `CHK("11.4.14.1-streaming-concat/c", r == 8'hA5) end
endmodule
//@rule 11.4.14.2-streaming-generic
module r_11_4_14_2_streaming_generic;
  logic [7:0] a = 8'h12; byte b [2]; bit [15:0] r;
  initial begin
    b = {>>{16'h3456}}; `CHK("11.4.14.2-streaming-generic/a", b[0] == 8'h34 && b[1] == 8'h56) ;
    b = {<<8{16'h3456}}; `CHK("11.4.14.2-streaming-generic/b", b[0] == 8'h56 && b[1] == 8'h34)
  end
endmodule
//@rule 11.4.14.2-streaming-type-slice
module r_11_4_14_2_streaming_type_slice;
  logic [15:0] w = 16'h1234; logic [15:0] r;
  initial begin r = {<<byte{w}}; `CHK("11.4.14.2-streaming-type-slice", r == 16'h3412) end
endmodule
//@rule 11.4.14.3-streaming-as-lvalue-struct
module r_11_4_14_3_streaming_as_lvalue_struct;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t; s_t s; logic [7:0] v = 8'h5A;
  initial begin {>>{s}} = v; `CHK("11.4.14.3-streaming-as-lvalue-struct", s.a == 4'h5 && s.b == 4'hA) end
endmodule
//@rule 11.4.14.3-streaming-unpacked-struct-members
module r_11_4_14_3_streaming_unpacked_struct_members;
  typedef struct { byte a; byte b; } s_t; s_t s; logic [15:0] r;
  initial begin s.a = 8'h12; s.b = 8'h34; r = {>>{s}}; `CHK("11.4.14.3-streaming-unpacked-struct-members", r == 16'h1234) end
endmodule
//@rule 11.4.14.4-streaming-dynamic
module r_11_4_14_4_streaming_dynamic;
  byte q [$]; byte d [];
  initial begin
    q = {>>{16'hABCD}}; d = new[2];
    {>>{d}} = 16'h1234;
    `CHK("11.4.14.4-streaming-dynamic", q.size() == 2 && q[0] == 8'hAB && q[1] == 8'hCD && d[0] == 8'h12 && d[1] == 8'h34)
  end
endmodule
//@rule 11.4.14.4-streaming-dynamic-lhs-resize
module r_11_4_14_4_streaming_dynamic_lhs_resize;
  byte q [$]; 
  initial begin {>>{q}} = 24'h010203; `CHK("11.4.14.4-streaming-dynamic-lhs-resize", q.size() == 3 && q[2] == 3) end
endmodule
//@rule 11.4.14.4-streaming-with
module r_11_4_14_4_streaming_with;
  byte d [4] = '{1, 2, 3, 4}; logic [15:0] r;
  initial begin r = {>>{d with [1 +: 2]}}; `CHK("11.4.14.4-streaming-with", r == 16'h0203) end
endmodule
//@rule 11.5.1-bit-part-select
module r_11_5_1_bit_part_select;
  logic [15:0] v = 16'hABCD; logic [0:15] w = 16'hABCD; int i = 4;
  initial `CHK("11.5.1-bit-part-select", v[3:0] == 4'hD && v[15:12] == 4'hA && v[0] == 1 && w[0] == 1 && w[0:3] == 4'hA && v[i +: 4] == 4'hC && v[i-1 -: 4] == 4'hD && w[i +: 4] == 4'hB)
endmodule
//@rule 11.5.1-bit-select-x
module r_11_5_1_bit_select_x;
  logic [7:0] v = 8'hFF; logic [3:0] i = 4'bx; int j = 8; int k = -1; logic r;
  initial `CHK("11.5.1-bit-select-x", (v[i] === 1'bx) && (v[j] === 1'bx) && (v[k] === 1'bx) && (v[7] === 1'b1))
endmodule
//@rule 11.5.1-part-select-oob
module r_11_5_1_part_select_oob;
  logic [7:0] v = 8'hFF; int s = 6; int t = -2;
  initial `CHK("11.5.1-part-select-oob", (v[s +: 4] === 4'bxx11) && (v[t +: 4] === 4'b11xx) && (v[10 +: 2] === 2'bxx))
endmodule
//@rule 11.5.1-part-select-write-oob
module r_11_5_1_part_select_write_oob;
  logic [7:0] v = 8'h00; int s = 6;
  initial begin v[s +: 4] = 4'hF; `CHK("11.5.1-part-select-write-oob", v == 8'hC0) end
endmodule
//@rule 11.5.1-select-signed-result
module r_11_5_1_select_signed_result;
  logic signed [7:0] s = -1; logic [7:0] r;
  initial begin r = s[3:0]; `CHK("11.5.1-select-signed-result", r == 8'h0F && s[3:0] > 0 && s[0] == 1) end
endmodule
//@rule 11.5.2-array-addressing
module r_11_5_2_array_addressing;
  int a [4] = '{1, 2, 3, 4}; int m [2][3]; logic [7:0] mem [4]; int i = 2;
  initial begin
    m[1][2] = 7; mem[i] = 8'hA5; mem[i][3:0] = 4'h3;
    `CHK("11.5.2-array-addressing", a[i] == 3 && a[i + 1] == 4 && m[1][2] == 7 && mem[2] == 8'hA3 && mem[2][7:4] == 4'hA && a[a[0]] == 2)
  end
endmodule
//@rule 11.5.2-array-oob-x
module r_11_5_2_array_oob_x;
  logic [7:0] mem [4]; int a [4] = '{1, 2, 3, 4}; logic [2:0] i = 3'bx; int j = 4; logic [7:0] r; int ri;
  initial begin r = mem[j]; ri = a[i]; `CHK("11.5.2-array-oob-x", r === 8'bx && ri == 0) end
endmodule
//@rule 11.5.3-longest-static-prefix
module r_11_5_3_longest_static_prefix;
  int a [4]; int i = 1; int n = 0;
  always @(a[2]) n++;
  initial begin #1 a[i] = 5; #1 a[2] = 6; #1 `CHK("11.5.3-longest-static-prefix", n == 1) end
endmodule
//@rule 11.5.3-longest-static-prefix-nonconst
module r_11_5_3_longest_static_prefix_nonconst;
  int a [4]; int i = 0; int n = 0;
  always @(a[i]) n++;
  initial begin #1 a[0] = 1; #1 i = 1; #1 a[1] = 2; #1 `CHK("11.5.3-longest-static-prefix-nonconst", n >= 2) end
endmodule
//@rule 11.6.1-expr-bit-length
module r_11_6_1_expr_bit_length;
  logic [3:0] a = 4'hF, b = 4'hF; logic [7:0] r; logic [4:0] c;
  initial begin
    r = a + b; c = a + b;
    `CHK("11.6.1-expr-bit-length", r == 8'h1E && c == 5'h1E && $bits(a + b) == 4 && $bits(a + 8'd1) == 8 && $bits(a == b) == 1 && $bits({a, b}) == 8 && $bits(a << 1) == 4 && $bits(a ** 2) == 4 && $bits(a ? b : 8'd0) == 8 && $bits(&a) == 1 && $bits(a[2:0]) == 3 && $bits(a && b) == 1 && $bits(a >> 8'd1) == 4 && $bits(-a) == 4 && $bits(~a) == 4)
  end
endmodule
//@rule 11.6.1-expr-bit-length-self-determined-operands
module r_11_6_1_expr_bit_length_sdo;
  logic [3:0] a = 4'hF; logic [7:0] sh = 8'd1; logic [11:0] r;
  initial begin r = a << sh; `CHK("11.6.1-expr-bit-length-self-determined-operands", r == 12'h01E && (a << sh) == 4'hE) end
endmodule
//@rule 11.6.2-example-add-shift
module r_11_6_2_example_add_shift;
  logic [3:0] a, b; logic [15:0] r1, r2;
  initial begin
    a = 4'h9; b = 4'h9;
    r1 = (a + b) >> 1; r2 = (a + b + 0) >> 1;
    `CHK("11.6.2-example-add-shift", r1 == 16'h9 && r2 == 16'h9)
  end
endmodule
//@rule 11.6.3-example-self-determined
module r_11_6_3_example_self_determined;
  logic [3:0] a = 4'hF; logic [4:0] r; logic [3:0] b;
  initial begin r = ~a + 5'd1; b = ~a; `CHK("11.6.3-example-self-determined", r == 5'h11 && b == 4'h0 && ((~a) + 5'd1) == 5'h11) end
endmodule
//@rule 11.6.3-example-x-z
module r_11_6_3_x_z_numeric;
  logic [3:0] a = 4'b1010; logic [4:0] r;
  initial begin r = {1'b0, a} + 5'bx; `CHK("11.6.3-example-x-z", r === 5'bxxxxx) end
endmodule
//@rule 11.7-signed-expressions
module r_11_7_signed_expressions;
  logic signed [3:0] s = -2; logic [3:0] u = 4'd2; logic signed [7:0] r; int i;
  initial begin
    `CHK("11.7-signed-expressions", ((s * s) == 4) && ((s * u) == 4'd12) && (($signed(u) * s) == -4) && ($unsigned(s) == 4'd14) && ((s + 4'sd1) == -1) && ((s > u) === 1'b1) && ((s > $signed(u)) === 1'b0) && (s >>> 1) == -1 && ((u >>> 1) == 4'd1))
  end
endmodule
//@rule 11.7-signed-expressions-literal
module r_11_7_signed_expressions_literal;
  logic signed [3:0] s = 4'sb1111;
  initial `CHK("11.7-signed-expressions-literal", (s == -1) && (4'sb1111 == -1) && (4'b1111 != -1) && ((s + 0) == -1) && ((s + 0) < 0) && (4'sb1111 < 0) && (4'b1111 > 0) && (32'sd1 - 2 < 0) && (1 - 2 < 0))
endmodule
//@rule 11.7-signed-expressions-sign-ext
module r_11_7_signed_expressions_sign_ext;
  logic signed [3:0] s = -1; logic [3:0] u = 4'hF; logic signed [7:0] r1; logic [7:0] r2, r3;
  initial begin r1 = s; r2 = s; r3 = u; `CHK("11.7-signed-expressions-sign-ext", r1 == -1 && r2 == 8'hFF && r3 == 8'h0F && ({4'b0, s} == 8'h0F) && ((s + 8'sd0) == -1) && ((u + 8'sd0) == 8'sd15)) end
endmodule
//@rule 11.7-signed-expressions-mixed-unsigned-poisons
module r_11_7_signed_expressions_mixed_poisons;
  logic signed [3:0] s = -1; logic [3:0] u = 4'd0; logic [7:0] r;
  initial begin r = s + u; `CHK("11.7-signed-expressions-mixed-unsigned-poisons", r == 8'h0F && ((s + u) > 0)) end
endmodule
//@rule 11.7-signed-expressions-ternary
module r_11_7_signed_expressions_ternary;
  logic signed [3:0] s = -1; logic [3:0] u = 4'hF; logic c = 1; logic [7:0] r;
  initial begin r = c ? s : u; `CHK("11.7-signed-expressions-ternary", r == 8'h0F) end
endmodule
//@rule 11.8.1-expression-types
module r_11_8_1_expression_types;
  logic signed [3:0] s = -1; logic [3:0] u = 4'hF; logic signed [7:0] t = -1;
  initial `CHK("11.8.1-expression-types", ((s < u) === 1'b0) && ((s < $signed(u)) === 1'b0) && ((s == t) === 1'b1) && ((s == u) === 1'b0 || (s == u) === 1'b1) && ($signed(u) == s))
endmodule
//@rule 11.8.1-expression-types-concat-select-unsigned
module r_11_8_1_expression_types_unsigned_ops;
  logic signed [3:0] s = -1; logic signed [7:0] t = -1;
  initial `CHK("11.8.1-expression-types-concat-select-unsigned", ({s} > 0) && (s[3:0] > 0) && (s[0] > 0) && ({2{s}} > 0) && ((&s) == 1'b1) && ((s == t) === 1'b1))
endmodule
//@rule 11.8.1-expression-types-real
module r_11_8_1_expression_types_real;
  real r = -1.5; integer i = 1;
  initial `CHK("11.8.1-expression-types-real", (r + i == -0.5) && (r < 0))
endmodule
//@rule 11.8.2-evaluation-steps
module r_11_8_2_evaluation_steps;
  logic [3:0] a = 4'hF, b = 4'h1; logic [7:0] r; logic signed [7:0] s;
  initial begin r = a + b; s = a + b; `CHK("11.8.2-evaluation-steps", r == 8'h10 && s == 16 && (a + b + 4'd0) == 4'd0 && (a + b) == 16) end
endmodule
//@rule 11.8.3-assignment-evaluation
module r_11_8_3_assignment_evaluation;
  logic signed [3:0] s = -1; logic [7:0] r; logic signed [7:0] t; logic [3:0] u = 4'hF;
  initial begin r = s + u; t = s + 4'sd0; `CHK("11.8.3-assignment-evaluation", r == 8'h1E && t == -1) end
endmodule
//@rule 11.8.4-signed-xz-ext-msb
module r_11_8_4_signed_xz_ext_msb;
  logic signed [3:0] a = 4'bx101; logic signed [3:0] b = 4'bz101; logic signed [7:0] ra, rb;
  initial begin ra = a; rb = b; `CHK("11.8.4-signed-xz-ext-msb", ra === 8'bxxxx_x101 && rb === 8'bzzzz_z101) end
endmodule
//@rule 11.8.4-signed-xz-msb-known
module r_11_8_4_signed_xz_msb_known;
  logic signed [3:0] a = 4'b1x01; logic signed [7:0] ra;
  initial begin ra = a; `CHK("11.8.4-signed-xz-msb-known", ra === 8'b1111_1x01) end
endmodule
//@rule 11.9-tagged-union-expr
module r_11_9_tagged_union_expr;
  typedef union tagged { int I; real R; void N; } u_t; u_t u;
  bit ok_i, ok_r;
  // `matches` is legal only in a cond_predicate (12.6), not as an operand of `&&` or `!`
  initial begin
    u = tagged I 5; ok_i = 0; ok_r = 0;
    if (u matches tagged I) ok_i = 1;
    if (u matches tagged R) ok_r = 1;
    `CHK("11.9-tagged-union-expr", ok_i && !ok_r && u.I == 5)
  end
endmodule
//@rule 11.10-string-literal-expr
module r_11_10_string_literal_expr;
  logic [8*3-1:0] s = "abc"; logic [7:0] c = "A";
  initial `CHK("11.10-string-literal-expr", s == "abc" && c == 8'h41 && ("abc" == 24'h616263) && ("a" < "b") && ($bits("hello") == 40) && {"a", "b"} == "ab" && ("ab" + 1) == 16'h6163 && ("ab" >> 8) == 16'h0061)
endmodule
//@rule 11.10.1-string-literal-ops
module r_11_10_1_string_literal_ops;
  logic [8*5:1] a = "hello"; logic [8*5:1] b;
  initial begin
    b = a; a = {a[8*4:1], "!"}; 
    `CHK("11.10.1-string-literal-ops", b == "hello" && a == "ello!" && (a != b) && a[8*5:8*4+1] == "e")
  end
endmodule
//@rule 11.10.1-string-literal-ops-concat-pad
module r_11_10_1_string_literal_ops_concat_pad;
  logic [8*8:1] s = "Hello"; logic [8*6:1] r;
  initial begin r = {s[8*3:1], "!!!"}; `CHK("11.10.1-string-literal-ops-concat-pad", r == "llo!!!" && s == 64'h0000_0048_656c_6c6f) end
endmodule
//@rule 11.10.2-string-padding
module r_11_10_2_string_padding;
  logic [8*10:1] s1, s2; logic [8*5:1] s3;
  initial begin
    s1 = "Hello"; s2 = "Hello "; s3 = "Hello World";
    `CHK("11.10.2-string-padding", s1 == 80'h0000000000_48656c6c6f && s2 == 80'h000000_48656c6c6f20 && s3 == "World" && s1 != s2)
  end
endmodule
//@rule 11.10.3-empty-string
module r_11_10_3_empty_string;
  logic [15:0] v = "";
  string s = "";
  initial `CHK("11.10.3-empty-string", v == 16'h0 && s.len() == 0 && $bits("") == 8 && "" == 8'h00 && ("" == s) && {"", "a"} == "a")
endmodule
//@rule 11.11-min-typ-max
module r_11_11_min_typ_max;
  logic a = 0; wire #(1:2:3) w = a;
  initial begin #5 a = 1; #1.5 `CHK("11.11-min-typ-max/a", w !== 1) ; #1 `CHK("11.11-min-typ-max/b", w === 1) end
endmodule
//@rule 11.11-min-typ-max-const-expr
module r_11_11_min_typ_max_const_expr;
  parameter MN = 1, TY = 2, MX = 3;
  logic a = 0; wire #(MN:TY:MX) w = a;
  initial begin #5 a = 1; #1.5 `CHK("11.11-min-typ-max-const-expr/a", w !== 1) ; #1 `CHK("11.11-min-typ-max-const-expr/b", w === 1) end
endmodule
//@rule 11.11-min-typ-max-in-expr
module r_11_11_min_typ_max_in_expr;
  int a;
  initial begin a = (1:2:3); `CHK("11.11-min-typ-max-in-expr", a == 2) end
endmodule
//@rule 11.11-min-typ-max-rise-fall
module r_11_11_min_typ_max_rise_fall;
  logic a = 0; wire #(1:2:3, 4:5:6) w = a; logic r1, r2, f1, f2;
  initial begin
    #5 a = 1; #1 r1 = w; #2 r2 = w; #5 a = 0; #4 f1 = w; #2 f2 = w;
    `CHK("11.11-min-typ-max-rise-fall", r1 !== 1 && r2 === 1 && f1 === 1 && f2 === 0)
  end
endmodule
//@rule 11.12-let
module r_11_12_let;
  let add(a, b) = a + b;
  let inc(x, y = 1) = x + y;
  let konst = 42;
  logic [3:0] u = 4'hF; int r;
  initial begin r = add(1, 2); `CHK("11.12-let", r == 3 && inc(5) == 6 && inc(5, 2) == 7 && konst == 42 && add(u, 1) == 16) end
endmodule
//@rule 11.12-let-typed
module r_11_12_let_typed;
  let m(logic [7:0] a, logic [7:0] b) = a > b ? a : b;
  let neg(int x) = -x;
  initial `CHK("11.12-let-typed", m(8'd3, 8'd9) == 9 && neg(4) == -4 && m(300, 2) == 8'd44)
endmodule
//@rule 11.12-let-untyped-context
module r_11_12_let_untyped_context;
  let sum3(a, b, c) = a + b + c;
  logic [3:0] x = 4'hF; logic [7:0] y; 
  initial begin y = sum3(x, x, x); `CHK("11.12-let-untyped-context", y == 8'h2D) end
endmodule
//@rule 11.12-let-scope
module r_11_12_let_scope;
  int v = 10;
  let get = v;
  initial begin int v = 20; `CHK("11.12-let-scope", get == 10) end
endmodule
//@rule 11.12-let-local-var-capture-time
module r_11_12_let_local_var_capture;
  int base = 1;
  let plus(x) = x + base;
  int r;
  initial begin base = 5; r = plus(2); `CHK("11.12-let-local-var-capture-time", r == 7) end
endmodule
//@rule 11.12-let-in-package
package lrmA_letpk; let twice(x) = 2 * x; endpackage
module r_11_12_let_in_package;
  import lrmA_letpk::*;
  initial `CHK("11.12-let-in-package", twice(4) == 8)
endmodule
