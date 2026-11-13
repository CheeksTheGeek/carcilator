// Bit copies of four-state clocks (lane v9-xsched): a trigger on a bit that is a copy of a four-state bit samples the source
// (LRM 9.4.2: edges through X and Z are those of the source's value, the copy carries both planes). A two-state copy of the
// clock converts X and Z to 0 and is not a copy: it keeps its own edges. A data reader of a copy keeps the copy unit.
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  reg ck;
  reg en = 1;
  wire g = ck & en;
  wire [3:0] bus;
  assign bus[0] = g;
  assign bus[1] = g;
  assign bus[2] = ck;
  assign bus[3] = ck;
  wire c0, c1, c2, c3;
  assign c0 = bus[0];
  assign c1 = bus[1];
  assign c2 = bus[2];
  assign c3 = bus[3];
  bit cb;
  assign cb = ck;
  reg [3:0] e0 = 0, e1 = 0, e2 = 0, e3 = 0, e4 = 0, e5 = 0;
  always @(posedge c0) e0 <= e0 + 1;
  always @(posedge c1) e1 <= e1 + 2;
  always @(negedge c2) e2 <= e2 + 1;
  always @(posedge c3 or negedge c3) e3 <= e3 + 1;
  always @(posedge cb) e4 <= e4 + 1;
  always @(posedge ck) e5 <= e5 + 1;
  // data readers of the copies
  reg [3:0] d;
  always @(posedge clk) d <= {c0, c1, c2, c3};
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
    $display("%0d ck=%b g=%b bus=%b d=%b e0=%0d e1=%0d e2=%0d e3=%0d e4=%0d e5=%0d", cyc, ck, g, bus, d, e0, e1, e2, e3, e4, e5);
    if (cyc == 45) $finish;
  end
endmodule
