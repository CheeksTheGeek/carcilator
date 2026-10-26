// A non-context import in an always_comb, ordered with $display like any other call.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" function int tick(input int a);
  int cnt = 0;
  int y;
  always_comb begin
    y = tick(cnt);
    $display("comb cnt=%0d y=%0d", cnt, y);
  end
  always @(posedge clk) begin
    cnt <= cnt + 1;
    $display("clk cnt=%0d y=%0d", cnt, y);
    if (cnt == 6) $finish;
  end
endmodule
