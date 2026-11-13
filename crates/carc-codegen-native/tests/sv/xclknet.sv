// A gated clock network (lane v9-xsched2): the gate output `g` is a single-driver wire that nothing but the bus copies reads, which
// wire folding substitutes into them, turning the bit copies into expressions of `ck & en` that no trigger can follow. The planner
// shares the clocks of the copies (the four-state bit chains of v9-xsched) and wire folding keeps the network's variables.
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  reg ck;
  reg en = 1;
  wire g0 = ck & en;
  wire g1 = ck | ~en;
  wire [3:0] bus;
  assign bus[1:0] = {2{g0}};
  assign bus[3:2] = {2{g1}};
  wire c0, c1, c2, c3;
  assign c0 = bus[0];
  assign c1 = bus[1];
  assign c2 = bus[2];
  assign c3 = bus[3];
  reg [3:0] e0 = 0, e1 = 0, e2 = 0, e3 = 0;
  always @(posedge c0) e0 <= e0 + 1;
  always @(posedge c1) e1 <= e1 + 2;
  always @(negedge c2) e2 <= e2 + 1;
  always @(posedge c3 or negedge c3) e3 <= e3 + 1;
  integer cyc = 0;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    case (cyc % 14)
      0: ck <= 1'b0;
      1: ck <= 1'b1;
      2: ck <= 1'bx;
      3: ck <= 1'b1;
      4: ck <= 1'bz;
      5: ck <= 1'b0;
      6: begin ck <= 1'b1; en <= 1'bx; end
      7: ck <= 1'b0;
      8: begin ck <= 1'b1; en <= 1'b1; end
      9: ck <= 1'bx;
      10: ck <= 1'b0;
      default: ck <= ~ck;
    endcase
    $display("%0d ck=%b e0=%0d e1=%0d e2=%0d e3=%0d", cyc, ck, e0, e1, e2, e3);
    if (cyc == 45) $finish;
  end
endmodule
