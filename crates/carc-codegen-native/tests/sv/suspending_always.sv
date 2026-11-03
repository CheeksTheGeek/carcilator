// `always @(posedge clk1) @(posedge clk2) ...` waits for another event inside its body: a
// persistent waiter on clk1 would wake it while it waits for clk2 (t_timing_sched_nba).
module t;
  bit clk1;
  assign #3 clk1 = ~clk1;
  bit clk2;
  assign #11 clk2 = ~clk2;
  int a1 = 0;
  int b1 = 0;
  int c1 = 0;
  always @(posedge clk1) #4 a1 <= a1 + 1;
  always @(posedge clk1) @(posedge clk2) b1 <= b1 + 1;
  always @(posedge clk1 or posedge clk2) c1 <= c1 + 1;
  initial begin
    #78 $display("a1=%0d b1=%0d c1=%0d", a1, b1, c1);
    $finish;
  end
endmodule
