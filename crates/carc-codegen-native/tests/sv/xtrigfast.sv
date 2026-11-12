// Edge samples of a four-state clock (lane v9-chgst): with bit 0 of the unknown plane clear the sample is one plane
// (`c == 1 && prev != 1` is a posedge, `c == 0 && prev != 0` a negedge); X/Z samples keep the table 9-2 terms
// (LRM 9.4.2: 0->1/X/Z and X/Z->1 are positive edges, 1->0/X/Z and X/Z->0 negative ones).
module tb;
  reg clk;
  reg en = 0;
  reg [7:0] p = 0, n = 0, c = 0;
  always @(posedge clk) p <= p + 8'd1;
  always @(negedge clk) n <= n + 8'd1;
  always @(posedge clk or negedge clk) c <= c + 8'd1;
  initial begin
    // starts X; walks through every transition of the table
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    #1 clk = 1'bx;
    #1 clk = 1'b1;
    #1 clk = 1'bz;
    #1 clk = 1'b0;
    #1 clk = 1'bx;
    #1 clk = 1'b0;
    #1 clk = 1'b1;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    #2 $display("p=%0d n=%0d c=%0d", p, n, c);
    $finish;
  end
endmodule
