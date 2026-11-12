module t; bit clk, a; int n;
  clocking cb @(posedge clk); input #1step a; endclocking
  clocking cd @(posedge clk); default input #1step; input a; endclocking
  clocking ce @(posedge clk); input a; endclocking
  assert property (@(posedge clk) cb.a || cd.a || ce.a) n++;
endmodule
