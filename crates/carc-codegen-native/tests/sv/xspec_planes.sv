// The planes of a four-state variable are separate fields (lane v8-xsplit): a store that changes one plane
// and keeps the other (known -> X with the value plane unchanged, X -> known with it unchanged), partial
// writes into an X variable, a non-blocking assignment of X (LRM 6.8, 7.4.6, 11.4.11), at a narrow width,
// one whose plane type is wider than the variable (12 bits in u16), and a wide variable (70 bits).
module xspec_planes;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0]  a = 8'h5a;            // known; its X twin keeps the value plane 5a
  logic [7:0]  b;                    // X until partly written
  logic [7:0]  c = 8'h33;
  logic [11:0] m = 12'habc;
  logic [11:0] mb;
  logic [69:0] w = 70'h3_ffff_ffff_ffff_ffff;
  logic [69:0] wb;
  logic [7:0]  blk;                  // blocking stores in a clocked block
  logic [31:0] cnt = 0;
  wire  [7:0]  s = a + 8'd1;         // comb reader of a
  wire  [11:0] sm = m ^ 12'h0f0;
  wire         ra = &a;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    case (cnt)
      // known -> X: the X bits sit where the old value plane is 0, so the value plane is unchanged
      0:  a <= 8'bx1x11x1x;
      1:  a <= 8'h5a;                // X -> known, same value plane
      2:  begin a <= 8'bx1x11x1x; m <= 12'bxxxx_1011_1100; w <= {{35{1'bx}}, 35'h7_ffff_ffff}; end
      3:  begin a <= 8'h5a; m <= 12'habc; w <= 70'h3_ffff_ffff_ffff_ffff; end
      4:  begin b[7:4] <= 4'h3; mb[3:0] <= 4'h9; wb[69:60] <= 10'h155; end   // partial writes into X variables
      5:  begin b[3:0] <= 4'hc; mb[11:4] <= 8'h5a; wb[59:0] <= 60'hfff_ffff_ffff_ffff; end
      6:  begin c <= 8'bxxxxxxxx; end // non-blocking X
      7:  begin c <= 8'h33; a[3:0] <= 4'bxxxx; m[5:2] <= 4'bzzzz; end
      8:  begin a[7:4] <= 4'h5; a[3:0] <= 4'ha; m[5:2] <= 4'hf; w[69] <= 1'bx; end
      9:  begin blk = 8'hf0; end
      10: begin blk = 8'bxxxx0000; end
      11: begin blk[7:4] = 4'hf; end
      12: begin blk[3:0] = 4'hx; end
      13: begin blk = 8'h0f; end
      default: ;
    endcase
  end
  always @(negedge clk) begin
    $display("t=%0t cnt=%0d a=%b b=%b c=%b m=%b mb=%b w=%h wb=%h blk=%b s=%b sm=%b ra=%b",
             $time, cnt, a, b, c, m, mb, w, wb, blk, s, sm, ra);
    if (cnt == 16) $finish;
  end
endmodule
