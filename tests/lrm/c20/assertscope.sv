`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 20.11: a control with a scope list changes only the assertions of those scopes (levels = hierarchy
// depth below each, 0 = all) or the one assertion named; a control without a list reaches all of them.
module chk(input logic clk, input logic v);
  int f = 0;
  always @(posedge clk) begin
    ai: assert (v) else f++;
  end
  ac: assert property (@(posedge clk) v) else f += 100;
endmodule
module wrap(input logic clk, input logic v);
  chk c(clk, v);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic v = 0;
  chk u1(clk, v); chk u2(clk, v); wrap w(clk, v);
  int a1, a2, a3;
  // one clock edge: how much each instance's failure counter grew
  task automatic step;
    int b1, b2, b3;
    b1 = u1.f; b2 = u2.f; b3 = w.c.f;
    #10;
    a1 = u1.f - b1; a2 = u2.f - b2; a3 = w.c.f - b3;
  endtask
  initial begin
    #1;
    step;
    `CHK("20.11.scope-all-on", a1 == 101 && a2 == 101 && a3 == 101)
    $assertoff(0, t.u1); step;
    `CHK("20.11.scope-instance-off", a1 == 0 && a2 == 101 && a3 == 101)
    $asserton; $assertoff(0, t.w); step;
    `CHK("20.11.scope-levels0-reaches-children", a1 == 101 && a2 == 101 && a3 == 0)
    $asserton; $assertoff(1, t.w); step;
    `CHK("20.11.scope-levels1-only-own-assertions", a1 == 101 && a2 == 101 && a3 == 101)
    $asserton; $assertoff(2, t.w); step;
    `CHK("20.11.scope-levels2-one-level-below", a3 == 0 && a1 == 101)
    $asserton; $assertoff(0, t.u1, t.u2); step;
    `CHK("20.11.scope-list-of-instances", a1 == 0 && a2 == 0 && a3 == 101)
    $asserton; $assertoff(0, t.u1.ai); step;
    `CHK("20.11.scope-one-assertion-by-label", a1 == 100 && a2 == 101)
    $asserton; $assertcontrol(4, 255, 7, 0, t.u2); step;
    `CHK("20.11.assertcontrol-scoped", a2 == 0 && a1 == 101 && a3 == 101)
    $assertoff(0, t.u1); $asserton; step;
    `CHK("20.11.global-control-after-scoped-reaches-all", a1 == 101 && a2 == 101 && a3 == 101)
    $assertoff; $asserton(0, t.u2); step;
    `CHK("20.11.scoped-on-after-global-off", a2 == 101 && a1 == 0 && a3 == 0)
    $asserton; $assertkill(0, t.u1); step;
    `CHK("20.11.assertkill-scoped", a1 == 0 && a2 == 101)
    $asserton; step;
    `CHK("20.11.on-after-kill", a1 == 101)
    $finish;
  end
endmodule
