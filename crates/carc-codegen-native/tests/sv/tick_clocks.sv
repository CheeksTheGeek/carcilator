`timescale 1ns/100ps
// Free-running clock generators (`always #d c = ~c;`) are timed events of the kernel; two clocks
// whose edges coincide, a monitor on each, a clock the initial block also writes.
module top;
  logic clk = 0, jclk = 0, gate = 0;
  always #5 clk = ~clk;
  always #16.5 jclk = ~jclk;
  always #7 gate = ~gate;
  initial gate = 1;
  int a = 0, b = 0, c = 0;
  always @(posedge clk) a <= a + 1;
  always @(posedge jclk) b <= b + 1;
  always @(negedge gate) c <= c + 1;
  always @(clk or jclk) if (clk && jclk) $display("%0t both high a=%0d b=%0d", $time, a, b);
  initial begin
    #200 $display("%0t a=%0d b=%0d c=%0d", $time, a, b, c);
    $finish;
  end
endmodule
