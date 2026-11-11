// Whole-variable stores in one fast body (lane v8-xfwd): of several whole stores of a variable on one straight-line path only the first
// keeps its X-present check. A store inside a branch does not dominate a store after it: with the first one skipped, the second must still
// clear the unknown plane that an earlier X input left (`w`, `u`). Inputs go through X, Z and known values.
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  logic [7:0] in, a;
  logic c;
  logic [7:0] acc, w, u, y;
  integer cyc = 0;
  // an unrolled accumulation: the same variable stored 8 times in a row
  always_comb begin
    acc = 8'h00;
    for (int i = 0; i < 4; i++) acc = acc | (in & (8'h03 << (i * 2)));
  end
  // the first store of `w` is on a branch, the second is not
  always_comb begin
    if (c) w = 8'h11;
    w = in & 8'hf0;
  end
  // both stores of `u` are on branches of different conditions, then one after both
  always_comb begin
    if (c) u = a;
    if (!c) u = in;
    u = u ^ 8'h0f;
  end
  always_comb begin
    y = 8'h00;
    y = y | a;
    if (c) y = in;
    y = y + 8'h01;
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    case (cyc % 9)
      0: begin in <= 8'h5a; a <= 8'h33; c <= 1'b0; end
      1: begin in <= 8'bx1x01010; a <= 8'h44; c <= 1'b0; end
      2: begin in <= 8'h3c; a <= 8'hzz; c <= 1'b0; end
      3: begin in <= 8'h3c; a <= 8'h55; c <= 1'b1; end
      4: begin in <= 8'bxxxxxxxx; a <= 8'h66; c <= 1'b1; end
      5: begin in <= 8'hc3; a <= 8'h77; c <= 1'b0; end
      6: begin in <= 8'h0f; a <= 8'bxxxx0000; c <= 1'bx; end
      7: begin in <= 8'hf0; a <= 8'h88; c <= 1'b0; end
      default: begin in <= in + 8'd7; a <= a + 8'd3; c <= ~c; end
    endcase
    $display("%0d in=%b a=%b c=%b acc=%b w=%b u=%b y=%b", cyc, in, a, c, acc, w, u, y);
    if (cyc == 40) $finish;
  end
endmodule
