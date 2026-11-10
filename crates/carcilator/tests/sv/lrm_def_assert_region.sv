module t;
  reg clk = 0; always #1 clk = ~clk;
  int n = 0;
  always @(posedge clk) n <= n + 1;
  assert property (@(posedge clk) 1) $display("n=%0d", n);
  initial #8 $finish;
endmodule
