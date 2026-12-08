// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The foreign core of the Versal NoC DDRMC user refresh shell (crate ddr4-mig-carc, uref.rs over crates/versal-uref): the DDRMC model, the PS register
// script (reg_config1) and the port monitor on the Table 14 pins. Instantiated by the generated shell (tools/memshell/gen_shell.py versal_noc_uref).
`timescale 1ps/1ps

(* carc_foreign = "ddr4_mig_carc::UrefMc", carc_clock = "mc_clk" *)
module versal_uref_core #(parameter int MC_CLK_PS = 3000, parameter int TREFI_PS = 7800000, parameter int CAL_CYCLES = 200) (
  input mc_clk,
  input ref_req_0_0, input ref_req_1_0,
  input [3:0] ref_rank_en_0_0, input [3:0] ref_rank_en_1_0,
  output [3:0] ref_ack_0_0, output [3:0] ref_ack_1_0,
  output ref_usr_port_available, output ref_usr_port_cal_done
);
endmodule
