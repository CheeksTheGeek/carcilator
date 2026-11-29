// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The foreign modules of the MIG-shaped DDR4 interface (crate ddr4-mig-carc) and the DFI-attachment shell `ddr4_dfi_phy`.
//
// ddr4_dfi_phy: a DDR4 PHY with a DFI 4.0 slave interface (frequency ratio 1:4) and DRAM pins. A user with his own controller
// instantiates this and drives the DFI ports; the DRAM pins go to DDR4 components (gen_shell.py of crates/ddr4-carc) or, with
// +DDR4_PATH=fast, are not used at all: the DFI-level memory answers (same DFI latencies, no pins, no CK).
//  * `dfi_clk` is generated here (memory clock / 4). Controller-to-PHY signals are sampled at the FALLING edge of dfi_clk (the
//    controller changes them after the rising edge); PHY-to-controller signals change at the falling edge of dfi_clk, half a
//    cycle before the rising edge a controller samples them on.
//  * DFI timing (1:4): tctrl_delay = 4 memory clocks, tphy_wrlat = CWL + AL - 1, tphy_wrdata = 0, trddata_en = CL + AL,
//    tphy_rdlat = 12 memory clocks (3R); docs/ref/dfi/README.md.
//  * The DFI protocol checker (crates/ddr4-dfi, docs/ref/dfi/rules.md) watches the bundle when MONITOR = 1.
`timescale 1ps/1ps
`include "ddr4_dfi.svh"

// ---------------------------------------------------------------------------------------------------------------- foreign cores
(* carc_foreign = "ddr4_mig_carc::MigMc", carc_clock = "ui_clk" *)
module ddr4_mig_mc #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 8, parameter int ECC = 0, parameter int DM = 1, parameter int RESET_PS = 2000000, parameter int CKE_PS = 2000000,
  parameter int NEG = 0, parameter int ZQ_EVERY = 3, parameter int RANKS = 1
) (
  input ui_clk, input sys_rst,
  input app_en, input app_hi_pri, input [2:0] app_cmd, input [31:0] app_addr, input app_wdf_wren, input app_wdf_end,
  input [511:0] app_wdf_data, input [63:0] app_wdf_mask, input app_ref_req, input app_zq_req, input app_correct_en,
  output app_rdy, output app_wdf_rdy, output app_rd_data_valid, output app_rd_data_end, output [511:0] app_rd_data,
  output init_calib_complete, output app_ref_ack, output app_zq_ack, output [7:0] ecc_single, output [7:0] ecc_multiple,
  output [51:0] ecc_err_addr,
  `DFI_P2C(input), `DFI_C2P(output)
);
endmodule

(* carc_foreign = "ddr4_mig_carc::MigAxiMc", carc_clock = "ui_clk" *)
module ddr4_mig_axi_mc #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 8, parameter int ECC = 0, parameter int DM = 1, parameter int RESET_PS = 2000000, parameter int CKE_PS = 2000000,
  parameter int NEG = 0, parameter int ZQ_EVERY = 3, parameter int RANKS = 1
) (
  input ui_clk, input sys_rst,
  input [3:0] s_axi_awid, input [31:0] s_axi_awaddr, input [7:0] s_axi_awlen, input [2:0] s_axi_awsize, input [1:0] s_axi_awburst,
  input s_axi_awvalid, output s_axi_awready,
  input [511:0] s_axi_wdata, input [63:0] s_axi_wstrb, input s_axi_wlast, input s_axi_wvalid, output s_axi_wready,
  input s_axi_bready, output [3:0] s_axi_bid, output [1:0] s_axi_bresp, output s_axi_bvalid,
  input [3:0] s_axi_arid, input [31:0] s_axi_araddr, input [7:0] s_axi_arlen, input [2:0] s_axi_arsize, input [1:0] s_axi_arburst,
  input s_axi_arvalid, output s_axi_arready,
  input s_axi_rready, output s_axi_rlast, output s_axi_rvalid, output [1:0] s_axi_rresp, output [3:0] s_axi_rid,
  output [511:0] s_axi_rdata,
  output init_calib_complete,
  `DFI_P2C(input), `DFI_C2P(output)
);
endmodule

(* carc_foreign = "ddr4_mig_carc::DfiPhyF" *)
module ddr4_dfi_phy_core #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 8, parameter int ECC = 0, parameter int DM = 1, parameter int RANKS = 1
) (
  input ck, input ck90, input ui_clk, input [71:0] dq_i,
  `DFI_C2P(input), `DFI_P2C(output),
  output ck_o, output reset_n_o, output [RANKS-1:0] cke_o, output [RANKS-1:0] cs_n_o, output act_n_o, output [17:0] a_o, output [1:0] bg_o, output [1:0] ba_o,
  output [RANKS-1:0] odt_o, output [71:0] dq_o, output [8:0] dq_oe, output [8:0] dm_o, output [8:0] dqs_o, output [8:0] dqs_oe,
  // the per bit write path (docs/design/ddr4-mig.md, training): the waveform one quarter clock earlier than dq_o / dm_o, used with the delays
  // wr_dly_o (16 bits per (lane, bit), bit 8 = DM_n, ps) while bit_wr_o is high, and the per bit read data delays rd_dly_o
  output [71:0] dq_e_o, output [8:0] dq_oe_e, output [8:0] dm_e_o, output bit_wr_o, output [1295:0] wr_dly_o, output [1151:0] rd_dly_o
);
endmodule

(* carc_foreign = "ddr4_mig_carc::DfiMon", carc_clock = "clk_n" *)
module ddr4_dfi_mon #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 8, parameter int ECC = 0, parameter int DM = 1, parameter int RANKS = 1
) (
  input clk_n,
  `DFI_C2P(input), `DFI_P2C(input)
);
endmodule

// ---------------------------------------------------------------------------------------------------------------- the PHY shell
module ddr4_dfi_phy #(
  parameter string GRADE = "DDR4-2666U", parameter int TCK_PS = 750, parameter int WIDTH = 8, parameter int DENSITY_GB = 4,
  parameter int LANES = 8, parameter int ECC = 0, parameter int DM = 1, parameter int MONITOR = 1, parameter int RANKS = 1
) (
  output logic dfi_clk,
  `DFI_C2P(input),
  `DFI_P2C(output logic),
  // DRAM pins (JESD79-4C names, one byte lane per component for x8; x16 components take two lanes)
  output ddr4_ck_t, output ddr4_ck_c, output ddr4_reset_n, output [RANKS-1:0] ddr4_cke, output [RANKS-1:0] ddr4_cs_n, output ddr4_act_n,
  output [16:0] ddr4_adr, output [1:0] ddr4_bg, output [1:0] ddr4_ba, output [RANKS-1:0] ddr4_odt,
  inout [8*LANES-1:0] ddr4_dq, inout [LANES-1:0] ddr4_dqs_t, inout [LANES-1:0] ddr4_dqs_c, inout [LANES-1:0] ddr4_dm_dbi_n
);
  localparam int HI = TCK_PS / 2;
  localparam int LO = TCK_PS - TCK_PS / 2;
  localparam int Q = TCK_PS / 4;

  logic ck = 0;
  logic ui = 0;
  logic [1:0] cnt = 0;
  bit fast;
  wire ck90;
  assign #(Q) ck90 = ck;
  initial begin
    fast = $test$plusargs("DDR4_PATH=fast");
    if (fast) begin
      // no memory clock at all: only the DFI clock (period 4 tCK)
      forever begin ui = 1; #(2 * TCK_PS); ui = 0; #(2 * TCK_PS); end
    end else begin
      #(HI);
      forever begin ck = 1; #(HI); ck = 0; #(LO); end
    end
  end
  // the DFI clock rises after memory clock edge 4k and falls after edge 4k+2
  always @(posedge ck) begin
    if (cnt == 2'd0) ui <= 1'b1;
    if (cnt == 2'd2) ui <= 1'b0;
    cnt <= cnt + 2'd1;
  end
  assign dfi_clk = ui;

  wire ck_o, reset_n_o, act_n_o;
  wire [8:0] dq_oe, dqs_o, dqs_oe;
  wire [RANKS-1:0] cke_o, cs_n_o, odt_o;
  wire [17:0] a_o;
  wire [1:0] bg_o, ba_o;
  wire [71:0] dq_o;
  wire [8:0] dm_o;
  wire [575:0] c_rddata;
  wire [3:0] c_rddata_valid, c_alert_n;
  wire c_init_complete, c_ctrlupd_ack, c_phyupd_req, c_lp_ack, c_err;
  wire [1:0] c_phyupd_type;
  wire [8:0] c_wrlvl_resp, c_rdlvl_resp;
  wire [71:0] dq_i;
  wire [71:0] dq_e_o;
  wire [8:0] dq_oe_e, dm_e_o;
  wire bit_wr_o;
  wire [1295:0] wr_dly_o;
  wire [1151:0] rd_dly_o;

  ddr4_dfi_phy_core #(.GRADE(GRADE), .TCK_PS(TCK_PS), .WIDTH(WIDTH), .DENSITY_GB(DENSITY_GB), .LANES(LANES), .ECC(ECC), .DM(DM), .RANKS(RANKS)) core (
    .ck(ck), .ck90(ck90), .ui_clk(ui), .dq_i(dq_i),
    .dfi_address, .dfi_bank, .dfi_bg, .dfi_act_n, .dfi_cs_n, .dfi_cke, .dfi_odt, .dfi_reset_n, .dfi_cid, .dfi_parity_in,
    .dfi_dram_clk_disable, .dfi_wrdata_en, .dfi_wrdata_cs_n, .dfi_wrdata, .dfi_wrdata_mask, .dfi_rddata_en, .dfi_rddata_cs_n,
    .dfi_init_start, .dfi_ctrlupd_req, .dfi_phyupd_ack, .dfi_lp_ctrl_req, .dfi_lp_data_req, .dfi_lp_wakeup, .dfi_wrlvl_en,
    .dfi_wrlvl_strobe, .dfi_rdlvl_en, .dfi_rdlvl_gate_en,
    .dfi_rddata(c_rddata), .dfi_rddata_valid(c_rddata_valid), .dfi_alert_n(c_alert_n), .dfi_init_complete(c_init_complete),
    .dfi_ctrlupd_ack(c_ctrlupd_ack), .dfi_phyupd_req(c_phyupd_req), .dfi_phyupd_type(c_phyupd_type), .dfi_lp_ack(c_lp_ack),
    .dfi_wrlvl_resp(c_wrlvl_resp), .dfi_rdlvl_resp(c_rdlvl_resp), .dfi_err(c_err),
    .ck_o(ck_o), .reset_n_o(reset_n_o), .cke_o(cke_o), .cs_n_o(cs_n_o), .act_n_o(act_n_o), .a_o(a_o), .bg_o(bg_o), .ba_o(ba_o),
    .odt_o(odt_o), .dq_o(dq_o), .dq_oe(dq_oe), .dm_o(dm_o), .dqs_o(dqs_o), .dqs_oe(dqs_oe),
    .dq_e_o(dq_e_o), .dq_oe_e(dq_oe_e), .dm_e_o(dm_e_o), .bit_wr_o(bit_wr_o), .wr_dly_o(wr_dly_o), .rd_dly_o(rd_dly_o));

  // PHY-to-controller signals: registered on the falling edge of the DFI clock
  always @(negedge ui) begin
    dfi_rddata <= c_rddata;
    dfi_rddata_valid <= c_rddata_valid;
    dfi_alert_n <= c_alert_n;
    dfi_init_complete <= c_init_complete;
    dfi_ctrlupd_ack <= c_ctrlupd_ack;
    dfi_phyupd_req <= c_phyupd_req;
    dfi_phyupd_type <= c_phyupd_type;
    dfi_lp_ack <= c_lp_ack;
    dfi_wrlvl_resp <= c_wrlvl_resp;
    dfi_rdlvl_resp <= c_rdlvl_resp;
    dfi_err <= c_err;
  end
  initial begin
    dfi_rddata = 0; dfi_rddata_valid = 0; dfi_alert_n = 4'hf; dfi_init_complete = 0; dfi_ctrlupd_ack = 0; dfi_phyupd_req = 0;
    dfi_phyupd_type = 0; dfi_lp_ack = 0; dfi_wrlvl_resp = 0; dfi_rdlvl_resp = 0; dfi_err = 0;
  end

  if (MONITOR != 0) begin : g_mon
    wire clk_n = ~ui;
    ddr4_dfi_mon #(.GRADE(GRADE), .TCK_PS(TCK_PS), .WIDTH(WIDTH), .DENSITY_GB(DENSITY_GB), .LANES(LANES), .ECC(ECC), .DM(DM), .RANKS(RANKS)) mon (
      .clk_n(clk_n),
      .dfi_address, .dfi_bank, .dfi_bg, .dfi_act_n, .dfi_cs_n, .dfi_cke, .dfi_odt, .dfi_reset_n, .dfi_cid, .dfi_parity_in,
      .dfi_dram_clk_disable, .dfi_wrdata_en, .dfi_wrdata_cs_n, .dfi_wrdata, .dfi_wrdata_mask, .dfi_rddata_en, .dfi_rddata_cs_n,
      .dfi_init_start, .dfi_ctrlupd_req, .dfi_phyupd_ack, .dfi_lp_ctrl_req, .dfi_lp_data_req, .dfi_lp_wakeup, .dfi_wrlvl_en,
      .dfi_wrlvl_strobe, .dfi_rdlvl_en, .dfi_rdlvl_gate_en,
      .dfi_rddata(c_rddata), .dfi_rddata_valid(c_rddata_valid), .dfi_alert_n(c_alert_n), .dfi_init_complete(c_init_complete),
      .dfi_ctrlupd_ack(c_ctrlupd_ack), .dfi_phyupd_req(c_phyupd_req), .dfi_phyupd_type(c_phyupd_type), .dfi_lp_ack(c_lp_ack),
      .dfi_wrlvl_resp(c_wrlvl_resp), .dfi_rdlvl_resp(c_rdlvl_resp), .dfi_err(c_err));
  end

  // pins
  assign ddr4_ck_t = ck_o;
  assign ddr4_ck_c = ~ck_o;
  assign ddr4_reset_n = reset_n_o;
  assign ddr4_cke = cke_o;
  assign ddr4_cs_n = cs_n_o;
  assign ddr4_act_n = act_n_o;
  assign ddr4_adr = a_o[16:0];
  assign ddr4_bg = bg_o;
  assign ddr4_ba = ba_o;
  assign ddr4_odt = odt_o;
  // per byte lane: write leveling moves a lane's DQS and data (the PHY's calibration engine, crates/ddr4-dfi/src/train.rs)
  // The classic waveform drives the pins until the training has given a bit a delay of its own (bit_wr_o): then DQ0..7 and DM_n are driven from
  // the early waveform through a transport delay per bit (wr_dly_o: the quarter clock the waveform was advanced by plus the bit's tap offset); the
  // read data comes back through the delay line of its bit (rd_dly_o), a delay of 0 is the net itself.
  generate for (genvar l = 0; l < LANES; l = l + 1) begin : g_lane
    assign ddr4_dqs_t[l] = dqs_oe[l] ? dqs_o[l] : 1'bz;
    assign ddr4_dqs_c[l] = dqs_oe[l] ? ~dqs_o[l] : 1'bz;
    for (genvar b = 0; b < 8; b = b + 1) begin : g_bit
      wire [15:0] wd = wr_dly_o[(l * 9 + b) * 16 +: 16];
      wire [15:0] rd = rd_dly_o[(l * 8 + b) * 16 +: 16];
      reg oe_q = 1'b0, v_q = 1'b0, r_q = 1'b0;
      always @(*) begin oe_q <= #(wd) dq_oe_e[l]; v_q <= #(wd) dq_e_o[8 * l + b]; end
      assign ddr4_dq[8 * l + b] = bit_wr_o ? (oe_q ? v_q : 1'bz) : (dq_oe[l] ? dq_o[8 * l + b] : 1'bz);
      always @(*) r_q <= #(rd) ddr4_dq[8 * l + b];
      assign dq_i[8 * l + b] = (rd == 16'd0) ? ddr4_dq[8 * l + b] : r_q;
    end
    begin : g_dm
      wire [15:0] wd = wr_dly_o[(l * 9 + 8) * 16 +: 16];
      reg oe_q = 1'b0, v_q = 1'b0;
      always @(*) begin oe_q <= #(wd) dq_oe_e[l]; v_q <= #(wd) dm_e_o[l]; end
      assign ddr4_dm_dbi_n[l] = bit_wr_o ? (oe_q ? v_q : 1'bz) : (dq_oe[l] ? dm_o[l] : 1'bz);
    end
  end endgenerate
  generate for (genvar k = 8 * LANES; k < 72; k = k + 1) begin : g_pad
    assign dq_i[k] = 1'b0;
  end endgenerate
endmodule
