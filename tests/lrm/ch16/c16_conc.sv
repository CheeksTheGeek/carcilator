// LRM 16.5, 16.12-16.15: concurrent assertions: sampling, actions, disable iff, abort, gating, vacuity.
// clk posedges at 5, 15, 25, ...  Stimulus is changed at negedges (t = 10, 20, ...) unless noted.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE preponed
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0; int n = 0;
  always @(posedge clk) if ($time == 5) a = 1;                   // Active-region change at the first edge, stays 1
  cover property (@(posedge clk) a) n++;
  initial begin
    #40;                                                         // edges 5, 15, 25, 35
    chk("16.5.1.sampled-is-preponed-value", n == 3);             // the edge at 5 sampled the old 0; a postponed sample would give 4
    $finish;
  end
endmodule
//// PROBE default_sampled
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic l; bit b; int ni = 0, nb = 0;
  initial #1 begin l = 1'b0; b = 1'b1; end
  cover property (@(posedge clk) $past(l) === 1'bx) ni++;        // first tick: default sampled value of a logic variable is x
  cover property (@(posedge clk) $past(b) == 1'b0) nb++;
  initial begin
    #30;
    chk("16.5.1.default-sampled-logic-x", ni == 1);
    chk("16.5.1.default-sampled-bit-0", nb == 1);
    $finish;
  end
endmodule
//// PROBE sampled_action
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0; bit got_a, got_sa, ran = 0;
  initial #1 b = 1;
  always @(posedge clk) if ($time == 5) a = 1;                   // Active-region change at the edge
  assert property (@(posedge clk) a == b) else if (!ran) begin got_a = a; got_sa = $sampled(a); ran = 1; end
  initial begin
    #6;
    chk("16.9.3.sampled-in-action-block", ran && got_a == 1 && got_sa == 0);   // action block sees current a; $sampled sees the assertion's value
    $finish;
  end
endmodule
//// PROBE gated_clock
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit en = 0, d = 1; int n = 0, ng = 0;
  always @(negedge clk) en <= ~en;                               // en = 0 at edge 5, 1 at 15, 0 at 25, 1 at 35, 0 at 45
  cover property (@(posedge clk iff en) d) n++;
  cover property (@(posedge clk) d) ng++;
  initial begin
    #47;
    chk("16.5.2.clock-iff-gate", n == 2);
    chk("16.5.2.ungated-clock", ng == 5);
    $finish;
  end
endmodule
//// PROBE disable_iff
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, rst = 0; int f = 0, f2 = 0;
  assert property (@(posedge clk) disable iff (rst) a |=> !a) else f++;
  assert property (@(posedge clk) a |=> !a) else f2++;
  initial begin
    #12 a = 1;                    // a = 1 sampled at edges 15..45
    #8 rst = 1;                   // t=20 .. 50
    #30 rst = 0;
    #2 a = 0;                     // t=52
    #18;                          // t=70
    chk("16.15.disable-iff-suppresses-fail", f == 0);
    chk("16.15.control-without-disable", f2 == 3);
    $finish;
  end
endmodule
//// PROBE disable_iff_async
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 1, rst = 0; int f = 0;
  assert property (@(posedge clk) disable iff (rst) a |=> 0) else f++;   // each attempt fails one tick after it starts
  initial begin
    #7 rst = 1; #2 rst = 0;       // pulse between edges 5 and 15 aborts the attempt that started at 5
    #38;                          // t=47
    chk("16.12.disable-iff-between-edges", f == 3);               // attempts at 15, 25, 35 fail at 25, 35, 45; the one from 5 is disabled
    $finish;
  end
endmodule
//// PROBE actions
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0; int p = 0, f = 0;
  initial begin #12 a = 1; #10 a = 0; #10 a = 1; #10 a = 0; end    // a sampled 1 at edges 15 and 35
  assert property (@(posedge clk) a) p++; else f++;
  initial begin
    #50;                                                           // edges 5..45
    chk("16.14.1.pass-action-count", p == 2);
    chk("16.14.1.fail-action-count", f == 3);
    $finish;
  end
endmodule
//// PROBE default_error
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0;
  assert property (@(posedge clk) a);                             // fails every tick, no else: default $error, simulation continues
  int reached = 0;
  initial begin #30 reached = 1; chk("16.14.1.default-error-continues", reached == 1); $finish; end
endmodule
//// PROBE cover_prop_vs_seq
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 1; int np = 0, ns = 0;
  cover property (@(posedge clk) a ##[1:2] a) np++;
  cover sequence (@(posedge clk) a ##[1:2] a) ns++;
  initial begin
    #52;                                                         // edges 5..45 = 5 ticks
    chk("16.14.3.cover-property-once-per-attempt", np == 4);     // attempts at ticks 0..3 each succeed (tick 4 pending)
    chk("16.14.3.cover-sequence-all-matches", ns == 4 + 3);      // each attempt matches at +1 and +2 where available
    $finish;
  end
endmodule
//// PROBE cover_pass_stmt
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0; int n = 0;
  initial begin #12 a = 1; #10 a = 0; #10 b = 1; end
  cover property (@(posedge clk) a ##1 !a ##1 b) n++;
  initial begin #60 chk("16.14.3.cover-pass-statement", n == 1); $finish; end
endmodule
//// PROBE restrict_no_action
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0; int n = 0;
  restrict property (@(posedge clk) a == 1);
  initial begin #30 chk("16.14.4.restrict-not-checked-in-simulation", 1); $finish; end
endmodule
//// PROBE assume_fail
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0; int f = 0;
  assume property (@(posedge clk) a) else f++;
  initial begin #30 chk("16.14.2.assume-fail-action", f == 3); $finish; end
endmodule
//// PROBE always_form
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0; int f = 0;
  always assert property (@(posedge clk) a) else f++;
  initial begin #30 chk("16.14.5.always-assert-property", f == 3); $finish; end
endmodule
//// PROBE initial_attempt
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0; int f = 0;
  initial assert property (@(posedge clk) a) else f++;            // procedural: one attempt at the next tick only
  initial begin #50 chk("16.14.6.initial-procedural-one-attempt", f == 1); $finish; end
endmodule
//// PROBE procedural_clock_inference
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0, b = 0; int f = 0;
  initial begin #12 a = 1; end
  always @(posedge clk) begin
    assert property (a |-> b) else f++;                          // clock inferred from the enclosing event control
  end
  initial begin #60 chk("16.14.6.inferred-clock-from-always", f == 5); $finish; end
endmodule
//// PROBE default_clocking
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 1, b = 0; int f = 0;
  default clocking cb @(posedge clk); endclocking
  assert property (a |-> b) else f++;                            // clock from default clocking
  initial begin #52 chk("16.16.default-clocking-for-assertion", f == 5); $finish; end
endmodule
//// PROBE default_disable
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 1, b = 0, rst = 1; int f = 0;
  default clocking cb @(posedge clk); endclocking
  default disable iff rst;
  assert property (a |-> b) else f++;
  initial begin #22 rst = 0; #30 chk("16.15.default-disable-iff", f == 3); $finish; end
endmodule
//// PROBE abort_sync
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 1, b = 0, ab = 0; int f = 0;
  assert property (@(posedge clk) sync_accept_on(ab) (a |-> ##2 b)) else f++;
  initial begin
    #22 ab = 1; #10 ab = 0;          // ab sampled true at edge 25 only
    #35;                              // t=67
    chk("16.12.14.sync_accept_on", f == 2);   // attempts 5, 15, 25 accepted; 35 fails at 55 and 45 fails at 65
    $finish;
  end
endmodule
//// PROBE reject_on
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 1, rj = 0; int f = 0;
  assert property (@(posedge clk) sync_reject_on(rj) a) else f++;
  initial begin
    #22 rj = 1; #10 rj = 0;
    #20;
    chk("16.12.14.sync_reject_on", f == 1);
    $finish;
  end
endmodule
//// PROBE case_prop
module t;
  bit clk = 0; always #5 clk = ~clk; bit [1:0] s = 0; bit x = 1; int f = 0;
  assert property (@(posedge clk) case (s) 2'd0: x; 2'd1: !x; default: 1'b1; endcase) else f++;
  initial begin #12 s = 1; #10 s = 2; #10 s = 3; #40 chk("16.12.16.case-property", f == 1); $finish; end
endmodule
//// PROBE recursive
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 1; int f = 0;
  property prop_always(p); p and (1'b1 |=> prop_always(p)); endproperty
  assert property (@(posedge clk) prop_always(a)) else f++;
  initial begin
    #42 a = 0;                    // low [42,48): sampled 0 at the edge 45 (tick 4; edges at 5, 15, ...)
    #6 a = 1;
    #20;
    chk("16.12.17.recursive-property", f == 5);   // attempts started at ticks 0..4 all fail at tick 4
    $finish;
  end
endmodule
