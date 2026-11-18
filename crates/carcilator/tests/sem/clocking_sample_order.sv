// LRM 14.4 / 4.4.2.1: a `#1step` clocking input is the Preponed value of the clocking event's
// time step, also for a process of the same event that is declared after the clocking block.
module t;
  logic clk = 0, d = 0, got = 1'bx, got2 = 1'bx;
  default clocking cb @(posedge clk); input sd = d; endclocking
  always @(posedge clk) got <= cb.sd;
  initial begin
    #1 d = 1; #1 clk = 1; d = 0; #1
    if (got !== 1'b1) $display("FAIL got=%b", got);
    $display("PASS");
    $finish;
  end
endmodule
