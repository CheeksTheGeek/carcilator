// LRM 16.8-16.17 hand-written probes (lane v9-lrm16). Expected values derived by hand from the LRM text.
// Stimulus: arrays indexed by clock tick k (posedge k samples element k; element 0 is the initial value).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE lv_basic
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] A = 16'b0110_0001_0010_0000;
  localparam bit [3:0] D [16] = '{0,5,9,0,0,0,0,3,0,0,6,0,0,0,0,0};
  localparam bit [3:0] Q [16] = '{0,0,0,5,9,0,0,0,0,3,0,0,7,0,0,0};
  bit a = A[0]; logic [3:0] d = D[0], q = Q[0];
  always @(negedge clk) begin a <= A[tick]; d <= D[tick]; q <= Q[tick]; end
  int m = 0, fl = 0, ps = 0;
  sequence s1; logic [3:0] x; (a, x = d) ##2 (q == x); endsequence
  property p1; logic [3:0] x; (a, x = d) |=> ##1 (q == x); endproperty
  cover sequence (@(posedge clk) s1) m++;
  assert property (@(posedge clk) p1) ps++; else fl++;
  initial begin #200;
    chk("16.10.local-var-per-thread-matches", m == 3);
    chk("16.10.local-var-property-fail-count", fl == 1);
    $finish; end
endmodule
//// PROBE seq_triggered
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] A = 16'b0010_0110_0000_0000;
  localparam bit [0:15] B = 16'b0001_1001_0000_0000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  sequence e1; @(posedge clk) a ##1 b; endsequence
  int tr = 0, m = 0;
  cover property (@(posedge clk) e1.triggered) tr++;
  cover sequence (@(posedge clk) e1) m++;
  initial begin #200;
    chk("16.9.11.triggered-at-endpoint-ticks", tr == 2);
    chk("16.9.11.sequence-matches", m == 2);
    $finish; end
endmodule
//// PROBE sampled_fns
// v by tick k=0..9: 0 1 3 2 2 6 6 6 6 6.  $rose(lsb 0->1): k1.  $fell(lsb 1->0): k3.  $stable: k4,k6,k7,k8,k9 (5).
// $changed: k1,k2,k3,k5 (4).  $rose(v[1]): v[1] is 0,0,1,1,1,1.. so k2 only.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [3:0] V [16] = '{0,1,3,2,2,6,6,6,6,6,6,6,6,6,6,6};
  logic [3:0] v = V[0];
  always @(negedge clk) v <= V[tick];
  int rs = 0, fe = 0, st = 0, ch = 0, rs1 = 0;
  cover property (@(posedge clk) tick > 0 && $rose(v)) rs++;
  cover property (@(posedge clk) tick > 0 && $fell(v)) fe++;
  cover property (@(posedge clk) tick > 0 && $stable(v)) st++;
  cover property (@(posedge clk) tick > 0 && $changed(v)) ch++;
  cover property (@(posedge clk) tick > 0 && $rose(v[1])) rs1++;
  initial begin #100;
    chk("16.9.3.rose-uses-lsb", rs == 1);
    chk("16.9.3.fell-uses-lsb", fe == 1);
    chk("16.9.3.stable", st == 5);
    chk("16.9.3.changed", ch == 4);
    chk("16.9.3.rose-bit-select", rs1 == 1);
    $finish; end
endmodule
//// PROBE expect_basic
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:7] A = 8'b1001_0000;
  localparam bit [0:7] B = 8'b0100_0000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  int pass = 0, fail = 0; time t1, t2, t3;
  initial begin
    expect (@(posedge clk) a ##1 b) pass++; else fail++;
    t1 = $time;
    expect (@(posedge clk) a ##1 b) pass++; else fail++;
    t2 = $time;
    expect (@(posedge clk) a ##1 b) pass++; else fail++;
    t3 = $time;
    #100;
    chk("16.17.expect-pass-count", pass == 1);
    chk("16.17.expect-fail-count", fail == 2);
    chk("16.17.expect-blocks-until-pass", t1 == 15);
    chk("16.17.expect-starts-next-tick-after", t2 == 25);
    chk("16.17.expect-fail-time", t3 == 45);
    $finish; end
endmodule
//// PROBE past_gated
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] EN = 16'b1011_0110_0100_0000;
  bit en = EN[0]; logic [7:0] q = 8'd10; logic [7:0] y;
  always @(negedge clk) begin en <= EN[tick]; q <= 10 + tick; end
  logic [7:0] r [16]; logic [7:0] r1 [16]; logic yx;
  always @(posedge clk) begin
    r[tick] = $past(q, 2, en);
    r1[tick] = $past(q, , en);
    if (tick == 0) yx = ($past(y) === 8'bx);
  end
  initial begin #160;
    chk("16.9.3.past-default-is-declared-initial-value", r[0] == 10 && r[1] == 10 && r[2] == 10);
    chk("16.9.3.past2-gated-kth-prior-enabled-tick", r[3] == 10 && r[4] == 12 && r[5] == 12 && r[6] == 13);
    chk("16.9.3.past2-gated-later", r[7] == 15 && r[8] == 15 && r[9] == 15);
    chk("16.9.3.past1-gated-omitted-ticks", r1[1] == 10 && r1[3] == 12 && r1[4] == 13 && r1[5] == 13 && r1[9] == 16);
    chk("16.9.3.past-default-x-for-uninitialised-logic", yx === 1'b1);
    $finish; end
endmodule
//// PROBE expect_task
// data holds the tick number (data == k at posedge k).  The LRM 16.17 example task waits 1 to 10 ticks for data == value.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  integer data = 0;
  always @(negedge clk) data <= tick;
  task automatic wait_for(integer value, output bit success);
    expect (@(posedge clk) ##[1:10] data == value) success = 1; else success = 0;
  endtask
  bit ok1, ok2, ok3, ok4, ok5; time t1, t2, t3, t4, t5;
  initial begin
    #12;                                  // between ticks 0 and 1: the attempt starts at tick 1 and sees data == 5 at tick 5
    wait_for(5, ok1); t1 = $time;
    wait_for(99, ok2); t2 = $time;        // starts at tick 6, window ticks 7..16: fails at tick 16
    expect (@(posedge clk) data > 100 |-> ##1 data > 0) ok3 = 1; else ok3 = 0;
    t3 = $time;                           // starts at tick 17: antecedent false, vacuous success at once
    expect (@(posedge clk) data % 2 == 0 |-> ##1 data % 2 == 1) ok4 = 1; else ok4 = 0;
    t4 = $time;                           // starts at tick 18 (even), tick 19 is odd: success at tick 19
    expect (@(posedge clk) data % 2 == 0 |-> ##1 data % 2 == 0) ok5 = 1; else ok5 = 0;
    t5 = $time;                           // starts at tick 20 (even), tick 21 is odd: fail at tick 21
    chk("16.17.expect-in-task-automatic-argument-success", ok1 === 1 && t1 == 55);
    chk("16.17.expect-in-task-failure-after-window", ok2 === 0 && t2 == 165);
    chk("16.17.expect-vacuous-implication-succeeds-next-tick", ok3 === 1 && t3 == 175);
    chk("16.17.expect-implication-success-time", ok4 === 1 && t4 == 195);
    chk("16.17.expect-implication-failure-time", ok5 === 0 && t5 == 215);
    $finish;
  end
endmodule
//// PROBE expect_after_observed
// The statement after an expect runs after the Observed region of the time step in which the property completes, so a
// nonblocking assignment made at that clock edge has already taken effect.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  int nbv = -1; always @(posedge clk) nbv <= tick;
  bit a = 1;
  int seen = -2;
  initial begin
    expect (@(posedge clk) a) ;                 // starts at tick 0 (t=5), succeeds there
    seen = nbv;                                 // after Observed of tick 0: nbv == tick == 0
    #20 chk("16.17.continuation-after-observed-sees-nba", seen == 0);
    $finish;
  end
endmodule
//// PROBE expect_default_error
// LOG 16.17.expect-default-error-reported Error.*Assertion failed
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0; int after = 0;
  initial begin
    expect (@(posedge clk) a);                 // fails at the first tick, no else clause: $error, then execution continues
    after = 1;
    #1 chk("16.17.expect-default-error-continues", after == 1);
    $finish;
  end
endmodule
//// PROBE expect_repeat_and_local
// The same expect executed repeatedly in a loop starts a fresh attempt each time (engine state is clear), and a
// local variable of the property is bound per attempt.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  integer data = 0; always @(negedge clk) data <= tick;
  int np = 0, nf = 0;
  property p; int x; (1, x = data) ##2 (data == x + 2); endproperty
  initial begin
    for (int i = 0; i < 4; i++) expect (@(posedge clk) p) np++; else nf++;
    #1 chk("16.17.expect-in-loop-all-succeed", np == 4 && nf == 0);
    chk("16.17.expect-loop-takes-three-ticks-each", tick == 12);
    $finish;
  end
endmodule
