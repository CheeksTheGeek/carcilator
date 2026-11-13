`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 31.9.4: delayed reference and data signals follow the original signals when the negative-limit
// option is off, so a model that clocks on them still works
module dff (input CLK, input D, output reg Q);
  wire dCLK, dD; reg ntf;
  always @(posedge dCLK) Q <= dD;
  specify
    (CLK => Q) = 2;
    $setuphold(posedge CLK, D, 3, 8, ntf, , , dCLK, dD);
  endspecify
endmodule
// 31.7: the && form with a negative-polarity condition on the data event, hold check
module cdff (input CLK, input D, input rst, output reg n);
  initial n = 0;
  specify $hold(posedge CLK, D &&& ~rst, 4, n); endspecify
endmodule
// 31.3.3: $setuphold notifier through a timestamp / timecheck condition position is accepted
module cc (input CLK, input D, input c, output reg n);
  initial n = 0;
  specify $setuphold(posedge CLK, D, 2, 2, n, , c); endspecify
endmodule
module t;
  reg clk = 0, d = 0; wire q; dff u1 (clk, d, q);
  reg c2 = 0, d2 = 0, r2 = 0; wire n2; cdff u2 (c2, d2, r2, n2);
  reg c3 = 0, d3 = 0, e3 = 1; wire n3; cc u3 (c3, d3, e3, n3);
  initial begin
    #10 d = 1; #10 clk = 1; #3 `CHK("31.9.4.delayed-signals-clock-model", q === 1'b1)
  end
  initial begin
    #100 c2 = 1; #2 d2 = 1; #0.001; `CHK("31.7.hold-cond-true-violation", n2 === 1'b1)
    #20 c2 = 0; r2 = 1; #10 c2 = 1; #2 d2 = 0; #0.001; `CHK("31.7.hold-cond-false-no-violation", n2 === 1'b1)
  end
  initial begin
    #100 c3 = 1; #1 d3 = 1; #0.001; `CHK("31.3.3.timecheck-cond-true", n3 === 1'b1)
    #20 c3 = 0; e3 = 0; #10 c3 = 1; #1 d3 = 0; #0.001; `CHK("31.3.3.timecheck-cond-false", n3 === 1'b1)
  end
endmodule
