// An edge-triggered body that suspends on a rare branch: the static prefix runs every edge, the
// rest of the activation (after #23) is a kernel continuation; edges during it are not seen.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  int slow = 0;
  int tail = 0;
  logic fire = 0;
  always @(negedge clk) begin
    cyc <= cyc + 1;
    if (fire) begin
      $display("%0t: fire cyc=%0d", $time, cyc);
      #23;
      slow <= slow + 1;
      $display("%0t: resumed slow=%0d tail=%0d", $time, slow, tail);
    end else begin
      tail <= tail + 1;
    end
  end
  always @(posedge clk) begin
    fire <= (cyc % 7) == 3;
    if (cyc == 40) begin
      $display("%0t: done cyc=%0d slow=%0d tail=%0d", $time, cyc, slow, tail);
      $finish;
    end
  end
endmodule
