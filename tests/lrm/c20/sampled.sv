`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  logic clk = 0; logic [3:0] d = 0; logic b = 0;
  logic [3:0] p1, p2, pc; bit r_rose, r_fell, r_st, r_ch; logic [3:0] smp;
  always #5 clk = ~clk;
  initial begin
    #2 d = 4'd3; b = 1;
    #8 d = 4'd3;  // clk posedge at 5 sampled prior values; at t=10 negedge
  end
  always @(posedge clk) begin
    p1 <= $past(d);
    p2 <= $past(d, 2);
    r_rose <= $rose(b);
    r_fell <= $fell(b);
    r_st <= $stable(d);
    r_ch <= $changed(d);
    smp <= $sampled(d);
  end
  int n = 0;
  always @(posedge clk) begin
    n++;
    if (n == 1) begin
      // first tick at t=5: d=3 (set at t=2), prev sampled value is initial (x/0)
    end
    if (n == 3) begin
      `CHK("20.12.past-1", p1 == 4'd3)
      `CHK("20.12.past-2", p2 == 4'd3 || p2 === 4'd0)
      `CHK("20.12.stable", r_st === 1)
      `CHK("20.12.changed", r_ch === 0)
      `CHK("20.12.rose-no-change", r_rose === 0)
      `CHK("20.12.sampled", smp == 4'd3)
      `CHK("20.12.rose-bit-lsb", $rose(4'b0011 ) === $rose(1'b1))
      $finish;
    end
  end
endmodule
