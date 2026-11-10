// $display / $fwrite of four-state values (narrow, wide, with X and Z) from clocked static units.
module tb;
  reg clk = 0;
  reg [7:0] a;
  reg [99:0] w;
  reg [3:0] z;
  integer fd;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    a <= a + 8'd3;
    w <= {w[98:0], 1'b1};
    z <= {z[2:0], 1'bz};
    $display("t=%0t a=%b %h %d w=%h z=%b", $time, a, a, a, w, z);
    $write("w=%0d a=%0d|", w[7:0], a);
    $display("%x", w);
  end
  initial begin
    #2 a = 8'hf0; w = 100'h0; z = 4'b0;
    #43 a[3] = 1'bx;
    #20 $finish;
  end
endmodule
