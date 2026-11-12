`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 20.12 / 16.9.3: global clocking sampled value functions. slang types $past_gclk as bit (GlobalValueChangeFunc), so the past_gclk row fails.
module t;
  logic clk = 0; always #5 clk = ~clk;
  global clocking gck @(posedge clk); endclocking
  logic [3:0] d = 0; int r = 0, f = 0, pst = -1, fut = 0, futfail = 0;
  always @(posedge clk) d <= d + 1;
  always @(posedge clk) begin
    if ($rose_gclk(d[0])) r++;
    if ($fell_gclk(d[0])) f++;
    if (d == 7) pst = $past_gclk(d);
  end
  // d[0] toggles every clock, so d[0] is never steady in the next tick: the future function fails each time
  assert property (@(posedge clk) $steady_gclk(d[0])) else futfail++;
  assert property (@(posedge clk) $changing_gclk(d[0])) fut++;
  initial begin #100; `CHK("20.12.rose_gclk", r > 0) `CHK("20.12.fell_gclk", f > 0) `CHK("20.12.past_gclk", pst == 6)
    `CHK("20.12.steady_gclk-fails-when-toggling", futfail > 0) `CHK("20.12.changing_gclk-passes-when-toggling", fut > 0) $finish; end
endmodule
