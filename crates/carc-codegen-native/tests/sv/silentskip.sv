// Clocked units that report on some path (a checker `$display`, an immediate assertion) are skipped
// while their inputs are unchanged and their last run was silent, and run at every edge while they
// report. The assertion-control state decides whether `assert` reports, so $assertoff / $asserton
// must wake them.
module t;
  reg clk = 0;
  reg [7:0] a = 0, b = 8'd200;
  reg [7:0] sum = 0, cnt = 0;
  reg [3:0] ph = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  // a checker: reports only when b < a <= 220
  always @(posedge clk) begin
    sum <= a + b;
    if (a > b && a <= 8'd220) $display("%0t CHK a=%0d b=%0d", $time, a, b);
  end
  // an immediate assertion in a clocked block
  always @(posedge clk) begin
    ph <= ph + (a[0] ? 4'd1 : 4'd0);
    assert (a <= 8'd220) else $warning("ASRT a=%0d b=%0d", a, b);
  end
  always @(posedge clk) cnt <= cnt + 8'd1;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    case (cyc)
      5:  a <= 8'd10;
      12: a <= 8'd210;     // the checker reports at every edge
      20: a <= 8'd250;     // the assertion reports at every edge
      25: $assertoff;      // silent, inputs unchanged
      32: $asserton;       // the assertion reports again with unchanged inputs
      38: a <= 8'd1;
      45: $finish;
    endcase
    if (cyc == 44) $display("done %0d sum=%0d ph=%0d cnt=%0d", cyc, sum, ph, cnt);
  end
endmodule
