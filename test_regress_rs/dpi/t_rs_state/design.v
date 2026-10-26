// Original test: an import with state between calls, called from a clocked process.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" function int next(input int step);
  int got;
  int n = 0;
  always @(posedge clk) begin
    got = next(3);
    $display("n=%0d got=%0d", n, got);
    n <= n + 1;
    if (n == 6) $finish;
  end
endmodule
