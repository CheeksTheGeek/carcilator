// LRM 16.9.8 first_match over sequences that wait without a bound (lane v9-lrm16).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE first_match_unbounded
// One attempt: a is high at tick 1 only, b at ticks 3,5,7,9, c at tick 3 only.  Every first_match below has exactly one
// match, at the first b at or after the point the delay allows: tick 3 (or tick 5 for ##[3:$] and for the second b of [->2]).
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] A = 16'b0100_0000_0000_0000;
  localparam bit [0:15] B = 16'b0001_0101_0100_0000;
  localparam bit [0:15] C = 16'b0001_0000_0000_0000;
  bit a = A[0], b = B[0], c = C[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; c <= C[tick]; end
  int n [8]; int tm [8]; int all = 0, f1 = 0, f2 = 0, f3 = 0;
  cover sequence (@(posedge clk) first_match(a ##[1:$] b)) begin n[0]++; tm[0] = tick - 1; end
  cover sequence (@(posedge clk) first_match(a ##1 b[=1:3])) n[1]++;
  cover sequence (@(posedge clk) first_match(a ##1 b[->1:3])) n[2]++;
  cover sequence (@(posedge clk) first_match(a ##1 b[->2:$])) begin n[3]++; tm[3] = tick - 1; end
  cover sequence (@(posedge clk) first_match(a ##[0:$] b)) n[4]++;
  cover sequence (@(posedge clk) first_match(a ##[3:$] b)) begin n[5]++; tm[5] = tick - 1; end
  cover sequence (@(posedge clk) a ##[1:$] b) all++;
  assert property (@(posedge clk) first_match(a ##[1:$] b) |-> c) else f1++;
  assert property (@(posedge clk) (a ##[1:$] b) |-> c) else f2++;
  assert property (@(posedge clk) first_match(a ##[1:6] b) |-> c) else f3++;
  initial begin #200;
    chk("16.9.8.first_match-delay-unbounded-one-match", n[0] == 1 && tm[0] == 3);
    chk("16.9.8.first_match-nonconsec-range", n[1] == 1);
    chk("16.9.8.first_match-goto-range", n[2] == 1);
    chk("16.9.8.first_match-goto-lower-bound-ends-at-nth", n[3] == 1 && tm[3] == 5);
    chk("16.9.8.first_match-delay-from-zero", n[4] == 1);
    chk("16.9.8.first_match-delay-min-3", n[5] == 1 && tm[5] == 5);
    chk("16.9.2.without-first_match-every-b-matches", all == 4);
    chk("16.9.8.first_match-implication-one-obligation", f1 == 0);
    chk("16.9.8.no-first_match-implication-obligation-per-match", f2 == 3);
    chk("16.9.8.first_match-bounded-implication", f3 == 0);
    $finish; end
endmodule
//// PROBE first_match_two_attempts
// a is high at ticks 1 and 2, b at 3 and 5: both attempts first match at tick 3 (two matches), and the attempt that
// started at tick 2 and the one from tick 1 do not match again at 5.
module t;
  bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
  localparam bit [0:15] A = 16'b0110_0000_0000_0000;
  localparam bit [0:15] B = 16'b0001_0100_0000_0000;
  bit a = A[0], b = B[0];
  always @(negedge clk) begin a <= A[tick]; b <= B[tick]; end
  int n = 0, n2 = 0, all = 0;
  cover sequence (@(posedge clk) first_match(a ##[1:$] b)) n++;
  cover sequence (@(posedge clk) first_match(a ##1 b[->1:2])) n2++;
  cover sequence (@(posedge clk) a ##[1:$] b) all++;
  initial begin #200;
    chk("16.9.8.first_match-one-match-per-attempt", n == 2);
    chk("16.9.8.first_match-goto-one-match-per-attempt", n2 == 2);
    chk("16.14.3.cover-sequence-counts-all-matches", all == 4);
    $finish; end
endmodule
