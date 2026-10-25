module t (
    input clk,
    output reg [3:0] x
);
  initial begin
    x = 0;
    #7 x = 1;
    #3 x = 2;
    #5 $finish;
  end
endmodule
