module t;
  reg clk = 0; always #1 clk = ~clk;
  initial begin
    cover (1) $display("cover hit");
    #5 $finish;
  end
  cover property (@(posedge clk) 1) $display("cp hit");
endmodule
