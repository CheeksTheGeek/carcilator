`include "chk.svh"
//@rule 6.3.1-logic-values
module r_6_3_1_logic_values;
  logic [3:0] a = 4'b01xz; logic b = 1'bz; wire c;
  initial `CHK("6.3.1-logic-values", a === 4'b01xz && b === 1'bz && c === 1'bz && (a[1] === 1'bx) && (a[0] === 1'bz) && (a == 4'b01xz) === 1'bx)
endmodule
//@rule 6.11.3-signed-unsigned-types
module r_6_11_3_signed_unsigned_types;
  byte b = 8'hFF; byte unsigned ub = 8'hFF; int i = -1; int unsigned ui = 32'hFFFFFFFF; shortint si = 16'hFFFF; time tm = 64'hFFFF_FFFF_FFFF_FFFF; integer ig = -1; bit [3:0] bb = 4'hF; bit signed [3:0] sb = 4'hF;
  initial `CHK("6.11.3-signed-unsigned-types", b < 0 && ub == 255 && i < 0 && ui > 0 && si < 0 && tm > 0 && ig < 0 && bb > 0 && sb < 0)
endmodule
//@rule 6.12.1-real-conversion
module r_6_12_1_real_conversion;
  int a, b, c, d; real r = 2.5, n = -2.5;
  initial begin a = r; b = n; c = 3.49; d = 3.5; `CHK("6.12.1-real-conversion", a == 3 && b == -3 && c == 3 && d == 4) end
endmodule
//@rule 6.20.1-parameter-syntax
module lrmA_pp #(parameter int P = 3, Q = P * 2, parameter type T = byte, localparam int L = P + Q) (output T o);
  assign o = T'(L);
endmodule
module r_6_20_1_parameter_syntax;
  byte o1; shortint o2;
  lrmA_pp u1(o1); lrmA_pp #(.P(5), .T(shortint)) u2(o2);
  initial begin #1 `CHK("6.20.1-parameter-syntax", o1 == 9 && o2 == 15 && u1.Q == 6 && u2.Q == 10) end
endmodule
//@rule 6.20.7-dollar-constant
module r_6_20_7_dollar_constant;
  int q [$] = '{1, 2, 3}; bit r1, r2, r3, r4;
  initial begin r1 = 5 inside {[$:7]}; r2 = 9 inside {[$:7]}; r3 = 3 inside {[3:$]}; r4 = 2 inside {[3:$]}; `CHK("6.20.7-dollar-constant", r1 && !r2 && r3 && !r4 && q[$] == 3) end
endmodule
