// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH PCS transmit testbench: the SystemVerilog reference MAC + RS (eth_mac.sv: station A's frames at the XGMII) -> the reference transmit PCS (eth_pcs_tx.sv: 64B/66B encoder
// and scrambler) -> the block interface -> the Carcilator foreign monitor eth_pcs_mon (crates/eth-carc: descrambles, judges the blocks with rules ETH-P1..P7, decodes them back
// to XGMII, assembles the frames and compares them bit for bit with the schedule; it ends the run). FRAMES = 0: the line stays idle (the scrambler check of ETH-P7).
//
//   +FAULT=n  injected defect of the transmit PCS (eth_pcs_tx.sv): 40 ETH-P1   41 ETH-P2   42 ETH-P3   43 ETH-P4   44 ETH-P5   45 ETH-P6   46 ETH-P7
// Output: "ETH E2E PASS [...]" / "ETH E2E FAIL [...]" and "ETH RULES [...] ids" (printed by the monitor), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int FRAMES = 16;
  parameter int DIC = 1;
  parameter longint WATCH_US = 400;

  logic clk = 1'b0;
  always #3200 clk = ~clk;               // 156.25 MHz: one block per clock
  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [63:0] a_d;
  wire [7:0] a_c;
  wire a_done;
  wire [31:0] a_sent, a_rcvd, a_bad, a_held;
  // station A transmits; B is silent (its receive input idles)
  eth_mac #(.STA(0), .DIC(DIC), .START_DELAY(FRAMES == 0 ? 100000000 : 40)) sta_a (.clk(clk), .rst_n(rst_n), .fault(8'd0), .tx_d(a_d), .tx_c(a_c), .rx_d(64'h0707070707070707), .rx_c(8'hFF),
                                                                                   .done(a_done), .sent(a_sent), .rcvd(a_rcvd), .rx_bad(a_bad), .held(a_held));

  wire [1:0] hdr;
  wire [63:0] data;
  eth_pcs_tx tx (.clk(clk), .rst_n(rst_n), .fault(fault), .xd(a_d), .xc(a_c), .hdr(hdr), .data(data));

  wire [31:0] viol;
  wire done;
  eth_pcs_mon #(.FRAMES(FRAMES)) mon (.clk(clk), .hdr(hdr), .data(data), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) a_sent=%0d viol=%0d", WATCH_US, a_sent, viol);
    $finish;
  end
endmodule
