// tier S: force of X on a cold variable, release, then known again
module tiers_force;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] a = 0;
  always @(posedge clk) a <= a + 8'd1;
  wire [7:0] b = a + 8'd1;
  wire [7:0] c = b ^ 8'h55;
  initial begin
    #52 force a = 8'bx;
    #20 release a;
    #40 force b = 8'bx0x1;
    #20 release b;
    #60 $finish;
  end
  always @(negedge clk) $display("%0t a=%b b=%b c=%b", $time, a, b, c);
endmodule
