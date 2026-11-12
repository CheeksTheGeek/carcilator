// LRM 16.4, 16.13: deferred assertion action region, multiclock sequences and properties (lane v9-lrm16).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE deferred_reactive
module t;
  bit bnba = 0; int saw = -1, saw2 = -1, cv = 0;
  function void rd1(); saw = bnba; endfunction
  function void rd2(); saw2 = bnba; endfunction
  initial begin
    bnba <= 1;
    assert #0 (0) else rd1();                // action runs in the Reactive region, after the NBA update
    cover #0 (1) rd2();                      // so does a cover pass statement
    #1 chk("16.4.observed-action-in-reactive-fail", saw == 1);
    chk("16.4.observed-action-in-reactive-cover", saw2 == 1);
    $finish;
  end
endmodule
//// PROBE multiclock_seq
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit clk2 = 0; int tick2 = 0; initial begin #1; forever #5 clk2 = ~clk2; end   // posedges at 6, 16, 26, ...
  always @(posedge clk2) tick2 <= tick2 + 1;
  localparam bit [0:15] A = 16'b0010_0100_0000_0000;
  localparam bit [0:15] B = 16'b0010_0010_0000_0000;
  bit a = A[0], b = B[0];
  always @(negedge clk) a <= A[tick];
  always @(negedge clk2) b <= B[tick2];
  int m = 0, fl = 0, ps = 0;
  cover sequence (@(posedge clk) a ##1 @(posedge clk2) b) m++;
  assert property (@(posedge clk) a |=> @(posedge clk2) b) ps++; else fl++;
  initial begin #200;
    chk("16.13.1.multiclock-concat-next-strictly-later-tick", m == 1);
    chk("16.13.2.multiclock-implication-fail-count", fl == 1);
    chk("16.13.2.multiclock-implication-pass-count", ps >= 1);
    $finish; end
endmodule
