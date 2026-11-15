// lane v9-calperf2: a 2 000-bit four-state register written through four slices by four always_ff blocks of one clock (Caliptra's
// key-vault buses): the commit of the non-blocking targets compares the planes with the shadow in place, unpacks the shadow without a
// copy, copies only a changed target, and commits a variable once per dispatch arm however many units write slices of it. X (the
// initial value, a literal) and Z enter through the slices; every cycle prints the register.
module top;
  logic clk = 0;
  logic [1999:0] q;
  logic [499:0] d0, d1, d2, d3;
  int n = 0;
  always #5 clk = ~clk;
  initial #155 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    d0 <= {50{10'(n * 3)}}; d1 <= (n == 4) ? 500'bx : {50{10'(n * 5)}}; d2 <= {50{10'(n * 7)}}; d3 <= (n == 6) ? {500{1'bz}} : {50{10'(n * 11)}};
  end
  always_ff @(posedge clk) q[499:0] <= d0 ^ {500{n[0]}};
  always_ff @(posedge clk) if (n % 3 != 1) q[999:500] <= d1 ^ q[499:0];
  always_ff @(posedge clk) q[1499:1000] <= d2 + q[999:500];
  always_ff @(posedge clk) if (n % 4 != 2) q[1999:1500] <= d3 ^ q[1499:1000];
  always @(posedge clk) if (n > 2) $display("%0d %h", n, q);
endmodule
