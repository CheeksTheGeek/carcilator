`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
// 31.9: negative setup/hold limits with the negative-limit option (--neg-tchk). Parameter NEG=1 runs
// with the option, NEG=0 without it (31.9.4: the delayed signals are then copies of the originals).
// 31.9.1: the delayed signals are really delayed, the check runs on them with adjusted limits.
module c1 (input CLK, input D, output reg Q, output reg n);   // negative setup
  wire dCLK, dD;
  initial n = 0;
  always @(posedge dCLK) Q <= dD;
  specify $setuphold(posedge CLK, D, -10, 20, n, , , dCLK, dD); endspecify
endmodule
module c2 (input CLK, input D, output reg Q, output reg n);   // negative hold
  wire dCLK, dD;
  initial n = 0;
  always @(posedge dCLK) Q <= dD;
  specify $setuphold(posedge CLK, D, 20, -10, n, , , dCLK, dD); endspecify
endmodule
module c3 (input CLK, input D, output reg Q);                  // 31.9.1: path shorter than the delay
  wire dCLK, dD;
  always @(posedge dCLK) Q <= dD;
  specify
    (CLK => Q) = 6;
    $setuphold(posedge CLK, posedge D, -3, 8, , , , dCLK, dD);
    $setuphold(posedge CLK, negedge D, -7, 13, , , , dCLK, dD);
  endspecify
endmodule
module c4 (input CLK, input D, output reg n);                  // implicit delayed signals
  initial n = 0;
  specify $setuphold(posedge CLK, D, -10, 20, n); endspecify
endmodule
module c5 (input CLK, input D, output reg n);                  // mutually inconsistent limits
  initial n = 0;
  specify $setuphold(posedge CLK, D, -10, -5, n); endspecify
endmodule
module t;
  parameter NEG = 1;
  reg clk = 0, d1 = 0, d2 = 0, d3 = 1, d4 = 0, d5 = 0;
  wire q1, q2, q3, n1, n2, n4, n5;
  c1 u1 (clk, d1, q1, n1);
  c2 u2 (clk, d2, q2, n2);
  c3 u3 (clk, d3, q3);
  c4 u4 (clk, d4, n4);
  c5 u5 (clk, d5, n5);
  // clock edges at 100, 200, 300, 400, 500
  initial begin
    #100 clk = 1; #10 clk = 0;
    #90 clk = 1; #10 clk = 0;
    #90 clk = 1; #10 clk = 0;
    #90 clk = 1; #10 clk = 0;
    #90 clk = 1; #10 clk = 0;
  end
  task at(input real tm); #(tm - $realtime); endtask
  // negative setup, window (10,20) after the edge
  initial begin
    at(105); d1 = 1;
    at(109.5); `CHK("31.9.1.setup-dclk-delayed-by-10", u1.dCLK === (NEG ? 1'b0 : 1'b1))
    at(110.5); `CHK("31.9.1.setup-dd-not-delayed", u1.dD === 1'b1)
    at(112); `CHK("31.9.1.setup-latches-value-stable-in-window", q1 === (NEG ? 1'b1 : 1'b0))
    `CHK("31.9.1.setup-no-violation-before-window", n1 === 1'b0)
    at(215); d1 = 0;                                // in the window of the edge at 200
    at(216); `CHK("31.9.3.setup-violation-toggles-notifier", n1 === 1'b1)
    at(310); d1 = 1;                                // lower end excluded
    at(311); `CHK("31.9.1a.setup-lower-end-excluded", n1 === 1'b1)
    at(420); d1 = 0;                                // upper end excluded
    at(421); `CHK("31.9.1a.setup-upper-end-excluded", n1 === 1'b1)
    at(515); d1 = 1;                                // violation again
    at(516); `CHK("31.9.3.setup-second-violation", n1 === 1'b0)
  end
  // negative hold, window (-20,-10) before the edge
  initial begin
    at(95); d2 = 1;                                 // before the window
    at(101); `CHK("31.9.1.hold-latches-old-value", q2 === (NEG ? 1'b0 : 1'b1))
    at(185); d2 = 0;                                // in the window of the edge at 200
    at(199.5); `CHK("31.9.3.hold-no-early-toggle", n2 === 1'b0)
    at(200.5); `CHK("31.9.3.hold-violation-at-edge", n2 === 1'b1)
    at(280); d2 = 1;                                // lower end excluded
    at(301); `CHK("31.9.1a.hold-lower-end-excluded", n2 === 1'b1)
    at(390); d2 = 0;                                // upper end excluded
    at(401); `CHK("31.9.1a.hold-upper-end-excluded", n2 === 1'b1)
    at(482); d2 = 1;                                // violation for the edge at 500
    at(491); `CHK("31.9.1.hold-dD-delayed-by-10", u2.dD === (NEG ? 1'b0 : 1'b1))
    at(493); `CHK("31.9.1.hold-dD-arrives", u2.dD === 1'b1)
    at(499.5); `CHK("31.9.3.hold-second-violation-at-edge", n2 === 1'b1)
    at(500.5); `CHK("31.9.3.hold-violation-toggles", n2 === 1'b0)
  end
  // 31.9.1: the delay of dCLK is 7, so Q does not change before 7 after the edge
  initial begin
    at(106.5); `CHK("31.9.1.path-6-stretched-to-7", q3 === (NEG ? 1'bx : 1'b1))
    at(107.5); `CHK("31.9.1.q-after-7", q3 === 1'b1)
  end
  // implicit delayed signals: the check works, the model cannot see them
  initial begin
    at(315); d4 = 1;                                // in the window of the edge at 300
    at(316); `CHK("31.9.1.implicit-violation", n4 === 1'b1)
  end
  // 31.9.1: inconsistent limits warn and become 0: no window, no violation
  initial begin
    at(205); d5 = 1; at(305); d5 = 0; at(405); d5 = 1;
    at(406); `CHK("31.9.1.inconsistent-limits-no-violation", n5 === 1'b0)
  end
  initial #700 $finish;
endmodule
