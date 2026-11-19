// LRM 16.8.2, 16.9.1, 16.9.4, 16.11, 17.6 (lane v10-sva). clk posedges at 5, 15, 25, ...; values set at time 0 are sampled
// at 5, the values set at 10 are sampled at 15, and so on. Expected results derived by hand from the LRM text.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE local_inout
// 16.8.2: the inout local formal lv is initialised from v1 (5) and written back to v1 (5 + 3 = 8) when sub_seq2 matches.
module dut #(int DO = 8) (input bit clk, output int m);
  bit c = 0, a = 0, b = 0; int data = 0, data_in = 0, data_out = 0, do1 = 0;
  initial begin
    c = 1; data = 5;                      // t0 (5)
    #10 c = 0; a = 1;                     // t1 (15)
    #10 a = 0; data_in = 3;               // t2 (25): !a, lv += data_in
    #10;                                  // t3 (35): !b
    #10 b = 1; data_out = 8;              // t4 (45): b && data_out == lv
    #10 b = 0; do1 = DO;                  // t5 (55): do1 == v1
  end
  sequence sub_seq2(local inout int lv);
    (a ##1 !a, lv += data_in) ##1 !b[*0:$] ##1 b && (data_out == lv);
  endsequence
  sequence seq2;
    int v1;
    (c, v1 = data) ##1 sub_seq2(v1) ##1 (do1 == v1);
  endsequence
  initial m = 0;
  cover sequence (@(posedge clk) seq2) m++;
endmodule
module t;
  bit clk = 0; always #5 clk = ~clk;
  int m_ok, m_bad;
  dut #(8) d1 (clk, m_ok);
  dut #(5) d2 (clk, m_bad);     // v1 would still be 5 if the inout value were not copied back
  initial begin #80;
    chk("16.8.2.local-inout-formal-initialised-and-copied-back", m_ok == 1);
    chk("16.8.2.local-inout-formal-writeback-observable", m_bad == 0);
    $finish; end
endmodule
//// PROBE local_output
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0, c = 0; int data = 0; int m = 0;
  initial begin
    a = 1; data = 7;          // t0
    #10 a = 0; b = 1;         // t1
    #10 b = 0; c = 1;         // t2
    #10 c = 0;
  end
  sequence sub_o(local output int ov);
    (a, ov = data) ##1 b;
  endsequence
  sequence s;
    int v;
    sub_o(v) ##1 (c && v == 7);
  endsequence
  cover sequence (@(posedge clk) s) m++;
  initial begin #50;
    chk("16.8.2.local-output-formal-assigned-to-actual", m == 1);
    $finish; end
endmodule
//// PROBE prec_and_or
// 16.9.1 Table 16-1: `and` binds tighter than `or`: x or y and z == x or (y and z).
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit x = 1, y = 1, z = 0; int m = 0;
  cover sequence (@(posedge clk) x or y and z) m++;     // x matches; (y and z) does not
  initial begin #40;                                    // 4 ticks
    chk("16.9.1.and-binds-tighter-than-or", m == 4);
    $finish; end
endmodule
//// PROBE prec_throughout
// 16.9.1: ## binds tighter than throughout: a throughout b ##1 c == a throughout (b ##1 c).
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 1, b = 1, c = 0, a2 = 1, b2 = 1, c2 = 0; int m = 0, m2 = 0;
  initial begin #10 a = 0; c = 1; b = 0; a2 = 1; c2 = 1; b2 = 0; #10 a = 0; c = 0; end   // tick 5: a b; tick 15: a=0 c=1
  cover sequence (@(posedge clk) a throughout b ##1 c) m++;     // a must hold at both ticks: it is 0 at the second
  cover sequence (@(posedge clk) a2 throughout b2 ##1 c2) m2++; // a2 holds at both: one match
  initial begin #50;
    chk("16.9.1.delay-binds-tighter-than-throughout", m == 0);
    chk("16.9.1.throughout-positive-control", m2 == 1);
    $finish; end
endmodule
//// PROBE prec_within_intersect
// within binds tighter than intersect and and: a within b ##1 c intersect d ##1 e == (a within (b ##1 c)) intersect (d ##1 e).
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0, c = 0, d = 1, e = 1; int m = 0;
  initial begin b = 1; a = 1; #10 c = 1; a = 0; #10 b = 0; c = 0; end   // tick 5: a b; tick 15: c
  cover sequence (@(posedge clk) a within b ##1 c intersect d ##1 e) m++;
  initial begin #20;
    chk("16.9.1.within-intersect-precedence", m == 1);
    $finish; end
endmodule
//// PROBE gclk_future
// 16.9.4: gclk posedges at 2, 6, 10, ...; clk posedges at 8, 24, 40, 56. v is 0, then 1 from 9, then 0 from 39.
module t;
  bit gclk = 0, clk = 0, v = 0;
  initial begin #2; forever #2 gclk = ~gclk; end         // posedge at 2, 6, 10, ...
  initial begin #8 clk = 1; forever begin #8 clk = 0; #8 clk = 1; end end   // posedge at 8, 24, 40, 56
  global clocking @(posedge gclk); endclocking
  int fut1 = 0, rise = 0, fall = 0, steady = 0, chg = 0;
  initial begin #9 v = 1; #30 v = 0; end
  cover property (@(posedge clk) $future_gclk(v) == 1) fut1++;
  cover property (@(posedge clk) $rising_gclk(v)) rise++;
  cover property (@(posedge clk) $falling_gclk(v)) fall++;
  cover property (@(posedge clk) $steady_gclk(v)) steady++;
  cover property (@(posedge clk) $changing_gclk(v)) chg++;
  initial begin #80;
    chk("16.9.4.future_gclk", fut1 == 2);
    chk("16.9.4.rising_gclk", rise == 1);
    chk("16.9.4.falling_gclk", fall == 1);
    chk("16.9.4.steady_gclk", steady == 2);
    chk("16.9.4.changing_gclk", chg == 2);
    $finish; end
endmodule
//// PROBE match_item_calls
// 16.11: a subroutine call as a sequence match item runs once per match thread, when the item's sequence matches.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0; int bumps = 0, m = 0, n = 0;
  function void bump(); bumps++; endfunction
  task automatic tbump(); n++; endtask
  initial begin #10 a = 1; #10 a = 0; b = 1; #10 b = 0; end    // a at tick 15, b at tick 25
  cover sequence (@(posedge clk) a ##1 (b, bump())) m++;
  cover sequence (@(posedge clk) a ##1 (b, tbump())) m++;
  initial begin #50;
    chk("16.11.void-function-match-item", bumps == 1);
    chk("16.11.task-match-item", n == 1);
    $finish; end
endmodule
//// PROBE match_item_incr
// 16.11: increment, compound assignment on local variables in match items.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0, c = 0; int m = 0;
  initial begin a = 1; #10 a = 0; b = 1; #30 b = 0; c = 1; #10 c = 0; end   // a at tick 5; b at ticks 15, 25, 35; c at 45
  sequence s; int n; (a, n = 0) ##1 (b, n++)[*3] ##1 (c && n == 3); endsequence
  sequence s2; int n; (a, n = 10) ##1 (b, n -= 2)[*3] ##1 (c && n == 4); endsequence
  int m2 = 0;
  cover sequence (@(posedge clk) s) m++;
  cover sequence (@(posedge clk) s2) m2++;
  initial begin #60;
    chk("16.11.postincrement-match-item", m == 1);
    chk("16.11.compound-assign-match-item", m2 == 1);
    $finish; end
endmodule
//// PROBE cg_sample_seq
// 17.6: a covergroup sample() called from a sequence match item.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0; int val = 0;
  covergroup cg with function sample(int v);
    cp: coverpoint v { bins lo = {1}; bins hi = {2}; }
  endgroup
  cg c = new;
  initial begin a = 1; val = 1; #10 b = 1; a = 0; val = 2; #10 b = 0; end    // a at tick 5, b at tick 15
  sequence s; int x; (a, x = val) ##1 (b, c.sample(x)); endsequence
  int m = 0;
  cover sequence (@(posedge clk) s) m++;
  initial begin #40;
    chk("17.6.covergroup-sample-from-sequence", c.get_inst_coverage() == 50.0);   // only bin lo (the value of x at the time of a)
    $finish; end
endmodule
