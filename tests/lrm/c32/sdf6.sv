`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 31.9 with limits annotated from an SDF file (--neg-tchk): the delayed signals follow the
// annotated negative setup limit; the instance with positive limits keeps undelayed signals
module ff (input CLK, input D, output reg Q, output reg n);
  wire dCLK, dD;
  initial n = 0;
  always @(posedge dCLK) Q <= dD;
  specify $setuphold(posedge CLK, D, 0, 0, n, , , dCLK, dD); endspecify
endmodule
module t;
  reg clk = 0, d1 = 0, d2 = 0;
  wire q1, q2, n1, n2;
  ff u1 (clk, d1, q1, n1);
  ff u2 (clk, d2, q2, n2);
  initial $sdf_annotate("sdf6.sdf", t);
  initial begin #100 clk = 1; #10 clk = 0; end
  initial begin
    #105 d1 = 1; d2 = 1;
    #4.5 `CHK("32.4.2.annotated-negative-setup-delays-clock", u1.dCLK === 1'b0)
    `CHK("32.4.2.positive-limits-no-delay", u2.dCLK === 1'b1)
    #1.5 `CHK("32.4.2.annotated-latches-new-value", q1 === 1'b1)
    `CHK("32.4.2.positive-limits-latch-old-value", q2 === 1'b0)
    #50 d1 = 0;
  end
  initial #300 $finish;
endmodule
