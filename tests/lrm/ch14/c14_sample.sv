// LRM 14.3, 14.4, 14.13: input skews and sampling.  clk posedges at 5, 15, 25.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE default1step
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] d1 = 0;
  clocking c1 @(posedge clk); input d1; endclocking            // default input skew is 1step
  initial #14 d1 = 1;
  always @(posedge clk) if ($time == 15) d1 = 2;                // Active-region change at the edge
  always @(c1) if ($time == 15) chk("14.13.1step-preponed", c1.d1 == 1 && d1 == 2);
  initial begin
    #16 chk("14.13.hold-between-events", c1.d1 == 1);
    #10 chk("14.13.resample-next-event", c1.d1 == 2);
    $finish;
  end
endmodule
//// PROBE explicit_skew
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] d2 = 0;
  clocking c2 @(posedge clk); input #2 d2; endclocking
  initial begin #12 d2 = 1; #2 d2 = 2; end                       // sampled at t=13 for the edge at 15
  always @(c2) if ($time == 15) chk("14.4.explicit-skew", c2.d2 == 1 && d2 == 2);
  initial #20 $finish;
endmodule
//// PROBE default_skew_item
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] dp = 0;
  clocking cd @(posedge clk); default input #3; input dp; endclocking
  initial begin #11 dp = 1; #2 dp = 2; end                       // t=12 -> 1
  always @(cd) if ($time == 15) chk("14.3.default-skew-item", cd.dp == 1 && dp == 2);
  initial #20 $finish;
endmodule
//// PROBE skew0
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] d0 = 0;
  clocking c0 @(posedge clk); input #0 d0; endclocking
  always @(posedge clk) d0 <= d0 + 1;                            // NBA at each edge
  always @(c0) if ($time == 15) chk("14.13.skew0-observed", c0.d0 == 2);
  initial #20 $finish;
endmodule
//// PROBE skew_time_unit
`timescale 1ns/1ps
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] dq = 0;
  clocking cq @(posedge clk); input #500ps dq; endclocking       // skew carries its own unit
  initial begin #14.4 dq = 1; #0.2 dq = 2; end                   // 14.4ns -> 1, 14.6ns -> 2; sampled at 14.5ns
  always @(cq) if ($time == 15) chk("14.4.skew-time-literal", cq.dq == 1);
  initial #20 $finish;
endmodule
//// PROBE skew_param
module t;
  bit clk = 0; always #5 clk = ~clk;
  parameter SK = 2;
  logic [7:0] dp = 0;
  clocking cd @(posedge clk); input #SK dp; endclocking
  initial begin #12 dp = 1; #2 dp = 2; end
  always @(cd) if ($time == 15) chk("14.4.skew-parameter", cd.dp == 1);
  initial #20 $finish;
endmodule
//// PROBE inout_input_sample
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] io = 0;
  clocking ci @(posedge clk); inout io; endclocking
  initial #14 io = 7;
  always @(ci) if ($time == 15) chk("14.3.inout-reads-input", ci.io == 7);
  initial #20 $finish;
endmodule
//// PROBE two_blocks_one_signal
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] s = 0;
  clocking pa @(posedge clk); input s; endclocking
  clocking na @(negedge clk); input s; endclocking
  initial begin #7 s = 1; #5 s = 2; end                           // 7 -> 1, 12 -> 2
  initial begin
    #13 chk("14.6.shared-signal-own-clock", pa.s == 0 && na.s == 1);   // pa sampled at edge 5 (0), na at edge 10 (1)
    $finish;
  end
endmodule
