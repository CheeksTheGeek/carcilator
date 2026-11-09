// Minimal reproducers of the attempt-merging and standalone-goto gaps (hand-sized vectors, LRM 16.9.2, 16.14.1, 16.14.3).
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
`define CLKGEN bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
`define SIG(s, v) bit s; localparam bit [0:15] s``_V = v; initial s = s``_V[0]; always @(negedge clk) if (tick < 15) s <= s``_V[tick];
//// PROBE fail_same_tick
module t;
  `CLKGEN
  `SIG(a, 16'b1110000000000000)
  `SIG(b, 16'b0110111111111111)
  int n = 0;
  assert property (@(posedge clk) a |-> always [1:3] b) else n++;   // attempts 0, 1, 2 all fail at tick 3 (b low)
  initial begin #(10*18+7); chk("16.14.1.each-failing-attempt-reported-same-tick", n == 3); $finish; end
endmodule
//// PROBE cover_property_same_tick
module t;
  `CLKGEN
  `SIG(a, 16'b1110000000000000)
  `SIG(b, 16'b0001000000000000)
  int n = 0;
  cover property (@(posedge clk) a ##[1:4] b) n++;                  // 3 attempts succeed at tick 3
  initial begin #(10*18+7); chk("16.14.3.cover-property-counts-each-attempt-same-tick", n == 3); $finish; end
endmodule
//// PROBE until_same_tick
module t;
  `CLKGEN
  `SIG(a, 16'b1100000000000000)
  `SIG(b, 16'b0000000000000000)
  `SIG(c, 16'b0001000000000000)
  int n = 0;
  assert property (@(posedge clk) a |-> (!c until b)) else n++;     // both attempts fail at tick 3 (c rises before b)
  initial begin #(10*18+7); chk("16.12.12.until-each-failing-attempt-reported", n == 2); $finish; end
endmodule
//// PROBE goto_standalone
module t;
  `CLKGEN
  `SIG(b, 16'b0110000000000000)
  int n = 0;
  // IEEE 1800-2023 16.9.2: b[->2] is (!b[*0:$] ##1 b)[*2]. With b = 0,1,1,0,... the attempts at ticks 0 and 1
  // match at tick 2 (the attempt at tick 2 would need a second true b, there is none): 2 matches, not 3.
  cover sequence (@(posedge clk) b[->2]) n++;
  initial begin #(10*18+7); chk("16.9.2.goto-attempt-may-start-on-false-tick", n == 2); $finish; end
endmodule
//// PROBE cover_seq_unbounded
module t;
  `CLKGEN
  `SIG(a, 16'b1100000000000000)
  `SIG(b, 16'b0001100000000000)
  int n = 0, nb = 0;
  cover sequence (@(posedge clk) a ##[1:$] b) n++;                  // 2 attempts x 2 matches = 4 (reported: distinct end ticks = 2)
  cover sequence (@(posedge clk) a ##[1:4] b) nb++;                 // bounded control: 4
  initial begin #(10*18+7);
    chk("16.7.cover-sequence-unbounded-delay-counts-every-match", n == 4);
    chk("16.7.cover-sequence-bounded-delay-counts-every-match", nb == 4);
    $finish;
  end
endmodule
