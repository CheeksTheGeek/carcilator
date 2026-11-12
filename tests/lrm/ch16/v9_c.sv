// LRM 16.7-16.12 formals, shorthand operators, action block region (lane v9-lrm16).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE seq_formals
// a is high at ticks 1,2,4,7.  m1: a ##2 a -> only (2,4).  m2: a ##[1:$] a -> pairs (1,2)(1,4)(1,7)(2,4)(2,7)(4,7)=6.
// m3: a[+] -> ends 1,2 (from 1), 2, 4, 7 = 5.  m5: a ##[0:$] a = 6 + 4 same-tick = 10.  m6: a ##[1:3] a -> (1,2)(1,4)(2,4)(4,7)=4.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] A = 16'b0110_1001_0000_0000;
  bit a = A[0];
  always @(negedge clk) a <= A[tick];
  sequence d2(x, n); x ##n x; endsequence
  sequence r1(x, hi); x ##[1:hi] x; endsequence
  int m1 = 0, m2 = 0, m3 = 0, m4 = 0, m5 = 0, m6 = 0;
  cover sequence (@(posedge clk) d2(a, 2)) m1++;
  cover sequence (@(posedge clk) r1(a, $)) m2++;
  cover sequence (@(posedge clk) a[+]) m3++;
  cover sequence (@(posedge clk) a ##[+] a) m4++;
  cover sequence (@(posedge clk) a ##[*] a) m5++;
  cover sequence (@(posedge clk) r1(a, 3)) m6++;
  initial begin #200;
    chk("16.8.untyped-formal-delay-constant-actual", m1 == 1);
    chk("16.8.dollar-actual-as-upper-bound", m2 == 6);
    chk("16.9.2.plus-repetition-shorthand", m3 == 5);
    chk("16.7.delay-plus-shorthand", m4 == 6);
    chk("16.7.delay-star-shorthand", m5 == 10);
    chk("16.8.formal-in-bounded-range", m6 == 4);
    $finish; end
endmodule
//// PROBE typed_formal
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [3:0] D [16] = '{1,5,1,2,5,1,0,0,0,0,0,0,0,0,0,0};
  logic [3:0] d = D[0];
  always @(negedge clk) d <= D[tick];
  sequence sq(bit [1:0] x); (d == x) ##1 1'b1; endsequence
  int m = 0;
  cover sequence (@(posedge clk) sq(5)) m++;
  initial begin #200;
    chk("16.8.1.typed-formal-actual-cast-to-formal-type", m == 3);
    $finish; end
endmodule
//// PROBE action_region
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  bit nb = 0; int saw = -1, f2 = 0, sawp = -1;
  always @(posedge clk) nb <= 1;
  assert property (@(posedge clk) tick == 0 |-> 1'b0) else saw = nb;
  assert property (@(posedge clk) nb == 0) else f2++;
  assert property (@(posedge clk) tick == 0 |-> 1'b1) sawp = nb;
  initial begin #100;
    chk("16.14.1.fail-action-sees-post-nba-value", saw == 1);
    chk("16.5.1.assertion-expression-uses-preponed-value", f2 == 9);
    chk("16.14.1.pass-action-sees-post-nba-value", sawp == 1);
    $finish; end
endmodule
