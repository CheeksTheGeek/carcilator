// A four-state clock (`logic clk; always #5 clk = ~clk;`) is a kernel tick, not a thread: no wake per
// toggle (lane v8-xdyn). A clock that starts as X stays X (LRM 11.4.3: ~x is x) and never makes an edge.
module top;
  logic clk = 1'b0;
  logic clkx;
  logic rst = 1'b1;
  logic [7:0] cnt;
  logic [7:0] cntx;
  initial begin cnt = 0; cntx = 0; #12 rst = 0; end
  always #5 clk = ~clk;
  always #3 clkx = ~clkx;
  always @(posedge clk) cnt <= rst ? 8'd0 : cnt + 8'd1;
  always @(posedge clkx) cntx <= cntx + 8'd1;
  initial begin
    #100;
    $display("cnt %0d cntx %b clkx %b", cnt, cntx, clkx);
    $finish;
  end
endmodule
