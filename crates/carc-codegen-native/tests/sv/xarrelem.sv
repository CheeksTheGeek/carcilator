// A waited-on array only event-driven code writes (lane v9-arrwk): a store reports its own element to the waiters instead of
// scanning the 300 elements. Elements written with a changed value, with the old value, and with X; a waiter on one element, a
// waiter on the whole array (a run-time index) and a `wait`; two- and four-state arrays.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic [63:0] q [0:299];
  bit   [31:0] t [0:299];
  integer c7 = 0, c250 = 0, d7 = 0, wh = 0, th = 0;
  reg [8:0] ri = 0;
  logic [63:0] rq;
  initial begin
    for (n = 0; n < 300; n = n + 1) begin q[n] = 64'd0; t[n] = 32'd0; end
    n = 0;
  end
  always @(posedge clk) begin
    q[n % 300] = (n % 5 == 0) ? q[n % 300] : (n % 11 == 0 ? 64'bx : q[n % 300] + 64'd1);
    t[(n * 7) % 300] <= t[(n * 7) % 300] + ((n % 3 == 0) ? 32'd0 : 32'd1);
    if (n % 50 == 0) $display("%0t n=%0d", $time, n);
    n = n + 1;
  end
  always @(q[7])   c7 = c7 + 1;
  always @(q[250]) c250 = c250 + 1;
  always @(t[7])   d7 = d7 + 1;
  always @(posedge clk) ri <= (ri == 299) ? 9'd0 : ri + 9'd1;
  always @* begin rq = q[ri]; wh = wh + 1; end
  reg [31:0] rt;
  always @(posedge clk) begin rt = t[ri]; th = th + (rt == 32'd1 ? 1 : 0); end
  initial begin wait (q[250] === 64'bx); $display("%0t q250 x", $time); end
  initial begin wait (t[7] >= 32'd5); $display("%0t t7 >= 5", $time); end
  initial begin
    #5000;
    $display("c %0d %0d d %0d wh %0d th %0d", c7, c250, d7, wh, th);
    $finish;
  end
endmodule
