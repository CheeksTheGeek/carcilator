`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 30.5.1 Table 30-2 / 30-3: the six-value form (5, 12, 17, 10, 6, 22) on a tri-state buffer
module tz (input c, input en, output q);
  assign q = en ? c : 1'bz;
  specify (c, en *> q) = (5, 12, 17, 10, 6, 22); endspecify
endmodule
// 30.5.3 example 1: the active path is the one whose source changed most recently
module sel1 (input A, input B, output Y);
  assign Y = A | B;
  specify (A => Y) = (6, 9); (B => Y) = (5, 11); endspecify
endmodule
// 30.5.3 example 2: state-dependent paths, the smallest delay of the active ones
module sel2 (input [3:0] MODE, input A, output Y);
  assign Y = A;
  specify
    if (MODE < 5) (A => Y) = (5, 9);
    if (MODE < 4) (A => Y) = (4, 8);
    if (MODE < 3) (A => Y) = (6, 5);
    if (MODE < 2) (A => Y) = (3, 2);
    if (MODE < 1) (A => Y) = (7, 7);
  endspecify
endmodule
// 30.4.4.4 ifnone
module ifn (input en, input a, output y);
  assign y = a;
  specify
    if (en) (a => y) = 3;
    ifnone (a => y) = 7;
  endspecify
endmodule
// 30.4.3 edge-sensitive path
module edg (input clk, input d, output reg q);
  always @(posedge clk) q <= d;
  specify (posedge clk => (q : d)) = 6; endspecify
endmodule
// 30.7 Figure 30-5: (A => Y) = (7, 9); the pulse of width 4 is rejected
module pul (input A, output Y);
  assign Y = A;
  specify (A => Y) = (7, 9); endspecify
endmodule
// 30.6 figure 30-4: the distributed delay (10) is longer than the path delay (4)
module dst (input a, output y);
  buf #10 (y, a);
  specify (a => y) = 4; endspecify
endmodule
// 30.5.1: a vector destination, a negative delay is zero
module vec (input [3:0] a, output [3:0] y, output z);
  assign y = a;
  assign z = a[0];
  specify (a => y) = 4; (a[0] => z) = -3; endspecify
endmodule
// 30.4.7 polarity
module pol (input a, output y1, output y2);
  assign y1 = a; assign y2 = ~a;
  specify (a +=> y1) = 2; (a -=> y2) = 3; endspecify
endmodule
module t;
  reg c = 0, en = 1; wire q;       tz   u1 (c, en, q);
  reg A = 0, B = 0; wire Y;        sel1 u2 (A, B, Y);
  reg [3:0] MODE = 2; reg sa = 0; wire sy; sel2 u3 (MODE, sa, sy);
  reg ie = 0, ia = 0; wire iy;     ifn u4 (ie, ia, iy);
  reg clk = 0, d = 0; wire eq;     edg u5 (clk, d, eq);
  reg pa = 0; wire py;             pul u6 (pa, py);
  reg da = 0; wire dy;             dst u7 (da, dy);
  reg [3:0] va = 0; wire [3:0] vy; wire vz; vec u8 (va, vy, vz);
  reg ga = 0; wire gy1, gy2;       pol u9 (ga, gy1, gy2);
  initial begin
    #50;
    // Table 30-2: 0 -> 1 takes t01 = 5 ... from en and c; here c rises with en = 1
    c = 1; #4.9; `CHK("30.5.1.t01-not-yet", q === 1'b0) #0.2; `CHK("30.5.1.t01-5", q === 1'b1)
    #20 c = 0; #11.9; `CHK("30.5.1.t10-not-yet", q === 1'b1) #0.2; `CHK("30.5.1.t10-12", q === 1'b0)
    #20 en = 0; #16.9; `CHK("30.5.1.t0z-not-yet", q === 1'b0) #0.2; `CHK("30.5.1.t0z-17", q === 1'bz)
    #20 en = 1; c = 1;  // z -> 1 (en changed with c: simultaneous, min of the active delays: tz1 = 10)
    #9.9; `CHK("30.5.1.tz1-not-yet", q === 1'bz) #0.2; `CHK("30.5.1.tz1-10", q === 1'b1)
    #20 en = 0; #5.9; `CHK("30.5.1.t1z-not-yet", q === 1'b1) #0.2; `CHK("30.5.1.t1z-6", q === 1'bz)
    #20 c = 0; en = 1; #21.9; `CHK("30.5.1.tz0-not-yet", q === 1'bz) #0.2; `CHK("30.5.1.tz0-22", q === 1'b0)
    // x transitions (30.5.2): 0 -> x takes min(t0z, t01) = 5; x -> 0 takes max(tz0, t10) = 22
    #30 c = 1'bx; #4.9; `CHK("30.5.2.t0x-not-yet", q === 1'b0) #0.2; `CHK("30.5.2.t0x-5", q === 1'bx)
    #30 c = 0; #21.9; `CHK("30.5.2.tx0-not-yet", q === 1'bx) #0.2; `CHK("30.5.2.tx0-22", q === 1'b0)
    // 30.5.3 example 1
    #50 A = 1; #5.9; `CHK("30.5.3.A-rise-not-yet", Y === 1'b0) #0.2; `CHK("30.5.3.A-rise-6", Y === 1'b1)
    #50 A = 0; #8.9; `CHK("30.5.3.A-fall-not-yet", Y === 1'b1) #0.2; `CHK("30.5.3.A-fall-9", Y === 1'b0)
    #50 B = 1; #4.9; `CHK("30.5.3.B-rise-not-yet", Y === 1'b0) #0.2; `CHK("30.5.3.B-rise-5", Y === 1'b1)
    #50 B = 0; #10.9; `CHK("30.5.3.B-fall-not-yet", Y === 1'b1) #0.2; `CHK("30.5.3.B-fall-11", Y === 1'b0)
    #50 A = 1; B = 1; #4.9; `CHK("30.5.3.sim-rise-not-yet", Y === 1'b0) #0.2; `CHK("30.5.3.sim-rise-min-5", Y === 1'b1)
    #50 A = 0; B = 0; #8.9; `CHK("30.5.3.sim-fall-not-yet", Y === 1'b1) #0.2; `CHK("30.5.3.sim-fall-min-9", Y === 1'b0)
    // 30.5.3 example 2, MODE = 2: rise 4, fall 5
    #50 sa = 1; #3.9; `CHK("30.5.3.mode-rise-not-yet", sy === 1'b0) #0.2; `CHK("30.5.3.mode-rise-4", sy === 1'b1)
    #50 sa = 0; #4.9; `CHK("30.5.3.mode-fall-not-yet", sy === 1'b1) #0.2; `CHK("30.5.3.mode-fall-5", sy === 1'b0)
    // ifnone
    #50 ia = 1; #6.9; `CHK("30.4.4.4.ifnone-not-yet", iy === 1'b0) #0.2; `CHK("30.4.4.4.ifnone-7", iy === 1'b1)
    #50 ie = 1; ia = 0; #2.9; `CHK("30.4.4.state-not-yet", iy === 1'b1) #0.2; `CHK("30.4.4.state-3", iy === 1'b0)
    // edge-sensitive path
    #50 clk = 1; #10 clk = 0; #50 d = 1; #5; clk = 1; #5.9; `CHK("30.4.3.edge-not-yet", eq === 1'b0) #0.2; `CHK("30.4.3.edge-6", eq === 1'b1)
    // pulse rejection, Figure 30-5
    #50 pa = 1; #4 pa = 0; #20; `CHK("30.7.pulse-rejected", py === 1'b0)
    pa = 1; #8; `CHK("30.7.pulse-wide-rise", py === 1'b1) pa = 0; #20; `CHK("30.7.pulse-wide-fall", py === 1'b0)
    // the larger of path and distributed delay
    #50 da = 1; #9.9; `CHK("30.6.dist-longer-not-yet", dy === 1'b0) #0.2; `CHK("30.6.dist-longer-10", dy === 1'b1)
    // vector destination, negative delay
    #50 va = 4'b1010; #3.9; `CHK("30.5.vector-not-yet", vy !== 4'b1010) #0.2; `CHK("30.5.vector-4", vy === 4'b1010)
    va = 4'b1011; #0.001; `CHK("30.5.negative-delay-zero", vz === 1'b1)
    // polarity does not change the delay
    #50 ga = 1; #1.9; `CHK("30.4.7.pos-not-yet", gy1 === 1'b0) #0.2; `CHK("30.4.7.pos-2", gy1 === 1'b1)
    #1.0 `CHK("30.4.7.neg-3", gy2 === 1'b0)
    $finish;
  end
endmodule
