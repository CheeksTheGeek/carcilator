// LRM 16.3, 16.4 (lane v9-lrm16b).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE deferred_flush
// A deferred assertion report is flushed when its process is rerun before the Observed region (16.4.1): the glitch
// x = 1; #0; x = 0 at t=10 gives the pass of the first run no report; the second run reports its fail.
module t;
  bit x = 0; int fp = 0, ff = 0;
  function void pf(); fp++; endfunction
  function void ff_(); ff++; endfunction
  always_comb assert #0 (x) pf(); else ff_();
  initial begin
    #10 x = 1; #0 x = 0;     // glitch: only the final (failing) evaluation is reported
    #10 x = 1;               // t=20: pass
    #1  x = 0;               // t=21: fail
    #10;
    // fails: t=0, t=10 (glitch end), t=21
    chk("16.4.1.glitch-pass-report-flushed", fp == 1);
    chk("16.4.1.glitch-fail-reported-once", ff == 3);
    $finish; end
endmodule
//// PROBE immediate_cover
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  int n = 0, nd = 0;
  function void nd_(); nd++; endfunction
  always @(posedge clk) begin
    cover (tick % 3 == 0) n++;
    cover #0 (tick % 3 == 0) nd_();
  end
  initial begin #96;      // ticks 0..9 (posedges 5..95): 0,3,6,9 -> 4
    chk("16.3.immediate-cover-pass-statement", n == 4);
    chk("16.4.deferred-cover-pass-statement", nd == 4);
    $finish; end
endmodule
