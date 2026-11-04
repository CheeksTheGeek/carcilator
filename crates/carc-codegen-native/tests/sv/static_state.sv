// Static tasks keep their locals between calls (LRM 13.3.1). `bump` counts its calls in `n` and keeps
// `last` from the previous call when the case below does not assign it; `pure_task` is called from an
// `initial` block as well as from a clocked body, so there is one copy of its locals and the clocked body
// cannot run it in the static evaluation.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  int shown = 0;

  task bump (input int sel, output int got);
    int n;
    int last;
    n = n + 1;
    case (sel)
      0: last = n * 10;
      1: last = n * 100;
    endcase
    got = last + n;
  endtask

  task shared_task (input int x, output int y);
    int k;
    k = k + x;
    y = k;
  endtask

  int g, h, s1, s2;
  initial begin
    shared_task(5, s1);
    $display("init shared=%0d", s1);
  end

  always @(posedge clk) begin
    cyc <= cyc + 1;
    bump(cyc % 3, g);
    if (cyc < 12) $display("%0t: cyc=%0d g=%0d", $time, cyc, g);
    if (cyc == 12) $finish;
  end
  always @(posedge clk) begin
    shared_task(cyc, h);
    if (cyc == 11) $display("h=%0d", h);
  end
  int u;
  always @(negedge clk) begin
    bump(1, u);
    if (cyc % 4 == 0) $display("%0t: neg bump=%0d", $time, u);
  end
endmodule
