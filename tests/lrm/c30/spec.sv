`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module pd (input a, b, output y, output z, output w);
  assign y = a;
  assign z = b;
  assign w = a & b;
  specify
    specparam tRise = 3, tFall = 5;
    (a => y) = (tRise, tFall);
    (b *> z) = 2;
    (a, b *> w) = 4;
  endspecify
endmodule
module pd2 (input a, output y);
  specify
    specparam D = 7;
    specparam D2 = D * 2;
    (a => y) = D2;
  endspecify
  buf (y, a);
endmodule
module pd3 (input clk, input d, output reg q);
  always @(posedge clk) q <= d;
  specify
    (posedge clk => (q : d)) = 6;
    if (d) (posedge clk => (q : d)) = 8;
  endspecify
endmodule
module pd4 (input a, output y);
  assign y = a;
  specify
    (a => y) = (2:3:4);
  endspecify
endmodule
module pd5 (input a, output y);
  assign #1 y = a;       // distributed delay + module path delay: the larger applies (30.6)
  specify (a => y) = 4; endspecify
endmodule
module t;
  reg a, b; wire y, z, w;
  pd u (a, b, y, z, w);
  reg a2; wire y2; pd2 u2 (a2, y2);
  reg a4; wire y4; pd4 u4 (a4, y4);
  reg a5; wire y5; pd5 u5 (a5, y5);
  initial begin
    a = 0; b = 0; a2 = 0; a4 = 0; a5 = 0; #20;
    a = 1; #2.9;
    `CHK("30.5.rise-delay-not-yet", y === 0)
    #0.2;
    `CHK("30.5.rise-delay-3", y === 1)
    #20; a = 0; #4.9;
    `CHK("30.5.fall-delay-not-yet", y === 1)
    #0.2;
    `CHK("30.5.fall-delay-5", y === 0)
    b = 1; #1.9;
    `CHK("30.4.full-path-not-yet", z === 0)
    #0.2;
    `CHK("30.4.full-path-delay-2", z === 1)
    #10; a = 1; #3.9;
    `CHK("30.4.list-path-not-yet", w === 0)
    #0.2;
    `CHK("30.4.list-path-delay-4", w === 1)
    a2 = 1; #13.9;
    `CHK("30.3.specparam-expr-not-yet", y2 === 0)
    #0.2;
    `CHK("30.3.specparam-expr-14", y2 === 1)
    a4 = 1; #2.9;
    `CHK("30.5.min-typ-max-default-typ", y4 === 0)
    #0.2;
    `CHK("30.5.min-typ-max-typ-is-3", y4 === 1)
    a5 = 1; #3.9;
    `CHK("30.6.module-path-delay-overrides-distributed-not-yet", y5 === 0)
    #0.2;
    `CHK("30.6.module-path-delay-overrides-distributed", y5 === 1)
    $finish;
  end
endmodule
