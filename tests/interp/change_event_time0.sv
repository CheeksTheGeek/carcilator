// A plain value-change `always @(x)` whose body does not suspend runs once at time 0, with the
// values the `initial` blocks left (Verilator: V3SenExprBuilder.h createTerm ET_CHANGED fires at
// initialization). Edge controls, named events, `@(*)`, and bodies that suspend do not.
module t;
  logic a;
  int i = 5;
  logic clk = 0, clk2 = 0, b = 0;
  event ev;
  initial a = 1'b1;
  always @(a) $display("[%0t] a=%b", $time, a);
  always @(posedge clk) $display("[%0t] posedge", $time);
  always @(ev) $display("[%0t] ev", $time);
  always @(i) begin
    $display("[%0t] i=%0d start", $time, i);
    #1;
    $display("[%0t] i=%0d end", $time, i);
  end
  always @(b or posedge clk2) $display("[%0t] b or posedge clk2 b=%b clk2=%b", $time, b, clk2);
  initial begin
    #2 i = 6;
    #1 a = 0;
    #1 clk = 1;
    #1 b = 1;
    #1 clk2 = 1;
    #1 -> ev;
    #1 $finish;
  end
endmodule
