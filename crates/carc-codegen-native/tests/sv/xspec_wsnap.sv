// lane v9-calperf2: four clocked units of one clock store slices of one 2 000-bit four-state variable by blocking assignments, and
// combinational logic reads it (the stores wake the readers through a snapshot of the variable taken before each unit and a compare
// after it). One snapshot before the first unit of the dispatch arm serves the four compares. X and Z enter through one slice and leave
// again, a slice is rewritten with the value it already holds, one is rewritten and restored by the next unit (no change).
module top;
  logic clk = 0;
  logic [1999:0] wd;
  logic [63:0] r1, r2;
  integer n = 0;
  always #5 clk = ~clk;
  initial begin
    wd = 'x;
    for (int i = 0; i < 2000; i += 32) wd[i +: 32] = 32'h243f6a88 + i;
  end
  always @(posedge clk) wd[0 +: 500] = (n == 5) ? {500{1'bx}} : {wd[1499:1000], wd[499:0]} ^ {500{n[0]}};
  always @(posedge clk) wd[500 +: 500] = (n % 4 == 1) ? wd[500 +: 500] : wd[500 +: 500] + n;
  always @(posedge clk) wd[1000 +: 500] = (n == 7) ? {500{1'bz}} : {wd[1000 +: 250], wd[1250 +: 250]};
  always @(posedge clk) wd[1500 +: 500] = (n % 3 == 0) ? ~wd[1500 +: 500] : wd[1500 +: 500];
  always @(posedge clk) n <= n + 1;
  assign r1 = wd[10 +: 64] ^ wd[600 +: 64];
  assign r2 = wd[1100 +: 64] + wd[1900 +: 64];
  always @(negedge clk) begin
    $display("%0d %h %h", n, r1, r2);
    if (n == 12) $finish;
  end
endmodule
