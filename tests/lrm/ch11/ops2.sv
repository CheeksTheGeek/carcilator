`include "chk.svh"
//@rule 11.4.3-power-table
module r_11_4_3_power_table;
  integer m2 = -2, m1 = -1, z = 0, o = 1, t = 2, n1 = -1, n2 = -2, n3 = -3, p3 = 3, p2 = 2, zz = 0, e40 = 40, b3 = 3, h = 100;
  logic [127:0] big; logic signed [7:0] s8 = -3;
  initial begin
    `CHK("11.4.3-power-table/lt-1-pos-odd", (m2 ** p3) == -8)
    `CHK("11.4.3-power-table/lt-1-pos-even", (m2 ** p2) == 4)
    `CHK("11.4.3-power-table/lt-1-neg", (m2 ** n1) == 0)
    `CHK("11.4.3-power-table/lt-1-zero", (m2 ** zz) == 1)
    `CHK("11.4.3-power-table/eq-1-pos-odd", (m1 ** p3) == -1)
    `CHK("11.4.3-power-table/eq-1-pos-even", (m1 ** p2) == 1)
    `CHK("11.4.3-power-table/eq-1-neg-odd", (m1 ** n1) == -1)
    `CHK("11.4.3-power-table/eq-1-neg-even", (m1 ** n2) == 1)
    `CHK("11.4.3-power-table/eq-1-neg-odd3", (m1 ** n3) == -1)
    `CHK("11.4.3-power-table/zero-pos", (z ** p3) == 0)
    `CHK("11.4.3-power-table/zero-zero", (z ** zz) == 1)
    `CHK("11.4.3-power-table/zero-neg", (z ** n1) === 32'bx)
    `CHK("11.4.3-power-table/one-neg", (o ** n3) == 1)
    `CHK("11.4.3-power-table/gt-1-neg", (t ** n1) == 0)
    `CHK("11.4.3-power-table/gt-1-neg2", (t ** n2) == 0)
    `CHK("11.4.3-power-table/gt-1-zero", (t ** zz) == 1)
    `CHK("11.4.3-power-table/literal-neg-exp", (2 ** -3'sb1) == 0)
    `CHK("11.4.3-power-table/literal-zero-neg", (0 ** -1) === 32'bx)
    `CHK("11.4.3-power-table/wrap32", (b3 ** e40) == 689956897)
    big = 2 ** h;
    `CHK("11.4.3-power-table/context-width", big === (128'd1 << 100))
    `CHK("11.4.3-power-table/signed8-wrap", (s8 ** 5) === 8'sd13)
    `CHK("11.4.3-power-table/signed8-odd", (s8 ** 3) === -8'sd27)
    `CHK("11.4.3-power-table/mod-neg-first", (-4'd12 % 3) == 1)
  end
endmodule
//@rule 11.4.3-div-overflow
module r_11_4_3_div_overflow;
  logic signed [7:0] m = -128, n = -1, r;
  int mi = 32'sh8000_0000, ni = -1;
  longint ml = 64'sh8000_0000_0000_0000, nl = -1;
  initial begin
    r = m / n; `CHK("11.4.3-div-overflow/s8-div", r === -8'sd128)
    r = m % n; `CHK("11.4.3-div-overflow/s8-mod", r === 8'sd0)
    `CHK("11.4.3-div-overflow/int-div", (mi / ni) == mi)
    `CHK("11.4.3-div-overflow/int-mod", (mi % ni) == 0)
    `CHK("11.4.3-div-overflow/longint-div", (ml / nl) == ml)
    `CHK("11.4.3-div-overflow/longint-mod", (ml % nl) == 0)
    `CHK("11.4.3-div-overflow/neg-trunc", (-7 / 2) == -3 && (7 / -2) == -3 && (-7 % 2) == -1 && (7 % -2) == 1)
    `CHK("11.4.3-div-overflow/neg-minus-neg", (-7 / -2) == 3 && (-7 % -2) == -1)
  end
endmodule
//@rule 11.4.10-shift-corner
module r_11_4_10_shift_corner;
  logic [7:0] u = 8'hA5; logic signed [7:0] s = 8'hA5; logic [2:0] xa = 3'bx01; integer big = 100; logic [7:0] r8; logic signed [7:0] rs8;
  logic [39:0] amt40 = 40'h1_0000_0000; logic [63:0] amt64 = 64'h1_0000_0000; logic [63:0] ones64 = '1; logic [4:0] zero5 = 0;
  initial begin
    `CHK("11.4.10-shift-corner/shl-width", (u << 8) === 8'h00)
    `CHK("11.4.10-shift-corner/shl-7", (u << 7) === 8'h80)
    `CHK("11.4.10-shift-corner/shr-width", (u >> 8) === 8'h00)
    rs8 = s >>> 8; `CHK("11.4.10-shift-corner/ashr-width", rs8 === 8'hFF)
    rs8 = s >>> big; `CHK("11.4.10-shift-corner/ashr-big", rs8 === 8'hFF)
    rs8 = s >> big; `CHK("11.4.10-shift-corner/lshr-big", rs8 === 8'h00)
    rs8 = 8'sh5A >>> big; `CHK("11.4.10-shift-corner/ashr-pos-big", rs8 === 8'h00)
    `CHK("11.4.10-shift-corner/shl-x-amount", (u << xa) === 8'bxxxx_xxxx)
    `CHK("11.4.10-shift-corner/shr-x-amount", (u >> xa) === 8'bxxxx_xxxx)
    rs8 = s >>> xa; `CHK("11.4.10-shift-corner/ashr-x-amount", rs8 === 8'bxxxx_xxxx)
    `CHK("11.4.10-shift-corner/shl-z-amount", (u << 3'bz00) === 8'bxxxx_xxxx)
    `CHK("11.4.10-shift-corner/shl-x-value", (4'b1x01 << 1) === 4'bx010)
    `CHK("11.4.10-shift-corner/shr-x-value", (4'b1x01 >> 1) === 4'b01x0)
    `CHK("11.4.10-shift-corner/ashr-x-value-signed", (4'sb1x01 >>> 1) === 4'sb11x0)
    `CHK("11.4.10-shift-corner/ashr-x-signbit", (4'sbx001 >>> 2) === 4'sbxxx0)
    `CHK("11.4.10-shift-corner/amt40-high-bit", (u << amt40) === 8'h00)
    `CHK("11.4.10-shift-corner/amt64-high-bit", (u >> amt64) === 8'h00)
    `CHK("11.4.10-shift-corner/amt64-all-ones", (u << ones64) === 8'h00)
    rs8 = s >>> amt64; `CHK("11.4.10-shift-corner/ashr-amt64-high-bit", rs8 === 8'hFF)
    `CHK("11.4.10-shift-corner/amt-zero", (u << zero5) === u && (u >> zero5) === u)
    `CHK("11.4.10-shift-corner/int-1-shl-31", (1 << 31) == 32'sh8000_0000 && (1 << 32) == 0)
    `CHK("11.4.10-shift-corner/neg-lshr", (-8 >> 1) == 2147483644)
    `CHK("11.4.10-shift-corner/neg-ashr", (-8 >>> 1) == -4)
  end
endmodule
//@rule 11.4.7-logical-x
module r_11_4_7_logical_x;
  initial begin
    `CHK("11.4.7-logical-x/and-xvec", (4'b0x00 && 1'b1) === 1'bx)
    `CHK("11.4.7-logical-x/and-known-one-bit", (4'b0x10 && 1'b1) === 1'b1)
    `CHK("11.4.7-logical-x/not-xvec", (!4'b0x00) === 1'bx)
    `CHK("11.4.7-logical-x/not-known-one-bit", (!4'b0x10) === 1'b0)
    `CHK("11.4.7-logical-x/or-x-one", (4'bx || 1'b1) === 1'b1)
    `CHK("11.4.7-logical-x/and-zero-x", (4'b0 && 1'bx) === 1'b0)
    `CHK("11.4.7-logical-x/and-x-one", (1'bx && 1'b1) === 1'bx)
    `CHK("11.4.7-logical-x/or-z-zero", (1'bz || 1'b0) === 1'bx)
    `CHK("11.4.7-logical-x/impl-x-zero", (1'bx -> 1'b0) === 1'bx)
    `CHK("11.4.7-logical-x/impl-zero-x", (1'b0 -> 1'bx) === 1'b1)
    `CHK("11.4.7-logical-x/impl-x-one", (1'bx -> 1'b1) === 1'b1)
    `CHK("11.4.7-logical-x/equiv-x", (1'bx <-> 1'b1) === 1'bx)
    `CHK("11.4.7-logical-x/result-width", $bits(4'b0x00 && 8'hFF) == 1)
  end
endmodule
//@rule 11.4.8-bitwise-xz-tables
module r_11_4_8_bitwise_xz_tables;
  initial begin
    `CHK("11.4.8-bitwise-xz-tables/xor-z-1", (1'bz ^ 1'b1) === 1'bx)
    `CHK("11.4.8-bitwise-xz-tables/and-z-0", (1'bz & 1'b0) === 1'b0)
    `CHK("11.4.8-bitwise-xz-tables/and-z-1", (1'bz & 1'b1) === 1'bx)
    `CHK("11.4.8-bitwise-xz-tables/or-z-1", (1'bz | 1'b1) === 1'b1)
    `CHK("11.4.8-bitwise-xz-tables/or-z-0", (1'bz | 1'b0) === 1'bx)
    `CHK("11.4.8-bitwise-xz-tables/not-z", (~1'bz) === 1'bx)
    `CHK("11.4.8-bitwise-xz-tables/xnor-x-x", (1'bx ~^ 1'bx) === 1'bx)
    `CHK("11.4.8-bitwise-xz-tables/xnor-0-0", (1'b0 ~^ 1'b0) === 1'b1)
    `CHK("11.4.8-bitwise-xz-tables/xnor-1-0", (1'b1 ^~ 1'b0) === 1'b0)
    `CHK("11.4.8-bitwise-xz-tables/vector", (4'b01xz & 4'b1111) === 4'b01xx && (4'b01xz | 4'b0000) === 4'b01xx && (4'b01xz ^ 4'b1111) === 4'b10xx)
    `CHK("11.4.8-bitwise-xz-tables/vector-mixed", (4'b0011 & 4'bxzxz) === 4'b00xx && (4'b0011 | 4'bxzxz) === 4'bxx11)
  end
endmodule
//@rule 11.4.5-eq-x-corners
module r_11_4_5_eq_x_corners;
  initial begin
    `CHK("11.4.5-eq-x-corners/eq-unknown", (4'b1x00 == 4'b1x00) === 1'bx)
    `CHK("11.4.5-eq-x-corners/eq-known-differ", (4'b1x00 == 4'b0x00) === 1'b0)
    `CHK("11.4.5-eq-x-corners/neq-known-differ", (4'b1x00 != 4'b0x00) === 1'b1)
    `CHK("11.4.5-eq-x-corners/neq-unknown", (4'b1x00 != 4'b1x00) === 1'bx)
    `CHK("11.4.5-eq-x-corners/caseeq-x", (4'b1x0z === 4'b1x0z) === 1'b1 && (4'b1x0z === 4'b1x0x) === 1'b0 && (4'b1x0z !== 4'b1x0x) === 1'b1)
    `CHK("11.4.5-eq-x-corners/rel-x", (4'b1x00 < 4'd5) === 1'bx && (4'b1x00 >= 4'd5) === 1'bx)
    `CHK("11.4.5-eq-x-corners/wild-lhs-x-rhs-x", (4'b1x00 ==? 4'b1x00) === 1'b1)
    `CHK("11.4.5-eq-x-corners/wild-lhs-x-rhs-known", (4'b1x00 ==? 4'b1100) === 1'bx)
    `CHK("11.4.5-eq-x-corners/wild-known-differ", (4'b0x00 ==? 4'b1x00) === 1'b0)
    `CHK("11.4.5-eq-x-corners/wild-neq", (4'b1x00 !=? 4'b1x00) === 1'b0 && (4'b0100 !=? 4'b1z00) === 1'b1)
    `CHK("11.4.5-eq-x-corners/wild-z-rhs", (4'b1010 ==? 4'b1z1z) === 1'b1)
    `CHK("11.4.5-eq-x-corners/mixed-sign-unsigned", (4'sb1111 == 8'b1111_1111) === 1'b0)
    `CHK("11.4.5-eq-x-corners/mixed-sign-both-signed", (4'sb1111 == 8'sb1111_1111) === 1'b1)
    `CHK("11.4.5-eq-x-corners/int-vs-unsigned32", (-1 == 32'hFFFF_FFFF) === 1'b1)
    `CHK("11.4.5-eq-x-corners/rel-mixed-unsigned", (-4'sd1 < 4'd1) === 1'b0 && (-1 < 32'd0) === 1'b0 && (-1 > 0) === 1'b0)
    `CHK("11.4.5-eq-x-corners/rel-signed", (-4'sd1 < 4'sd1) === 1'b1)
  end
endmodule
//@rule 11.4.11-cond-merge-wide
module r_11_4_11_cond_merge_wide;
  logic [129:0] a = {65{2'b10}}, b = {65{2'b11}}; logic [7:0] r8; logic [3:0] r4; logic cx = 1'bx, cz = 1'bz;
  initial begin
    `CHK("11.4.11-cond-merge-wide/wide", (cx ? a : b) === {65{2'b1x}})
    `CHK("11.4.11-cond-merge-wide/wide-z-cond", (cz ? a : b) === {65{2'b1x}})
    `CHK("11.4.11-cond-merge-wide/equal-operands", (cx ? a : a) === a)
    r8 = cx ? 8'b1100_1100 : 8'b1010_1010; `CHK("11.4.11-cond-merge-wide/byte", r8 === 8'b1xx0_1xx0)
    r4 = cz ? 4'b1z0z : 4'b1z1z; `CHK("11.4.11-cond-merge-wide/z-z-is-x", r4 === 4'b1xxx)
    r4 = cx ? 4'b1x00 : 4'b1x00; `CHK("11.4.11-cond-merge-wide/x-equal", r4 === 4'b1x00)
    r4 = (4'b00x0 ? 4'b1111 : 4'b1010); `CHK("11.4.11-cond-merge-wide/vec-cond-x", r4 === 4'b1x1x)
    r4 = (4'b01x0 ? 4'b1111 : 4'b1010); `CHK("11.4.11-cond-merge-wide/vec-cond-known-one", r4 === 4'b1111)
    `CHK("11.4.11-cond-merge-wide/signed-ext", (cx ? 4'sb1000 : 4'sb1000) === 4'sb1000)
  end
endmodule
//@rule 11.4.13-inside-extra
module r_11_4_13_inside_extra;
  int a = 7; int na = -7; real ra = 7.0; real tol = 2.5; int t4 = 4, t5 = 5, t9 = 9, t10 = 10; real r1 = 5.25, r2 = 8.75, r3 = 8.76; string s = "b", s2 = "q"; bit [3:0] u0 = 0, u15 = 15; int lo = -100;
  logic [2:0] zlhs = 3'bz11, k1 = 3'b1x1, k0 = 3'b0x1, k5 = 3'b101;
  initial begin
    `CHK("11.4.13-inside-extra/abs-tol", (a inside {[5 +/- 2]}) && !(a inside {[10 +/- 2]}) && (a inside {[9 +/- 2]}))
    `CHK("11.4.13-inside-extra/rel-tol", (a inside {[10 +%- 50]}) && !(a inside {[20 +%- 50]}))
    `CHK("11.4.13-inside-extra/tol-integral-trunc", !(5 inside {[7 +%- 25]}) && (6 inside {[7 +%- 25]}) && (8 inside {[7 +%- 25]}) && !(9 inside {[7 +%- 25]}))
    `CHK("11.4.13-inside-extra/tol-negative-A", (-8 inside {[-7 +%- 25]}) && (-6 inside {[-7 +%- 25]}) && !(-9 inside {[-7 +%- 25]}) && !(-5 inside {[-7 +%- 25]}))
    `CHK("11.4.13-inside-extra/tol-real", (r1 inside {[ra +%- 25]}) && (r2 inside {[ra +%- 25]}) && !(r3 inside {[ra +%- 25]}))
    `CHK("11.4.13-inside-extra/strings", (s inside {["a":"c"]}) && !(s2 inside {["a":"c"]}) && (s inside {"b", "x"}) && !(s2 inside {"b", "x"}))
    `CHK("11.4.13-inside-extra/z-lhs-unknown", (zlhs inside {3'b1?1, 3'b011}) === 1'bx)
    `CHK("11.4.13-inside-extra/wild-hit", (k5 inside {3'b1?1}) === 1'b1)
    `CHK("11.4.13-inside-extra/lhs-x-wild-hit", (k1 inside {3'b1?1}) === 1'b1)
    `CHK("11.4.13-inside-extra/lhs-x-known-rhs", (k1 inside {3'b101}) === 1'bx)
    `CHK("11.4.13-inside-extra/lhs-x-mismatch", (k0 inside {3'b1?1}) === 1'b0)
    // (non-constant operands: slang folds a constant `7 +/- 2.5` itself and rounds the offset)
    `CHK("11.4.13-inside-extra/tol-real-offset-truncates", !(t4 inside {[a +/- tol]}) && (t5 inside {[a +/- tol]}) && (t9 inside {[a +/- tol]}) && !(t10 inside {[a +/- tol]}))
    `CHK("11.4.13-inside-extra/dollar-signed", (lo inside {[$:5]}) && !(lo inside {[5:$]}))
    `CHK("11.4.13-inside-extra/dollar-unsigned", (u0 inside {[$:5]}) && (u15 inside {[5:$]}) && !(u15 inside {[$:5]}))
    `CHK("11.4.13-inside-extra/result-1bit", $bits(a inside {1, 2}) == 1)
    `CHK("11.4.13-inside-extra/empty-range", !(a inside {[8:7]}))
    `CHK("11.4.13-inside-extra/real-singular", (ra inside {7.0, 1.0}) && !(ra inside {6.5}))
  end
endmodule
//@rule 11.4.1-assign-ops-shifts
module r_11_4_1_assign_ops_shifts;
  logic signed [7:0] s = -4; logic [7:0] u = 8'h80; logic [3:0] a = 4'hF; logic signed [7:0] s2 = 8'sd3; logic [7:0] bx = 8'b1x0z_1010;
  int i = 5;
  initial begin
    s >>>= 1; `CHK("11.4.1-assign-ops-shifts/ashr-signed", s === -8'sd2)
    u >>>= 1; `CHK("11.4.1-assign-ops-shifts/ashr-unsigned-is-logical", u === 8'h40)
    s <<<= 2; `CHK("11.4.1-assign-ops-shifts/ashl", s === -8'sd8)
    a += 8'h01; `CHK("11.4.1-assign-ops-shifts/narrow-lhs-wrap", a === 4'h0)
    a -= 1; `CHK("11.4.1-assign-ops-shifts/narrow-lhs-sub", a === 4'hF)
    a *= 8'd3; `CHK("11.4.1-assign-ops-shifts/narrow-lhs-mul", a === 4'hD)
    a /= 2; `CHK("11.4.1-assign-ops-shifts/div", a === 4'h6)
    a %= 4; `CHK("11.4.1-assign-ops-shifts/mod", a === 4'h2)
    a ^= 4'b0110; a |= 4'b1000; a &= 4'b1110; `CHK("11.4.1-assign-ops-shifts/bitwise", a === 4'b1100)
    bx += 1; `CHK("11.4.1-assign-ops-shifts/x-add", bx === 8'bxxxx_xxxx)
    s2 <<= 3'bx; `CHK("11.4.1-assign-ops-shifts/shift-by-x", s2 === 8'bxxxx_xxxx)
    i -= 10; `CHK("11.4.1-assign-ops-shifts/neg", i == -5)
    i %= 3; `CHK("11.4.1-assign-ops-shifts/neg-mod", i == -2)
  end
endmodule
//@rule 11.8-cast-conversions
module r_11_8_cast_conversions;
  real r25 = 2.5, rm25 = -2.5, r24 = 2.4, rm05 = -0.5; logic signed [3:0] s4 = 4'b1000; logic [3:0] u4 = 4'b1000; bit [3:0] b4;
  int i;
  initial begin
    `CHK("11.8-cast-conversions/int-round-half-up", int'(r25) == 3)
    `CHK("11.8-cast-conversions/int-round-half-neg", int'(rm25) == -3)
    `CHK("11.8-cast-conversions/int-round-down", int'(r24) == 2)
    `CHK("11.8-cast-conversions/int-round-neg-half", int'(rm05) == -1)
    i = r25; `CHK("11.8-cast-conversions/assign-round", i == 3)
    i = rm25; `CHK("11.8-cast-conversions/assign-round-neg", i == -3)
    b4 = 17.6; `CHK("11.8-cast-conversions/real-to-narrow", b4 == 4'd2)
    `CHK("11.8-cast-conversions/byte-trunc", byte'(300) == 44)
    `CHK("11.8-cast-conversions/size-trunc", 4'(5'b11111) === 4'b1111)
    `CHK("11.8-cast-conversions/size-signext", 8'(s4) === 8'b1111_1000)
    `CHK("11.8-cast-conversions/size-zeroext", 8'(u4) === 8'b0000_1000)
    `CHK("11.8-cast-conversions/signed-cast", signed'(u4) == -8)
    `CHK("11.8-cast-conversions/unsigned-cast", unsigned'(-4'sd1) == 15)
    `CHK("11.8-cast-conversions/dollar-signed", $signed(u4) < 0)
    `CHK("11.8-cast-conversions/dollar-unsigned", $unsigned(s4) == 8)
    `CHK("11.8-cast-conversions/real-cast", real'(3) == 3.0)
    `CHK("11.8-cast-conversions/shortreal-cast", shortreal'(0.1) != 0.1)
    `CHK("11.8-cast-conversions/bit-cast-trunc", bit'(2'b10) == 1'b0)
    `CHK("11.8-cast-conversions/longint-neg", longint'(-1) < 0)
    // $rtoi truncates toward zero (20.5), unlike the casts above that round
    `CHK("11.8-cast-conversions/rtoi-truncates", $rtoi(33.55) == 33 && $rtoi(-33.55) == -33 && $rtoi(0.99) == 0 && $rtoi(-0.5) == 0 && $rtoi(2.0) == 2 && $rtoi(r25) == 2 && $rtoi(rm25) == -2)
  end
endmodule
//@rule 11.3.1-real-corners
module r_11_3_1_real_corners;
  shortreal sa = 16777216.0, sb = 1.0, sc, sx = 3.3, sy = 3.3, sq = 0.1; real d, z, z2, z3, nan, inf, zr = 0.0, ra = 16777216.0; int i7 = 7;
  initial begin
    sc = sa + sb; `CHK("11.3.1-real-corners/shortreal-add-rounds", sc == 16777216.0)
    d = sa + 1.0; `CHK("11.3.1-real-corners/shortreal-plus-real-literal", d == 16777217.0)
    z2 = sx + 0.0; `CHK("11.3.1-real-corners/shortreal-widen", z2 == 3.299999952316284)
    `CHK("11.3.1-real-corners/shortreal-vs-real", sq != 0.1 && sq == shortreal'(0.1))
    nan = zr / zr; inf = 1.0 / zr;
    `CHK("11.3.1-real-corners/nan-compare", (nan != nan) && !(nan == nan) && !(nan < 1.0) && !(nan >= 1.0) && !(nan > 1.0) && !(nan <= 1.0))
    `CHK("11.3.1-real-corners/inf-compare", (inf > 1e308) && (-inf < -1e308) && (inf == inf))
    `CHK("11.3.1-real-corners/int-real-mix", (i7 / 2.0 == 3.5) && (7 / 2 == 3) && (-7 / 2 == -3) && (3 == 3.0) && (-1 < 0.5))
    `CHK("11.3.1-real-corners/cond-real-cond", (2.5 ? 7 : 8) == 7 && (0.0 ? 7 : 8) == 8)
    `CHK("11.3.1-real-corners/cond-mixed-types", (1'b0 ? 1 : 2.5) == 2.5 && (1'b1 ? 1 : 2.5) == 1.0)
    `CHK("11.3.1-real-corners/result-1bit", $bits(2.5 && 1.0) == 1 && $bits(2.5 < 3.0) == 1)
    `CHK("11.3.1-real-corners/pow-neg-int", (2.0 ** -3) == 0.125 && (10.0 ** -1) == 0.1)
    `CHK("11.3.1-real-corners/pow-zero-zero", (0.0 ** 0) == 1.0)
    `CHK("11.3.1-real-corners/unary-minus", -(2.5) == -2.5 && +(2.5) == 2.5)
    `CHK("11.3.1-real-corners/logical-not-nan", !nan == 0)
  end
endmodule
//@rule 11.4.14-streaming-lrm-examples
module r_11_4_14_streaming_lrm_examples;
  int j = { "A", "B", "C", "D" }; logic [31:0] r32; logic [5:0] r6; logic [7:0] r8; logic [3:0] r4;
  int a, b, c; logic [10:0] up [3:0]; logic [11:1] p1, p2, p3, p4; bit [96:1] y; bit [99:0] d; logic [3:0] x4 = 4'b1x0z;
  initial begin
    r32 = {>>{j}}; `CHK("11.4.14-streaming-lrm-examples/fwd", r32 === 32'h41424344)
    r32 = {<<byte{j}}; `CHK("11.4.14-streaming-lrm-examples/byte-rev", r32 === 32'h44434241)
    r32 = {<<16{j}}; `CHK("11.4.14-streaming-lrm-examples/half-rev", r32 === 32'h43444142)
    r8 = {<<{8'b0011_0101}}; `CHK("11.4.14-streaming-lrm-examples/bit-rev", r8 === 8'b1010_1100)
    r6 = {<<4{6'b11_0101}}; `CHK("11.4.14-streaming-lrm-examples/unaligned-slice", r6 === 6'b0101_11)
    r6 = {>>4{6'b11_0101}}; `CHK("11.4.14-streaming-lrm-examples/unaligned-fwd", r6 === 6'b1101_01)
    r4 = {<<2{ {<<{4'b1101}} }}; `CHK("11.4.14-streaming-lrm-examples/nested", r4 === 4'b1110)
    r8 = {>>{4'b1101}}; `CHK("11.4.14-streaming-lrm-examples/widen-right-fwd", r8 === 8'b1101_0000)
    r8 = {<<{4'b1101}}; `CHK("11.4.14-streaming-lrm-examples/widen-right-rev", r8 === 8'b1011_0000)
    r4 = {<<{x4}}; `CHK("11.4.14-streaming-lrm-examples/four-state", r4 === 4'bz0x1)
    a = 32'h1111; b = 32'h2222; c = 32'h3333; y = {>>{a, b, c}}; `CHK("11.4.14-streaming-lrm-examples/pack-abc", y === {a, b, c})
    d = {>>{a, b, c}}; `CHK("11.4.14-streaming-lrm-examples/pack-padded", d === {a, b, c, 4'b0})
    {>>{a, b, c}} = 96'b1; `CHK("11.4.14-streaming-lrm-examples/unpack-exact", a == 0 && b == 0 && c == 1)
    a = 5; {>>{a, b, c}} = 100'b11111; `CHK("11.4.14-streaming-lrm-examples/unpack-truncate", a == 0 && b == 0 && c == 1)
    up[3] = 11'h111; up[2] = 11'h222; up[1] = 11'h333; up[0] = 11'h444;
    {>>{p1, p2, p3, p4}} = up; `CHK("11.4.14-streaming-lrm-examples/unpack-array", p1 == 11'h111 && p2 == 11'h222 && p3 == 11'h333 && p4 == 11'h444)
  end
endmodule
//@rule 11.4.14.4-streaming-with-forms
module r_11_4_14_4_streaming_with_forms;
  byte d [4] = '{1, 2, 3, 4}; byte q [$] = '{10, 20, 30, 40, 50}; byte dy []; int i = 1, n = 2; logic [15:0] r; logic [31:0] r32;
  initial begin
    r = {>>{d with [2:3]}}; `CHK("11.4.14.4-streaming-with-forms/fixed-colon", r == 16'h0304)
    r = {>>{d with [i +: 2]}}; `CHK("11.4.14.4-streaming-with-forms/fixed-runtime-start", r == 16'h0203)
    r = {>>{d with [3 -: 2]}}; `CHK("11.4.14.4-streaming-with-forms/fixed-minus", r == 16'h0304)
    r = {>>{d with [2]}}; `CHK("11.4.14.4-streaming-with-forms/fixed-single", r == 16'h0300)
    r = {>>{q with [1 +: 2]}}; `CHK("11.4.14.4-streaming-with-forms/queue-plus", r == 16'h141e)
    r = {>>{q with [n:3]}}; `CHK("11.4.14.4-streaming-with-forms/queue-runtime-bounds", r == 16'h1e28)
    r = {>>{q with [4 -: 2]}}; `CHK("11.4.14.4-streaming-with-forms/queue-minus", r == 16'h2832)
    r = {>>{q with [i]}}; `CHK("11.4.14.4-streaming-with-forms/queue-single", r == 16'h1400)
    r32 = {<<byte{q with [0 +: 4]}}; `CHK("11.4.14.4-streaming-with-forms/reverse-bytes", r32 == 32'h281e140a)
    dy = new[3]; dy = '{7, 8, 9}; r = {>>{dy with [0 +: 2]}}; `CHK("11.4.14.4-streaming-with-forms/dynamic", r == 16'h0708)
    r = {>>{8'hAA, q with [1 +: 1]}}; `CHK("11.4.14.4-streaming-with-forms/mixed-operands", r == 16'hAA14)
  end
endmodule
//@rule 11.4.14.4-streaming-with-oob-default
module r_11_4_14_4_streaming_with_oob_default;
  byte q [$] = '{10, 20, 30, 40, 50}; logic [47:0] r;
  // a range past the end streams the whole array and then nonexistent-entry values (Table 7-1)
  initial begin r = {>>{q with [3 +: 4], 8'hAA}}; `CHK("11.4.14.4-streaming-with-oob-default", r == 48'h2832_0000_AA00) end
endmodule
//@rule 11.4.14.4-streaming-with-unpack
module r_11_4_14_4_streaming_with_unpack;
  byte q [$]; byte stream [$] = '{1, 2, 3, 4, 5, 6}; int len = 3; byte head, tail;
  initial begin
    {>>byte{head, q with [0 +: len], tail}} = stream;
    `CHK("11.4.14.4-streaming-with-unpack", head == 1 && q.size() == 3 && q[0] == 2 && q[1] == 3 && q[2] == 4 && tail == 5)
  end
endmodule
//@rule 11.4.14.4-streaming-with-unpack-offset
module r_11_4_14_4_streaming_with_unpack_offset;
  byte q [$] = '{9, 9}; byte p [$] = '{7, 7, 7, 7}; byte stream [$] = '{1, 2, 3, 4, 5}; byte tail, t2;
  initial begin
    // the range starts at 1 (the array grows to 4, element 0 is kept); the next operand follows the range
    {>>byte{q with [1 +: 3], tail}} = stream;
    `CHK("11.4.14.4-streaming-with-unpack-offset/plus", q.size() == 4 && q[0] == 9 && q[1] == 1 && q[2] == 2 && q[3] == 3 && tail == 4)
    // `[3 -: 2]` is elements 2 and 3; the others keep their values
    {>>byte{p with [3 -: 2], t2}} = stream;
    `CHK("11.4.14.4-streaming-with-unpack-offset/minus", p.size() == 4 && p[0] == 7 && p[1] == 7 && p[2] == 1 && p[3] == 2 && t2 == 3)
  end
endmodule
//@rule 11.3.1-shortreal-arith-real-lhs
module r_11_3_1_shortreal_arith_real_lhs;
  shortreal sx = 3.3, sy = 3.3; real z, z3;
  // the type of sx * sy is shortreal whatever it is assigned to (11.8.1): single-precision rounding
  initial begin
    z = sx * sy; `CHK("11.3.1-shortreal-arith-real-lhs/mul", z == 10.889999389648438)
    z3 = sx / shortreal'(7.0); `CHK("11.3.1-shortreal-arith-real-lhs/div", z3 == 0.4714285731315613)
  end
endmodule
//@rule 11.11-gate-delay-lists
module r_11_11_gate_delay_lists;
  reg a = 0, en = 1; wire y1, y3; reg r1, r2, f1, f2, t1, t2;
  // a gate output takes the rise delay to 1, the fall delay to 0 and the turn-off delay to z (28.16.1)
  and #(2, 5) g1 (y1, a, 1'b1);
  bufif1 #(2, 4, 6) g3 (y3, a, en);
  initial begin
    #10 a = 1; #1 r1 = y1; #2 r2 = y1;
    #7 a = 0; #4 f1 = y1; #2 f2 = y1;
    #10 en = 0; #5 t1 = y3; #2 t2 = y3;
    `CHK("11.11-gate-delay-lists", r1 !== 1 && r2 === 1 && f1 === 1 && f2 === 0 && t1 === 0 && t2 === 1'bz)
  end
endmodule
