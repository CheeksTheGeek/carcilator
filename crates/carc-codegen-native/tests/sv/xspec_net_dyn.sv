// A net with one driver that runs on the event kernel (a delayed continuous assignment, a module
// output written by a timed process), read by static units.
module drv(input clk, output reg [7:0] q, output reg z);
  initial begin q = 8'hxx; z = 1'bx; end
  always @(posedge clk) begin
    #2 q <= q + 8'd3;
    #1 z <= ~z;
  end
endmodule
module tb;
  reg clk = 0;
  reg [7:0] r = 8'h11;
  wire [7:0] w1;
  wire [7:0] w2;
  wire z2;
  reg [7:0] s1, s2;
  reg zz;
  assign #1 w1 = r ^ 8'h0f;
  drv d(.clk(clk), .q(w2), .z(z2));
  always #5 clk = ~clk;
  always @(posedge clk) begin
    r <= r + 8'd1;
    s1 <= w1 + 8'd1;
    s2 <= w2 ^ 8'h5a;
    zz <= z2 | s1[0];
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t r=%h w1=%h w2=%b s1=%h s2=%b z2=%b zz=%b", $time, r, w1, w2, s1, s2, z2, zz);
    end
    $finish;
  end
endmodule
