`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 32.7: default pulse limits of an annotated delay follow the invocation percentages (run with
// --pulse-reject-percent 40 --pulse-error-percent 80), PATHPULSEPERCENT, and INCREMENT mode on
// pulse limits (not below 0)
module dly (input a, output y);
  assign y = a;
  specify (a => y) = 10; endspecify
endmodule
module t;
  reg a = 0; wire y1, y2, y3, y4;
  dly u1 (a, y1); dly u2 (a, y2); dly u3 (a, y3); dly u4 (a, y4);
  initial $sdf_annotate("sdf7.sdf", t);
  initial begin
    // pulse width 6 at 100: u1 delay 20 limits 8 and 16: rejected; u2 delay 10 limits 2 and 5: passes;
    // u3 limits (percent of 10: 4, 8) + (-4, -1) = 0 and 7: x; u4 limits 0: passes
    #100 a = 1; #6 a = 0; #4.5;
    `CHK("32.7.sdf-delay-default-limits-from-percentages", y1 === 1'b0)
    `CHK("32.7.pathpulsepercent-pulse-passes", y2 === 1'b1)
    `CHK("32.7.increment-limits-x-pulse", y3 === 1'bx)
    `CHK("32.7.increment-limits-clamped-to-zero", y4 === 1'b1)
    #30;
    `CHK("32.7.all-quiet-after", y1 === 1'b0 && y2 === 1'b0 && y3 === 1'b0 && y4 === 1'b0)
  end
  initial #300 $finish;
endmodule
