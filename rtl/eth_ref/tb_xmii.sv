// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH xMII testbench: the SystemVerilog reference transmitter (eth_xmii_tx.sv: station A's frames) on the GMII (IFK = 0) or the MII (IFK = 1, RATE 100 or 10 Mb/s; SIDE 1:
// the pins are judged as the receive pins RX_DV / RX_ER / RXD) and the Carcilator foreign monitor (crates/eth-carc: eth_gmii_mon / eth_mii_mon): clock and setup / hold rules to
// the picosecond, frame assembly, MAC rules, bit-exact comparison with the schedule; it ends the run.
//
//   +FAULT=n  injected defect of the transmitter (eth_xmii_tx.sv): 26 ETH-M1   27 ETH-M9   28 ETH-G6 / ETH-I5   29 ETH-I4
//   +FAULT=n for the PTP run (PTP = 1): 60 ETH-T6 one-step origin +5 ns   61 ETH-T7 Follow_Up +5 ns   62 ETH-T7 no Follow_Up   65 ETH-T3   66 ETH-T2   67 ETH-T1   68 ETH-T4
//   +TX_DLY_PS=n   launch delay of the data pins after the rising clock edge (default 2000 ps GMII, 10000 ps MII)
//   +CLK_HI_PS=n +CLK_LO_PS=n   clock high and low time (defaults: GMII 4000 / 4000, MII 100 Mb/s 20000 / 20000, 10 Mb/s 200000 / 200000)
// Output: "ETH E2E PASS [...]" / "ETH E2E FAIL [...]" and "ETH RULES [...] ids" (printed by the monitor, which ends the run), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int IFK = 0;                 // 0 GMII, 1 MII
  parameter int RATE = 100;              // MII: 100 or 10 Mb/s
  parameter int SIDE = 0;                // MII: 1 = receive pins
  parameter int PTP = 0;                 // 1: the PTP run: Sync (one-step and two-step) and Follow_Up with timestamps (section [PM] of the schedule)
  parameter int FRAMES = PTP ? 6 : 16;
  parameter int MAXSZ = 2;
  parameter longint WATCH_US = 60000;

  integer hi, lo, fv;
  logic [7:0] fault;
  logic clk = 1'b0;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    hi = (IFK == 0) ? 4000 : (RATE == 100 ? 20000 : 200000);
    lo = hi;
    if ($value$plusargs("CLK_HI_PS=%d", fv)) hi = fv;
    if ($value$plusargs("CLK_LO_PS=%d", fv)) lo = fv;
    forever begin
      #lo clk = 1'b1;
      #hi clk = 1'b0;
    end
  end
  logic rst_n = 1'b0;
  initial #50000 rst_n = 1'b1;

  wire en, er, tx_done;
  wire [7:0] d;
  wire [31:0] viol;
  wire done;
  eth_xmii_tx #(.IFK(IFK), .PTPK(PTP), .RXS(IFK == 1 && SIDE == 1), .PERIOD_PS((IFK == 0) ? 8000 : (RATE == 100 ? 40000 : 400000))) tx (.clk(clk), .rst_n(rst_n), .fault(fault), .en(en), .er(er), .d(d), .done(tx_done));

  generate
    if (IFK == 0) begin : g_gmii
      eth_gmii_mon #(.FRAMES(FRAMES), .MAXSZ(MAXSZ), .COOL(PTP ? 100 : 40), .PTP(PTP)) mon (.clk(clk), .en(en), .er(er), .d(d), .viol(viol), .done(done));
    end else begin : g_mii
      eth_mii_mon #(.FRAMES(FRAMES), .MAXSZ(MAXSZ), .RATE(RATE), .SIDE(SIDE), .COOL(PTP ? 100 : 40), .PTP(PTP)) mon (.clk(clk), .en(en), .er(er), .d(d[3:0]), .viol(viol), .done(done));
    end
  endgenerate

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) tx_done=%b viol=%0d", WATCH_US, tx_done, viol);
    $finish;
  end
endmodule
