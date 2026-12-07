// F4: procedural assign/deassign held on a reg that another process drives with a delayed non-blocking
// assignment (MMCME4_ADV pll_locked_tmp2 -> LOCKED). LRM 9.3.1: after `deassign` the reg keeps its value until the
// next ordinary assignment, which then takes effect. iverilog: q=1 after the deassign; carcilator (native): q stays 0.
`timescale 1ns/1ps
module m(input rst, input p, output reg q);
  always @(p)
    if (p == 0) q = p;
    else q <= #2 p;
  always @(rst)
    if (rst) begin assign q = 0; end
    else begin deassign q; end
endmodule
module tb;
  reg rst = 1, p = 0; wire q;
  m u(.rst(rst), .p(p), .q(q));
  initial begin
    #10 rst = 0;
    #10 p = 1;
    #10 $display("t=%0t q=%b (expect 1)", $time, q);
    $finish;
  end
endmodule
