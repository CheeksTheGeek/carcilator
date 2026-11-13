`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
module a1 (input a, input b, output y, output z);
  specparam D = 4, E = 6;           // a specparam outside a specify block (6.20.5)
  assign y = a; assign z = b;
  specify (a, b *> y, z) = (D, E); endspecify   // one statement, several sources and destinations
endmodule
module a2 (input c, input en, output q);
  assign q = en ? c : 1'bz;
  specify (c, en *> q) = (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12); endspecify
endmodule
module a3 (input a, output reg y);
  always @(a) y = a;
  specify (a => y) = 3; endspecify    // a reg destination
endmodule
module t;
  reg a = 0, b = 0; wire y, z; a1 u1 (a, b, y, z);
  reg c = 0, en = 1; wire q; a2 u2 (c, en, q);
  reg a3a = 0; wire a3y; a3 u3 (a3a, a3y);
  initial begin
    #50 a = 1; b = 1; #3.9; `CHK("30.4.6.multi-first-not-yet", y === 0 && z === 0) #0.2; `CHK("30.4.6.multi-rise-4", y === 1) #2 `CHK("30.4.6.multi-both-outputs-rise-6", z === 1)
    #50 c = 1; #0.9; `CHK("30.5.1.twelve-values-t01-not-yet", q === 0) #0.2; `CHK("30.5.1.twelve-values-t01", q === 1)
    #20 c = 1'bx; #8.9; `CHK("30.5.1.twelve-values-t1x-not-yet", q === 1'b1) #0.2; `CHK("30.5.1.twelve-values-t1x-9", q === 1'bx)   // t1x is the ninth value
    #20 a3a = 1; #2.9; `CHK("30.4.2.reg-destination-not-yet", a3y === 1'b0) #0.2; `CHK("30.4.2.reg-destination", a3y === 1'b1)
    $finish;
  end
endmodule
