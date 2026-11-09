// LRM 14.16: synchronous drives.  clk posedges at 5, 15, 25, 35; negedges at 10, 20, 30.
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE skew0
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] a0 = 0; int ev0 = -1;
  clocking co @(posedge clk); output a0; endclocking           // default output skew 0
  always @(a0) ev0 = int'($time);
  initial begin
    @(posedge clk);                                              // t=5
    co.a0 <= 8'h11;
    #0 chk("14.16.not-immediate", a0 == 0);
    #1 chk("14.16.skew0-same-step", a0 == 8'h11 && ev0 == 5);
    $finish;
  end
endmodule
//// PROBE skew_n
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] a2 = 0; int ev2 = -1;
  clocking co @(posedge clk); output #2 a2; endclocking
  always @(a2) ev2 = int'($time);
  initial begin
    @(posedge clk); co.a2 <= 8'h22;                              // t=5, drives at 7
    #1 chk("14.16.skew2-not-before", a2 == 0);
    #2 chk("14.16.skew2", a2 == 8'h22 && ev2 == 7);
    $finish;
  end
endmodule
//// PROBE skew_edge
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] an = 0; int evn = -1;
  clocking co @(posedge clk); output negedge an; endclocking
  always @(an) evn = int'($time);
  initial begin
    @(posedge clk); co.an <= 8'h33;                              // t=5, driven on the negedge at 10
    #3 chk("14.16.negedge-not-yet", an == 0);
    #3 chk("14.16.output-negedge-skew", an == 8'h33 && evn == 10);
    $finish;
  end
endmodule
//// PROBE inout
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] io = 0;
  clocking co @(posedge clk); inout io; endclocking
  initial begin
    @(posedge clk); co.io <= 8'hAA;                              // t=5
    #1 chk("14.16.1.inout-drive-changes-signal", io == 8'hAA);
    chk("14.16.1.inout-drive-not-in-sampled-input", co.io == 0);
    @(posedge clk); #1;                                          // t=15: sampled again (preponed value AA)
    chk("14.16.1.inout-resample-sees-driven-value", co.io == 8'hAA);
    $finish;
  end
endmodule
//// PROBE bit_slice
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] bits = 8'h00;
  clocking co @(posedge clk); output bits; endclocking
  initial begin
    @(posedge clk);
    co.bits[3:0] <= 4'h5;
    co.bits[7] <= 1'b1;
    #1 chk("14.16.bit-slice-drive", bits == 8'h85);
    $finish;
  end
endmodule
//// PROBE last_wins
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] a0 = 0;
  clocking co @(posedge clk); output a0; endclocking
  initial begin
    @(posedge clk);
    co.a0 <= 8'h0F; co.a0 <= 8'hF0;
    #1 chk("14.16.2.last-drive-wins", a0 == 8'hF0);
    $finish;
  end
endmodule
//// PROBE net_driver
module t;
  bit clk = 0; always #5 clk = ~clk;
  wire [3:0] w;
  clocking co @(posedge clk); output w; endclocking
  initial begin
    #1 chk("14.16.net-driver-initial-z", w === 4'bzzzz);
    @(posedge clk); co.w <= 4'h6;
    #1 chk("14.16.net-driven", w === 4'h6);
    $finish;
  end
endmodule
//// PROBE net_resolution
module t;
  bit clk = 0; always #5 clk = ~clk;
  wire [3:0] w;
  assign w = 4'hz;
  assign (weak1, weak0) w = 4'b1111;
  clocking co @(posedge clk); output w; endclocking
  initial begin
    #1 chk("14.16.net-weak-vs-z", w === 4'b1111);
    @(posedge clk); co.w <= 4'h6;
    #1 chk("14.16.net-clocking-driver-strong", w === 4'h6);
    $finish;
  end
endmodule
//// PROBE off_edge
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] v = 0;
  default clocking cb @(posedge clk); output v; endclocking
  initial begin
    #3 cb.v <= 8'h55;                                           // issued off-edge, acts as ##1
    chk("14.16.off-edge-not-immediate", v != 8'h55);
    #1 chk("14.16.off-edge-not-before-edge", v != 8'h55);       // t=4
    #2 chk("14.16.off-edge-next-event", v == 8'h55);            // t=6: matured at the edge at 5
    $finish;
  end
endmodule
//// PROBE blocking_proc_assign_ok
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [7:0] j = 0;
  clocking pe @(posedge clk); output j; endclocking
  initial begin
    j = 8'h12;                                                   // procedural assignment to the signal is legal
    chk("14.16.2.proc-assign-to-output-signal", j == 8'h12);
    $finish;
  end
endmodule
