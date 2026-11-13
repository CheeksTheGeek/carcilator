module t;
  logic clk = 0, a = 0, b = 0;
  as1: assert property (@(posedge clk) a |-> b) else $display("as1 failed");
  cv1: cover property (@(posedge clk) a);
  assume property (@(posedge clk) 1);
  always #5 clk = ~clk;
  initial begin
    #1 a = 1;
    #20 $finish;
  end
endmodule
