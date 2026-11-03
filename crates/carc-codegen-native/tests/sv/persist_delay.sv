// Event-driven `always @(posedge clk)` bodies with a `#d` in the middle (each one shares a written
// variable with its continuation, so none can run static): the sensitivity is constant, so one
// persistent waiter serves every activation. The delay is shorter than, longer than and equal to a
// multiple of the clock period: edges that arrive while the body is suspended must be missed, and
// the edge of the very time step in which the body completes must be seen or missed exactly as a
// subscription made at completion would.
module top;
  logic clk = 0;
  always #2 clk = ~clk;
  int a = 0, b = 0, c = 0, d = 0, ra = 0, rb = 0, rc = 0, rd = 0;
  logic [3:0] edge_cnt = 0;
  always @(posedge clk) begin
    a <= a + 1;
    #1;
    a <= a + 100;
    ra <= ra + 1;
  end
  always @(posedge clk) begin
    b <= b + 1;
    #7;
    b <= b + 100;
    rb <= rb + 1;
  end
  always @(posedge clk) begin
    c <= c + 1;
    #8;
    c <= c + 100;
    rc <= rc + 1;
  end
  always @(posedge clk or negedge clk) begin
    d <= d + 1;
    #3;
    d <= d + 100;
    rd <= rd + 1;
  end
  always @(posedge clk) edge_cnt <= edge_cnt + 1;
  initial begin
    #203 $display("a=%0d/%0d b=%0d/%0d c=%0d/%0d d=%0d/%0d edges=%0d", a, ra, b, rb, c, rc, d, rd, edge_cnt);
    $finish;
  end
endmodule
