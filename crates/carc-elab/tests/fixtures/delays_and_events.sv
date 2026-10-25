module top;
  logic clk = 0;
  logic [3:0] n = 0;
  logic a = 0, b = 0;
  always #5 clk = ~clk;
  always @(posedge clk) n <= n + 1;
  always @(a or b) if ($time > 0) $display("t=%0t ab=%b%b", $time, a, b);
  initial begin
    #1 $display("t=%0t n=%0d", $time, n);
    @(posedge clk);
    $display("t=%0t n=%0d", $time, n);
    @(negedge clk);
    $display("t=%0t n=%0d", $time, n);
    #3 a = 1;
    #4 b = 1;
    @(posedge clk or negedge clk);
    $display("t=%0t n=%0d", $time, n);
    #20 $display("t=%0t n=%0d", $time, n);
    $finish;
  end
endmodule
