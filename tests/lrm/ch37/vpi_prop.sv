module t;
  logic clk = 0, rst = 0, req = 0, ack = 0, d = 0;
  logic [3:0] a = 1, b = 1;
  always #5 clk = ~clk;
  p1: assert property (@(posedge clk) disable iff (rst) req |-> ##[1:3] ack);
  p2: assert property (@(posedge clk) req ##1 ack [*2] |=> !d);
  p3: cover property (@(posedge clk) a == b);
  p4: assert property (@(posedge clk) not (req and ack));
  p5: assert property (@(posedge clk) if (req) ack else d);
  p6: assert property (@(posedge clk) s_eventually ack);
  initial #50 $finish;
endmodule
