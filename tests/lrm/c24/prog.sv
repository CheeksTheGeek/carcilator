`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module dut(input logic clk, output logic [3:0] q);
  initial q = 0;
  always @(posedge clk) q <= q + 1;
endmodule
program tb(input logic clk, input logic [3:0] q);
  int seen;
  int count = 0;
  initial begin
    // 24.3: program code runs in the Reactive region: it sees values after the design's NBA update of this timestep
    @(posedge clk);
    seen = q;
    `CHK("24.4.program-sees-post-NBA-value", seen == 1)
    @(posedge clk);
    `CHK("24.4.program-sees-post-NBA-value-2", q == 2)
    count++;
  end
  final `CHK("24.3.program-final-block", count == 1)
endprogram
program p2;
  int x;
  initial begin x = 1; #3; `CHK("24.3.program-delay", $time == 3); end
endprogram
module t;
  logic clk = 0; logic [3:0] q;
  dut d(.clk(clk), .q(q));
  tb  b(.clk(clk), .q(q));
  p2  pp();
  always #5 clk = ~clk;
  initial begin
    #30;
    $display("FAIL 24.7.sim-continued-after-all-programs-finished");
  end
endmodule
