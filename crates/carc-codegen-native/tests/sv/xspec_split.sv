// A clocked body that suspends inside (a static prefix and an event-driven continuation, `stat.rs` split units)
// waits on four-state variables and stores four-state variables after the wait: the continuation is a typed
// process over two-plane fields. `flag` starts X (X to 0 is a negedge, X to 1 a posedge, LRM table 9-2).
module tb;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] cnt = 0;
  logic [3:0] a;
  logic flag;
  logic [7:0] big = 8'h0;
  logic [3:0] outv;
  logic ob;
  logic [3:0] seen;
  always @(posedge clk) cnt <= cnt + 4'd1;
  always @(negedge clk) begin
    if (cnt == 4'd3) begin
      a <= 4'd9;
      @(posedge flag);
      outv[1:0] <= a[1:0] + 2'd1;
      outv[3:2] <= {a[0], 1'bx};
      ob = flag;
      @(a or negedge flag);
      seen <= a;
      outv[3] = 1'b1;
    end else begin
      big <= big + 8'd1;
    end
  end
  initial begin
    #57 flag = 0;
    #20 flag = 1;
    #40 a = 4'bx01z;
    #30 flag = 0;
    #60 flag = 1'bx;
    #25 flag = 1;
    #200 $finish;
  end
  always @(posedge clk) $display("t=%0t cnt=%0d a=%b flag=%b big=%h outv=%b ob=%b seen=%b", $time, cnt, a, flag, big, outv, ob, seen);
endmodule
