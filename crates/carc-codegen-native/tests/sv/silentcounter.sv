// A reporting unit that reads a free-running counter (`cyc >= limit`, the shape of a testbench's
// `+max_cycles` check) is dirty at every edge: with CARC_SILENT_SKIP=1 it must stay an "always"
// unit, while the checker on `a`/`b` (inputs that change rarely) is skippable.
module t;
  reg clk = 0;
  reg [7:0] a = 0, b = 8'd200;
  reg [7:0] sum = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) cyc <= cyc + 1;
  always @(posedge clk) begin
    sum <= a + b;
    if (a > b && a <= 8'd220) $display("%0t CHK a=%0d b=%0d", $time, a, b);
  end
  always @(posedge clk) begin
    if (cyc >= 30) $display("%0t LIMIT cyc=%0d", $time, cyc);
  end
  always @(posedge clk) begin
    case (cyc)
      5:  a <= 8'd10;
      12: a <= 8'd210;
      20: a <= 8'd1;
    endcase
  end
  initial #358 $finish;
endmodule
