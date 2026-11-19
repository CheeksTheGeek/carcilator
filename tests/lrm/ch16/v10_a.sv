// LRM 16.14.6 procedural concurrent assertions (lane v10-sva): const/automatic capture, activation, flush points, disable.
// clk posedges at 5, 15, 25, ...; expected values derived by hand from the LRM text.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE const_cap
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit [9:0] foo = '1, bar = 10'b1101010111;   // bar[3], bar[5], bar[7] = 0
  int i;                                      // static, declared outside the procedure: sampled in the Preponed region
  int f2 = 0, f3 = 0, f4 = 0;
  always @(posedge clk) begin
    for (i = 0; i < 10; i++) begin
      a2: assert property (foo[const'(i)] && bar[i]) else f2++;
      a3: assert property (foo[const'(i)] && bar[const'(i)]) else f3++;
    end
  end
  always @(posedge clk) begin
    for (int j = 0; j < 10; j++) begin
      a4: assert property (foo[j] && bar[j]) else f4++;
    end
  end
  initial begin #20;   // ticks 5 and 15
    chk("16.14.6.1.const-cast-both-uses", f3 == 6);          // three failing indices per cycle
    chk("16.14.6.1.automatic-saved-value", f4 == 6);
    chk("16.14.6.1.static-sampled-in-preponed", f2 == 10);    // 1st cycle i samples 0 (bar[0]=1: no failure); 2nd cycle i samples 10: bar[10] reads 0, 10 failures
    $finish; end
endmodule
//// PROBE static_local
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit [9:0] foo = '1, bar = 10'b1101010111;
  int f2 = 0;
  always @(posedge clk) begin
    int i;     // declared in the procedure: still a static variable, sampled
    for (i = 0; i < 10; i++) begin
      a2: assert property (foo[const'(i)] && bar[i]) else f2++;
    end
  end
  initial begin #20;
    chk("16.14.6.1.static-local-sampled-in-preponed", f2 == 10);
    $finish; end
endmodule
//// PROBE a7_persist
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit [1:0] foo = 2'b01, bar = 2'b01; bit w = 1, act = 1;
  int f7 = 0, p7 = 0;
  initial begin #7 act = 0; #13 w = 0; end   // w low from 20: sampled 0 at the tick 25
  always @(posedge clk) begin : procedural_block_1
    if (act == 1) begin
      for (int i = 0; i < 2; i++) begin
        a7: assert property (foo[i] |=> bar[i] ##1 (w == 1'b1)) p7++; else f7++;
      end
    end
  end
  initial begin #30;
    chk("16.14.6.1.matured-instance-survives-activation-condition", f7 == 1 && p7 == 0);  // the instance queued at 5 (i=0) fails at 25 on w; i=1 is vacuous
    $finish; end
endmodule
//// PROBE a9_a10
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit en = 0; int n9 = 0, n10 = 0, tick = 0;
  always @(posedge clk) begin
    tick++;
    en = (tick == 2);       // 1 from the tick 15 until the tick 25
    if (en) begin a9: assert property (@(posedge clk) 1) n9++; end
    if ($sampled(en)) begin a10: assert property (@(posedge clk) 1) n10++; end
  end
  initial begin
    #20; chk("16.14.6.1.if-en-current-value", n9 == 1 && n10 == 0);
    #10; chk("16.14.6.1.if-sampled-en-one-step-later", n9 == 1 && n10 == 1);
    $finish; end
endmodule
//// PROBE flush_comb
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0; wire not_a; assign not_a = !a;
  int f1 = 0, p1 = 0;
  default clocking @(posedge clk); endclocking
  always @(posedge clk) a <= 1;     // a (and then not_a) change in the clock's time step before the Observed region
  always_comb begin : b1
    a1: assert property (const'(not_a) != const'(a)) p1++; else f1++;
  end
  initial begin #20;
    chk("16.14.6.2.always_comb-flush-no-glitch-failure", f1 == 0);
    chk("16.14.6.2.always_comb-final-instance-passes", p1 >= 1);
    $finish; end
endmodule
//// PROBE disable_one
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit bad_val = 1, bad_val_ok = 0; int fl = 0;
  default clocking @(posedge clk); endclocking
  initial begin #12 bad_val = 0; bad_val_ok = 1; #10 bad_val_ok = 0; end
  always @(bad_val or bad_val_ok) begin : b1
    a1: assert property (bad_val) else fl++;
    if (bad_val_ok) begin disable a1; end
  end
  initial begin #20;
    chk("16.14.6.4.disable-assertion-clears-pending", fl == 0);   // queued and disabled at 12: never matures
    #10;
    chk("16.14.6.4.undisabled-instance-matures", fl == 1);        // queued at 22 with bad_val_ok 0: fails at 25
    $finish; end
endmodule
//// PROBE disable_block
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, c = 1, clear = 0; int fl = 0;
  default clocking @(posedge clk); endclocking
  initial begin #12 a = 1; #0 clear = 1; #10 a = 0; end
  always @(a) begin : b2
    if (c) begin a2: assert property (!a) else fl++; end
  end
  always @(clear) begin : b3 disable b2; end
  initial begin #20;
    chk("16.14.6.4.disable-outermost-flushes-queue", fl == 0);
    #10;
    chk("16.14.6.4.later-instance-unaffected", fl == 0);          // a = 0 at 22 queues a passing instance
    $finish; end
endmodule
