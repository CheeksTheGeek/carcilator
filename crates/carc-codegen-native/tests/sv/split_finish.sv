// The shape of the RTLMeter testbench watchdog: the delayed branch always ends the run, and the
// tail of the body writes the register the prefix writes. The unit runs static: the continuation
// cannot overlap a later static commit (the run is finishing, the unit is busy until then).
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  int retired = 0;
  logic bump = 0;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    bump <= (cyc % 3) != 0 && cyc < 30;
  end
  always @(posedge clk) begin
    if (cyc % 10 == 9) begin
      if (retired == 0) begin
        $display("%0t: watchdog cyc=%0d", $time, cyc);
        #10;
        $display("%0t: TEST FAILED retired=%0d", $time, retired);
        $finish;
      end
      retired <= 0;
    end else if (bump) retired <= retired + 1;
    if (cyc == 25) $display("%0t: still running retired=%0d", $time, retired);
  end
  // `bump` stops at cycle 30, so the register stays zero and the watchdog fires
  initial #5000 $finish;
endmodule
