`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`timescale 1ns/1ps
`define TCMOD(name, chk) module name(input clk, input d, output reg n); initial n = 0; specify chk endspecify endmodule
`TCMOD(m_setup,   $setup(d, posedge clk, 3, n);)
`TCMOD(m_hold,    $hold(posedge clk, d, 2, n);)
`TCMOD(m_suhold,  $setuphold(posedge clk, d, 3, 2, n);)
`TCMOD(m_removal, $removal(posedge d, posedge clk, 2, n);)
`TCMOD(m_recov,   $recovery(posedge d, posedge clk, 4, n);)
`TCMOD(m_recrem,  $recrem(posedge d, posedge clk, 4, 2, n);)
`TCMOD(m_skew,    $skew(posedge clk, posedge d, 5, n);)
`TCMOD(m_width,   $width(posedge clk, 5, 0, n);)
`TCMOD(m_widthth, $width(posedge clk, 5, 2, n);)
`TCMOD(m_period,  $period(posedge clk, 10, n);)
`TCMOD(m_nochg,   $nochange(posedge clk, d, 0, 0, n);)
`TCMOD(m_nochgo,  $nochange(posedge clk, d, 2, 2, n);)
`TCMOD(m_negh,    $hold(negedge clk, d, 2, n);)
`TCMOD(m_edgelist, $setup(d, edge[10] clk, 3, n);)
module m_cond(input clk, input d, input en, output reg n, output reg n2, output reg n3);
  initial begin n = 0; n2 = 0; n3 = 0; end
  specify
    $setup(d, posedge clk &&& en, 3, n);
    $setup(d, posedge clk &&& (en == 1'b1), 3, n2);
    $setup(d, posedge clk &&& (en === 1'b1), 3, n3);
  endspecify
endmodule
module m_vec(input clk, input [7:0] d, output reg n, output reg nx, output reg nz);
  initial begin n = 0; nz = 1'bz; end
  specify $setup(d, posedge clk, 10, n); $hold(posedge clk, d, 10, nx); $hold(posedge clk, d, 10, nz); endspecify
endmodule
module t;
  // --- $setup (31.3.1): (ref - limit) < data < ref; end points are not violations
  reg c1 = 0, d1 = 0; wire n1; m_setup u1 (c1, d1, n1);
  initial begin
    #100 d1 = 1; #1 c1 = 1;           // data 1 before the edge: violation
    #0.001; `CHK("31.3.1.setup-inside", n1 === 1'b1)
    #20 c1 = 0; #10 d1 = 0; #3 c1 = 1; // exactly the limit: no violation
    #0.001; `CHK("31.3.1.setup-at-limit", n1 === 1'b1)
    #20 c1 = 0; #10 d1 = 1; #4 c1 = 1; // outside
    #0.001; `CHK("31.3.1.setup-outside", n1 === 1'b1)
    #20 c1 = 0; #10 d1 = 0; c1 = 1;    // simultaneous: not a violation of $setup
    #0.001; `CHK("31.3.1.setup-simultaneous", n1 === 1'b1)
    #20 c1 = 0; #10 d1 = 1; #2 c1 = 1; // again inside: toggles back
    #0.001; `CHK("31.3.1.setup-second", n1 === 1'b0)
  end
  // --- $hold (31.3.2): ref <= data < ref + limit
  reg c2 = 0, d2 = 0; wire n2; m_hold u2 (c2, d2, n2);
  initial begin
    #100 c2 = 1; #1 d2 = 1; #0.001; `CHK("31.3.2.hold-inside", n2 === 1'b1)
    #20 c2 = 0; #10 c2 = 1; #2 d2 = 0; #0.001; `CHK("31.3.2.hold-at-limit", n2 === 1'b1)
    #20 c2 = 0; #10 c2 = 1; d2 = 1; #0.001; `CHK("31.3.2.hold-simultaneous", n2 === 1'b0)
    #20 c2 = 0; #10 d2 = 0; c2 = 1; #0.001; `CHK("31.3.2.hold-simultaneous-data-first", n2 === 1'b1)
  end
  // --- $setuphold (31.3.3)
  reg c3 = 0, d3 = 0; wire n3; m_suhold u3 (c3, d3, n3);
  initial begin
    #100 d3 = 1; #2 c3 = 1; #0.001; `CHK("31.3.3.setup-inside", n3 === 1'b1)
    #20 c3 = 0; #10 d3 = 0; #3 c3 = 1; #0.001; `CHK("31.3.3.setup-at-limit", n3 === 1'b1)
    #20 c3 = 0; #10 d3 = 1; c3 = 1; #0.001; `CHK("31.3.3.simultaneous", n3 === 1'b0)
    #20 c3 = 0; #10 c3 = 1; #1 d3 = 0; #0.001; `CHK("31.3.3.hold-inside", n3 === 1'b1)
    #20 c3 = 0; #10 c3 = 1; #2 d3 = 1; #0.001; `CHK("31.3.3.hold-at-limit", n3 === 1'b1)
  end
  // --- $removal (31.3.4): the timecheck event is the reference (d here), data is clk
  reg c4 = 0, d4 = 0; wire n4; m_removal u4 (c4, d4, n4);
  initial begin
    #100 c4 = 1; #1 d4 = 1; #0.001; `CHK("31.3.4.removal-inside", n4 === 1'b1)
    #20 c4 = 0; d4 = 0; #10 c4 = 1; #2 d4 = 1; #0.001; `CHK("31.3.4.removal-at-limit", n4 === 1'b1)
    #20 c4 = 0; d4 = 0; #10 c4 = 1; d4 = 1; #0.001; `CHK("31.3.4.removal-simultaneous", n4 === 1'b1)
  end
  // --- $recovery (31.3.5): rst edge, then clk within [rst, rst + limit)
  reg c5 = 0, d5 = 0; wire n5; m_recov u5 (c5, d5, n5);
  initial begin
    #100 d5 = 1; #3 c5 = 1; #0.001; `CHK("31.3.5.recovery-inside", n5 === 1'b1)
    #20 c5 = 0; d5 = 0; #10 d5 = 1; #4 c5 = 1; #0.001; `CHK("31.3.5.recovery-at-limit", n5 === 1'b1)
    #20 c5 = 0; d5 = 0; #10 d5 = 1; c5 = 1; #0.001; `CHK("31.3.5.recovery-simultaneous", n5 === 1'b0)
  end
  // --- $recrem (31.3.6): $recrem(rst, clk, recovery 4, removal 2)
  reg c6 = 0, d6 = 0; wire n6; m_recrem u6 (c6, d6, n6);
  initial begin
    #100 c6 = 1; #1 d6 = 1; #0.001; `CHK("31.3.6.removal-inside", n6 === 1'b1)
    #20 c6 = 0; d6 = 0; #10 c6 = 1; #2 d6 = 1; #0.001; `CHK("31.3.6.removal-at-limit", n6 === 1'b1)
    #20 c6 = 0; d6 = 0; #10 d6 = 1; #3 c6 = 1; #0.001; `CHK("31.3.6.recovery-inside", n6 === 1'b0)
    #20 c6 = 0; d6 = 0; #10 d6 = 1; #4 c6 = 1; #0.001; `CHK("31.3.6.recovery-at-limit", n6 === 1'b0)
  end
  // --- $skew (31.4.1)
  reg c7 = 0, d7 = 0; wire n7; m_skew u7 (c7, d7, n7);
  initial begin
    #100 c7 = 1; #6 d7 = 1; #0.001; `CHK("31.4.1.skew-late", n7 === 1'b1)
    #20 c7 = 0; d7 = 0; #10 c7 = 1; #5 d7 = 1; #0.001; `CHK("31.4.1.skew-at-limit", n7 === 1'b1)
    #20 c7 = 0; d7 = 0; #10 c7 = 1; d7 = 1; #0.001; `CHK("31.4.1.skew-simultaneous", n7 === 1'b1)
  end
  // --- $width (31.4.4)
  reg c8 = 0, d8 = 0; wire n8; m_width u8 (c8, d8, n8);
  initial begin
    #100 c8 = 1; #3 c8 = 0; #0.001; `CHK("31.4.4.width-short", n8 === 1'b1)
    #20 c8 = 1; #5 c8 = 0; #0.001; `CHK("31.4.4.width-at-limit", n8 === 1'b1)
  end
  reg c9 = 0, d9 = 0; wire n9; m_widthth u9 (c9, d9, n9);
  initial begin
    #100 c9 = 1; #1 c9 = 0; #0.001; `CHK("31.4.4.width-glitch", n9 === 1'b0)
    #20 c9 = 1; #3 c9 = 0; #0.001; `CHK("31.4.4.width-above-threshold", n9 === 1'b1)
  end
  // --- $period (31.4.5)
  reg c10 = 0, d10 = 0; wire n10; m_period u10 (c10, d10, n10);
  initial begin
    #100 c10 = 1; #4 c10 = 0; #4 c10 = 1; #0.001; `CHK("31.4.5.period-short", n10 === 1'b1)
    #6 c10 = 0; #4 c10 = 1; #0.001; `CHK("31.4.5.period-at-limit", n10 === 1'b1)
  end
  // --- $nochange (31.4.6)
  reg c11 = 0, d11 = 0; wire n11; m_nochg u11 (c11, d11, n11);
  initial begin
    #100 c11 = 1; d11 = 1; #0.001; `CHK("31.4.6.nochange-simultaneous", n11 === 1'b0)
    #5 d11 = 0; #0.001; `CHK("31.4.6.nochange-while-high", n11 === 1'b1)
    #5 c11 = 0; #5 d11 = 1; #0.001; `CHK("31.4.6.nochange-while-low", n11 === 1'b1)
  end
  reg c12 = 0, d12 = 0; wire n12; m_nochgo u12 (c12, d12, n12);
  initial begin
    #100 d12 = 1; #1 c12 = 1; #0.001; `CHK("31.4.6.start-offset", n12 === 1'b1)
    #10 c12 = 0; #1 d12 = 0; #0.001; `CHK("31.4.6.end-offset-inside", n12 === 1'b0)
    #20 d12 = 1; #0.001; `CHK("31.4.6.outside", n12 === 1'b0)
  end
  // --- edge control (31.5)
  reg c13 = 0, d13 = 0; wire n13; m_negh u13 (c13, d13, n13);
  initial begin
    #100 c13 = 1; #1 d13 = 1; #0.001; `CHK("31.5.negedge-hold-ignores-posedge", n13 === 1'b0)
    #20 c13 = 0; #1 d13 = 0; #0.001; `CHK("31.5.negedge-hold-fires", n13 === 1'b1)
  end
  reg c14 = 0, d14 = 0; wire n14; m_edgelist u14 (c14, d14, n14);
  initial begin
    #100 c14 = 1; #5 d14 = 1; #5 c14 = 0; #0.001; `CHK("31.5.edge-list-10-fires", n14 === 1'b0)
    #20 d14 = 0; #2 c14 = 1; #0.001; `CHK("31.5.edge-list-01-does-not", n14 === 1'b0)
    #20 d14 = 1; #2 c14 = 0; #0.001; `CHK("31.5.edge-list-10", n14 === 1'b1)
  end
  // --- conditioned events (31.7)
  reg c15 = 0, d15 = 0, e15 = 0; wire n15a, n15b, n15c; m_cond u15 (c15, d15, e15, n15a, n15b, n15c);
  initial begin
    #100 e15 = 0; d15 = 1; #1 c15 = 1; #0.001;
    `CHK("31.7.cond-false-no-check", n15a === 1'b0 && n15b === 1'b0 && n15c === 1'b0)
    #20 c15 = 0; e15 = 1; #10 d15 = 0; #1 c15 = 1; #0.001;
    `CHK("31.7.cond-true-checks", n15a === 1'b1 && n15b === 1'b1 && n15c === 1'b1)
    #20 c15 = 0; e15 = 1'bx; #10 d15 = 1; #1 c15 = 1; #0.001;
    `CHK("31.7.cond-x-nondeterministic-enables", n15a === 1'b1 && n15b === 1'b0 && n15c === 1'b1)
  end
  // --- vectors (31.8), notifier values (31.6)
  reg c16 = 0; reg [7:0] d16 = 8'b00101110; wire n16, n16x, n16z; m_vec u16 (c16, d16, n16, n16x, n16z);
  initial begin
    #100 d16 = 8'b01010011; #5 c16 = 1; #0.001;
    `CHK("31.8.vector-one-violation", n16 === 1'b1)
    #0 d16 = 8'b11111111; #0.001;   // data again within the hold window of the same edge: hold violation toggles
    `CHK("31.6.notifier-x-becomes-known", n16x !== 1'bx)
    `CHK("31.6.notifier-z-stays-z", n16z === 1'bz)
  end
  initial begin #1000 $finish; end
endmodule
