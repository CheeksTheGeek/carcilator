// Clocked units on a four-state clock that goes through X and Z (LRM 9.4.2, table 9-2): X -> 1 and
// 0 -> X are posedges, 1 -> X and X -> 0 negedges; a posedge flop, a negedge flop and one with an
// asynchronous reset count them. The clock has no declaration initialiser and starts as X, so the
// first move to 1 is a posedge.
module tb;
  reg clk;
  reg rst = 0;
  reg [7:0] pos = 0, neg = 0, data = 0;
  always @(posedge clk) pos <= pos + 8'd1;
  always @(negedge clk) neg <= neg + 8'd1;
  always @(posedge clk or posedge rst) begin
    if (rst) data <= 8'd0;
    else data <= data + 8'd3;
  end
  initial begin
    clk = 1'bx;
    #3 clk = 1'b1;
    #3 clk = 1'b0;
    #2 clk = 1'bx;
    #2 clk = 1'b1;
    #2 clk = 1'bz;
    #2 clk = 1'b0;
    #2 rst = 1;
    #2 clk = 1'b1;
    #2 rst = 0;
    #2 clk = 1'bx;
    #2 clk = 1'b0;
    repeat (3) #5 clk = ~clk;
    #5 $display("pos=%0d neg=%0d data=%0d", pos, neg, data);
    $finish;
  end
  always @(posedge clk) $display("t=%0t pos edge clk=%b pos=%0d", $time, clk, pos);
  always @(negedge clk) $display("t=%0t neg edge clk=%b neg=%0d", $time, clk, neg);
endmodule
