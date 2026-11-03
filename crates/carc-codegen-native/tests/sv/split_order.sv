// Bodies that suspend and print on the same edge: Verilator runs them as coroutines in the active
// region, in reverse process order; a plain clocked body (NBA region) does not print here.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  always @(posedge clk) cyc <= cyc + 1;
  int sum = 0;
  always @(negedge clk) sum <= sum + cyc;
  int x = 0, y = 0, z = 0;
  always @(negedge clk) begin
    if (cyc % 3 == 1) $display("%0t first  x=%0d", $time, x);
    if (cyc % 6 == 1) begin #2; x <= x + 1; $display("%0t first  resumed", $time); end
  end
  always @(negedge clk) begin
    if (cyc % 3 == 1) $display("%0t second y=%0d", $time, y);
    if (cyc % 6 == 1) begin #2; y <= y + 1; $display("%0t second resumed", $time); end
  end
  always @(negedge clk) begin
    if (cyc % 3 == 1) $display("%0t third  z=%0d", $time, z);
    if (cyc % 6 == 1) begin #2; z <= z + 1; $display("%0t third  resumed", $time); end
  end
  initial begin #130 $display("sum=%0d x=%0d y=%0d z=%0d", sum, x, y, z); $finish; end
endmodule
