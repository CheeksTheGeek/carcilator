// LRM 14.3, 14.5, 14.10, 14.14, 14.15: hierarchical expressions, clocking events, global clocking, sync events
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE hier_expr
module sub; logic [3:0] state = 4'h9; endmodule
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [3:0] a = 4'h1, b = 4'h2; logic [7:0] sig = 8'b0010_1100;
  sub s();
  clocking hx @(posedge clk);
    input st = s.state;
    input cat = {a, b};
    input sl = sig[5:2];
  endclocking
  initial begin
    #6;
    chk("14.5.hier-expr", hx.st == 4'h9);
    chk("14.5.concat-expr", hx.cat == 8'h12);
    chk("14.5.slice-expr", hx.sl == 4'b1011);
    $finish;
  end
endmodule
//// PROBE events
module t;
  bit clk = 0, clk2 = 0; always #5 clk = ~clk;
  logic [7:0] sig = 0;
  clocking ed @(edge clk); input sig; endclocking
  clocking nn @(clk); input sig; endclocking
  clocking ev @(posedge clk or negedge clk2); input sig; endclocking
  int ne = 0, nn_ = 0, nev = 0;
  always @(ed) ne++;
  always @(nn) nn_++;
  always @(ev) nev++;
  initial begin
    #16;                                                         // edges at 5, 10, 15
    chk("14.3.edge-clocking-event", ne == 3);
    chk("14.3.no-edge-clocking-event", nn_ == 3);
    chk("14.3.event-expr-or", nev == 2);
    $finish;
  end
endmodule
//// PROBE global
module t;
  bit clk = 0, clk2 = 0; always #5 clk = ~clk;
  global clocking gc @(clk or clk2); endclocking
  int ng = 0, ng2 = 0;
  always @($global_clock) ng++;
  always @(gc) ng2++;
  initial begin
    #16;
    chk("14.14.global-clock-event", ng == 3);
    chk("14.14.global-clocking-block-event", ng2 == 3);
    $finish;
  end
endmodule
//// PROBE global_hier
module subsystem1; logic subclk1 = 0; global clocking g1 @(subclk1); endclocking common_sub c(); initial forever #3 subclk1 = ~subclk1; endmodule
module subsystem2; logic subclk2 = 0; global clocking g2 @(subclk2); endclocking common_sub c(); initial forever #5 subclk2 = ~subclk2; endmodule
module common_sub; int n = 0; always @($global_clock) n++; endmodule
module t;
  subsystem1 s1(); subsystem2 s2();
  initial begin
    #31;
    chk("14.14.global-clock-nearest-enclosing", s1.c.n == 10 && s2.c.n == 6);
    $finish;
  end
endmodule
//// PROBE sync_event
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] s2 = 0;
  clocking sc @(posedge clk); input s2; endclocking
  int pe_cnt = 0, chg = 0, ne_cnt = 0;
  initial begin #4 s2 = 1; #10 s2 = 0; #10 s2 = 1; end            // 4: 1, 14: 0, 24: 1
  always @(posedge sc.s2) pe_cnt++;                              // sampled: edge5->1(posedge), 15->0, 25->0(1 at 24? sampled at 25 = 1)
  always @(negedge sc.s2) ne_cnt++;
  always @(sc.s2) chg++;
  initial begin
    #30;
    chk("14.15.posedge-on-sampled", pe_cnt == 2 && ne_cnt == 1);     // sampled values 1 (5), 0 (15), 1 (25)
    chk("14.15.change-on-sampled", chg == 3);
    $finish;
  end
endmodule
//// PROBE sync_event_slice
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [3:0] sig = 0; int a = 2;
  clocking dom @(posedge clk); input sig; endclocking
  int n = 0;
  initial begin
    #1 fork begin @(negedge dom.sig[a]); n++; end join_none
    #2 sig = 4'b0100;                                            // t=3: sampled 1 at 5
    #10 sig = 4'b0000;                                           // t=13: sampled 0 at 15 -> negedge of bit 2
    #6 chk("14.15.event-bit-select", n == 1);
    $finish;
  end
endmodule
//// PROBE block_event_order
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [3:0] v = 0;
  clocking cv @(negedge clk); input v; endclocking
  always @(negedge clk) v = v + 1;
  int ok_new = 0, bad = 0;
  always @(cv) if (cv.v == v - 1) ok_new++; else bad++;          // 1step sample taken before the Active-region increment
  initial begin
    #26;
    chk("14.10.block-event-after-sample", ok_new == 2 && bad == 0);
    $finish;
  end
endmodule
//// PROBE trigger_region
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [3:0] q = 0;
  clocking cb @(posedge clk); input #0 q; endclocking
  always @(posedge clk) q <= q + 1;
  int saw = -1;
  always @(cb) saw = cb.q;                                       // Observed-region event: sees NBA result
  initial begin #6 chk("14.10.block-event-observed", saw == 1); $finish; end
endmodule
//// PROBE program_clocking
program p(input logic clk, input logic [7:0] d, output logic [7:0] w);
  clocking cd @(posedge clk); input d; output w; endclocking
  initial begin
    @(cd); cd.w <= cd.d + 1;
    @(cd); chk("14.8.program-clocking-drive", w == 8'd6);
    $finish;
  end
endprogram
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] d = 5, w;
  p u(clk, d, w);
endmodule
