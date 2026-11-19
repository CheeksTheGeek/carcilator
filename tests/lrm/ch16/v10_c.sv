// LRM 16.14.8, 16.12.21, 16.3, 16.6, 17.7.2 (lane v10-sva). clk posedges at 5, 15, 25, 35 (the ticks 1..4 below).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE nonvacuous
// 16.14.8: a cover property counts only the nonvacuous successes. a: 1 0 1 0, b = c = 1.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 1, b = 1, c = 1; initial begin #10 a = 0; #10 a = 1; #10 a = 0; end
  int n1 = 0, n2 = 0, n3 = 0, n4 = 0, n6 = 0, n7 = 0, n8 = 0, n9 = 0, n10 = 0;
  cover property (@(posedge clk) a |-> b) n1++;                         // h
  cover property (@(posedge clk) if (a) b) n2++;                        // g
  cover property (@(posedge clk) if (a) b else c) n3++;                 // g
  cover property (@(posedge clk) not (a |-> !b)) n4++;                  // d
  cover property (@(posedge clk) (a |-> b) and (a |-> c)) n6++;         // f
  cover property (@(posedge clk) (a |-> b) or (!a |-> c)) n7++;         // e
  cover property (@(posedge clk) a |=> b) n8++;                         // h
  cover property (@(posedge clk) nexttime a) n9++;                      // l
  cover property (@(posedge clk) a ##1 b) n10++;                        // a
  initial begin #46;
    chk("16.14.8.h-overlapped-implication", n1 == 2);
    chk("16.14.8.g-if-without-else", n2 == 2);
    chk("16.14.8.g-if-else", n3 == 5);
    chk("16.14.8.d-not-nonvacuous-iff-operand", n4 == 2);
    chk("16.14.8.f-and-either-operand", n6 == 2);
    chk("16.14.8.e-or-either-operand", n7 == 5);
    chk("16.14.8.h-nonoverlapped-implication", n8 == 2);
    chk("16.14.8.l-nexttime", n9 == 1);
    chk("16.14.8.a-sequence-always-nonvacuous", n10 == 2);
    $finish; end
endmodule
//// PROBE finite_end
// 16.12.21: at the end of the simulation weak obligations hold and strong ones fail. a stays 1 and b never comes.
// LOG 16.12.21.s_until-fails-at-end S_UNTIL_FAIL
// LOG 16.12.21.s_eventually-fails-at-end S_EVENTUALLY_FAIL
// LOG 16.12.21.s_nexttime-fails-at-end S_NEXTTIME_FAIL
// LOG 16.12.21.s_always-window-fails-at-end S_ALWAYS_FAIL
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 1, b = 0; int fw = 0;
  assert property (@(posedge clk) a until b) else fw++;
  assert property (@(posedge clk) a |-> ##10 b) else fw++;
  assert property (@(posedge clk) always a) else fw++;
  assert property (@(posedge clk) nexttime[20] b) else fw++;
  assert property (@(posedge clk) a s_until b) else $display("S_UNTIL_FAIL");
  assert property (@(posedge clk) s_eventually b) else $display("S_EVENTUALLY_FAIL");
  assert property (@(posedge clk) s_nexttime[20] b) else $display("S_NEXTTIME_FAIL");
  assert property (@(posedge clk) s_always [1:30] a) else $display("S_ALWAYS_FAIL");
  initial begin #45;
    chk("16.12.21.weak-operators-hold-at-end", fw == 0);
    $finish; end
endmodule
//// PROBE severity
// LOG 16.3.severity-pass-message PASSMSG
// LOG 16.3.severity-fail-message FAILMSG
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 1;
  always @(posedge clk) begin
    assert (a) $info("PASSMSG"); else $error("FAILMSG");
    assert (!a) $info("PASSMSG2"); else $error("FAILMSG");
  end
  initial begin #12 $finish; end
endmodule
//// PROBE dynarray
// 16.6: sampled dynamic array and queue elements.
module t;
  bit clk = 0; always #5 clk = ~clk;
  int d[]; int q[$]; int n = 0, m = 0;
  initial begin d = new[2]; d[1] = 7; q.push_back(3); #10 d[1] = 8; q[0] = 4; end
  cover property (@(posedge clk) d[1] == 7 ##1 d[1] == 8) n++;
  cover property (@(posedge clk) q[0] == 3 ##1 q[0] == 4) m++;
  initial begin #30;
    chk("16.6.sampled-dynamic-array-element", n == 1);
    chk("16.6.sampled-queue-element", m == 1);
    $finish; end
endmodule
//// PROBE free_assume
// 17.7.2: assumptions constrain free variables; every time step.
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit bad_k = 0, bad_r = 0; int ticks = 0;
  checker cr(event ck, output bit bk, br);
    rand bit [31:0] k;
    rand bit [3:0] r;
    assume property (@ck k == 32'd1234);
    assume property (@ck r > 4'd12 && r != 4'd14);
    always_ff @ck begin if (k != 32'd1234) bk <= 1; if (r <= 12 || r == 14) br <= 1; end
  endchecker
  cr c(posedge clk, bad_k, bad_r);
  initial begin #200;
    chk("17.7.2.assume-equal-constant-constrains-free-variable", !bad_k);
    chk("17.7.2.assume-range-constrains-free-variable", !bad_r);
    $finish; end
endmodule
