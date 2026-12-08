// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// DFI 6.0.1 PHY of a DDR5 / LPDDR5 / LPDDR6 channel as a Carcilator foreign module (crates/dfi-phy-carc, docs/design/dfi.md).
// The DFI side is these ports; the DRAM pin side and the device model are inside the Rust model (no pins here). Four phases are carried (`_pN` of the
// signals are packed in phase order, phase 0 in the low bits); a link with fewer phases leaves the upper ones at 0. Chip selects are active high, 2 bits per phase,
// up to two ranks (2 bits per phase). Each DFI clock is one rising edge of `clk`; outputs change after the edge, like registers.
//   MEM 0 DDR5 (1:2 / 1:2), 1 LPDDR5 (RC / RD: command and data ratio 1:2, 1:4 or 2:4), 2 LPDDR6 (RC / RD 1:2 or 2:4)   WIDTH device width (DDR5)   DW bits per data phase of
//   dfi_wrdata / dfi_rddata   TCK_PS / ORG (LPDDR5 only: CK period ps, 0 = default 1250; GRADE then 5500 / 6400; ORG 0 default of the ratio, 1 BG, 2 16B, 3 8B)   MRA the mode register that the model reports at the end
// `x_phyupd_go`: a test pin (not DFI): a rising edge makes the PHY raise one dfi_phyupd_req.
`timescale 1ps/1ps
(* carc_foreign = "dfi_phy_carc::DfiPhy", carc_clock = "clk" *)
module dfi_phy #(
  parameter int MEM = 0, parameter int WIDTH = 8, parameter int DENSITY_GB = 16, parameter int GRADE = 4800, parameter int BIN = 66, parameter int DW = 32,
  parameter int RC = 1, parameter int RD = 4, parameter int MRA = 10, parameter int TCK_PS = 0, parameter int ORG = 0
) (
  input clk,
  input dfi_init_start,
  input [3:0] dfi_reset_n,   // LPDDR4 (MEM 3) only: dfi_reset_n_pN / dfi_cke_pN of DFI 4.0 / 5.2; left unconnected by the other memories
  input [3:0] dfi_cke,
  input [2:0] dfi_cmd_freq_ratio,
  input [2:0] dfi_data_freq_ratio,
  input [7:0] dfi_cs,
  input [55:0] dfi_cmdaddr,
  input [3:0] dfi_wrdata_en,
  input [7:0] dfi_wrdata_cs,
  input [3:0] dfi_rddata_en,
  input [7:0] dfi_rddata_cs,
  input [3:0] dfi_wck_en,
  input [7:0] dfi_wck_cs,
  input [7:0] dfi_wck_toggle,
  input [4*DW-1:0] dfi_wrdata,
  input dfi_ctrlupd_req,
  input dfi_phyupd_ack,
  input dfi_lp_ctrl_req,
  input [4:0] dfi_lp_ctrl_wakeup,
  input dfi_lp_data_req,
  input [4:0] dfi_lp_data_wakeup,
  input x_phyupd_go,
  output dfi_init_complete,
  output [3:0] dfi_rddata_valid,
  output [4*DW-1:0] dfi_rddata,
  output dfi_ctrlupd_ack,
  output dfi_phyupd_req,
  output dfi_lp_ctrl_ack,
  output dfi_lp_data_ack
);
endmodule
