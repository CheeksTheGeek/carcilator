`include "chk.svh"
//@rule 6.11-widths
module r_6_11_widths;
  initial `CHK("6.11-widths", $bits(shortint) == 16 && $bits(int) == 32 && $bits(longint) == 64 && $bits(byte) == 8 && $bits(bit) == 1 && $bits(logic) == 1 && $bits(reg) == 1 && $bits(integer) == 32 && $bits(time) == 64)
endmodule
//@rule 6.11.1-signedness
module r_6_11_1_signedness;
  byte b; shortint s; int i; longint l; integer n; bit [7:0] u; logic [7:0] lg; reg [7:0] rg; time t;
  initial begin
    b = 8'hFF; s = 16'hFFFF; i = 32'hFFFF_FFFF; l = 64'hFFFF_FFFF_FFFF_FFFF; n = -1; u = 8'hFF; lg = 8'hFF; rg = 8'hFF; t = 64'hFFFF_FFFF_FFFF_FFFF;
    `CHK("6.11.1-signedness", b < 0 && s < 0 && i < 0 && l < 0 && n < 0 && u > 0 && lg > 0 && rg > 0 && t > 0)
  end
endmodule
//@rule 6.11.1-signed-unsigned-kw
module r_6_11_1_signed_unsigned_kw;
  int unsigned a; byte unsigned b; bit signed [7:0] c; logic signed [3:0] d; integer unsigned e;
  initial begin
    a = -1; b = -1; c = 8'hFF; d = 4'hF; e = -1;
    `CHK("6.11.1-signed-unsigned-kw", a > 0 && b == 255 && c == -1 && d == -1 && e > 0)
  end
endmodule
//@rule 6.11.2-2state-init
module r_6_11_2_2state_init;
  bit [7:0] a; int b; byte c; shortint d; longint e;
  initial `CHK("6.11.2-2state-init", a === 8'h0 && b === 0 && c === 0 && d === 0 && e === 0)
endmodule
//@rule 6.11-time-4state
module r_6_11_time_4state;
  time t; integer i;
  initial begin #1 `CHK("6.11-time-4state", t === 64'bx && i === 32'bx) end
endmodule
//@rule 6.11-packed-array-signed
module r_6_11_packed_array_signed;
  bit [3:0][7:0] a; logic signed [3:0][7:0] b;
  initial begin a = 32'hFFFF_FFFF; b = 32'hFFFF_FFFF; `CHK("6.11-packed-array-signed", a > 0 && b < 0 && a[1] == 8'hFF) end
endmodule
//@rule 6.12-real
module r_6_12_real;
  real r; shortreal s; realtime t;
  initial begin
    r = 1.0/3.0; s = 1.0/3.0; t = 2.5;
    `CHK("6.12-real", $bits(r) == 64 && $bits(s) == 32 && $bits(t) == 64 && r != s && s == shortreal'(r) && t == 2.5 && r > 0.333333 && r < 0.333334)
  end
endmodule
//@rule 6.12-real-default
module r_6_12_real_default;
  real r; shortreal s;
  initial `CHK("6.12-real-default", r == 0.0 && s == 0.0)
endmodule
//@rule 6.12-real-int-conv
module r_6_12_real_int_conv;
  int i; real r; logic [7:0] b; integer n;
  initial begin
    r = 3; i = 2.6; b = 7.5; n = -0.5;
    `CHK("6.12-real-int-conv", r == 3.0 && i == 3 && b == 8 && n == -1)
  end
endmodule
//@rule 6.12-real-x-to-int
module r_6_12_real_x_to_int;
  real r; logic [7:0] l;
  initial begin l = 8'bxxxx_0001; r = l; `CHK("6.12-real-x-to-int", r == 1.0) end
endmodule
//@neg 6.12-real-bitselect
module n; real r; initial begin r = 1.0; if (r[0]) ; end endmodule
//@neg 6.12-real-modulo
module n; real r; real s; initial begin r = 5.0; s = r % 2.0; end endmodule
//@neg 6.12-real-bitwise
module n; real r; real s; initial begin r = 5.0; s = r & 1.0; end endmodule
//@rule 6.12-real-ops
module r_6_12_real_ops;
  real a = 5.5, b = 2.0;
  initial `CHK("6.12-real-ops", a + b == 7.5 && a - b == 3.5 && a * b == 11.0 && a / b == 2.75 && a ** b == 30.25 && (a > b) && !(a == b) && -a == -5.5 && (a ? 1 : 0) == 1 && (a && b) && (!(0.0)))
endmodule
//@rule 6.12-shortreal-ops
module r_6_12_shortreal_ops;
  shortreal a = 1.5; shortreal b = 0.25;
  initial `CHK("6.12-shortreal-ops", a + b == 1.75 && a * b == 0.375)
endmodule
//@rule 6.13-void
module r_6_13_void;
  int c = 0;
  function void f(); c++; endfunction
  function int g(); c += 10; return 1; endfunction
  initial begin f(); void'(g()); `CHK("6.13-void", c == 11) end
endmodule
//@rule 6.14-chandle
module r_6_14_chandle;
  chandle h, h2;
  initial `CHK("6.14-chandle", h == null && h2 == h && !(h != null))
endmodule
//@neg 6.14-chandle-int-assign
module n; chandle h; int i; initial h = 5; endmodule
//@neg 6.14-chandle-arith
module n; chandle h; int i; initial i = h + 1; endmodule
//@rule 6.15-class-handle
module r_6_15_class_handle;
  class C; int v; endclass
  C a, b;
  initial begin
    a = new; a.v = 3; b = a; b.v = 4;
    `CHK("6.15-class-handle", a.v == 4 && a == b && a != null)
  end
endmodule
