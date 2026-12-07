// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// rtile_ref_sr: function-aware reference endpoint for the Intel R-tile Avalon-ST IP for PCI Express user interface (docs/ref/intel_rtile_ports.md, rules
// docs/ref/intel_rtile_rules.md): several physical functions and SR-IOV virtual functions, 128 / 256-bit data per segment (the x4 ports of a 4x4 bifurcation
// have 128). Written from scratch from the guide's port and rule tables (Intel/Altera 683501 v26.1.1); no vendor model, example design or IP file was used.
//
// The device is rtl/ptile_ref_sr (a context per function, one DMA engine, the register window at BAR0 + 0xF000, MSI-X tables, INTx per PF, FLR per PF and per VF,
// the CII window); this module is the R-TILE INTERFACE AROUND IT, the half of the application that differs between the tiles:
//  * RX: the R-tile's segments (hvalid / dvalid / pvalid, a TLP's slots in segment order) are queued slot by slot (256 slots) and handed to the device one slot per
//    cycle while it is ready. rx_st_ready is tied high: the buffer is protected by the credits this application grants (init / ack / update: 32 / 32 / 32 header and
//    64 / 32 / 128 data credits for P / NP / CPL, never more than the 256 slots hold) and returns the credits of a TLP when its last slot has left the queue;
//  * TX: the device's TLPs are queued slot by slot and sent in segment 0 only (a TLP starts there in every mode), one slot per cycle, valid only while tx_st_ready is
//    high (a TLP in progress pauses while it is low), and a TLP starts only when this application holds the credits the IP reported (one header credit, one data
//    credit per 16 bytes; infinite counters excepted); the IP's init is acknowledged;
//  * configuration: there is no tl_cfg. Every PF's configuration space is read byte by byte through the Hard IP reconfiguration interface (address [19:17] = PF
//    number): a capability-list walk, then a 17-byte sweep (Command, Device Control, Link Control, MSI, MSI-X control); the values are presented to the device as the tl_cfg
//    values it expects, and `cfg_sweeps` counts the rounds over all PFs: a DMA start and an interrupt wait for two complete rounds (the configuration read after the
//    request arrived is the one acted on). A VF's configuration is not read: as in rtl/ptile_ref_sr, the VFs' bus master and MSI-X enable are assumed set (CII = 0)
//    or followed through the CII (CII = 1) (the guide 3.2.1: the VF configuration is not directly available);
//  * FLR: the PF's flr_rcvd_pf_o pulse and the VF's flr_rcvd_vf_o pulse are what the device's edge detection reacts to; the answers are its one-cycle pulses.
// Faults: the device's own (+PTILE_FAULT=<n>, +PTILE_FAULT_PORT, +PTILE_FAULT_CTX: see rtl/ptile_ref_sr) and the interface's (+RTILE_FAULT=<n>, tools/rtile/faults.py):
// 2 valid while ready is low, 3 a pause inside a TLP, 24 / 25 reconfiguration reads dropped / pipelined, 26 / 27 RX credit initialisation faults (each run on
// the SR-IOV configuration ends with its rule: tools/rtile/faults.py); 28 a TX TLP sent without credits is implemented but never fires with the programs of tools/rtile (they
// do not exhaust the IP's grants): untested.
`timescale 1ps/1ps

module rtile_ref_sr #(
  parameter integer NSEG = 1,
  parameter integer SDW = 8,                 // data DWs per segment: 8 (256-bit), 4 (the x4 ports' 128-bit bus)
  parameter integer NPF = 1,
  parameter integer V0 = 0,
  parameter integer V1 = 0,
  parameter integer V2 = 0,
  parameter integer V3 = 0,
  parameter integer V4 = 0,
  parameter integer V5 = 0,
  parameter integer V6 = 0,
  parameter integer V7 = 0,
  parameter integer SPARSE = 0,              // see ptile_ref_sr: the VFs the application implements are S0..S15 (4096 pf + VF number)
  parameter integer S0 = -1, parameter integer S1 = -1, parameter integer S2 = -1, parameter integer S3 = -1,
  parameter integer S4 = -1, parameter integer S5 = -1, parameter integer S6 = -1, parameter integer S7 = -1,
  parameter integer S8 = -1, parameter integer S9 = -1, parameter integer S10 = -1, parameter integer S11 = -1,
  parameter integer S12 = -1, parameter integer S13 = -1, parameter integer S14 = -1, parameter integer S15 = -1,
  parameter integer MSIX_NV = 16,
  parameter integer MSIX_TBL_OFF = 32'hE000,
  parameter integer MSIX_PBA_OFF = 32'hF800,
  parameter integer CII = 0,
  parameter integer VSEC = 0,
  parameter integer PORTID = 0,
  parameter integer BIFW = 0,                // 1: a double-width bifurcated port (2x8w / 4x4w): a TLP may also start in segment 1 behind a TLP with data that ends in segment 0 (Tbl 60)
  parameter integer VFRD = 0                 // 1: after every round over the PFs, read the first DW of the configuration space of PF 0's first and last VF and of a VF beyond TotalVFs through hip_reconfig
) (
  input  wire clk,
  input  wire reset_status_n,
  input  wire link_up,
  // RX (from the IP)
  input  wire [NSEG*SDW*32-1:0] rx_st_data,
  input  wire [NSEG*128-1:0] rx_st_hdr,
  input  wire [NSEG*32-1:0]  rx_st_prefix,
  input  wire [NSEG-1:0]     rx_st_sop,
  input  wire [NSEG-1:0]     rx_st_eop,
  input  wire [NSEG-1:0]     rx_st_dvalid,
  input  wire [NSEG-1:0]     rx_st_hvalid,
  input  wire [NSEG-1:0]     rx_st_pvalid,
  input  wire [NSEG*(SDW == 8 ? 3 : 2)-1:0] rx_st_empty,
  input  wire [NSEG*3-1:0]   rx_st_bar,
  input  wire [NSEG*3-1:0]   rx_st_pfnum,
  input  wire [NSEG*11-1:0]  rx_st_vfnum,
  input  wire [NSEG-1:0]     rx_st_vfactive,
  output reg                 rx_st_ready,
  // TX (to the IP)
  output reg  [NSEG*SDW*32-1:0] tx_st_data,
  output reg  [NSEG*128-1:0] tx_st_hdr,
  output reg  [NSEG*32-1:0]  tx_st_tlp_prfx,
  output reg  [NSEG-1:0]     tx_st_sop,
  output reg  [NSEG-1:0]     tx_st_eop,
  output reg  [NSEG-1:0]     tx_st_dvalid,
  output reg  [NSEG-1:0]     tx_st_hvalid,
  output reg  [NSEG-1:0]     tx_st_pvalid,
  input  wire                tx_st_ready,
  // credits: RX (this application is the sink), TX (the IP is the sink)
  output reg  [2:0]  rx_hcrdt_update,
  output reg  [5:0]  rx_hcrdt_cnt,
  output reg  [2:0]  rx_hcrdt_init,
  input  wire [2:0]  rx_hcrdt_init_ack,
  output reg  [2:0]  rx_dcrdt_update,
  output reg  [11:0] rx_dcrdt_cnt,
  output reg  [2:0]  rx_dcrdt_init,
  input  wire [2:0]  rx_dcrdt_init_ack,
  input  wire [2:0]  tx_hcrdt_update,
  input  wire [5:0]  tx_hcrdt_cnt,
  input  wire [2:0]  tx_hcrdt_init,
  output wire [2:0]  tx_hcrdt_init_ack,
  input  wire [2:0]  tx_dcrdt_update,
  input  wire [11:0] tx_dcrdt_cnt,
  input  wire [2:0]  tx_dcrdt_init,
  output wire [2:0]  tx_dcrdt_init_ack,
  // Hard IP reconfiguration interface (Avalon-MM, 8-bit)
  output reg  [31:0] hip_address,
  output reg         hip_read,
  input  wire [7:0]  hip_readdata,
  input  wire        hip_readdatavalid,
  input  wire        hip_waitrequest,
  // interrupts, FLR
  output wire [7:0]  app_int,
  input  wire [7:0]  app_int_ready,
  input  wire [7:0]  flr_rcvd_pf,
  output wire [7:0]  flr_completed_pf,
  input  wire        flr_rcvd_vf,
  input  wire [2:0]  flr_rcvd_pf_num,
  input  wire [10:0] flr_rcvd_vf_num,
  output wire        flr_completed_vf,
  output wire [2:0]  flr_completed_pf_num,
  output wire [10:0] flr_completed_vf_num,
  // configuration intercept interface (CII = 1)
  input  wire        cii_req,
  input  wire [3:0]  cii_hdr_first_be,
  input  wire [2:0]  cii_func_num,
  input  wire        cii_wr_vf_active,
  input  wire [10:0] cii_vf_num,
  input  wire        cii_wr,
  input  wire [9:0]  cii_addr,
  input  wire [31:0] cii_dout,
  output wire        cii_override_en,
  output wire [31:0] cii_override_din,
  output wire        cii_halt
);
  localparam integer SW = SDW * 32;
  localparam integer EW = (SDW == 8) ? 3 : 2;

  integer FAULT, FPORT;
  initial begin
    if (!$value$plusargs("RTILE_FAULT=%d", FAULT)) FAULT = 0;
    if (!$value$plusargs("RTILE_FAULT_PORT=%d", FPORT)) FPORT = 0;
    if (FPORT != PORTID) FAULT = 0;   // a bifurcated IP: the fault is in the application of port +RTILE_FAULT_PORT (default 0) only
  end

  wire rst = ~reset_status_n | ~link_up;

  // ------------------------------------------------------------------ the device (rtl/ptile_ref_sr), one segment
  reg  [SW-1:0]  u_rx_data;
  reg  [127:0]   u_rx_hdr;
  reg            u_rx_sop, u_rx_eop, u_rx_valid;
  reg  [EW-1:0]  u_rx_empty;
  reg  [2:0]     u_rx_bar, u_rx_pf;
  reg            u_rx_vfa;
  reg  [10:0]    u_rx_vfn;
  wire           u_rx_ready;
  wire [SW-1:0]  u_tx_data;
  wire [127:0]   u_tx_hdr;
  wire [31:0]    u_tx_prfx;
  wire           u_tx_sop, u_tx_eop, u_tx_valid;
  reg            u_tx_ready;
  reg  [15:0]    tl_cfg_ctl;
  reg  [4:0]     tl_cfg_add;
  reg  [2:0]     tl_cfg_func;
  reg  [15:0]    cfg_sweeps;

  ptile_ref_sr #(.NSEG(1), .SDW(SDW), .NPF(NPF), .V0(V0), .V1(V1), .V2(V2), .V3(V3), .V4(V4), .V5(V5), .V6(V6), .V7(V7), .SPARSE(SPARSE), .S0(S0), .S1(S1), .S2(S2), .S3(S3), .S4(S4), .S5(S5), .S6(S6), .S7(S7), .S8(S8), .S9(S9), .S10(S10), .S11(S11), .S12(S12), .S13(S13), .S14(S14), .S15(S15),
                 .MSIX_NV(MSIX_NV), .MSIX_TBL_OFF(MSIX_TBL_OFF), .MSIX_PBA_OFF(MSIX_PBA_OFF),
                 .CII(CII), .VSEC(VSEC), .PORTID(PORTID), .CFGSYNC(1)) dev (
    .clk(clk), .reset_status_n(reset_status_n), .link_up(link_up),
    .rx_st_data(u_rx_data), .rx_st_hdr(u_rx_hdr), .rx_st_sop(u_rx_sop), .rx_st_eop(u_rx_eop), .rx_st_valid(u_rx_valid), .rx_st_empty(u_rx_empty),
    .rx_st_bar_range(u_rx_bar), .rx_st_func_num(u_rx_pf), .rx_st_vf_active(u_rx_vfa), .rx_st_vf_num(u_rx_vfn), .rx_st_ready(u_rx_ready),
    .tx_st_data(u_tx_data), .tx_st_hdr(u_tx_hdr), .tx_st_tlp_prfx(u_tx_prfx), .tx_st_sop(u_tx_sop), .tx_st_eop(u_tx_eop), .tx_st_valid(u_tx_valid),
    .tx_st_err(), .tx_st_ready(u_tx_ready),
    .tl_cfg_ctl(tl_cfg_ctl), .tl_cfg_add(tl_cfg_add), .tl_cfg_func(tl_cfg_func),
    .app_int(app_int), .flr_rcvd_pf(flr_rcvd_pf), .flr_completed_pf(flr_completed_pf),
    .flr_rcvd_vf(flr_rcvd_vf), .flr_rcvd_pf_num(flr_rcvd_pf_num), .flr_rcvd_vf_num(flr_rcvd_vf_num),
    .flr_completed_vf(flr_completed_vf), .flr_completed_pf_num(flr_completed_pf_num), .flr_completed_vf_num(flr_completed_vf_num),
    .cii_req(cii_req), .cii_hdr_first_be(cii_hdr_first_be), .cii_func_num(cii_func_num), .cii_wr_vf_active(cii_wr_vf_active), .cii_vf_num(cii_vf_num),
    .cii_wr(cii_wr), .cii_addr(cii_addr), .cii_dout(cii_dout),
    .cii_override_en(cii_override_en), .cii_override_din(cii_override_din), .cii_halt(cii_halt),
    .cfg_sweeps(cfg_sweeps)
  );

  // ------------------------------------------------------------------ RX: slot queue, credits
  localparam integer RXD = 256;
  reg [255:0] f_data [0:RXD-1];
  reg [127:0] f_hdr  [0:RXD-1];
  reg [7:0]   f_flag [0:RXD-1];   // {bar[2:0], empty[2:0], eop, sop}
  reg [14:0]  f_fn   [0:RXD-1];   // {vf_num[10:0], vf_active, pf[2:0]}
  reg [8:0]   f_wp, f_rp;
  wire [8:0]  f_cnt = f_wp - f_rp;
  integer s;
  reg [8:0] wp_v;
  reg [15:0] rx_cyc;
  // the credits of the TLP that leaves the queue
  reg         rel_ev;
  reg [1:0]   rel_cls;
  reg [10:0]  rel_dcr;
  reg [1:0]   x_cls;
  reg         x_hasdata;
  reg [10:0]  x_len;
  wire [2:0]  c_fmt = f_hdr[f_rp[7:0]][127:125];
  wire [4:0]  c_typ = f_hdr[f_rp[7:0]][124:120];
  wire [10:0] c_len = (f_hdr[f_rp[7:0]][105:96] == 10'd0) ? 11'd1024 : {1'b0, f_hdr[f_rp[7:0]][105:96]};
  wire        c_sop = f_flag[f_rp[7:0]][0];
  wire        c_eop = f_flag[f_rp[7:0]][1];
  wire [1:0]  c_cls = (c_typ == 5'b01010 || c_typ == 5'b01011) ? 2'd2 : ((c_typ == 5'b00000 && c_fmt[1]) || (c_typ[4:3] == 2'b10)) ? 2'd0 : 2'd1;
  wire        c_hasdata = c_fmt[1] && c_fmt != 3'b100;
  reg  [1:0]  e_cls;
  reg         e_hasdata;
  reg  [10:0] e_len;
  integer     ui;

  always @(posedge clk) begin
    rx_cyc <= rx_cyc + 16'd1;
    rx_st_ready <= 1'b1;   // tied high (683501 4.3.1.3)
    rel_ev <= 1'b0;
    u_rx_valid <= 1'b0;
    if (rst) begin
      f_wp <= 9'd0; f_rp <= 9'd0; rx_cyc <= 16'd0;
    end else begin
      wp_v = f_wp;
      for (s = 0; s < NSEG; s = s + 1) begin
        if (rx_st_hvalid[s] || rx_st_dvalid[s] || rx_st_pvalid[s]) begin
          f_data[wp_v[7:0]] <= 256'(rx_st_data[s*SW +: SW]);
          f_hdr[wp_v[7:0]]  <= rx_st_hdr[s*128 +: 128];
          f_flag[wp_v[7:0]] <= {rx_st_bar[s*3 +: 3], 3'(rx_st_empty[s*EW +: EW]), rx_st_eop[s], rx_st_sop[s]};
          f_fn[wp_v[7:0]]   <= {rx_st_vfnum[s*11 +: 11], rx_st_vfactive[s], rx_st_pfnum[s*3 +: 3]};
          wp_v = wp_v + 9'd1;
        end
      end
      f_wp <= wp_v;
      // hand one slot to the device while it is ready
      if (f_cnt != 9'd0 && u_rx_ready) begin
        u_rx_valid <= 1'b1;
        u_rx_data <= f_data[f_rp[7:0]][SW-1:0];
        u_rx_hdr <= f_hdr[f_rp[7:0]];
        u_rx_sop <= c_sop; u_rx_eop <= c_eop;
        u_rx_empty <= f_flag[f_rp[7:0]][1 + EW:2];
        u_rx_bar <= f_flag[f_rp[7:0]][7:5];
        u_rx_pf <= f_fn[f_rp[7:0]][2:0]; u_rx_vfa <= f_fn[f_rp[7:0]][3]; u_rx_vfn <= f_fn[f_rp[7:0]][14:4];
        f_rp <= f_rp + 9'd1;
        // a TLP leaves the queue at its last slot: its header and data credits go back (class: 0 posted, 1 non-posted, 2 completion)
        e_cls = c_sop ? c_cls : x_cls;
        e_hasdata = c_sop ? c_hasdata : x_hasdata;
        e_len = c_sop ? c_len : x_len;
        if (c_sop) begin x_cls <= c_cls; x_hasdata <= c_hasdata; x_len <= c_len; end
        if (c_eop) begin
          rel_ev <= 1'b1; rel_cls <= e_cls; rel_dcr <= e_hasdata ? (e_len + 11'd3) >> 2 : 11'd0;
        end
      end
    end
  end

  // RX credits: this application is the sink (as rtl/rtile_ref): init for the six counters at link-up, the grants as update cycles (header <= 3, data <= 15
  // per cycle), init dropped three cycles after the last update; afterwards every TLP that left the queue returns its credits.
  reg [15:0] g_r [0:5];
  reg [15:0] acc [0:5];
  reg [2:0]  rcr_s;
  reg [1:0]  gap_c;
  integer    ck;
  reg [15:0] mn;
  reg        any_left;
  always @(posedge clk) begin
    rx_hcrdt_update <= 3'b0; rx_dcrdt_update <= 3'b0; rx_hcrdt_cnt <= 6'h0; rx_dcrdt_cnt <= 12'h0;
    if (rst) begin
      rcr_s <= 3'd0; rx_hcrdt_init <= 3'b0; rx_dcrdt_init <= 3'b0; gap_c <= 2'd0;
      for (ck = 0; ck < 6; ck = ck + 1) begin acc[ck] <= 16'h0; g_r[ck] <= 16'h0; end
    end else begin
      case (rcr_s)
        3'd0: begin
          rx_hcrdt_init <= 3'b111; rx_dcrdt_init <= 3'b111;
          if (FAULT == 26) begin rx_hcrdt_update <= 3'b111; rx_hcrdt_cnt <= 6'b010101; rx_dcrdt_update <= 3'b111; rx_dcrdt_cnt <= 12'h111; end   // FAULT 26: updates in the cycle init is asserted, before init_ack
          g_r[0] <= 16'd32; g_r[1] <= 16'd32; g_r[2] <= 16'd32; g_r[3] <= 16'd64; g_r[4] <= 16'd32; g_r[5] <= 16'd128;
          rcr_s <= 3'd1;
        end
        3'd1: if (&{rx_hcrdt_init_ack, rx_dcrdt_init_ack}) rcr_s <= 3'd2;
        3'd2: begin
          any_left = 1'b0;
          for (ck = 0; ck < 6; ck = ck + 1) begin
            if (g_r[ck] != 16'd0) begin
              mn = (g_r[ck] < ((ck < 3) ? 16'd3 : 16'd15)) ? g_r[ck] : ((ck < 3) ? 16'd3 : 16'd15);
              if (ck < 3) begin rx_hcrdt_update[ck] <= 1'b1; rx_hcrdt_cnt[2*ck +: 2] <= mn[1:0]; end
              else begin rx_dcrdt_update[ck-3] <= 1'b1; rx_dcrdt_cnt[4*(ck-3) +: 4] <= mn[3:0]; end
              g_r[ck] <= g_r[ck] - mn;
              if (g_r[ck] != mn) any_left = 1'b1;
            end
          end
          if (!any_left) begin rcr_s <= 3'd3; gap_c <= 2'd0; end
        end
        3'd3: begin
          gap_c <= gap_c + 2'd1;
          if (gap_c == 2'd2 - ((FAULT == 27) ? 2'd2 : 2'd0)) begin rx_hcrdt_init <= 3'b0; rx_dcrdt_init <= 3'b0; rcr_s <= 3'd4; end   // FAULT 27: init drops right after the last update
        end
        default: begin
          for (ck = 0; ck < 6; ck = ck + 1) begin
            mn = (acc[ck] < ((ck < 3) ? 16'd3 : 16'd15)) ? acc[ck] : ((ck < 3) ? 16'd3 : 16'd15);
            if (rel_ev && ((ck < 3 && rel_cls == ck) || (ck >= 3 && rel_cls == ck - 3)))
              acc[ck] <= acc[ck] - mn + ((ck < 3) ? 16'd1 : {5'h0, rel_dcr});
            else acc[ck] <= acc[ck] - mn;
            if (mn != 16'd0) begin
              if (ck < 3) begin rx_hcrdt_update[ck] <= 1'b1; rx_hcrdt_cnt[2*ck +: 2] <= mn[1:0]; end
              else begin rx_dcrdt_update[ck-3] <= 1'b1; rx_dcrdt_cnt[4*(ck-3) +: 4] <= mn[3:0]; end
            end
          end
        end
      endcase
    end
  end

  // ------------------------------------------------------------------ TX: the device's slots, credits, ready
  // TX credits: the IP is the sink. The application acknowledges every init and adds up the grants; infinite = an update with count 0 during init.
  assign tx_hcrdt_init_ack = tx_hcrdt_init;
  assign tx_dcrdt_init_ack = tx_dcrdt_init;
  reg [31:0] tx_gr [0:5];
  reg [31:0] tx_cs [0:5];
  reg [5:0]  tx_inf;
  integer    tk;
  always @(posedge clk) begin
    if (rst) begin
      for (tk = 0; tk < 6; tk = tk + 1) tx_gr[tk] <= 32'h0;
      tx_inf <= 6'h0;
    end else begin
      for (tk = 0; tk < 3; tk = tk + 1) begin
        if (tx_hcrdt_update[tk]) begin
          tx_gr[tk] <= tx_gr[tk] + {30'h0, tx_hcrdt_cnt[2*tk +: 2]};
          if (tx_hcrdt_cnt[2*tk +: 2] == 2'd0 && tx_hcrdt_init[tk]) tx_inf[tk] <= 1'b1;
        end
        if (tx_dcrdt_update[tk]) begin
          tx_gr[3+tk] <= tx_gr[3+tk] + {28'h0, tx_dcrdt_cnt[4*tk +: 4]};
          if (tx_dcrdt_cnt[4*tk +: 4] == 4'd0 && tx_dcrdt_init[tk]) tx_inf[3+tk] <= 1'b1;
        end
      end
    end
  end

  // the device's TX slots (it sees tx_st_ready_o three cycles late, as on the P-tile: ready for it drops with margin)
  localparam integer TXD = 256;
  reg [255:0] t_data [0:TXD-1];
  reg [127:0] t_hdr  [0:TXD-1];
  reg [31:0]  t_prfx [0:TXD-1];
  reg [1:0]   t_flag [0:TXD-1];   // {eop, sop}
  reg [8:0]   t_wp, t_rp;
  wire [8:0]  t_cnt = t_wp - t_rp;
  wire [2:0]  h_fmt = t_hdr[t_rp[7:0]][127:125];
  wire [4:0]  h_typ = t_hdr[t_rp[7:0]][124:120];
  wire [10:0] h_len = (t_hdr[t_rp[7:0]][105:96] == 10'd0) ? 11'd1024 : {1'b0, t_hdr[t_rp[7:0]][105:96]};
  wire        h_sop = t_flag[t_rp[7:0]][0];
  wire        h_eop = t_flag[t_rp[7:0]][1];
  wire [1:0]  h_cls = (h_typ == 5'b01010 || h_typ == 5'b01011) ? 2'd2 : ((h_typ == 5'b00000 && h_fmt[1]) || (h_typ[4:3] == 2'b10)) ? 2'd0 : 2'd1;
  wire        h_hasdata = h_fmt[1] && h_fmt != 3'b100;
  wire [10:0] h_dc = h_hasdata ? (h_len + 11'd3) >> 2 : 11'd0;
  reg         e_open, e_data, gap_done;
  reg  [31:0] cs_v [0:5];
  reg  [8:0]  rp_v;
  reg         open_v, ed_v, c_ok, gap_v, prev_end;
  reg  [1:0]  sl_cls;
  wire [1:0]  h_cls_n = h_cls;
  // double-width bifurcated port: collect a few TLPs (at most 6 cycles) before sending, so that two TLPs are queued and the Tbl 60 starts in segment 1 occur
  reg  [3:0]  bw_wait;
  wire        bw_skip = (BIFW != 0) && !e_open && (9'(t_wp - t_rp) < 9'd3) && (bw_wait < 4'd6);
  integer     ci2, sg;
  reg  [127:0] hdr_v;
  reg  [2:0]  fmt_v;
  reg  [4:0]  typ_v;
  reg  [9:0]  len_v;
  reg  [10:0] dc_v;
  reg  [1:0]  cl_v;
  reg         hd_v;
  integer     ns_v;

  always @(posedge clk) begin
    u_tx_ready <= (t_cnt < 9'd192) && !rst;
    if (rst) begin
      bw_wait <= 4'd0; t_wp <= 9'd0; t_rp <= 9'd0; e_open <= 1'b0; e_data <= 1'b0; gap_done <= 1'b0;
      tx_st_dvalid <= {NSEG{1'b0}}; tx_st_hvalid <= {NSEG{1'b0}}; tx_st_pvalid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      tx_st_data <= {NSEG*SW{1'b0}}; tx_st_hdr <= {NSEG*128{1'b0}}; tx_st_tlp_prfx <= {NSEG*32{1'b0}};
      for (ci2 = 0; ci2 < 6; ci2 = ci2 + 1) tx_cs[ci2] <= 32'h0;
    end else begin
      if (u_tx_valid) begin
        t_data[t_wp[7:0]] <= 256'(u_tx_data);
        t_hdr[t_wp[7:0]] <= u_tx_hdr;
        t_prfx[t_wp[7:0]] <= u_tx_prfx;
        t_flag[t_wp[7:0]] <= {u_tx_eop, u_tx_sop};
        t_wp <= t_wp + 9'd1;
      end
      tx_st_dvalid <= {NSEG{1'b0}}; tx_st_hvalid <= {NSEG{1'b0}}; tx_st_pvalid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      tx_st_tlp_prfx <= {NSEG*32{1'b0}};
      if (t_cnt == 9'd0) bw_wait <= 4'd0;
      if ((tx_st_ready || FAULT == 2) && t_cnt != 9'd0 && bw_skip) bw_wait <= bw_wait + 4'd1;
      if ((tx_st_ready || FAULT == 2) && t_cnt != 9'd0 && !bw_skip) begin
        bw_wait <= 4'd0;   // FAULT 2: valid also while ready is low (with +RTILE_TX_STALL: for more than 16 cycles)
        rp_v = t_rp; open_v = e_open; ed_v = e_data; gap_v = 1'b0; prev_end = 1'b0;
        for (ci2 = 0; ci2 < 6; ci2 = ci2 + 1) cs_v[ci2] = tx_cs[ci2];
        // the slots of one TLP follow in segment order, then segment 0 of the next cycle; a TLP starts in segment 0 (and 2 of four) only
        for (sg = 0; sg < NSEG; sg = sg + 1) begin
          if (t_wp != rp_v) begin
            hdr_v = t_hdr[rp_v[7:0]];
            fmt_v = hdr_v[127:125]; typ_v = hdr_v[124:120]; len_v = hdr_v[105:96];
            hd_v = fmt_v[1] && fmt_v != 3'b100;
            cl_v = (typ_v == 5'b01010 || typ_v == 5'b01011) ? 2'd2 : ((typ_v == 5'b00000 && fmt_v[1]) || (typ_v[4:3] == 2'b10)) ? 2'd0 : 2'd1;
            dc_v = hd_v ? (((len_v == 10'd0) ? 11'd1024 : {1'b0, len_v}) + 11'd3) >> 2 : 11'd0;
            ns_v = hd_v ? ((((len_v == 10'd0) ? 1024 : int'(len_v)) + SDW - 1) / SDW) : 1;   // the slots of this TLP: it starts only when all of them are queued (the segments of a TLP follow without a gap)
            c_ok = 1'b0;
            if (open_v) begin
              // FAULT 3: a pause inside a TLP (one cycle without a valid segment)
              if (FAULT == 3 && !gap_done && !(sg == 0 && 1'b0)) begin gap_v = 1'b1; end
              else c_ok = 1'b1;
            end else if (t_flag[rp_v[7:0]][0] && (sg == 0 || (NSEG == 4 && sg == 2) || (BIFW != 0 && sg == 1 && ((prev_end && hd_v) || FAULT == 29))) && 9'(t_wp - rp_v) >= ns_v) begin   // FAULT 29: segment 1 starts a TLP whether or not segment 0 ended one (Tbl 60)
              // a TLP starts when the credits are there: one header credit and one per 16 bytes of data (an infinite counter always)
              if (FAULT == 28 || ((tx_inf[cl_v] || (tx_gr[cl_v] - cs_v[cl_v]) >= 32'd1) && (tx_inf[3 + cl_v] || (tx_gr[3 + cl_v] - cs_v[3 + cl_v]) >= {21'h0, dc_v}))) begin
                cs_v[cl_v] = cs_v[cl_v] + 32'd1; cs_v[3 + cl_v] = cs_v[3 + cl_v] + {21'h0, dc_v};
                ed_v = hd_v;
                c_ok = 1'b1;
              end
            end
            if (c_ok) begin
              tx_st_data[sg*SW +: SW] <= t_data[rp_v[7:0]][SW-1:0];
              tx_st_hdr[sg*128 +: 128] <= t_flag[rp_v[7:0]][0] ? t_hdr[rp_v[7:0]] : 128'h0;
              tx_st_tlp_prfx[sg*32 +: 32] <= t_flag[rp_v[7:0]][0] ? t_prfx[rp_v[7:0]] : 32'h0;
              tx_st_hvalid[sg] <= t_flag[rp_v[7:0]][0];
              tx_st_dvalid[sg] <= t_flag[rp_v[7:0]][0] ? hd_v : ed_v;
              tx_st_pvalid[sg] <= t_flag[rp_v[7:0]][0] && t_prfx[rp_v[7:0]] != 32'h0;
              tx_st_sop[sg] <= t_flag[rp_v[7:0]][0];
              tx_st_eop[sg] <= t_flag[rp_v[7:0]][1];
              prev_end = t_flag[rp_v[7:0]][1] && (t_flag[rp_v[7:0]][0] ? hd_v : ed_v);
              open_v = !t_flag[rp_v[7:0]][1];
              rp_v = rp_v + 9'd1;
            end
          end
        end
        t_rp <= rp_v; e_open <= open_v; e_data <= ed_v;
        for (ci2 = 0; ci2 < 6; ci2 = ci2 + 1) tx_cs[ci2] <= cs_v[ci2];
        if (gap_v) gap_done <= 1'b1;
        if (!open_v) gap_done <= 1'b0;
      end
    end
  end

  // ------------------------------------------------------------------ configuration read through the Hard IP reconfiguration interface
  // For each PF in turn (address [19:17]): a capability-list walk (0x34, then id / next of every capability) finds the PCI Express, MSI and MSI-X capabilities,
  // then 17 bytes are read (a sweep): Command, Device Control (MPS, MRRS), Link Control (RCB), MSI control / address / data, MSI-X control.
  reg [7:0]  cb [0:NPF*17-1];
  integer    cbi;
  initial for (cbi = 0; cbi < NPF*17; cbi = cbi + 1) cb[cbi] = 8'h0;
  reg [7:0]  pcie_off, msi_off, msix_off, cw_ptr, cw_id;
  // VF configuration reads through the Hard IP reconfiguration interface (address [31:21] VF number, [16] VF active, [19:17] PF): the shell serves a VF's space (an enabled VF; a VF that
  // is not enabled, or does not exist, reads 0; an enabled VF reads FFFF in the Vendor ID and its Device ID: SR-IOV spec); a probe line is printed when the first DW read of a target changes
  reg [10:0] rd_vfn;
  reg        rd_vfa;
  reg [2:0]  pr_t;
  reg [1:0]  pr_b;
  reg [31:0] pr_w;
  reg [31:0] pr_seen [0:3];
  integer    pr_i;
  initial for (pr_i = 0; pr_i < 4; pr_i = pr_i + 1) pr_seen[pr_i] = 32'h0;
  reg [3:0]  ctl_s;
  reg [4:0]  sw_i;
  reg [3:0]  walks;
  reg [2:0]  rf_pf;
  reg [1:0]  rc_s;
  reg        rcq_go, rcq_done, f24_done, f25_done;
  reg [7:0]  rcq_data;
  reg [15:0] rcq_addr;
  always @(posedge clk) begin
    rcq_done <= 1'b0;
    if (rst) begin
      ctl_s <= 4'd0; rc_s <= 2'd0; hip_read <= 1'b0; hip_address <= 32'h0; rcq_go <= 1'b0; sw_i <= 5'd0; walks <= 4'd0; cfg_sweeps <= 16'd0; rf_pf <= 3'd0;
      rd_vfn <= 11'h0; rd_vfa <= 1'b0; pr_t <= 3'd0; pr_b <= 2'd0;
      pcie_off <= 8'h0; msi_off <= 8'h0; msix_off <= 8'h0; f24_done <= 1'b0; f25_done <= 1'b0;
    end else begin
      // the read engine: S0 idle, S1 the request is held until waitrequest is low (accepted), S2 wait for the data
      case (rc_s)
        2'd0: if (rcq_go) begin hip_address <= {rd_vfn, 1'b0, rf_pf, rd_vfa, rcq_addr}; hip_read <= 1'b1; rcq_go <= 1'b0; rc_s <= 2'd1; end
        2'd1: if (hip_read && !hip_waitrequest) begin
          hip_read <= 1'b0; rc_s <= 2'd2;
          if (FAULT == 24 && !f24_done) begin hip_read <= 1'b1; f24_done <= 1'b1; end   // FAULT 24: a second read that is dropped while waitrequest is high
        end
        2'd2: begin
          if (FAULT == 24 && hip_read) hip_read <= 1'b0;
          if (FAULT == 25 && !f25_done && !hip_read && !hip_waitrequest && !hip_readdatavalid) begin hip_read <= 1'b1; f25_done <= 1'b1; end   // FAULT 25: a read before the data came back
          else if (FAULT == 25 && hip_read && !hip_waitrequest) hip_read <= 1'b0;
          if (hip_readdatavalid) begin rcq_data <= hip_readdata; rcq_done <= 1'b1; rc_s <= 2'd0; end
        end
        default: rc_s <= 2'd0;
      endcase
      // the controller
      case (ctl_s)
        4'd0: begin rcq_addr <= 16'h34; rcq_go <= 1'b1; ctl_s <= 4'd1; walks <= 4'd0; pcie_off <= 8'h0; msi_off <= 8'h0; msix_off <= 8'h0; end
        4'd1: if (rcq_done) begin
          cw_ptr <= rcq_data;
          if (rcq_data == 8'h0) begin ctl_s <= 4'd4; sw_i <= 5'd0; end
          else begin rcq_addr <= {8'h0, rcq_data}; rcq_go <= 1'b1; ctl_s <= 4'd2; end
        end
        4'd2: if (rcq_done) begin cw_id <= rcq_data; rcq_addr <= {8'h0, cw_ptr} + 16'd1; rcq_go <= 1'b1; ctl_s <= 4'd3; end
        4'd3: if (rcq_done) begin
          if (cw_id == 8'h10) pcie_off <= cw_ptr;
          if (cw_id == 8'h05) msi_off <= cw_ptr;
          if (cw_id == 8'h11) msix_off <= cw_ptr;
          walks <= walks + 4'd1;
          if (rcq_data == 8'h0 || walks == 4'd14) begin ctl_s <= 4'd4; sw_i <= 5'd0; end
          else begin cw_ptr <= rcq_data; rcq_addr <= {8'h0, rcq_data}; rcq_go <= 1'b1; ctl_s <= 4'd2; end
        end
        4'd4: begin   // a sweep item
          case (sw_i)
            5'd0:  rcq_addr <= 16'h04;
            5'd1:  rcq_addr <= {8'h0, pcie_off} + 16'd8;
            5'd2:  rcq_addr <= {8'h0, pcie_off} + 16'd9;
            5'd3:  rcq_addr <= {8'h0, pcie_off} + 16'd16;
            5'd16: rcq_addr <= {8'h0, msix_off} + 16'd3;
            default: rcq_addr <= {8'h0, msi_off} + {11'h0, sw_i} - 16'd2;   // items 4..15: the MSI capability bytes +2..+13
          endcase
          rcq_go <= 1'b1; ctl_s <= 4'd5;
        end
        4'd5: if (rcq_done) begin
          cb[rf_pf*17 + sw_i] <= rcq_data;
          if (sw_i == 5'd16) begin
            sw_i <= 5'd0; ctl_s <= 4'd0;
            if (rf_pf + 3'd1 >= NPF) begin rf_pf <= 3'd0; cfg_sweeps <= cfg_sweeps + 16'd1; if (VFRD != 0 && V0 > 0) ctl_s <= 4'd6; end else rf_pf <= rf_pf + 3'd1;
          end else begin sw_i <= sw_i + 5'd1; ctl_s <= 4'd4; end
        end
        4'd6: begin   // VF probe: targets VF 0 and VF 1 of PF 0, its last VF, and the VF just beyond TotalVFs
          rd_vfa <= 1'b1; rd_vfn <= (pr_t == 3'd0) ? 11'd0 : (pr_t == 3'd1) ? 11'd1 : (pr_t == 3'd2) ? 11'(V0 - 1) : 11'(V0);
          pr_b <= 2'd0; rcq_addr <= 16'h0; rcq_go <= 1'b1; ctl_s <= 4'd7;
        end
        4'd7: if (rcq_done) begin
          pr_w[8*pr_b +: 8] <= rcq_data;
          if (pr_b == 2'd3) ctl_s <= 4'd8;
          else begin pr_b <= pr_b + 2'd1; rcq_addr <= {14'h0, pr_b + 2'd1}; rcq_go <= 1'b1; end
        end
        4'd8: begin
          if (pr_w != pr_seen[pr_t]) begin
            $display("RTILE-REF: hip_reconfig VF probe (port %0d, pf 0, vf %0d, vf_active): configuration DW0 %08h (was %08h)", PORTID, rd_vfn, pr_w, pr_seen[pr_t]);
            pr_seen[pr_t] <= pr_w;
          end
          if (pr_t == 3'd3) begin pr_t <= 3'd0; rd_vfa <= 1'b0; rd_vfn <= 11'h0; ctl_s <= 4'd0; end
          else begin pr_t <= pr_t + 3'd1; ctl_s <= 4'd6; end
        end
        default: ctl_s <= 4'd0;
      endcase
    end
  end

  // the configuration as tl_cfg values (guide 683059 Tbl 74 layout, what rtl/ptile_ref_sr reads): every needed address of every PF in turn
  reg [3:0] ta;
  reg [2:0] tf;
  function [4:0] tla(input [3:0] a);
    case (a)
      4'd0: tla = 5'd0;
      4'd1: tla = 5'd2;
      4'd2: tla = 5'd6;
      4'd3: tla = 5'd7;
      4'd4: tla = 5'd8;
      4'd5: tla = 5'd9;
      4'd6: tla = 5'd12;
      default: tla = 5'd13;
    endcase
  endfunction
  function [15:0] tlv(input [2:0] pf, input [3:0] a);
    integer bb;
    begin
      bb = pf * 17;
      case (a)
        4'd0: tlv = {8'h0, cb[bb][2], 1'b0, cb[bb+2][6:4], cb[bb+1][7:5]};   // bus master [7], MRRS [5:3], MPS [2:0]
        4'd1: tlv = {1'b0, cb[bb+3][3], 14'h0};                                // RCB [14]
        4'd2: tlv = {cb[bb+7], cb[bb+6]};                                      // MSI address [15:0]
        4'd3: tlv = {cb[bb+9], cb[bb+8]};
        4'd4: tlv = {cb[bb+11], cb[bb+10]};
        4'd5: tlv = {cb[bb+13], cb[bb+12]};
        4'd6: tlv = {9'h0, cb[bb+16][6], cb[bb+16][7], cb[bb+4][6:4], cb[bb+5][7], cb[bb+4][0]};   // MSI enable [0], 64-bit [1], MME [4:2], MSI-X enable [5], mask [6]
        default: tlv = {cb[bb+15], cb[bb+14]};                                 // MSI data
      endcase
    end
  endfunction
  always @(posedge clk) begin
    if (rst) begin ta <= 4'd0; tf <= 3'd0; end
    else begin
      ta <= (ta == 4'd7) ? 4'd0 : ta + 4'd1;
      if (ta == 4'd7) tf <= (tf + 3'd1 >= NPF) ? 3'd0 : tf + 3'd1;
    end
    tl_cfg_func <= tf; tl_cfg_add <= tla(ta); tl_cfg_ctl <= tlv(tf, ta);
  end
endmodule
