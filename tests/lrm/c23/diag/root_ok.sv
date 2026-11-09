module c; initial $display("v=%0d", $root.t.top); endmodule
module t; int top = 5; c u(); initial #1 $finish; endmodule
