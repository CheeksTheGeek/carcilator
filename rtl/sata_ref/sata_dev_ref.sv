// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// placeholder, replaced below
`timescale 1ps/1ps
module sata_dev_ref #(parameter integer MAXGEN = 3) (
  input clk,
  input rx_burst, input rx_dwv, input [39:0] rx_sym, input [1:0] rx_mode, input [1:0] rx_spd,
  output tx_burst, output tx_dwv, output [39:0] tx_sym, output [1:0] tx_mode, output [1:0] tx_spd);
  assign tx_burst = 1'b0; assign tx_dwv = 1'b0; assign tx_sym = 40'd0; assign tx_mode = 2'd0; assign tx_spd = 2'd1;
endmodule
