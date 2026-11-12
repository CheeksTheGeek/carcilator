module t;
  logic clk = 0; logic [3:0] a = 4'd0; wire [3:0] b = a + 4'd1;
  always #5 clk = ~clk;
  initial begin
    #3 a = 4'd5;
    #4 a = 4'd9;
    #1 a = 4'd6;
    #30 $finish;
  end
endmodule
