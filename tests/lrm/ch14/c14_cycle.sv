// LRM 14.11/14.12/14.16: cycle delays and default clocking.  clk posedges at 5, 15, 25, ...
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE literal
module t;
  bit clk = 0; always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  initial begin
    ##1; chk("14.11.cycle-delay-1", $time == 5);
    ##3; chk("14.11.cycle-delay-3", $time == 35);
    $finish;
  end
endmodule
//// PROBE expr
module t;
  bit clk = 0; always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  int n = 2;
  initial begin
    ##(n + 1); chk("14.11.cycle-delay-expr", $time == 25);
    ##n;       chk("14.11.cycle-delay-ident", $time == 45);
    $finish;
  end
endmodule
//// PROBE fraction
module t;
  bit clk = 0; always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  initial begin
    #8 ##1; chk("14.11.fraction-of-cycle", $time == 15);
    $finish;
  end
endmodule
//// PROBE zero_after_event
module t;
  bit clk = 0; always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  initial begin
    ##1;
    ##0; chk("14.11.zero-after-event-no-suspend", $time == 5);
    $finish;
  end
endmodule
//// PROBE zero_before_event
module t;
  bit clk = 0; always #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  initial begin
    #1 ##0; chk("14.11.zero-before-event-suspends", $time == 5);
    $finish;
  end
endmodule
//// PROBE drive_zero
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] v = 0;
  default clocking cb @(posedge clk); output v; endclocking
  initial begin
    ##1;                                                         // t=5
    cb.v <= ##0 8'h7;                                            // no effect: as if absent
    #1 chk("14.16.drive-cycle-delay-0", v == 8'h7);
    $finish;
  end
endmodule
//// PROBE drive_cycle
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] w = 0;
  default clocking cb @(posedge clk); output w; endclocking
  initial begin
    logic [7:0] r;
    ##1;                                                         // t=5
    r = 8'h42;
    cb.w <= ##2 r;                                               // matures at the edge at 25
    r = 8'h99;
    #11 chk("14.16.cycle-delay-not-yet", w == 0);                // t=16
    #10 chk("14.16.cycle-delay-rhs-sampled-now", w == 8'h42);    // t=26
    $finish;
  end
endmodule
//// PROBE prefix_drive
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] v = 0;
  default clocking cb @(posedge clk); output v; endclocking
  initial begin
    ##1 cb.v <= 8'hA5;                                           // procedural ##1 then a drive at t=5
    #1 chk("14.16.cycle-prefix-then-drive", v == 8'hA5);
    ##2 cb.v <= 8'h5A;                                           // t=25
    #1 chk("14.16.cycle-prefix-then-drive-2", v == 8'h5A);
    $finish;
  end
endmodule
//// PROBE default_other_block
module t;
  bit clk = 0, clk2 = 0; always #5 clk = ~clk; always #7 clk2 = ~clk2;
  clocking busA @(posedge clk); endclocking
  clocking busB @(posedge clk2); endclocking
  default clocking busB;
  initial begin ##1; chk("14.12.default-clocking-by-name", $time == 7); $finish; end
endmodule
