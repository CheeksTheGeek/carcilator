// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH link testbench: two SystemVerilog reference stations (eth_mac.sv: MAC + XGMII reconciliation sublayer) wired to each other at the 64-bit XGMII, and the Carcilator
// foreign module eth_xgmii_link (crates/eth-carc) tapping both directions: frame assembly, MAC rules, bit-exact comparison with the schedule (tools/eth/sched.txt); it ends the run.
//
//   +FAULT=n  injected defect (eth_frame.svh / eth_mac.sv), the rule it breaks (ids of docs/ref/eth/rules.md):
//        1 ETH-M5   bad FCS                       2 ETH-M1   preamble octet 0x54               3 ETH-M2   SFD 0xD4                 4 ETH-M3   runt frame (no pad)
//        5 ETH-M4   frame one octet over 2000     6 ETH-X7   interpacket gap of 8..15 octets (DIC)    7 ETH-M6   Length/Type 1501         8 ETH-M7   Length 150, 100 octets of data
//        9 ETH-M8   over-padded Length frame     10 ETH-M10  PAUSE of 70 octets             11 ETH-M11  PAUSE reserved field != 0 12 ETH-M12  PAUSE opcode 0x0007
//       13 ETH-M13  PAUSE to a unicast address   14 ETH-M14  PFC priority_enable_vector msb 1  15 ETH-M15  PAUSE ignored by station A   16 ETH-M16  PFC ignored by station A
//       17 ETH-M17  VLAN VID 0xFFF               18 ETH-M18  C-tag outside an S-tag
//       19 ETH-X1   reserved control character   20 ETH-X2   Start on lane 2                    21 ETH-X3   Sequence on lane 2        22 ETH-X4   Idle inside a frame
//       23 ETH-X5   data octet after Terminate   24 ETH-X6   ordered set of type 4              25 ETH-X8   B sends with a gap of 4 octets (RXB = 1)
//       30 ETH-U1   X on the pins of A (idle column)
// Output: "ETH E2E PASS [...]" / "ETH E2E FAIL [...]" and "ETH RULES [...] ids" (printed by the link monitor, which ends the run), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int DIC = 0;                 // 1: the reconciliation sublayers use the Deficit Idle Count
  parameter int MAXSZ = 2;               // 0 basic, 1 Q-tagged, 2 envelope frames
  parameter int FRAMES_A = 16;
  parameter int FRAMES_B = 5;
  parameter int RXB = 0;                 // 1: the B to A direction is judged as a receiving RS (ETH-X8, five octets)
  parameter longint WATCH_US = 400;

  logic clk = 1'b0;
  always #3200 clk = ~clk;               // 156.25 MHz
  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [63:0] a_d, b_d;
  wire [7:0] a_c, b_c;
  wire a_done, b_done;
  wire [31:0] a_sent, a_rcvd, a_bad, a_held, b_sent, b_rcvd, b_bad, b_held;

  eth_mac #(.STA(0), .DIC(DIC)) sta_a (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(a_d), .tx_c(a_c), .rx_d(b_d), .rx_c(b_c), .done(a_done), .sent(a_sent), .rcvd(a_rcvd),
                                      .rx_bad(a_bad), .held(a_held));
  eth_mac #(.STA(1), .DIC(DIC)) sta_b (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(b_d), .tx_c(b_c), .rx_d(a_d), .rx_c(a_c), .done(b_done), .sent(b_sent), .rcvd(b_rcvd),
                                      .rx_bad(b_bad), .held(b_held));

  wire [31:0] viol;
  wire done;
  eth_xgmii_link #(.FRAMES_A(FRAMES_A), .FRAMES_B(FRAMES_B), .MAXSZ(MAXSZ), .RXB(RXB)) lnk (.clk(clk), .a_d(a_d), .a_c(a_c), .b_d(b_d), .b_c(b_c), .ext_done(1'b0), .viol(viol), .done(done));

  // what the stations saw (the monitor's PASS line is the verdict; these lines show that the PAUSE / PFC paths were exercised)
  always @(posedge a_done) $display("ETH TB: A sent=%0d rcvd=%0d bad=%0d held=%0d  B sent=%0d rcvd=%0d bad=%0d held=%0d", a_sent, a_rcvd, a_bad, a_held, b_sent, b_rcvd, b_bad, b_held);

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) a_sent=%0d b_sent=%0d viol=%0d", WATCH_US, a_sent, b_sent, viol);
    $finish;
  end
endmodule
