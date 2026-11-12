`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 20.12: $fell, $past with a count, with a gating expression and an explicit clocking event.
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] d = 0;
  int fell_seen = 0, past2 = -1, pg = -1;
  always @(posedge clk) d <= d + 1;
  always @(posedge clk) begin
    if ($fell(d[0])) fell_seen++;
    if (d == 6) begin past2 = $past(d, 2); pg = $past(d, 1, d != 3, @(posedge clk)); end
  end
  initial begin
    #100;
    `CHK("20.12.fell", fell_seen > 0)
    `CHK("20.12.past-n", past2 == 4)
    `CHK("20.12.past-gate-and-clock", pg == 5)
    $finish;
  end
endmodule
