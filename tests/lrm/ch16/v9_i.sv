// LRM 16.13 multiclock sequences and properties (lane v9-lrm16c). Clocks: clk posedges at 10,20,30,...; clk1
// posedges at 15,25,35,... (half a period later); clkb is clk through a continuous assignment (same time step).
// Data change times sit between ticks so every sampled value is known from the schedule alone.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE mc_next_strict
module t;
  bit clk = 0, clk1 = 0; wire clkb = clk;
  initial begin #5; forever #5 clk = ~clk; end   // posedge at 10, 20, ...
  initial begin #10; forever #5 clk1 = ~clk1; end   // posedge at 15, 25, ...
  bit a = 0, b = 0, b2 = 0;
  initial begin #12 a = 1; b2 = 1; #10 a = 0; b2 = 0; #1 b = 1; #10 b = 0; end   // a, b2 high [12,22); b high [23,33)
  int m = 0, m2 = 0, m0 = 0;
  // 16.13.1: ##1 goes to the nearest strictly subsequent tick of the second clock; clkb ticks with clk at 20 and 30.
  cover sequence (@(posedge clk) a ##1 @(posedge clkb) b) m++;       // a@20, b@30 -> 1 match
  cover sequence (@(posedge clk) a ##1 @(posedge clkb) b2) m2++;     // b2@30 is 0, b2@20 is not strictly later -> none
  // 16.13.1: ##0 may overlap: b2@20 is the same tick.
  cover sequence (@(posedge clk) a ##0 @(posedge clkb) b2) m0++;     // a@20 && b2@20 -> 1 match
  initial begin #100;
    chk("16.13.1.concat-1-strictly-later-tick", m == 1);
    chk("16.13.1.concat-1-not-the-same-tick", m2 == 0);
    chk("16.13.1.concat-0-same-tick", m0 == 1);
    $finish; end
endmodule
//// PROBE mc_chain3
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end   // posedge at 10, 20, ...
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, b = 0, c = 0;
  // a high at the clk tick 20, b at the clk1 tick 25, c at the clk tick 30: one full chain; a again at 50 but b low at 55.
  initial begin #12 a = 1; #10 a = 0; #1 b = 1; #5 b = 0; #1 c = 1; #7 c = 0; #8 a = 1; #10 a = 0; end   // a [12,22) [44,54), b [23,28), c [29,36)
  int m = 0, fl = 0, ps = 0;
  // 16.13.4 (a): clock changes at ##1 and changes back; the end point is a tick of the last clock.
  cover sequence (@(posedge clk) a ##1 @(posedge clk1) b ##1 @(posedge clk) c) m++;
  assert property (@(posedge clk) a |=> @(posedge clk1) b ##1 @(posedge clk) c) ps++; else fl++;
  initial begin #100;
    chk("16.13.4.three-stage-cover-match-count", m == 1);
    chk("16.13.2.multiclock-implication-chain-fail-count", fl == 1);
    chk("16.13.2.multiclock-implication-chain-pass-count", ps >= 1);
    $finish; end
endmodule
//// PROBE mc_impl
module t;
  bit clk = 0, clk1 = 0; wire clkb = clk;
  initial begin #5; forever #5 clk = ~clk; end   // posedge at 10, 20, ...
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, b = 0, d = 0, x = 0;
  // a high [12,22); b high [32,42) ; d high [37,47)
  initial begin #12 a = 1; #10 a = 0; #10 b = 1; #5 d = 1; #5 b = 0; #5 d = 0; end
  int f1 = 0, p1 = 0, f2 = 0, p2 = 0, f3 = 0, p3 = 0, f4 = 0;
  // 16.13.2 |-> : the consequent clock ticks at the end of the antecedent (clkb with clk at 20): checked at once.
  assert property (@(posedge clk) a |-> @(posedge clkb) a) p1++; else f1++;
  // 16.13.2 |=> : strictly later tick: a@20, then clkb at 30, where a is already low.
  assert property (@(posedge clk) a |=> @(posedge clkb) a) p2++; else f2++;
  // 16.13.3 clock flow: clk flows across |=> to b (clk tick 30: b low at 30) so b fails; the d part is never reached.
  assert property (@(posedge clk) a |=> b ##1 @(posedge clk1) d) p3++; else f3++;
  // 16.13.2 |-> with a consequent on a clock whose next tick is later: a@20 -> clk1 at 25: b is low at 25.
  assert property (@(posedge clk) a |-> @(posedge clk1) b) else f4++;
  initial begin #100;
    chk("16.13.2.overlap-impl-same-tick-no-fail", f1 == 0);
    chk("16.13.2.overlap-impl-same-tick-pass", p1 >= 1);
    chk("16.13.2.nonoverlap-impl-strictly-later-fails", f2 == 1);
    chk("16.13.3.clock-flows-across-nonoverlap-impl", f3 == 1);
    chk("16.13.2.overlap-impl-next-tick-of-other-clock", f4 == 1);
    $finish; end
endmodule
//// PROBE mc_flow_pass
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end   // posedge at 10, 20, ...
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, b = 0, d = 0;
  // a high [12,22) -> clk tick 20; b high [32,42) -> clk tick 40 is wrong: |=> goes to clk tick 30 where b must hold.
  initial begin #12 a = 1; #10 a = 0; #5 b = 1; #6 d = 1; #7 b = 0; #5 d = 0; end   // a [12,22), b [27,40), d [33,45)
  int f3 = 0, p3 = 0;
  // 16.13.3 clock flow, 16.13.4 (f): b is a clk term (tick 30), then ##1 moves to clk1 tick 35 where d must hold.
  assert property (@(posedge clk) a |=> b ##1 @(posedge clk1) d) begin p3++; end else f3++;
  initial begin #100;
    chk("16.13.3.flow-then-clock-change-no-fail", f3 == 0);
    chk("16.13.3.flow-then-clock-change-pass", p3 >= 1);
    $finish; end
endmodule
//// PROBE mc_if_else
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end   // posedge at 10, 20, ...
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit c = 1, a = 0, b = 0, e = 0;
  // c high at all clk ticks. At the clk tick 20 the condition holds: b is checked at the nearest clk1 tick at or after: 25.
  initial begin #14 b = 1; #8 b = 0; end    // b high [14,22): at 15 yes, at 25 no
  int f1 = 0, f2 = 0;
  assert property (@(posedge clk) c ##1 1 |-> if (c) @(posedge clk1) b else @(posedge clk) e) else f1++;
  // else branch: no c; the else branch is checked at the nearest clk tick (same tick): e is low -> fails each time.
  assert property (@(posedge clk) !c |-> if (c) @(posedge clk1) b else @(posedge clk) e) else f2++;
  initial begin #50;
    chk("16.13.2.if-branch-other-clock-checked-at-next-tick", f1 >= 1);
    $finish; end
endmodule
//// PROBE mc_sampled_clocked
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end   // posedge at 10, 20, ...
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, x = 0;
  // x rises at 17, so between the clk1 ticks 15 and 25 it rises; falls at 27; rises again at 37.
  initial begin #12 a = 1; #5 x = 1; #5 a = 0; #5 x = 0; #10 x = 1; end
  int f = 0, p = 0;
  // 16.9.3 / 16.13.3: $rose inside the clk1 stage compares clk1-tick samples (x: 0 at 15, 1 at 25 -> rose).
  assert property (@(posedge clk) a |-> @(posedge clk1) $rose(x)) p++; else f++;
  initial begin #60;
    chk("16.13.3.rose-uses-stage-clock-no-fail", f == 0);
    chk("16.13.3.rose-uses-stage-clock-pass", p >= 1);
    $finish; end
endmodule
//// PROBE mc_negedge_disable
// clk posedge at 10, 20, ...; clk1 negedge at 20, 30, ... (coincides with clk posedges: the next tick must be strictly later).
module t;
  bit clk = 0, clk1 = 0, rst = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #15; forever #5 clk1 = ~clk1; end   // posedge 15, 25, ..; negedge 20, 30, ...
  bit a = 0, b = 0;
  // a [22,32) -> sampled 1 at clk 30; b [33,43) -> sampled 1 at the negedge 40. a [52,62) -> clk 60; b low at 70; rst [63,73).
  initial begin #22 a = 1; #10 a = 0; #1 b = 1; #10 b = 0; #9 a = 1; #10 a = 0; #1 rst = 1; #10 rst = 0; end
  int fn = 0, fd = 0, pn = 0;
  assert property (@(posedge clk) a |=> @(negedge clk1) b) pn++; else fn++;
  assert property (@(posedge clk) disable iff (rst) a |=> @(negedge clk1) b) else fd++;
  initial begin #100;
    chk("16.13.2.negedge-clock-strictly-later-than-coincident-tick", fn == 1);
    chk("16.12.14.disable-iff-aborts-multiclock-attempt", fd == 0);
    chk("16.13.2.negedge-clock-pass", pn >= 1);
    $finish; end
endmodule
//// PROBE mc_named
// 16.13.4 (a)-(c), (e): a named multiclocked sequence, as a property, and in an implication.
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, b = 0, c = 0;
  // a [12,22) -> clk 20; b [23,28) -> clk1 25; c [29,36) -> clk 30.
  initial begin #12 a = 1; #10 a = 0; #1 b = 1; #5 b = 0; #1 c = 1; #7 c = 0; end
  sequence mult_s; @(posedge clk) a ##1 @(posedge clk1) b ##1 @(posedge clk) c; endsequence
  property mult_p2; mult_s; endproperty
  int m = 0, f = 0, p = 0;
  cover sequence (mult_s) m++;
  assert property (@(posedge clk) a |-> mult_p2) p++; else f++;
  initial begin #50;
    chk("16.13.4.named-multiclock-sequence-cover", m == 1);
    chk("16.13.4.named-multiclock-property-in-implication", f == 0 && p >= 1);
    $finish; end
endmodule
//// PROBE mc_local
// 16.13.7 / 16.10: a local variable assigned in the clk stage is read in the clk1 stage of the same attempt.
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, b = 0, d = 0;
  initial begin #12 a = 1; d = 1; b = 1; #10 a = 0; d = 0; end   // a, d, b high [12,22): d=1 at clk 20, b=1 at clk1 15 and 25? b stays high to the end
  sequence s; int x; @(posedge clk) (a, x = d) ##1 @(posedge clk1) (b == x); endsequence
  int m = 0;
  cover sequence (s) m++;
  initial begin #50;
    chk("16.13.7.local-variable-flows-across-clock-change", m == 1);
    $finish; end
endmodule
