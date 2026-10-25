module t (input clk);
  int n = 0;
  always @(posedge clk) begin
    n <= n + 1;
    $display("[%0t] %m n=%0d", $time, n);
    if (n == 2) $finish;
  end
  final $display("final n=%0d", n);
endmodule
