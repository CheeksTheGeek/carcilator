// `always #d clk <= !clk;` (RTLMeter Servant's testbench) is a kernel clock tick, not a thread:
// the toggle is queued for the NBA region of the tick's time step, as the thread would do. Flops
// on the clock, a counter driven by the other edge, a time-0 stimulus and a second generator that
// ticks at the same instants (ordering of the toggles of two clocks in one step).
module top;
  logic clk = 1'b0;
  logic clk2 = 1'b0;
  logic rst = 1'b1;
  logic [7:0] a = 0, b = 0, c = 0;
  always #3 clk <= !clk;
  always #3 clk2 <= !clk2;
  initial #7 rst = 1'b0;
  always @(posedge clk) a <= rst ? 8'd0 : a + 8'd1;
  always @(negedge clk) b <= a + 8'd2;
  always @(posedge clk2) c <= c + {7'd0, clk} + 8'd1;
  always @(posedge clk) if (a == 8'd9) $display("%0t a=%0d b=%0d c=%0d", $time, a, b, c);
  initial begin
    #100;
    $display("a=%0d b=%0d c=%0d clk=%b", a, b, c, clk);
    $finish;
  end
endmodule
