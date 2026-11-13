`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 30.7.2: global reject/error limit percentages (run with --pulse-reject-percent 40
// --pulse-error-percent 80: reject below 4, x from 4 to below 8, pass from 8) and 30.7.4.1 the
// global pulse style (run with -GDET=1 --pulse-on-detect: the x starts at detection)
module buf10 (input a, output y);
  assign y = a;
  specify (a => y) = 10; endspecify
endmodule
module t;
  parameter DET = 0;
  reg a = 0; wire y;
  buf10 u (a, y);
  initial begin
    #100 a = 1; #3 a = 0;
    #12 `CHK("30.7.2.pulse-below-reject-limit-rejected", y === 1'b0)
    #85 a = 1; #6 a = 0;
    #0.5 `CHK("30.7.4.1.on-detect-x-at-detection", y === (DET ? 1'bx : 1'b0))
    #3 `CHK("30.7.4.1.on-event-x-not-yet", y === (DET ? 1'bx : 1'b0))
    #1.5 `CHK("30.7.2.pulse-between-limits-x", y === 1'bx)
    #6.5 `CHK("30.7.2.x-pulse-ends", y === 1'b0)
    #85 a = 1; #9 a = 0;
    #1.5 `CHK("30.7.2.pulse-above-error-limit-passes", y === 1'b1)
    #10 `CHK("30.7.2.passed-pulse-ends", y === 1'b0)
  end
  initial #500 $finish;
endmodule
