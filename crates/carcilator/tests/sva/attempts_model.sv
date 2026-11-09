// Every attempt is evaluated and reported on its own (IEEE 1800-2023 16.9, 16.14.1, 16.14.3), also
// when several finish at one tick; action blocks run in the Reactive region and read current values;
// `disable iff` is asynchronous; `$past` takes a gating expression (16.9.3).
module t;
  bit clk = 0;
  always #5 clk = ~clk;
  int tick = 0;
  always @(posedge clk) tick <= tick + 1;
`define SIG(s, v) bit s; localparam bit [0:15] s``_V = v; initial s = s``_V[0]; always @(negedge clk) if (tick < 15) s <= s``_V[tick];
  `SIG(a1, 16'b1110000000000000)
  `SIG(b1, 16'b0110111111111111)
  `SIG(a2, 16'b1110000000000000)
  `SIG(b2, 16'b0001000000000000)
  `SIG(a3, 16'b1100000000000000)
  `SIG(b3, 16'b0000000000000000)
  `SIG(c3, 16'b0001000000000000)
  `SIG(b4, 16'b0110000000000000)
  `SIG(a5, 16'b1100000000000000)
  `SIG(b5, 16'b0001100000000000)
  `SIG(g6, 16'b0101010101010101)
  `SIG(a6, 16'b0011001100110011)
  int n1 = 0, n2 = 0, n3 = 0, n4 = 0, n5 = 0, n5b = 0, n6 = 0;
  // Three attempts fail together at tick 3 (b1 low).
  assert property (@(posedge clk) a1 |-> always [1:3] b1) else n1++;
  // Three attempts succeed together at tick 3.
  cover property (@(posedge clk) a2 ##[1:4] b2) n2++;
  // Two attempts fail together at tick 3 (c3 before b3).
  assert property (@(posedge clk) a3 |-> (!c3 until b3)) else n3++;
  // b4 is true at ticks 1 and 2: the attempts that started at ticks 0 and 1 both match at tick 2.
  cover sequence (@(posedge clk) b4[->2]) n4++;
  // Two attempts x two matches each; the bounded delay counts the same.
  cover sequence (@(posedge clk) a5 ##[1:$] b5) n5++;
  cover sequence (@(posedge clk) a5 ##[1:4] b5) n5b++;
  // `$past(a6, 1, g6)`: the value of a6 at the previous tick where g6 held.
  cover property (@(posedge clk) $past(a6, 1, g6)) n6++;

  // The action block reads current values; `$sampled` gives the assertion's view.
  bit a = 0, b = 0, got_a, got_sa, ran = 0;
  initial #1 b = 1;
  always @(posedge clk) if ($time == 5) a = 1;
  assert property (@(posedge clk) a == b) else if (!ran) begin got_a = a; got_sa = $sampled(a); ran = 1; end

  // A `disable iff` pulse between two ticks aborts the attempt that started at tick 0.
  bit d = 1, rst = 0;
  int f = 0;
  assert property (@(posedge clk) disable iff (rst) d |=> 0) else f++;
  initial begin #107 rst = 1; #2 rst = 0; end

  initial begin
    #(10 * 18 + 7);
    if (n1 == 3 && n2 == 3 && n3 == 2 && n4 == 2 && n5 == 4 && n5b == 4 && n6 == 6 && ran && got_a == 1 &&
        got_sa == 0 && f == 17)
      $display("PASS");
    else
      $display("FAIL n1=%0d n2=%0d n3=%0d n4=%0d n5=%0d n5b=%0d n6=%0d ran=%0d got_a=%0d got_sa=%0d f=%0d", n1, n2, n3,
               n4, n5, n5b, n6, ran, got_a, got_sa, f);
    $finish;
  end
endmodule
