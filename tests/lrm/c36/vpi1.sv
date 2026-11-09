module t;
  reg [7:0] v = 8'hA5; reg [3:0] xv = 4'bx1z0; real rv = 2.5; int r;
  initial begin
    #1 v = 8'h01; #1 v = 8'h02;
    #10 $finish;
  end
endmodule
