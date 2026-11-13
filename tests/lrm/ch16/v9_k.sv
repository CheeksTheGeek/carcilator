// LRM 16.13 / 16.14 attempt multiplicity at a clock hand-off (lane v9-lrm16d). clk posedges at 10,20,30,...;
// clk1 posedges at 42, 82, 122 (every fourth clk tick). a is high at the clk ticks 20, 30, 40: three attempts
// hand off to the same clk1 tick 42, and 16.14 evaluates and reports every attempt on its own.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE mult_fail
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #22; forever #20 clk1 = ~clk1; end
  bit a = 0, b = 0;
  initial begin #15 a = 1; #30 a = 0; end   // a high [15,45): sampled 1 at 20, 30, 40
  int f1 = 0, p1 = 0, f2 = 0, f3 = 0;
  assert property (@(posedge clk) a |-> @(posedge clk1) b) p1++; else f1++;
  assert property (@(posedge clk) a |=> @(posedge clk1) b) else f2++;
  assert property (@(posedge clk) a ##0 @(posedge clk1) b) else f3++;
  initial begin #130;
    chk("16.14.hand-off-overlap-three-failing-attempts", f1 == 3);
    chk("16.14.hand-off-overlap-pass-count-only-vacuous", p1 == 9);   // 12 clk ticks, 3 with a: the other 9 pass vacuously
    chk("16.14.hand-off-nonoverlap-three-failing-attempts", f2 == 3);
    chk("16.14.hand-off-seq-failing-attempts", f3 == 12);   // 3 fail in the clk1 stage, 9 have a false at their own tick
    $finish; end
endmodule
//// PROBE mult_pass
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #22; forever #20 clk1 = ~clk1; end
  bit a = 0, b = 0;
  initial begin #15 a = 1; #30 a = 0; end
  initial begin #41 b = 1; #5 b = 0; end    // b high [41,46): sampled 1 at the clk1 tick 42
  int f1 = 0, p1 = 0, m = 0;
  assert property (@(posedge clk) a |-> @(posedge clk1) b) p1++; else f1++;
  cover sequence (@(posedge clk) a ##1 @(posedge clk1) b) m++;
  initial begin #130;
    chk("16.14.hand-off-three-passing-attempts", p1 == 12 && f1 == 0);   // 3 non-vacuous + 9 vacuous
    chk("16.14.hand-off-cover-three-matches", m == 3);
    $finish; end
endmodule
//// PROBE mult_lane
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #22; forever #20 clk1 = ~clk1; end
  bit a = 0, b = 0, c = 0;
  initial begin #15 a = 1; #30 a = 0; end
  initial begin #41 b = 1; #5 b = 0; end    // b is 1 at the clk1 tick 42, c is 0 at the next one (82)
  int f1 = 0, p1 = 0;
  // the three attempts all start the clk1 stage at 42 and fail together at 82, one tick (one lane) later
  assert property (@(posedge clk) a |-> @(posedge clk1) b ##1 c) p1++; else f1++;
  initial begin #130;
    chk("16.14.hand-off-delayed-stage-three-failing-attempts", f1 == 3);
    $finish; end
endmodule
//// PROBE mult_two_windows
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #22; forever #20 clk1 = ~clk1; end
  bit a = 0, b = 0;
  // hand-off to 42 (b low): the clk ticks 20, 30, 40; to 82 (b high): the clk ticks 60 and 70
  initial begin #15 a = 1; #30 a = 0; #9 a = 1; #20 a = 0; end   // a high [15,45) and [54,74): sampled 1 at 20,30,40,60,70
  initial begin #55 b = 1; #30 b = 0; end    // high [55,85): sampled 1 at the clk1 tick 82
  int f1 = 0, p1 = 0;
  assert property (@(posedge clk) a |-> @(posedge clk1) b) p1++; else f1++;
  initial begin #130;
    chk("16.14.hand-off-windows-fail-count", f1 == 3);
    chk("16.14.hand-off-windows-pass-count", p1 == 9);   // 2 non-vacuous + 7 vacuous
    $finish; end
endmodule
