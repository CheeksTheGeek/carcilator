// LRM 16.12.2 sequence property strength; 16.13.5-16.13.6 .matched (lane v9-lrm16c).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE strong_weak
// 16.12.2: weak(s) holds unless a finite prefix shows s cannot match; strong(s) needs a match. a and b hold at the
// last tick (60) of the simulation, so the c that would complete `b ##1 c` never comes: the weak attempt is not
// refuted, the strong one is.
module t;
  bit clk = 0; always #5 clk = ~clk;       // posedge at 5, 15, ..., 55
  bit a = 0, b = 0, c = 0;
  initial begin #51 a = 1; b = 1; end      // a, b high from 51: sampled at 55
  int fw = 0, fd = 0;
  assert property (@(posedge clk) a |-> weak(b ##1 c)) else fw++;
  assert property (@(posedge clk) a |-> strong(b ##1 c)) else $display("STRONG-FAIL-ACTION");
  assert property (@(posedge clk) a |-> (b ##1 c)) else fd++;    // assert: sequence_expr is evaluated as weak
  // LOG 16.12.2.strong-unfinished-fails-at-end STRONG-FAIL-ACTION
  final begin
    chk("16.12.2.weak-not-failed-at-end", fw == 0);
    chk("16.12.2.default-in-assert-is-weak", fd == 0);
  end
  initial #58 $finish;
endmodule
//// PROBE strong_cover
// 16.12.2: in cover property a sequence_expr is evaluated as strong: the attempt that cannot finish is not a pass.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0, c = 0;
  initial begin #11 a = 1; b = 1; #10 c = 1; #20 a = 0; b = 0; c = 0; #20 a = 1; b = 1; end   // a,b [11,41) c [21,41) a,b [61..)
  int p = 0;
  cover property (@(posedge clk) a ##0 (b ##1 c)) p++;
  initial begin #80;
    chk("16.12.2.cover-sequence-property-counts-matches", p == 2);
    $finish; end
endmodule
//// PROBE seq_matched
// 16.13.5-16.13.6: e1 is clocked by clk (posedge at 10, 20, ...), the destination by clk1 (posedge at 15, 25, ...).
// e1 matches at the clk ticks 30 (a@20, b@30) and 60 (a@50, b@60). matched stores each match until the first clk1 tick
// after it: true at the clk1 ticks 35 and 65 only, not at 45 or 75.
module t;
  bit clk = 0, clk1 = 0;
  initial begin #5; forever #5 clk = ~clk; end
  initial begin #10; forever #5 clk1 = ~clk1; end
  bit a = 0, b = 0;
  initial begin #12 a = 1; #10 a = 0; #1 b = 1; #10 b = 0; #9 a = 1; #10 a = 0; #1 b = 1; #10 b = 0; end   // a [12,22) [42,52); b [23,33) [53,63)
  sequence e1; @(posedge clk) a ##1 b; endsequence
  int hits = 0, tr = 0;
  cover property (@(posedge clk1) e1.matched) hits++;
  cover property (@(posedge clk) e1.triggered) tr++;
  initial begin #90;
    chk("16.13.6.matched-held-until-next-destination-tick", hits == 2);
    chk("16.13.6.triggered-at-source-end-points", tr == 2);
    $finish; end
endmodule
