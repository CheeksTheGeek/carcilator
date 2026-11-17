// A lone `always #d clk <= !clk;`: the kernel applies the toggle in place when nothing else runs in the step
// (`Kernel::nba_t_tick`) and queues it as before otherwise. The steps below cover both: a plain step, a step
// where a timed `initial` wakes at the toggle's instant (the write must wait for the NBA region), an event
// thread watching the clock (woken by the in-place store), a combinational reader of the clock and a flop.
module top;
  logic clk = 1'b0;
  logic [7:0] a = 0, e = 0, w = 0;
  logic [7:0] seen = 0;
  wire inv = ~clk;
  always #4 clk <= !clk;
  always @(posedge clk) a <= a + 8'd1;
  always @(clk) e <= e + 8'd1;
  always @(inv) w <= w + 8'd1;
  // wakes at the instants of toggles (t = 8, 16, 24) and in between
  initial begin
    #8 seen = a;
    #8 seen = seen + a;
    #5 seen = seen + 8'd1;
    #3 seen = seen + a;
  end
  always @(negedge clk) $display("%0t neg a=%0d e=%0d w=%0d seen=%0d", $time, a, e, w, seen);
  initial begin
    #77;
    $display("a=%0d e=%0d w=%0d seen=%0d clk=%b", a, e, w, seen, clk);
    $finish;
  end
endmodule
