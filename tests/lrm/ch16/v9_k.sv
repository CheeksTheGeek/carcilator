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
//// PROBE until_seq
// 16.12.12: p until q over sequence operands; the evaluation of an operand that starts at tick u is decided at its end.
// Signals are loaded at the negedge so the sample at posedge i is bit i of each vector.
module cs #(parameter bit [0:11] AV = 0, XV = 0, YV = 0, parameter int KIND = 0) (input bit clk, output int f);
  bit a, x, y; int k = 0;
  initial begin a = AV[0]; x = XV[0]; y = YV[0]; f = 0; end
  always @(negedge clk) if (k < 11) begin k++; a = AV[k]; x = XV[k]; y = YV[k]; end
  if (KIND == 0) begin : g
    assert property (@(posedge clk) a |-> ((x ##1 x) until y)) else f++;
  end else if (KIND == 1) begin : g
    assert property (@(posedge clk) a |-> ((x ##1 x) until_with (y ##1 y))) else f++;
  end else begin : g
    assert property (@(posedge clk) a |-> ((x ##1 x) until (y ##1 y))) else f++;
  end
endmodule
module t;
  bit clk = 0; always #5 clk = ~clk;
  int fa, fb, fc, fd, fe, ff, fg;
  // a: x holds for two ticks at every evaluation up to tick 3 and y comes at tick 3: no failure
  cs #(12'b100000000000, 12'b111110000000, 12'b000100000000, 0) ua (clk, fa);
  // b: x ##1 x fails at the evaluation that starts at tick 1 (x is low at tick 2), y never
  cs #(12'b100000000000, 12'b110000000000, 12'b000000000000, 0) ub (clk, fb);
  // c: two attempts (ticks 0, 1) are alive and fail together, each reported, at the evaluation of tick 4
  cs #(12'b110000000000, 12'b111110000000, 12'b000000000000, 0) uc (clk, fc);
  // d: until_with: q (y ##1 y) at tick 2 together with p (x ##1 x) at tick 2
  cs #(12'b100000000000, 12'b111100000000, 12'b001100000000, 1) ud (clk, fd);
  // e: until_with: p fails at the evaluation of tick 1 before q
  cs #(12'b100000000000, 12'b110000000000, 12'b001100000000, 1) ue (clk, ff);
  // f: until_with: q holds at tick 2 but p (x ##1 x) does not there, so the property fails
  cs #(12'b100000000000, 12'b111000000000, 12'b001100000000, 1) uf (clk, fe);
  // g: the same signals with plain until: q at tick 2 ends it, p is not required there
  cs #(12'b100000000000, 12'b111000000000, 12'b001100000000, 2) ug (clk, fg);
  initial begin #200;
    chk("16.12.12.until-seq-lhs-q-ends-it", fa == 0);
    chk("16.12.12.until-seq-lhs-fails-before-q", fb == 1);
    chk("16.12.12.until-seq-two-attempts-each-reported", fc == 2);
    chk("16.12.12.until_with-seq-overlap-passes", fd == 0);
    chk("16.12.12.until_with-seq-lhs-fails-first", ff == 1);
    chk("16.12.12.until_with-seq-lhs-must-hold-with-q", fe == 1);
    chk("16.12.12.until-seq-lhs-not-required-with-q", fg == 0);
    $finish; end
endmodule
//// PROBE rec_until
// 16.12.17: recursive properties unroll per attempt, so all attempts alive at the failing tick fail together and each is
// reported (16.14). Edges at 5, 15, 25, ...; x is low [38,52): sampled 0 at 45.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a1 = 0, a2 = 0, x = 1, y = 0, y2 = 0;
  initial begin a1 = 1; a2 = 1; #8 a1 = 0; #10 a2 = 0; end    // a1 sampled at 5; a2 sampled at 5 and 15
  initial begin #22 y2 = 1; #6 y2 = 0; end                    // y2 sampled 1 at 25
  initial begin #38 x = 0; #14 x = 1; end
  int f1 = 0, f2 = 0, f3 = 0, f4 = 0;
  property weak_until(p, q); q or (p and (1'b1 |=> weak_until(p, q))); endproperty
  property always_p(p); p and (1'b1 |=> always_p(p)); endproperty
  assert property (@(posedge clk) a1 |-> weak_until(x, y)) else f1++;
  assert property (@(posedge clk) a1 |-> weak_until(x, y2)) else f2++;
  assert property (@(posedge clk) a2 |-> weak_until(x, y)) else f3++;
  assert property (@(posedge clk) always_p(x)) else f4++;
  initial begin #100;
    chk("16.12.17.weak-until-recursion-fails-when-p-fails", f1 == 1);
    chk("16.12.17.weak-until-recursion-q-ends-it", f2 == 0);
    chk("16.12.17.weak-until-recursion-two-attempts", f3 == 2);
    chk("16.12.17.always-recursion-attempts-fail-together", f4 == 5);   // the attempts from the edges 5, 15, 25, 35, 45 are all alive at 45
    $finish; end
endmodule
//// PROBE mc_local_carry
// 16.13.7: a local variable assigned in one clock stage keeps that value in the later stages of the same attempt, however the
// signal it was copied from changes afterwards. clk edges at 10, 20, ...; clk1 edges at 15, 25, 35, ...
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, d = 0, b = 0, c = 0;
  initial begin #12 a = 1; d = 1; #10 a = 0; d = 0; end     // a, d sampled 1 at the clk edge 20; d is 0 again at the clk1 edge 25
  initial begin #24 b = 1; #4 b = 0; end                    // b sampled 1 at the clk1 edge 25
  initial begin #30 c = 1; #8 c = 0; end                    // c sampled 1 at the clk1 edge 35
  int m1 = 0, m2 = 0, m3 = 0, m4 = 0, m5 = 0;
  sequence s1; int x; @(posedge clk) (a, x = d) ##1 @(posedge clk1) (x && !d); endsequence   // x is 1, d is 0 at 25
  sequence s2; int x; @(posedge clk) (a, x = d) ##1 @(posedge clk1) (d == x); endsequence    // d is 0 at 25, x is 1
  sequence s3; int x; @(posedge clk) (a, x = d) ##1 @(posedge clk1) b ##1 (c == x); endsequence   // read two clk1 ticks later
  sequence s4; int x; @(posedge clk) (a, x = d) ##1 @(posedge clk1) b ##1 (c != x); endsequence
  sequence s5; int x; @(posedge clk) (a, x = d + 1) ##0 @(posedge clk1) (x == 2); endsequence    // ##0: the same tick
  cover sequence (s1) m1++;
  cover sequence (s2) m2++;
  cover sequence (s3) m3++;
  cover sequence (s4) m4++;
  cover sequence (s5) m5++;
  initial begin #80;
    chk("16.13.7.carried-value-not-the-current-signal", m1 == 1 && m2 == 0);
    chk("16.13.7.carried-value-read-at-a-later-age-of-the-stage", m3 == 1 && m4 == 0);
    chk("16.13.7.overlap-hand-off-carries-the-value", m5 == 1);
    $finish; end
endmodule
//// PROBE and_locals
// 16.10: a local variable assigned in both operands of `and` / `intersect` keeps its own value in each operand; the value flows
// out of the composite only if exactly one operand assigns it. clk edges at 10, 20, ...
module t;
  bit clk = 0; initial begin #5; forever #5 clk = ~clk; end
  bit a = 0, b = 0, d1 = 0, d2 = 0;
  initial begin #12 a = 1; d1 = 1; d2 = 0; #10 b = 1; a = 0; d1 = 0; d2 = 1; #10 b = 0; d2 = 0; end   // at 20: a, d1; at 30: b, d2
  int m1 = 0, m2 = 0;
  // each operand has its own x: the left x = d1 (1 at 20), the right x = d1 (also read at 20, 1); both match at 30 together
  sequence s1; int x, y; (a, x = d1) ##1 (b && x) and (a, y = d1) ##1 (b && y); endsequence
  // the operands read their own copies: left reads x (= d1 = 1), right reads y (= d2 = 0 at 20): right never matches
  sequence s2; int x, y; (a, x = d1) ##1 (b && x) and (a, y = d2) ##1 (b && y); endsequence
  // the same variable assigned differently in the two operands: each operand reads its own value (16.10)
  sequence s3; int x; (a, x = d1) ##1 (b && x) and (a, x = d2) ##1 (b && !x); endsequence
  sequence s4; int x; (a, x = d1) ##1 (b && x) intersect (a, x = d2) ##1 (b && !x); endsequence
  int m3 = 0, m4 = 0;
  cover sequence (@(posedge clk) s1) m1++;
  cover sequence (@(posedge clk) s2) m2++;
  cover sequence (@(posedge clk) s3) m3++;
  cover sequence (@(posedge clk) s4) m4++;
  initial begin #80;
    chk("16.10.and-same-variable-each-operand-reads-its-own", m3 == 1);
    chk("16.10.intersect-same-variable-each-operand-reads-its-own", m4 == 1);
    chk("16.10.and-operands-keep-their-own-locals", m1 == 1);
    chk("16.10.and-operand-with-false-local-does-not-match", m2 == 0);
    $finish; end
endmodule
