module t;
  logic clk = 0, a = 0, b = 0;
  int fa_cnt = 0;
  as1: assert property (@(posedge clk) a |-> b) else fa_cnt++;
  cv1: cover property (@(posedge clk) a);
  assume property (@(posedge clk) 1);
  as2: assert property (@(posedge clk) b |-> a);
  as3: assert property (@(posedge clk) a |-> a);
  always #5 clk = ~clk;
  initial begin
    #1 a = 1;
    #31 $finish;
  end
endmodule
