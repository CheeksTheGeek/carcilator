// `clk` starts X, so X -> 0 is a negedge in four-state: no elision for a negedge term on it.
module t;
  logic clk;
  int n = 0;
  initial begin clk = 0; #1 clk = 1; #1 clk = 0; #1 $display("n=%0d", n); $finish; end
  always @(negedge clk) n = n + 1;
endmodule
