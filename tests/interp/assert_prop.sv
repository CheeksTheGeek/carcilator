// Concurrent assertions: implication, ##N delays, sequence antecedents, disable iff and the
// pass/fail action blocks. Each assertion counts its actions; the counters are printed on the
// falling edge so the result does not depend on how the simulator orders the actions.
// `disable iff` reads current values (IEEE 1800-2023 16.12), after the NBA updates of the edge, and a disabled
// evaluation runs neither action (16.14.1: "neither the pass nor fail statements of the action_block are
// executed"), so `g` counts no pass for the attempts that rst disables (Verilator samples rst and counts them).
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  logic a = 0, b = 0, c = 0, rst = 0;
  int pa, fa, pb, fb, pc, fc, pd, fd, pe, fe, pf, ff, pg, fg, ph, fh, pi, fi;

  always @(posedge clk) begin
    cyc <= cyc + 1;
    a <= (cyc % 3) == 0;
    b <= (cyc % 3) == 2;
    c <= (cyc % 4) == 1;
    rst <= cyc == 9;
    if (cyc == 20) $finish;
  end

  assert property (@(posedge clk) a |=> b) pa++; else fa++;
  assert property (@(posedge clk) a |-> b) pb++; else fb++;
  assert property (@(posedge clk) a |-> ##1 b) pc++; else fc++;
  assert property (@(posedge clk) a |-> ##2 c) pd++; else fd++;
  assert property (@(posedge clk) c ##1 a |-> b) pe++; else fe++;
  assert property (@(posedge clk) a |=> b ##1 c) pf++; else ff++;
  assert property (@(posedge clk) disable iff (rst) a |-> ##1 b) pg++; else fg++;
  assert property (@(posedge clk) cyc < 15) ph++; else fh++;
  assert property (@(posedge clk) a ##1 !a) pi++; else fi++;

  always @(negedge clk)
    $display("cyc=%0d a:%0d/%0d b:%0d/%0d c:%0d/%0d d:%0d/%0d e:%0d/%0d f:%0d/%0d g:%0d/%0d h:%0d/%0d i:%0d/%0d",
             cyc, pa, fa, pb, fb, pc, fc, pd, fd, pe, fe, pf, ff, pg, fg, ph, fh, pi, fi);
endmodule
