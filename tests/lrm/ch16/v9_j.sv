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
