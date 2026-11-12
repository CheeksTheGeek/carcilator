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
