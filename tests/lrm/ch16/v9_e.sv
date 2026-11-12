// LRM 16.9.2.1, 16.10, 16.12.1, 16.12.18, 16.14, 16.18 (lane v9-lrm16).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE empty_match
// b is high at ticks 1,6,11; a at 2,12; c at 3,4,13.  b ##1 a[*0:1] ##2 c is (b ##2 c) or (b ##1 a ##2 c):
// b1,c3 and b1,a2,c4 and b11,c13 match (b6,c8 and b11,a12,c14 do not): 3 matches.  a[*0] ##0 b never matches.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] A = 16'b0010_0000_0000_1000;
  localparam bit [0:15] B = 16'b0100_0010_0001_0000;
  localparam bit [0:15] C = 16'b0001_1000_0000_0100;
  bit a = A[0], b = B[0], c = C[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; c <= C[tick]; end
  int m1 = 0, m2 = 0, m3 = 0;
  cover sequence (@(posedge clk) a[*0] ##0 b) m1++;
  cover sequence (@(posedge clk) b ##1 a[*0:1] ##2 c) m2++;
  cover sequence (@(posedge clk) (b ##2 c) or (b ##1 a ##2 c)) m3++;
  initial begin #200;
    chk("16.9.2.1.empty-fused-with-b-never-matches", m1 == 0);
    chk("16.9.2.1.optional-element-expands-to-or", m2 == 3);
    chk("16.9.2.1.expansion-is-equivalent", m3 == 3);
    $finish; end
endmodule
//// PROBE lv_init
// a at 2,3,7; b at 3,4,8; c at 4,5,9.  Each attempt starts with cnt = 0 and counts its own a, b: the three
// attempts a2 b3 c4, a3 b4 c5, a7 b8 c9 all reach cnt == 2 at their c.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] A = 16'b0011_0001_0000_0000;
  localparam bit [0:15] B = 16'b0001_1000_1000_0000;
  localparam bit [0:15] C = 16'b0000_1100_0100_0000;
  bit a = A[0], b = B[0], c = C[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; c <= C[tick]; end
  sequence sx; int cnt = 0; (a, cnt = cnt + 1) ##1 (b, cnt = cnt + 1) ##1 (c && cnt == 2); endsequence
  int m = 0, bad = 0;
  cover sequence (@(posedge clk) sx) m++;
  property pn; int n = 1; (a, n = n + 5) |-> ##1 (b ##1 c) and (1, n = n + 0); endproperty
  assert property (@(posedge clk) sx) else bad++;
  initial begin #200;
    chk("16.10.declaration-assignment-initialises-each-attempt", m == 3);
    $finish; end
endmodule
//// PROBE prop_typed_formal
// d is 1,2,1,3,0,...; the actual 5 is cast to the 2-bit formal (value 1): d == 1 at ticks 0 and 2, followed by d == 2 at
// tick 1 (success) and by d == 3 at tick 3 (failure).
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [3:0] D [16] = '{1,2,1,3,0,0,0,0,0,0,0,0,0,0,0,0};
  logic [3:0] d = D[0];
  always @(negedge clk) d <= D[tick];
  property ptf(bit [1:0] x); (d == x) |-> ##1 (d == x + 1); endproperty
  int f = 0;
  assert property (@(posedge clk) ptf(5)) else f++;
  initial begin #200;
    chk("16.12.18.typed-property-formal-cast-to-formal-type", f == 1);
    $finish; end
endmodule
//// PROBE prop_before_decl
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit a = 0, b = 0; always @(negedge clk) begin a <= (tick == 2); b <= 0; end
  int f = 0;
  assert property (@(posedge clk) pa) else f++;
  property pa; a |-> b; endproperty
  initial begin #100;
    chk("16.12.1.property-instantiated-before-declaration", f == 1);
    $finish; end
endmodule
//// PROBE places
// a is high at tick 2 and b never: each assertion below fails once.
module ifc(input bit clk, input bit a, input bit b, output int f);
  initial f = 0;
  assert property (@(posedge clk) a |-> b) else f++;
endmodule
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit a = 0, b = 0; always @(negedge clk) a <= (tick == 2);
  int f_mod = 0, f_gen[2] = '{0, 0}, f_proc = 0, f_init = 0, f_always = 0;
  int f_ifc;
  ifc u(.clk, .a, .b, .f(f_ifc));
  assert property (@(posedge clk) a |-> b) else f_mod++;
  for (genvar g = 0; g < 2; g++) begin : gb
    assert property (@(posedge clk) a |-> b) else f_gen[g]++;
  end
  always @(posedge clk) assert property (a |-> b) else f_always++;
  bit en = 1; int f_if = 0;
  always @(posedge clk) if (en) assert property (a |-> b) else f_if++;
  initial begin #100;
    chk("16.14.assertion-in-module", f_mod == 1);
    chk("16.14.assertion-in-generate-loop", f_gen[0] == 1 && f_gen[1] == 1);
    chk("16.14.assertion-in-interface-like-instance", f_ifc == 1);
    chk("16.14.assertion-in-always-with-inferred-clock", f_always == 1);
    chk("16.14.6.procedural-under-if-inferred-clock", f_if == 1);
    $finish; end
endmodule
//// PROBE clocking_assert
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit a = 0, b = 0; always @(negedge clk) begin a <= (tick == 2 || tick == 5); b <= (tick == 3); end
  clocking cb @(posedge clk); input a, b; endclocking
  int f1 = 0, f2 = 0;
  assert property (@(posedge clk) cb.a |-> ##1 cb.b) else f1++;
  assert property (@(posedge clk) a |-> ##1 b) else f2++;
  initial begin #100;
    chk("16.18.clocking-input-sampled-like-signal", f1 == 1 && f2 == 1);
    $finish; end
endmodule
//// PROBE proc_with_siblings
// A procedural concurrent assertion that shares its procedure with other statements, clock inferred from the always.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit a = 0, b = 0; always @(negedge clk) a <= (tick == 2);
  int cnt = 0, f = 0;
  always @(posedge clk) begin
    cnt++;
    assert property (a |-> b) else f++;
  end
  initial begin #100;
    chk("16.14.6.procedural-assertion-with-sibling-statements", f == 1 && cnt >= 9);
    $finish; end
endmodule
//// PROBE proc_initial_block
// The statement runs at t=12; the single attempt starts at the next tick (1), where a is high and b is not.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit a = 0, b = 0; always @(negedge clk) a <= (tick >= 1);
  int f = 0;
  initial begin
    #12 assert property (@(posedge clk) a |-> b) else f++;
  end
  initial begin #100;
    chk("16.14.6.procedural-in-initial-block-one-attempt", f == 1);
    $finish; end
endmodule
//// PROBE abort_async_between_ticks
// a is high at tick 2 (t=25).  acc pulses from t=32 to t=33, between ticks 2 and 3, and is low at every tick.  The
// asynchronous accept_on/reject_on look at it in every time step (using the sampled value of that step), so the pulse
// ends the attempt; the synchronous forms only look at ticks and never see it.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit a = 0, b = 0, acc = 0, rj = 0; always @(negedge clk) a <= (tick == 2);
  initial begin #32 acc = 1; rj = 1; #1 acc = 0; rj = 0; end
  int f_async_acc = 0, f_sync_acc = 0, f_async_rej = 0, f_sync_rej = 0;
  assert property (@(posedge clk) a |-> accept_on(acc) (##2 b)) else f_async_acc++;
  assert property (@(posedge clk) a |-> sync_accept_on(acc) (##2 b)) else f_sync_acc++;
  assert property (@(posedge clk) a |-> reject_on(rj) (##2 1'b1)) else f_async_rej++;
  assert property (@(posedge clk) a |-> sync_reject_on(rj) (##2 1'b1)) else f_sync_rej++;
  initial begin #100;
    chk("16.12.14.accept_on-async-sees-pulse-between-ticks", f_async_acc == 0);
    chk("16.12.14.sync_accept_on-ignores-pulse-between-ticks", f_sync_acc == 1);
    chk("16.12.14.reject_on-async-sees-pulse-between-ticks", f_async_rej == 1);
    chk("16.12.14.sync_reject_on-ignores-pulse-between-ticks", f_sync_rej == 0);
    $finish; end
endmodule
