// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// The PIPE 7.1 mode checker (crate pipe71-carc: Rust foreign module Pipe71Mon) attached to the PIPE pins of a PHY from the outside. It only observes: a testbench wires it
// to the same nets as the PHY shell, so the GPL-3.0-or-later PHY crates never link the proprietary pipe71 crate (tools/pipe/license_gate.sh).
// pipe71_mon_bus: PCIe mode, original architecture, NL lanes as vectors over the lanes (the layout of pipe_phy_bus), one Pipe71Mon per lane.
`timescale 1ps/1ps

(* carc_foreign = "pipe71_carc::Pipe71Mon", carc_clock = "pclk" *)
module Pipe71Mon #(parameter Mode = 0, parameter Arch = 0, parameter Lanes = 1, parameter MaxRate = 1, parameter PclkInput = 1, parameter PclkHz = 0)
(
  input pclk,
  input reset_n,
  input tx_elec_idle_0,
  input tx_detect_rx_0,
  input [3:0] power_down_0,
  input [3:0] rate_0,
  input [2:0] width_0,
  input [4:0] pclk_rate_0,
  input rx_standby_0,
  input rx_termination_0,
  input tx_data_valid_0,
  input [7:0] m2p_message_bus_0,
  input pclk_change_ack_0,
  input async_power_change_ack_0,
  input tx_start_block_0,
  input rx_valid_0,
  input rx_data_valid_0,
  input [2:0] rx_status_0,
  input rx_elec_idle_0,
  input phy_status_0,
  input rx_standby_status_0,
  input [7:0] p2m_message_bus_0,
  input pclk_change_ok_0,
  input rx_start_block_0,
  output [31:0] p71_violations
);
endmodule

module pipe71_mon_bus #(parameter NL = 1, parameter MAX_RATE = 1, parameter PCLK_IN = 1)
(
  input pclk, input reset_n,
  input [NL-1:0] tx_elec_idle, tx_detect_rx, rx_standby, rx_termination, tx_data_valid, pclk_change_ack, async_power_change_ack,
  input [NL-1:0] rx_valid, rx_data_valid, rx_elec_idle, phy_status, rx_standby_status, pclk_change_ok,
  input [4*NL-1:0] power_down, rate,
  input [3*NL-1:0] width, rx_status,
  input [5*NL-1:0] pclk_rate,
  input [8*NL-1:0] m2p_message_bus, p2m_message_bus
);
  genvar g;
  generate
    for (g = 0; g < NL; g = g + 1) begin : l
      Pipe71Mon #(.Mode(0), .Arch(0), .Lanes(1), .MaxRate(MAX_RATE), .PclkInput(PCLK_IN), .PclkHz(0)) m (
        .pclk(pclk), .reset_n(reset_n),
        .tx_elec_idle_0(tx_elec_idle[g]), .tx_detect_rx_0(tx_detect_rx[g]), .power_down_0(power_down[4*g +: 4]), .rate_0(rate[4*g +: 4]),
        .width_0(width[3*g +: 3]), .pclk_rate_0(pclk_rate[5*g +: 5]), .rx_standby_0(rx_standby[g]), .rx_termination_0(rx_termination[g]),
        .tx_data_valid_0(tx_data_valid[g]), .m2p_message_bus_0(m2p_message_bus[8*g +: 8]), .pclk_change_ack_0(pclk_change_ack[g]),
        .async_power_change_ack_0(async_power_change_ack[g]), .tx_start_block_0(1'b0),
        .rx_valid_0(rx_valid[g]), .rx_data_valid_0(rx_data_valid[g]), .rx_status_0(rx_status[3*g +: 3]), .rx_elec_idle_0(rx_elec_idle[g]),
        .phy_status_0(phy_status[g]), .rx_standby_status_0(rx_standby_status[g]), .p2m_message_bus_0(p2m_message_bus[8*g +: 8]),
        .pclk_change_ok_0(pclk_change_ok[g]), .rx_start_block_0(1'b0), .p71_violations());
    end
  endgenerate
endmodule
