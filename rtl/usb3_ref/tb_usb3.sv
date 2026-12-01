// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USB3 testbench: the PIPE PHY + USB 3 host (usb3_pipe_host, a Carcilator foreign module of crates/usb3-pipe-carc) <-> the RTL device controller behind PIPE
// (usb3_dev_pipe.sv). The host enumerates the device and runs bulk loopback traffic and U1 / U2 entry and exit; the USB 3 link / protocol checker watches the line, the
// PIPE checker the PIPE pins.
//   +FAULT=n         RTL fault (see usb3_dev_pipe.sv): 1 bad CRC-16 header, 2 extra LCRD, 3 skipped header sequence number, 4 short U1 exit LFPS answer, 5 wrong TS2,
//                    6..10 device-initiated power management faults (LGO_U3, no U1 residency, short U3 wakeup, FUNCTION_WAKE not enabled, LGO with unacknowledged packet),
//                    11..13 inband reset faults (device keeps its address after a Hot Reset, Hot Reset with only four Reset TS2, Warm Reset detected too late),
//                    14 LGO_U2 although only U1_ENABLE was set, 15..19 isochronous / stream faults (wrong PING_RESPONSE endpoint, iso seq, iso LPF, stream ID 0, data in Idle),
//                    20..77 the later faults of the Gen 2, dual-lane, loopback, compliance, polarity, block header and power management timer runs: see the header of usb3_dev_pipe.sv
//   +USB3_SIZES=a,b  bulk loopback sizes   +USB3_SEED=n   +USB3_QUIET   +USB3_NOUX   +USB3_SETTLE=n
// Output: "USB3 E2E PASS" or "USB3 E2E FAIL ..." (printed by the foreign module, which then calls $finish), "USB3 RULES" (the set of violated rule IDs), and a watchdog
// failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer TSEQ_SETS = 65536;     // TSEQ ordered sets in Polling.RxEQ (specification: 65536)
  parameter integer QUIET     = 6000000;   // Rx.Detect.Quiet in PCLK cycles (specification: 12 ms)
  parameter integer UX        = 1;         // run the U1 / U2 phase
  parameter integer PM        = 0;         // host program of the device-initiated power management scenario (1), without enabling remote wake (2)
  parameter integer DEV_PM_IDLE = 0;       // RTL: device-initiated U1 / U2 entry after this many idle cycles
  parameter integer DEV_PM_UX = 1;
  parameter integer ECHO_DELAY = 0;
  parameter integer DEV_WAKE  = 0;
  parameter integer U3_WAKE   = 0;
  parameter integer WARM      = 0;         // host: Warm Reset LFPS length in cycles (0: not used; specification 100 ms = 50,000,000)
  parameter integer ISO       = 0;         // host program: bulk IN streams and isochronous IN service intervals
  parameter integer WARM_DET  = 0;         // RTL: Warm Reset detection time in cycles
  parameter integer NEG       = 0;         // SuperSpeedPlus negotiation: host (HCAP2) and RTL (CAP2) run SCD1 / SCD2 / LBPM in Polling and train at the matched rate
  parameter integer HCAP2     = 1;         // host: Gen 2x1 capable
  parameter integer CAP2      = 1;         // RTL: Gen 2x1 capable
  parameter integer HX2       = 0;         // host: dual-lane capable (with HCAP2 0 Gen 1x2)
  parameter integer X2        = 0;         // RTL: dual-lane capable (with CAP2 0 Gen 1x2)
  parameter integer FB        = 0;         // PHY capability fallback after a failed training (Table 7-15): host model and RTL
  parameter integer LANES     = 1;         // 2: the PHY model has two lanes (PIPE Table 10-1 per-lane pins); the lane 1 pins are tied off in the RTL unless X2 is set
  parameter integer POLL_TO   = 180000000; // tPollingLFPSTimeout in PCLK cycles (360 ms; scaled in the compliance / timeout runs): host model, checker and RTL
  parameter integer ACT_TO    = 6000000;   // RTL: tPollingActiveTimeout / tPollingConfigurationTimeout in PCLK cycles (12 ms)
  parameter integer NOTIFY_BURST = 0;      // RTL: Device Notification header packets sent back to back after SET_CONFIGURATION (the host holds its Rx buffers with +USB3_DNHOLD)
  parameter integer HUB       = 0;         // host: a hub between the host model and the PHY, the device behind its port 1 (Gen 1 only)
  parameter integer ISO_PKTS  = 2;         // RTL: data packets per isochronous IN service interval (the host reads the same number: +USB3_ISOPKTS=n +USB3_ISOBURST=b)
  parameter integer LOOP      = 0;         // host: loopback master (Loopback bit in the Polling.Configuration TS2, BERT program); the RTL is the slave whenever it sees that bit
  parameter integer SINB      = 0;        // host program: multi-packet bulk IN streams (bursts, Burst End, retry, ACK(Deferred)); the RTL needs no parameter (vendor request 55h)
  parameter integer LOOPM     = 0;        // RTL: loopback master (the Loopback bit in its Polling.Configuration TS2, BERT program at Gen 1x1); the host is the slave
  parameter integer LOOP_SKP  = 0;         // RTL: Gen 1x1 loopback slave adds / removes SKP ordered sets (1 add, 2 remove, 3 alternate)
  parameter integer LDM       = 0;         // RTL: PTM, the device is the LDM Requester (LDM_MAX TS Requests LDM_GAP cycles apart)
  parameter integer LDM_GAP   = 3000;
  parameter integer LDM_MAX   = 3;
  parameter integer LOOP_LATE = 0;         // RTL: a loopback slave that stays in Polling.Idle this many cycles longer (the race the master's entry handshake covers)
  parameter integer HNEG      = -1;        // host: SuperSpeedPlus negotiation (-1: as NEG; 0 with NEG = 1: a plain SuperSpeed host, the RTL falls back to Gen 1)
  parameter longint WATCH_CYC = 400000000; // watchdog, PCLK cycles

  logic pclk = 1'b0;
  wire  phy_g2;
  // PCLK = the symbol clock of the PHY's rate: 2000 ps at 5 GT/s (500 MHz class), 825 ps at 10 GT/s (one symbol per cycle, defined here); the PHY model's phy_g2 output selects it
  // +PCLK_FIXED (fault run for U3-N7): PCLK stays at 2000 ps although the PHY runs at 10 GT/s, so the symbols leave the PHY at the wrong pitch
  logic pclk_fixed;
  initial pclk_fixed = $test$plusargs("PCLK_FIXED");
  always begin
    #((phy_g2 && !pclk_fixed) ? 412 : 1000) pclk = 1'b1;
    #((phy_g2 && !pclk_fixed) ? 413 : 1000) pclk = 1'b0;
  end

  logic [6:0] fault;
  integer fv;
  initial begin
    fault = 7'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[6:0];
  end

  wire reset_n, tx_data_k, tx_elec_idle, tx_detect_rx, rx_termination, rx_polarity;
  wire [3:0] power_down;
  wire [7:0] tx_data;
  wire phy_status, rx_valid, rx_data_k, rx_elec_idle;
  wire [7:0] rx_data;
  wire [2:0] rx_status;
  wire [3:0] rate, tx_sync_header, rx_sync_header;
  wire tx_start_block, tx_data_valid, rx_start_block, rx_data_valid, tx_ones_zeros;
  // lane 1 (PIPE Table 10-1, per-lane signals; Rate, Reset# and TxDataValid are shared)
  wire tx_data_k1, tx_elec_idle1, tx_detect_rx1, rx_termination1, rx_polarity1;
  wire [3:0] power_down1;
  wire [7:0] tx_data1;
  wire phy_status1, rx_valid1, rx_data_k1, rx_elec_idle1;
  wire tx_start_block1, rx_start_block1, rx_data_valid1;
  wire [3:0] tx_sync_header1, rx_sync_header1;
  wire [7:0] rx_data1;
  wire [2:0] rx_status1;

  usb3_pipe_host #(.ADDR(5), .SEED(1), .TSEQ_SETS(TSEQ_SETS), .QUIET(QUIET), .UX(UX), .PM(PM), .WARM(WARM), .ISO(ISO), .NEG((HNEG < 0) ? NEG : HNEG), .HCAP2(HCAP2), .HX2(HX2), .FB(FB), .LANES(LANES), .POLL_TO(POLL_TO), .ACT_TO(ACT_TO), .LOOP(LOOP), .LOOPM(LOOPM), .SINB(SINB), .HUB(HUB)) host (
    .pclk(pclk), .reset_n(reset_n), .power_down(power_down), .tx_data(tx_data), .tx_data_k(tx_data_k), .tx_elec_idle(tx_elec_idle),
    .tx_detect_rx(tx_detect_rx), .rx_termination(rx_termination), .rx_polarity(rx_polarity),
    .rate(rate), .tx_start_block(tx_start_block), .tx_sync_header(tx_sync_header), .tx_data_valid(tx_data_valid), .tx_ones_zeros(tx_ones_zeros),
    .phy_status(phy_status), .rx_valid(rx_valid), .rx_data(rx_data), .rx_data_k(rx_data_k), .rx_elec_idle(rx_elec_idle), .rx_status(rx_status),
    .rx_start_block(rx_start_block), .rx_sync_header(rx_sync_header), .rx_data_valid(rx_data_valid), .phy_g2(phy_g2),
    .power_down1(power_down1), .tx_data1(tx_data1), .tx_data_k1(tx_data_k1), .tx_elec_idle1(tx_elec_idle1), .tx_detect_rx1(tx_detect_rx1),
    .rx_termination1(rx_termination1), .rx_polarity1(rx_polarity1),
    .phy_status1(phy_status1), .rx_valid1(rx_valid1), .rx_data1(rx_data1), .rx_data_k1(rx_data_k1), .rx_elec_idle1(rx_elec_idle1), .rx_status1(rx_status1),
    .tx_start_block1(tx_start_block1), .tx_sync_header1(tx_sync_header1), .rx_start_block1(rx_start_block1), .rx_sync_header1(rx_sync_header1), .rx_data_valid1(rx_data_valid1));

  usb3_dev_pipe #(.TSEQ_SETS(TSEQ_SETS), .QUIET(QUIET), .DEV_PM_IDLE(DEV_PM_IDLE), .DEV_PM_UX(DEV_PM_UX), .ECHO_DELAY(ECHO_DELAY), .DEV_WAKE(DEV_WAKE), .U3_WAKE(U3_WAKE), .WARM_DET(WARM_DET), .NEG(NEG), .CAP2(CAP2), .X2(X2), .FB(FB), .NOTIFY_BURST(NOTIFY_BURST), .ISO_PKTS(ISO_PKTS), .POLL_TO(POLL_TO), .ACT_TO(ACT_TO), .LOOP_LATE(LOOP_LATE), .LOOP_SKP(LOOP_SKP), .LOOP_M(LOOPM), .LDM(LDM), .LDM_GAP(LDM_GAP), .LDM_MAX(LDM_MAX)) dut (
    .pclk(pclk), .reset_n(reset_n), .power_down(power_down), .tx_data(tx_data), .tx_data_k(tx_data_k), .tx_elec_idle(tx_elec_idle),
    .tx_detect_rx(tx_detect_rx), .rx_termination(rx_termination), .rx_polarity(rx_polarity),
    .rate(rate), .tx_start_block(tx_start_block), .tx_sync_header(tx_sync_header), .tx_data_valid(tx_data_valid), .tx_ones_zeros(tx_ones_zeros),
    .phy_status(phy_status), .rx_valid(rx_valid), .rx_data(rx_data), .rx_data_k(rx_data_k), .rx_elec_idle(rx_elec_idle), .rx_status(rx_status),
    .rx_start_block(rx_start_block), .rx_sync_header(rx_sync_header), .rx_data_valid(rx_data_valid),
    .power_down1(power_down1), .tx_data1(tx_data1), .tx_data_k1(tx_data_k1), .tx_elec_idle1(tx_elec_idle1), .tx_detect_rx1(tx_detect_rx1),
    .rx_termination1(rx_termination1), .rx_polarity1(rx_polarity1),
    .phy_status1(phy_status1), .rx_valid1(rx_valid1), .rx_data1(rx_data1), .rx_data_k1(rx_data_k1), .rx_elec_idle1(rx_elec_idle1), .rx_status1(rx_status1),
    .tx_start_block1(tx_start_block1), .tx_sync_header1(tx_sync_header1), .rx_start_block1(rx_start_block1), .rx_sync_header1(rx_sync_header1), .rx_data_valid1(rx_data_valid1),
    .fault(fault));

  longint cycles = 0;
  always @(posedge pclk) begin
    cycles <= cycles + 1;
    if (cycles == WATCH_CYC) begin
      $display("USB3 E2E FAIL: watchdog (%0d cycles) without the host program ending", WATCH_CYC);
      $finish;
    end
  end
endmodule
