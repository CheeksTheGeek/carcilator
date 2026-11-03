// Derived clocks: a divider chain (each stage clocks the next, so every stage fires one
// evaluation round after the previous), a gated clock (comb) and a clock made from a flop and a
// gate. The rounds after the first only matter while a trigger source moved; the counts the
// stages reach must equal the interpreter's.
module tb;
  reg clk = 0;
  reg rst_b = 0;
  reg d1 = 0, d2 = 0, d3 = 0;
  reg [7:0] c0 = 0, c1 = 0, c2 = 0, c3 = 0, cg = 0, cx = 0;
  reg en = 0;
  wire gclk = clk & en;
  wire xclk = d2 ^ gclk;
  integer t;
  always #5 clk = ~clk;
  always @(posedge clk or negedge rst_b)
    if (!rst_b) begin d1 <= 0; c0 <= 0; end else begin d1 <= ~d1; c0 <= c0 + 1; end
  always @(posedge d1 or negedge rst_b)
    if (!rst_b) begin d2 <= 0; c1 <= 0; end else begin d2 <= ~d2; c1 <= c1 + 1; end
  always @(posedge d2 or negedge rst_b)
    if (!rst_b) begin d3 <= 0; c2 <= 0; end else begin d3 <= ~d3; c2 <= c2 + c1; end
  always @(negedge d3) c3 <= c3 + c2 + 1;
  always @(posedge gclk) cg <= cg + c0;
  always @(posedge xclk or negedge xclk) cx <= cx + 1;
  initial begin
    #12 rst_b = 1;
    for (t = 0; t < 90; t = t + 1) begin
      @(negedge clk);
      en = t[2] ^ t[4];
      if (t == 70) rst_b = 0;
      if (t == 73) rst_b = 1;
      #1 $display("t=%0d c0=%0d c1=%0d c2=%0d c3=%0d cg=%0d cx=%0d d=%b%b%b", t, c0, c1, c2, c3, cg, cx, d1, d2, d3);
    end
    $finish;
  end
endmodule
