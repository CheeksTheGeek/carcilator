// Copy forwarding of four-state variables (lane v8-xfwd): a static reader of `assign b = a;` reads `a` when both are two-plane
// variables, with X and Z in the source (LRM 10.3: the net takes the value of the driver, an unknown bit included; the readers
// are woken by every change of the source, an X-only change included, LRM 9.4.2 / 4.5).
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  reg [7:0] a;
  reg [7:0] b;
  integer cyc = 0;
  // a chain of copies of a source that holds X and Z
  wire [7:0] c1, c2, c3;
  assign c1 = a;
  assign c2 = c1;
  assign c3 = c2;
  // a chain whose first link breaks the X (`===` is known): the copies after it carry known values
  wire [7:0] c4, c5, c6;
  assign c4 = (a[0] === 1'bx) ? 8'h5a : a;
  assign c5 = c4;
  assign c6 = c5;
  reg [7:0] o1, o2, o3;
  always_comb o1 = c3 + 8'd1;
  always_comb o2 = c6 ^ c2;
  always @(posedge clk) o3 <= c3 & 8'hf0;  // a clocked reader samples the settled copy
  // clock copies read through an edge, the clock going 0 -> 1 -> X -> 1 -> Z -> 0
  reg ck = 0;
  wire ck1, ck2;
  assign ck1 = ck;
  assign ck2 = ck1;
  reg [3:0] e1 = 0, e2 = 0;
  always @(posedge ck2) e1 <= e1 + 1;
  always @(negedge ck1) e2 <= e2 + 1;
  // the copy of a flop's own output, read by the flop that writes it (the in-place non-blocking store must not be read through the copy)
  reg [7:0] f = 8'd1;
  wire [7:0] fc;
  assign fc = f;
  reg [7:0] g;
  always @(posedge clk) begin
    f <= fc + 8'd3;
    g <= fc;
  end
  // an X-only change of the source (known 0 -> X -> known 0 with a zero value plane) wakes the readers of the copy
  reg [3:0] h;
  wire [3:0] hc;
  assign hc = h;
  reg hx;
  always_comb hx = (hc == 4'd0);
  // a dynamic process reads copies: they stay
  initial begin
    #33 $display("dyn c1=%b ck1=%b fc=%b", c1, ck1, fc);
    #20 $display("dyn c1=%b ck1=%b fc=%b", c1, ck1, fc);
    #20 $display("dyn c1=%b ck1=%b fc=%b", c1, ck1, fc);
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    case (cyc % 12)
      0: begin a <= 8'd7;       ck <= 1'b1; h <= 4'd0; end
      1: begin a <= 8'b0000x000; ck <= 1'bx; h <= 4'bx; end
      2: begin a <= 8'b0000z011; ck <= 1'b1; h <= 4'd0; end
      3: begin a <= 8'd200;     ck <= 1'bz; h <= 4'bx; end
      4: begin a <= 8'bxxxxxxxx; ck <= 1'b0; h <= 4'd1; end
      5: begin a <= 8'd3;       ck <= 1'b1; h <= 4'd0; end
      6: begin a <= 8'b1x1x1x1x; ck <= 1'b0; h <= 4'bx; end
      7: begin a <= 8'd255;     ck <= 1'b1; h <= 4'd0; end
      default: begin a <= a + 8'd1; ck <= ~ck; h <= h + 4'd1; end
    endcase
    $display("%0d a=%b c3=%b c6=%b o1=%b o2=%b o3=%b e1=%0d e2=%0d f=%b g=%b h=%b hx=%b", cyc, a, c3, c6, o1, o2, o3, e1, e2, f, g, h, hx);
    if (cyc == 40) $finish;
  end
endmodule
