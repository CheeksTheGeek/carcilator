module t;
  logic [3:0] a = 4'd0, q = 4'd0;
  string s = "a";
  initial begin
    #5 begin q <= a + 4'd1; a = 4'd7; end
    #3 s = "bcd";
    #12 $finish;
  end
endmodule
