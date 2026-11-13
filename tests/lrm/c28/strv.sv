`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 28.12 / 21.2.1.4: %v of a net with several drivers prints the strength the combination
// of the drivers has (28.12.1 unequal strengths, 28.12.2 equal strengths and opposite values,
// ambiguous ranges: Figure 28-16 gives 36X)
module t;
  reg a1 = 1, b1 = 0;
  wire w1;
  assign (strong1, weak0) w1 = a1;
  assign (pull1, pull0) w1 = b1;
  reg a2 = 1, b2 = 0;
  wire w2;
  assign (weak1, weak0) w2 = a2;
  assign (weak1, weak0) w2 = b2;
  // Figure 28-16
  reg a3 = 1, b3 = 1'bx, c3 = 0, d3 = 0;
  wire w3;
  and (strong1, highz0) n1 (w3, a3, b3);
  and (strong1, weak0) n2 (w3, c3, d3);
  // like values: the greater strength; z drivers add nothing
  reg a4 = 1, b4 = 1, c4 = 1'bz;
  wire w4;
  assign (weak1, weak0) w4 = a4;
  assign (pull1, pull0) w4 = b4;
  assign (strong1, strong0) w4 = c4;
  // an unknown driver of different strengths 6 and 3 against nothing
  wire w5;
  assign (strong1, weak0) w5 = 1'bx;
  tri1 [1:0] w6;
  reg [1:0] a6 = 2'bzz;
  assign (weak1, weak0) w6 = a6;
  wire [1:0] w7;
  reg [1:0] a7 = 2'b10, b7 = 2'b01;
  assign (strong1, strong0) w7 = a7;
  assign (strong1, weak0) w7 = b7;
  initial begin
    #1;
    `CHK("28.12.1.strong1-beats-pull0", $sformatf("%v", w1) == "St1")
    a1 = 0; #1;
    `CHK("28.12.1.pull0-beats-weak0", $sformatf("%v", w1) == "Pu0")
    b1 = 1; #1;
    `CHK("28.12.1.pull1-beats-weak0", $sformatf("%v", w1) == "Pu1")
    `CHK("28.12.2.equal-strengths-opposite-values-WeX", $sformatf("%v", w2) == "WeX")
    a2 = 0; #1;
    `CHK("28.12.1.like-values-same-signal", $sformatf("%v", w2) == "We0")
    `CHK("28.12.2.figure-28-16-range-36X", $sformatf("%v", w3) == "36X")
    `CHK("28.12.1.like-values-greater-strength", $sformatf("%v", w4) == "Pu1")
    `CHK("28.12.2.unknown-with-two-strengths", $sformatf("%v", w5) == "36X")
    `CHK("28.15.1.tri1-undriven-bit-pull1", $sformatf("%v", w6) == "Pu1 Pu1")
    `CHK("28.12.2.vector-per-bit", $sformatf("%v", w7) == "St1 StX")
  end
endmodule
