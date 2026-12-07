// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USB4 testbench: a Host Router, two Device Routers in a chain (Host - Dev1 - Dev2) built from the reference RTL (usb4_router.sv), and usb4_env, the Carcilator foreign module
// of crates/usb4-carc that is the Connection Manager (through the Host Interface Adapter of the Host Router), the tunneled traffic of the Protocol Adapters, the Link plug control
// and the rule checker on both Links.
//   +FAULT=n         Router defect (see the header of usb4_router.sv)      +STIM=n  Router 1 reports a link error once (1) or twice (2)
//   +USB4_SETTLE=us  +USB4_QUIET  +USB4_SEED=n  +USB4_PKTS=n  +USB4_ROUTER  (plusargs of the foreign module, crates/usb4-carc/src/lib.rs)
// Output: "USB4 E2E PASS" or "USB4 E2E FAIL ..." and "USB4 RULES <ids>" (printed by the foreign module, which then calls $finish); a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer CLK_PS = 3200;
  parameter longint WATCH_CYC = 1000000000;
  parameter integer RESP_US = 20;

  logic clk = 1'b0;
  always begin
    #(CLK_PS / 2) clk = 1'b1;
    #(CLK_PS - CLK_PS / 2) clk = 1'b0;
  end

  logic [7:0] fault, stim;
  integer fv, sv;
  initial begin
    fault = 8'd0;
    stim = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("STIM=%d", sv)) stim = sv[7:0];
  end

  // Router ports
  wire [6:0] h_rxv, h_rxs, h_rxe, h_txv, h_txs, h_txe;
  wire [7*32-1:0] h_rxd, h_txd;
  wire [8:0] d1_rxv, d1_rxs, d1_rxe, d1_txv, d1_txs, d1_txe;
  wire [9*32-1:0] d1_rxd, d1_txd;
  wire [6:0] d2_rxv, d2_rxs, d2_rxe, d2_txv, d2_txs, d2_txe;
  wire [7*32-1:0] d2_rxd, d2_txd;
  wire [3:0] lu;
  wire [2:0] wk;                                      // PCIe Wake events, one bit per Router (Host, Device 1, Device 2)
  wire [6:0] h_rdy, d2_rdy;
  wire [8:0] d1_rdy;

  // environment streams
  wire [34:0] hi_rx, hi_tx;
  wire [34:0] h_pcie_rx, h_pcie_tx, h_usb3_rx, h_usb3_tx, h_dp_rx, h_dp_tx;
  wire [34:0] d1_pcie_rx, d1_pcie_tx, d1_usb3_rx, d1_usb3_tx;
  wire [34:0] d2_pcie_rx, d2_pcie_tx, d2_usb3_rx, d2_usb3_tx, d2_dp_rx, d2_dp_tx, d2_aux_rx, d2_aux_tx;
  wire [34:0] t0d, t0u, t1d, t1u;

  // ---- Host Router: 1 / 2 lanes (Lane 0 down), 3 Host Interface, 4 PCIe down, 5 USB3 down, 6 DP IN
  assign h_rxv[0] = 1'b0; assign h_rxs[0] = 1'b0; assign h_rxe[0] = 1'b0; assign h_rxd[31:0] = 32'h0;
  assign h_rxv[1] = d1_txv[1]; assign h_rxs[1] = d1_txs[1]; assign h_rxe[1] = d1_txe[1]; assign h_rxd[63:32] = d1_txd[63:32];
  assign h_rxv[2] = 1'b0; assign h_rxs[2] = 1'b0; assign h_rxe[2] = 1'b0; assign h_rxd[95:64] = 32'h0;
  assign {h_rxe[3], h_rxs[3], h_rxv[3], h_rxd[127:96]} = hi_rx;
  assign {h_rxe[4], h_rxs[4], h_rxv[4], h_rxd[159:128]} = h_pcie_rx;
  assign {h_rxe[5], h_rxs[5], h_rxv[5], h_rxd[191:160]} = h_usb3_rx;
  assign {h_rxe[6], h_rxs[6], h_rxv[6], h_rxd[223:192]} = h_dp_rx;
  assign hi_tx = {h_txe[3], h_txs[3], h_txv[3], h_txd[127:96]};
  assign h_pcie_tx = {h_txe[4], h_txs[4], h_txv[4], h_txd[159:128]};
  assign h_usb3_tx = {h_txe[5], h_txs[5], h_txv[5], h_txd[191:160]};
  assign h_dp_tx = {h_txe[6], h_txs[6], h_txv[6], h_txd[223:192]};
  assign t0d = {h_txe[1], h_txs[1], h_txv[1], h_txd[63:32]};

  // ---- Device Router 1: 1 / 2 UFP lanes, 3 / 4 DFP lanes, 5 PCIe up, 6 PCIe down, 7 USB3 up, 8 USB3 down
  assign d1_rxv[0] = 1'b0; assign d1_rxs[0] = 1'b0; assign d1_rxe[0] = 1'b0; assign d1_rxd[31:0] = 32'h0;
  assign d1_rxv[1] = h_txv[1]; assign d1_rxs[1] = h_txs[1]; assign d1_rxe[1] = h_txe[1]; assign d1_rxd[63:32] = h_txd[63:32];
  assign d1_rxv[2] = 1'b0; assign d1_rxs[2] = 1'b0; assign d1_rxe[2] = 1'b0; assign d1_rxd[95:64] = 32'h0;
  assign d1_rxv[3] = d2_txv[1]; assign d1_rxs[3] = d2_txs[1]; assign d1_rxe[3] = d2_txe[1]; assign d1_rxd[127:96] = d2_txd[63:32];
  assign d1_rxv[4] = 1'b0; assign d1_rxs[4] = 1'b0; assign d1_rxe[4] = 1'b0; assign d1_rxd[159:128] = 32'h0;
  assign {d1_rxe[5], d1_rxs[5], d1_rxv[5], d1_rxd[191:160]} = d1_pcie_rx;
  assign d1_rxv[6] = 1'b0; assign d1_rxs[6] = 1'b0; assign d1_rxe[6] = 1'b0; assign d1_rxd[223:192] = 32'h0;
  assign {d1_rxe[7], d1_rxs[7], d1_rxv[7], d1_rxd[255:224]} = d1_usb3_rx;
  assign d1_rxv[8] = 1'b0; assign d1_rxs[8] = 1'b0; assign d1_rxe[8] = 1'b0; assign d1_rxd[287:256] = 32'h0;
  assign d1_pcie_tx = {d1_txe[5], d1_txs[5], d1_txv[5], d1_txd[191:160]};
  assign d1_usb3_tx = {d1_txe[7], d1_txs[7], d1_txv[7], d1_txd[255:224]};
  assign t0u = {d1_txe[1], d1_txs[1], d1_txv[1], d1_txd[63:32]};
  assign t1d = {d1_txe[3], d1_txs[3], d1_txv[3], d1_txd[127:96]};

  // ---- Device Router 2: 1 / 2 UFP lanes, 3 PCIe up, 4 USB3 up, 5 DP OUT, 6 DP OUT AUX
  assign d2_rxv[0] = 1'b0; assign d2_rxs[0] = 1'b0; assign d2_rxe[0] = 1'b0; assign d2_rxd[31:0] = 32'h0;
  assign d2_rxv[1] = d1_txv[3]; assign d2_rxs[1] = d1_txs[3]; assign d2_rxe[1] = d1_txe[3]; assign d2_rxd[63:32] = d1_txd[127:96];
  assign d2_rxv[2] = 1'b0; assign d2_rxs[2] = 1'b0; assign d2_rxe[2] = 1'b0; assign d2_rxd[95:64] = 32'h0;
  assign {d2_rxe[3], d2_rxs[3], d2_rxv[3], d2_rxd[127:96]} = d2_pcie_rx;
  assign {d2_rxe[4], d2_rxs[4], d2_rxv[4], d2_rxd[159:128]} = d2_usb3_rx;
  assign {d2_rxe[5], d2_rxs[5], d2_rxv[5], d2_rxd[191:160]} = d2_dp_rx;
  assign {d2_rxe[6], d2_rxs[6], d2_rxv[6], d2_rxd[223:192]} = d2_aux_rx;
  assign d2_pcie_tx = {d2_txe[3], d2_txs[3], d2_txv[3], d2_txd[127:96]};
  assign d2_usb3_tx = {d2_txe[4], d2_txs[4], d2_txv[4], d2_txd[159:128]};
  assign d2_dp_tx = {d2_txe[5], d2_txs[5], d2_txv[5], d2_txd[191:160]};
  assign d2_aux_tx = {d2_txe[6], d2_txs[6], d2_txv[6], d2_txd[223:192]};
  assign t1u = {d2_txe[1], d2_txs[1], d2_txv[1], d2_txd[63:32]};

  wire [6:0] h_lu = {5'b0, 1'b0, 1'b0} | (lu[0] ? 7'b0000010 : 7'b0);
  wire [8:0] d1_lu = (lu[0] ? 9'b000000010 : 9'b0) | (lu[1] ? 9'b000001000 : 9'b0);
  wire [6:0] d2_lu = lu[1] ? 7'b0000010 : 7'b0;

  wire [31:0] h_nf, h_nc, h_nd, h_ng, h_ns, d1_nf, d1_nc, d1_nd, d1_ng, d1_ns, d2_nf, d2_nc, d2_nd, d2_ng, d2_ns;
  wire [7*32-1:0] h_ndv, d2_ndv;
  wire [9*32-1:0] d1_ndv;

  usb4_router #(.HOST(1), .NADP(7), .CLK_PS(CLK_PS), .UPSTREAM(3), .HASDROM(0), .RESP_US(RESP_US), .ROUTER_ID(0),
                .F_KINDS("host_kinds.hex"), .F_RCS("host_rcs.hex"), .F_RRW("host_rrw.hex"), .F_ACS("host_acs.hex"), .F_ARW("host_arw.hex"), .F_AWCLR("host_awclr.hex"),
                .F_ARCLR("host_arclr.hex"), .F_DROM("host_drom.hex")) rh (
    .clk(clk), .fault(fault), .stim(stim), .link_up(h_lu), .rx_v(h_rxv), .rx_sop(h_rxs), .rx_eop(h_rxe), .rx_d(h_rxd), .wake_i(wk[0]), .dptx_i(16'h0), .rx_rdy(h_rdy), .tx_v(h_txv), .tx_sop(h_txs), .tx_eop(h_txe), .tx_d(h_txd),
    .n_fwd(h_nf), .n_ctrl(h_nc), .n_drop(h_nd), .n_grants(h_ng), .n_syncs(h_ns), .n_deliv(h_ndv));

  usb4_router #(.HOST(0), .NADP(9), .CLK_PS(CLK_PS), .UPSTREAM(1), .HASDROM(1), .RESP_US(RESP_US), .ROUTER_ID(1),
                .F_KINDS("dev1_kinds.hex"), .F_RCS("dev1_rcs.hex"), .F_RRW("dev1_rrw.hex"), .F_ACS("dev1_acs.hex"), .F_ARW("dev1_arw.hex"), .F_AWCLR("dev1_awclr.hex"),
                .F_ARCLR("dev1_arclr.hex"), .F_DROM("dev1_drom.hex")) r1 (
    .clk(clk), .fault(fault), .stim(stim), .link_up(d1_lu), .rx_v(d1_rxv), .rx_sop(d1_rxs), .rx_eop(d1_rxe), .rx_d(d1_rxd), .wake_i(wk[1]), .dptx_i(16'h0), .rx_rdy(d1_rdy), .tx_v(d1_txv), .tx_sop(d1_txs), .tx_eop(d1_txe), .tx_d(d1_txd),
    .n_fwd(d1_nf), .n_ctrl(d1_nc), .n_drop(d1_nd), .n_grants(d1_ng), .n_syncs(d1_ns), .n_deliv(d1_ndv));

  usb4_router #(.HOST(0), .NADP(7), .CLK_PS(CLK_PS), .UPSTREAM(1), .HASDROM(1), .RESP_US(RESP_US), .ROUTER_ID(2),
                .F_KINDS("dev2_kinds.hex"), .F_RCS("dev2_rcs.hex"), .F_RRW("dev2_rrw.hex"), .F_ACS("dev2_acs.hex"), .F_ARW("dev2_arw.hex"), .F_AWCLR("dev2_awclr.hex"),
                .F_ARCLR("dev2_arclr.hex"), .F_DROM("dev2_drom.hex")) r2 (
    .clk(clk), .fault(fault), .stim(stim), .link_up(d2_lu), .rx_v(d2_rxv), .rx_sop(d2_rxs), .rx_eop(d2_rxe), .rx_d(d2_rxd), .wake_i(wk[2]), .dptx_i(16'h0), .rx_rdy(d2_rdy), .tx_v(d2_txv), .tx_sop(d2_txs), .tx_eop(d2_txe), .tx_d(d2_txd),
    .n_fwd(d2_nf), .n_ctrl(d2_nc), .n_drop(d2_nd), .n_grants(d2_ng), .n_syncs(d2_ns), .n_deliv(d2_ndv));

  usb4_env env (
    .clk(clk), .hi_tx(hi_tx), .hi_rx(hi_rx), .hi_rdy(h_rdy[3]),
    .h_pcie_rdy(h_rdy[4]), .h_usb3_rdy(h_rdy[5]), .h_dp_rdy(h_rdy[6]), .d1_pcie_rdy(d1_rdy[5]), .d1_usb3_rdy(d1_rdy[7]),
    .d2_pcie_rdy(d2_rdy[3]), .d2_usb3_rdy(d2_rdy[4]), .d2_dp_rdy(d2_rdy[5]), .d2_aux_rdy(d2_rdy[6]),
    .h_pcie_tx(h_pcie_tx), .h_usb3_tx(h_usb3_tx), .h_dp_tx(h_dp_tx), .d1_pcie_tx(d1_pcie_tx), .d1_usb3_tx(d1_usb3_tx),
    .d2_pcie_tx(d2_pcie_tx), .d2_usb3_tx(d2_usb3_tx), .d2_dp_tx(d2_dp_tx), .d2_aux_tx(d2_aux_tx),
    .h_pcie_rx(h_pcie_rx), .h_usb3_rx(h_usb3_rx), .h_dp_rx(h_dp_rx), .d1_pcie_rx(d1_pcie_rx), .d1_usb3_rx(d1_usb3_rx),
    .d2_pcie_rx(d2_pcie_rx), .d2_usb3_rx(d2_usb3_rx), .d2_dp_rx(d2_dp_rx), .d2_aux_rx(d2_aux_rx),
    .t0d(t0d), .t0u(t0u), .t1d(t1d), .t1u(t1u), .lu(lu), .wake(wk), .dptx());

  longint cycles = 0;
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (cycles == WATCH_CYC) begin
      $display("USB4 E2E FAIL: watchdog (%0d cycles) without the run ending", WATCH_CYC);
      $finish;
    end
  end
endmodule
