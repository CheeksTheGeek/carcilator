// LRM 16.5.1, 16.8.2, 16.9.4, 16.11, 16.12.15, 16.12.19, 16.14.2, 16.14.3, 16.14.7, 16.14.8, 16.16 (lane v9-lrm16b).
// Patterns: at tick n (the n-th posedge, counting from 0) the sampled value of a is A[n], of b is B[n].
//   A = 1 at ticks 2,3,7,8,9,14      B = 1 at 3,4,9,10,16        run for ticks 0..19.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE dist_inside
// x is tick%8 at tick n; dist is inside: {[1:3], 7} hold, 0,4,5,6 fail -> ticks 0,4,5,6,8,12,13,14 fail (8 of 16).
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit [3:0] x = 0; always @(negedge clk) x <= tick % 8;
  int f = 0;
  assert property (@(posedge clk) x dist {[1:3] := 10, 7 :/ 1}) else f++;
  initial begin #160;
    chk("16.14.2.dist-in-assert-is-inside-weights-ignored", f == 8);
    $finish; end
endmodule
//// PROBE cover_nonvacuous
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:19] A = 20'b0011_0001_1100_0010_0000;
  localparam bit [0:19] B = 20'b0001_1000_0110_0000_1000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  int c_impl = 0, c_ifnoelse = 0, c_next = 0, c_not = 0, c_succ = 0;
  cover property (@(posedge clk) a |-> b) c_impl++;
  cover property (@(posedge clk) if (a) b) c_ifnoelse++;
  cover property (@(posedge clk) nexttime (a |-> b)) c_next++;
  cover property (@(posedge clk) not (a |-> b)) c_not++;
  cover property (@(posedge clk) a |=> b) c_succ++;
  initial begin #200;
    // a&b at ticks 3 and 9; a&!b at 2,7,8,14
    chk("16.14.3.cover-property-counts-nonvacuous-successes-only", c_impl == 2);
    chk("16.14.8.if-without-else-vacuous-when-false", c_ifnoelse == 2);
    chk("16.14.8.nexttime-nonvacuous-iff-operand-nonvacuous", c_next == 2);
    chk("16.14.8.not-nonvacuous-iff-operand-nonvacuous", c_not == 4);
    // a |=> b: a@2->b3 ok, a@3->b4 ok, a@7->b8 no, a@8->b9 ok, a@9->b10 ok, a@14->b15 no
    chk("16.14.3.cover-property-nonoverlap-successes", c_succ == 4);
    $finish; end
endmodule
//// PROBE gclk
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  global clocking gc @(posedge clk); endclocking
  localparam bit [0:19] A = 20'b0011_0001_1100_0010_0000;
  bit a = A[0];
  always @(negedge clk) a <= A[tick];
  int r = 0, fl = 0, ch = 0, st = 0, pf = 0;
  cover property (@(posedge clk) $rose_gclk(a)) r++;
  cover property (@(posedge clk) $fell_gclk(a)) fl++;
  cover property (@(posedge clk) $changing_gclk(a)) ch++;
  cover property (@(posedge clk) $stable_gclk(a)) st++;
  cover property (@(posedge clk) $past_gclk(a) && !a) pf++;
  initial begin #200;
    chk("16.9.4.rose_gclk", r == 3);
    chk("16.9.4.fell_gclk", fl == 3);
    chk("16.9.4.changing_gclk", ch == 6);
    chk("16.9.4.stable_gclk", st == 14);
    chk("16.9.4.past_gclk", pf == 3);
    $finish; end
endmodule
//// PROBE weak_default
// a at ticks 3 and 17 only; b never.  `##5 b` is weak: the attempt at 3 fails at tick 8; the one at 17 is still open
// when the simulation ends and a weak property then holds (16.12.21).
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit a = 0; always @(negedge clk) a <= (tick == 3 || tick == 17);
  bit b = 0;
  int f_plain = 0, f_weak = 0;
  assert property (@(posedge clk) a |-> ##5 b) else f_plain++;
  assert property (@(posedge clk) a |-> weak(##5 b)) else f_weak++;
  initial begin #200;
    chk("16.12.15.sequence-property-weak-by-default", f_plain == 1);
    chk("16.12.15.weak-operator-open-attempt-holds-at-end", f_weak == 1);
    $finish; end
endmodule
//// PROBE lv_formals
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:19] A = 20'b0011_0001_1100_0010_0000;
  bit a = A[0];
  always @(negedge clk) a <= A[tick];
  sequence sq(local input int lv, bit e);
    e ##1 (tick == lv + 1);
  endsequence
  property pok(local input int lv, bit e);
    e |=> (tick == lv + 1);
  endproperty
  property pbad(local input int lv, bit e);
    e |=> (tick == lv + 2);
  endproperty
  int m = 0, fok = 0, fbad = 0;
  cover sequence (@(posedge clk) sq(tick, a)) m++;
  assert property (@(posedge clk) pok(tick, a)) else fok++;
  assert property (@(posedge clk) pbad(tick, a)) else fbad++;
  initial begin #200;
    chk("16.8.2.sequence-local-input-formal-bound-at-start", m == 6);
    chk("16.12.19.property-local-input-formal-holds", fok == 0);
    chk("16.12.19.property-local-input-formal-fails-per-attempt", fbad == 6);
    $finish; end
endmodule
//// PROBE match_call
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:19] A = 20'b0011_0001_1100_0010_0000;
  localparam bit [0:19] B = 20'b0001_1000_0110_0000_1000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  int mc = 0;
  function void inc(); mc++; endfunction
  int sum = 0;
  function void acc(int v); sum += v; endfunction
  sequence sx; int x; (a ##1 b, x = tick, acc(x)); endsequence
  cover sequence (@(posedge clk) sx);
  // a##1b matches at 2-3, 3-4, 8-9, 9-10
  cover sequence (@(posedge clk) (a ##1 b, inc()));
  initial begin #200;
    chk("16.11.subroutine-call-once-per-match", mc == 4);
    chk("16.11.subroutine-call-argument-local-variable", sum == 26);
    $finish; end
endmodule
//// PROBE lv_flow
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:19] A = 20'b0011_0001_1100_0010_0000;
  localparam bit [0:19] B = 20'b0001_1000_0110_0000_1000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  int m_ok = 0, m_bad = 0;
  sequence s_ok; int x; (a, x = tick) ##1 (b, x = x + 1) ##1 (tick == x + 1); endsequence
  sequence s_bad; int x; (a, x = tick) ##1 (b, x = x + 1) ##1 (tick == x + 2); endsequence
  cover sequence (@(posedge clk) s_ok) m_ok++;
  cover sequence (@(posedge clk) s_bad) m_bad++;
  initial begin #200;
    chk("16.10.local-var-flows-through-concatenation", m_ok == 4 && m_bad == 0);
    $finish; end
endmodule
//// PROBE lv_or
// Each thread of an `or` keeps its own copy of the local variable (16.10): the a-thread sets x to 1, the b-thread to 2.
// A match needs x == 1 one tick later, i.e. the a-thread: a at 2,3,7,8,9,14 -> 6 matches.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:19] A = 20'b0011_0001_1100_0010_0000;
  localparam bit [0:19] B = 20'b0001_1000_0110_0000_1000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  int m_or = 0;
  sequence s_or; int x; ((a, x = 1) or (b, x = 2)) ##1 (x == 1); endsequence
  cover sequence (@(posedge clk) s_or) m_or++;
  initial begin #200;
    chk("16.10.local-var-or-threads-keep-own-copy", m_or == 6);
    $finish; end
endmodule
//// PROBE inferred_disable
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit x = 0, rst = 0;
  always @(negedge clk) begin x <= (tick >= 4); rst <= (tick >= 8 && tick < 12); end
  default disable iff rst;
  property p(bit v, bit d = $inferred_disable); disable iff (d) v; endproperty
  int f = 0;
  // x false at ticks 0..3 (4 fails; rst low), true from 4 on.
  assert property (@(posedge clk) p(x)) else f++;
  initial begin #160;
    chk("16.14.7.inferred-disable-default-actual", f == 4);
    $finish; end
endmodule
//// PROBE default_clocking_resolve
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:19] A = 20'b0011_0001_1100_0010_0000;
  localparam bit [0:19] B = 20'b0001_1000_0110_0000_1000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  default clocking cb @(posedge clk); endclocking
  int f = 0;
  assert property (a |=> b) else f++;
  initial begin #200;
    chk("16.16.default-clocking-resolves-clock", f == 2);
    $finish; end
endmodule
//// PROBE sampled_automatic
// An automatic variable's value used in a procedural concurrent assertion is its current value (16.5.1).
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  int f = 0;
  always @(posedge clk) begin
    automatic int v = tick;
    assert property (@(posedge clk) 1'b1 |-> (v != 5)) else f++;
  end
  initial begin #200;
    chk("16.5.1.automatic-variable-current-value", f == 1);
    $finish; end
endmodule
