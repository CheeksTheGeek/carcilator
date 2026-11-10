// The X-present bitmap (lane v8-xsplitB): a change of the unknown plane alone wakes a reader (known -> X with the
// value plane unchanged, X -> known with it unchanged), X through a chain of comb readers and a flop, a narrow, a
// 12-bit and a wide variable, and a partial known write that clears the last X bit of a variable.
module xspec_xbitmap;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0]  a = 8'h00;
  logic [11:0] m = 12'h0f0;
  logic [79:0] w = 80'h0;
  logic [3:0]  p;
  logic [7:0]  r;
  logic [31:0] cnt = 0;
  wire  [7:0]  s = a + 8'd0;
  wire         z = (a === 8'h00);
  wire  [11:0] t = m & 12'h0ff;
  wire  [79:0] u = w | 80'h1;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    r <= s ^ 8'h0f;
    case (cnt)
      0: a <= 8'hxx;
      1: a <= 8'h00;                     // X -> known, value plane unchanged
      2: m[3:0] <= 4'bx;
      3: m[3:0] <= 4'h0;                 // the last X bit of m is cleared by a partial known write
      4: w[79:70] <= 10'hx;
      5: w[79:70] <= 10'h0;
      6: begin p[1:0] <= 2'bxz; end
      7: begin p[3:2] <= 2'b10; p[1:0] <= 2'b01; end
      8: begin a <= 8'bxxxxxxxx; w <= {80{1'bx}}; end
      9: begin a <= 8'h12; w <= 80'h1234; end
      default: ;
    endcase
  end
  always @(negedge clk) begin
    $display("t=%0t cnt=%0d a=%b s=%b z=%b m=%b t=%b w=%h u=%h p=%b r=%b", $time, cnt, a, s, z, m, t, w, u, p, r);
    if (cnt == 12) $finish;
  end
endmodule
