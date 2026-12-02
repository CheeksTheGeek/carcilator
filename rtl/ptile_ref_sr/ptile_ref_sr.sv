// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// ptile_ref_sr: function-aware reference endpoint for the Intel P-tile Avalon-ST IP for PCI Express user interface (docs/ref/intel_ptile_ports.md,
// rules docs/ref/intel_ptile_rules.md): several physical functions and SR-IOV virtual functions, 128 / 256 / 512-bit data (NSEG segments of SDW
// data DWs). Written from scratch from the guide's port and rule tables (Intel/Altera 683059 v26.1.1); no vendor model, example design or IP file
// was used. A SIMULATION reference (BAR RAMs are read and written a segment per cycle).
//
// The same device as rtl/ptile_ref (and rtl/pcie4_ref_ep), once per FUNCTION CONTEXT: contexts 0..NPF-1 are the PFs, then the VFs of PF 0, of PF 1,
// ... (V0..V3 VFs). Each context has its own BAR0 (64 KiB RAM, register window at 0xF000, MSI-X table at MSIX_TBL_OFF, PBA at MSIX_PBA_OFF), its own
// registers (SRC_LO SRC_HI LEN DST_OFFSET / CTRL STATUS IRQ_CTRL IRQ_STATUS as in ptile_ref) and its own DMA; one DMA engine serves the contexts that have
// a GO pending, lowest first. What is specific to the function-aware shape:
//  * RX: rx_st_func_num_o / rx_st_vf_active_o / rx_st_vf_num_o (with sop) pick the context; a completion must name the context whose DMA it belongs to
//    (error code 8 otherwise);
//  * TX: tx_st_hdr_i[95:80] = {vf_num, vf_active, func_num} of the context that sends (the IP supplies bus / device number): completions of a PIO read,
//    the DMA's requests and write-back, the MSI / MSI-X message;
//  * the PFs' configuration comes from tl_cfg (tl_cfg_func_o selects the PF: command, MPS / MRRS from PF 0); a VF's configuration space is NOT visible
//    there (guide 3.2.1.2): without the configuration intercept interface (CII = 0) this application assumes a VF's bus master and MSI-X enable are set,
//    with CII = 1 it follows the VF's configuration writes it sees on cii_*;
//  * INTx: app_int_i[pf] of a PF context; VFs interrupt through MSI-X only;
//  * FLR: flr_rcvd_pf_o[pf] (level) resets the PF and its VFs, flr_rcvd_vf_o (pulse with pf_num / vf_num) the VF; the answer is flr_completed_pf_i[pf] /
//    flr_completed_vf_i with the numbers, one cycle, the cycle after.
// Port names are the IP's without the p<n>_ prefix, directions reversed.
`timescale 1ps/1ps

module ptile_ref_sr #(
  parameter integer NSEG = 1,
  parameter integer SDW = 8,                 // data DWs per segment: 8 (256-bit), 4 (the x4 core's 128-bit bus)
  parameter integer NPF = 1,
  parameter integer V0 = 0,
  parameter integer V1 = 0,
  parameter integer V2 = 0,
  parameter integer V3 = 0,
  parameter integer V4 = 0,
  parameter integer V5 = 0,
  parameter integer V6 = 0,
  parameter integer V7 = 0,
  parameter integer SPARSE = 0,              // 1: the VFs the application implements are the ones named by S0..S15 (a context each: 4096 pf + VF number, -1 = unused), whatever V0..V7 say: a device with 2048 VFs (guide: 8 PFs, 2K VFs) cannot have a 64 KiB RAM per VF, the application is the device behind the VFs the test touches
  parameter integer S0 = -1, parameter integer S1 = -1, parameter integer S2 = -1, parameter integer S3 = -1,
  parameter integer S4 = -1, parameter integer S5 = -1, parameter integer S6 = -1, parameter integer S7 = -1,
  parameter integer S8 = -1, parameter integer S9 = -1, parameter integer S10 = -1, parameter integer S11 = -1,
  parameter integer S12 = -1, parameter integer S13 = -1, parameter integer S14 = -1, parameter integer S15 = -1,
  parameter integer MSIX_NV = 16,
  parameter integer MSIX_TBL_OFF = 32'hE000,
  parameter integer MSIX_PBA_OFF = 32'hF800,
  parameter integer CII = 0,                 // 1: follow the VFs' configuration through the CII
  parameter integer VSEC = 0,                // 1: implement the Intel VSEC register window (config 0xD00..0xD3F) through the CII
  parameter integer PORTID = 0,              // the port of a bifurcated IP this application serves: +PTILE_FAULT applies to port +PTILE_FAULT_PORT (default 0) only
  parameter integer CFGSYNC = 0              // 1: the configuration is not tl_cfg but reads of the R-tile's Hard IP reconfiguration interface (rtl/rtile_ref_sr): wait for cfg_sweeps instead of a fixed time
) (
  input  wire clk,
  input  wire reset_status_n,
  input  wire link_up,
  // RX (from the IP)
  input  wire [NSEG*SDW*32-1:0] rx_st_data,
  input  wire [NSEG*128-1:0] rx_st_hdr,
  input  wire [NSEG-1:0]     rx_st_sop,
  input  wire [NSEG-1:0]     rx_st_eop,
  input  wire [NSEG-1:0]     rx_st_valid,
  input  wire [NSEG*(SDW == 8 ? 3 : 2)-1:0] rx_st_empty,
  input  wire [NSEG*3-1:0]   rx_st_bar_range,
  input  wire [NSEG*3-1:0]   rx_st_func_num,
  input  wire [NSEG-1:0]     rx_st_vf_active,
  input  wire [NSEG*11-1:0]  rx_st_vf_num,
  output reg                 rx_st_ready,
  // TX (to the IP)
  output reg  [NSEG*SDW*32-1:0] tx_st_data,
  output reg  [NSEG*128-1:0] tx_st_hdr,
  output reg  [NSEG*32-1:0]  tx_st_tlp_prfx,
  output reg  [NSEG-1:0]     tx_st_sop,
  output reg  [NSEG-1:0]     tx_st_eop,
  output reg  [NSEG-1:0]     tx_st_valid,
  output wire [NSEG-1:0]     tx_st_err,
  input  wire                tx_st_ready,
  // configuration output
  input  wire [15:0] tl_cfg_ctl,
  input  wire [4:0]  tl_cfg_add,
  input  wire [2:0]  tl_cfg_func,
  // interrupts, FLR
  output reg  [7:0]  app_int,
  input  wire [7:0]  flr_rcvd_pf,
  output reg  [7:0]  flr_completed_pf,
  input  wire        flr_rcvd_vf,
  input  wire [2:0]  flr_rcvd_pf_num,
  input  wire [10:0] flr_rcvd_vf_num,
  output reg         flr_completed_vf,
  output reg  [2:0]  flr_completed_pf_num,
  output reg  [10:0] flr_completed_vf_num,
  // configuration intercept interface (CII = 1)
  input  wire        cii_req,
  input  wire [3:0]  cii_hdr_first_be,
  input  wire [2:0]  cii_func_num,
  input  wire        cii_wr_vf_active,
  input  wire [10:0] cii_vf_num,
  input  wire        cii_wr,
  input  wire [9:0]  cii_addr,
  input  wire [31:0] cii_dout,
  output reg         cii_override_en,
  output reg  [31:0] cii_override_din,
  output reg         cii_halt,
  // complete reads of every PF's configuration so far (CFGSYNC = 1)
  input  wire [15:0] cfg_sweeps = 16'h0
);
  function integer sval(input integer k);
    case (k)
      0: sval = S0; 1: sval = S1; 2: sval = S2; 3: sval = S3; 4: sval = S4; 5: sval = S5; 6: sval = S6; 7: sval = S7;
      8: sval = S8; 9: sval = S9; 10: sval = S10; 11: sval = S11; 12: sval = S12; 13: sval = S13; 14: sval = S14; 15: sval = S15;
      default: sval = -1;
    endcase
  endfunction
  function integer snum(input integer dummy);
    integer q;
    begin
      snum = 0;
      for (q = 0; q < 16; q = q + 1) if (sval(q) >= 0) snum = snum + 1;
    end
  endfunction
  // sparse: the last context is a sink for a VF the application does not implement (nothing in the test addresses one)
  localparam integer NV = (SPARSE != 0) ? snum(0) + 1 : V0 + V1 + V2 + V3 + V4 + V5 + V6 + V7;
  localparam integer NCTX = NPF + NV;
  localparam integer EW = (SDW == 8) ? 3 : 2;
  localparam integer SW = SDW * 32;
  localparam integer IRQW = 30 * NPF + 20;   // tl_cfg sweeps every PF: wait one and a half sweeps before the enable / mask bits are looked at

  // fault injection for the checker tests (+PTILE_FAULT=<n>, tools/ptile/faults.py); 0 = a correct application
  integer FAULT, FPORT;
  initial begin
    if (!$value$plusargs("PTILE_FAULT=%d", FAULT)) FAULT = 0;
    if (!$value$plusargs("PTILE_FAULT_PORT=%d", FPORT)) FPORT = 0;
    if (FPORT != PORTID) FAULT = 0;
  end
  // a fault 20..23 targets this context (default: the first VF)
  integer FCTX;
  initial if (!$value$plusargs("PTILE_FAULT_CTX=%d", FCTX)) FCTX = NPF;

  assign tx_st_err = {NSEG{1'b0}};
  integer WIDE, PREFIX;
  initial begin
    if (!$value$plusargs("PTILE_WIDE_TAGS=%d", WIDE)) WIDE = 0;
    if (!$value$plusargs("PTILE_PREFIX=%d", PREFIX)) PREFIX = 0;
    tx_st_tlp_prfx = {NSEG*32{1'b0}};
  end

  wire rst = ~reset_status_n | ~link_up;

  // ------------------------------------------------------------------ function contexts
  function integer vcount(input integer p);
    case (p)
      0: vcount = V0; 1: vcount = V1; 2: vcount = V2; 3: vcount = V3;
      4: vcount = V4; 5: vcount = V5; 6: vcount = V6; 7: vcount = V7;
      default: vcount = 0;
    endcase
  endfunction
  // the first VF context of PF p (the VF contexts follow the PF contexts, PF 0's VFs first)
  function integer vbase(input integer p);
    integer q;
    begin
      vbase = NPF;
      for (q = 0; q < p; q = q + 1) vbase = vbase + vcount(q);
    end
  endfunction
  function [7:0] ctx_pf(input [7:0] c);
    integer p;
    begin
      ctx_pf = c;
      if (int'(c) >= NPF) begin
        ctx_pf = 8'd0;
        if (SPARSE != 0) begin
          if (int'(c) - NPF < 16 && sval(int'(c) - NPF) >= 0) ctx_pf = 8'(sval(int'(c) - NPF) / 4096);
        end else
          for (p = 0; p < 8; p = p + 1) if (int'(c) >= vbase(p) && int'(c) < vbase(p) + vcount(p)) ctx_pf = 8'(p);
      end
    end
  endfunction
  function [11:0] ctx_vf(input [7:0] c);
    reg [7:0] p;
    begin
      p = ctx_pf(c);
      if (int'(c) < NPF) ctx_vf = 12'd0;
      else if (SPARSE != 0) ctx_vf = (int'(c) - NPF < 16 && sval(int'(c) - NPF) >= 0) ? 12'(sval(int'(c) - NPF) % 4096) : 12'd0;
      else ctx_vf = 12'(int'(c) - vbase(int'(p)));
    end
  endfunction
  // the context a (PF, vf_active, VF number) names
  function [7:0] ctx_of(input [2:0] pf, input vfa, input [10:0] vf);
    integer q;
    begin
      if (!vfa) ctx_of = {5'b0, pf};
      else if (SPARSE != 0) begin
        ctx_of = 8'(NCTX - 1);
        for (q = 15; q >= 0; q = q - 1) if (sval(q) == int'(pf) * 4096 + int'(vf)) ctx_of = 8'(NPF + q);
      end else ctx_of = 8'(vbase(int'(pf)) + int'(vf));
    end
  endfunction
  // tx_st_hdr_i[95:80] of a context: {vf_num[11:0], vf_active, func_num[2:0]}
  function [15:0] ctx_id(input [7:0] c);
    reg [7:0] p;
    begin
      p = ctx_pf(c);
      ctx_id = {ctx_vf(c), (c >= NPF) ? 1'b1 : 1'b0, p[2:0]};
    end
  endfunction

  // ------------------------------------------------------------------ memories and registers
  reg [31:0] ram [0:NCTX*16384-1];
  integer ri;
  initial for (ri = 0; ri < NCTX*16384; ri = ri + 1) ram[ri] = 32'h0;

  reg [15:0] cfgv [0:255];   // tl_cfg values by {function, address}
  integer ci;
  initial for (ci = 0; ci < 256; ci = ci + 1) cfgv[ci] = 16'h0;
  always @(posedge clk) cfgv[{tl_cfg_func, tl_cfg_add}] <= tl_cfg_ctl;

  function [15:0] cfv(input [2:0] pf, input [4:0] add);
    cfv = cfgv[{pf, add}];
  endfunction

  wire [12:0] mps_b  = 13'd128 << cfgv[0][2:0];
  wire [12:0] mrrs_b = 13'd128 << cfgv[0][5:3];
  wire [12:0] rcb_b  = cfgv[2][14] ? 13'd128 : 13'd64;

  localparam [13:0] REG0 = 14'h3C00;     // dword index of 0xF000
  localparam [13:0] PBA0 = MSIX_PBA_OFF / 4;
  localparam [13:0] TBL0 = MSIX_TBL_OFF / 4;
  reg [31:0]  r_src_lo [0:NCTX-1];
  reg [31:0]  r_src_hi [0:NCTX-1];
  reg [31:0]  r_len    [0:NCTX-1];
  reg [31:0]  r_dst    [0:NCTX-1];
  reg [31:0]  r_irq    [0:NCTX-1];
  reg [3:0]   st_ec    [0:NCTX-1];
  reg [NCTX-1:0] st_done, st_err, st_busy, st_msifail, irq_status, go_pend, dead;
  reg [NCTX-1:0] vf_bme, vf_mxen, vf_mxmask;   // a VF's command / MSI-X state as this application knows it
  reg [NCTX*256-1:0] pba;
  // VSEC register window (CII): 16 DWs
  reg [31:0] vsec [0:15];
  integer vi;
  initial for (vi = 0; vi < 16; vi = vi + 1) vsec[vi] = 32'h0;
  initial begin vf_bme = {NCTX{CII == 0}}; vf_mxen = {NCTX{CII == 0}}; vf_mxmask = {NCTX{1'b0}}; end

  // per-context views of the configuration
  function bme_of(input [7:0] c);
    reg [7:0] p;
    begin p = ctx_pf(c); bme_of = (c < NPF) ? cfv(p[2:0], 5'd0) >> 7 & 1'b1 : vf_bme[c]; end
  endfunction
  function mxen_of(input [7:0] c);
    reg [7:0] p;
    begin p = ctx_pf(c); mxen_of = (c < NPF) ? cfv(p[2:0], 5'd12) >> 5 & 1'b1 : vf_mxen[c]; end
  endfunction
  function mxmask_of(input [7:0] c);
    reg [7:0] p;
    begin p = ctx_pf(c); mxmask_of = (c < NPF) ? cfv(p[2:0], 5'd12) >> 6 & 1'b1 : vf_mxmask[c]; end
  endfunction

  function [31:0] dw0(input [2:0] fmt, input [4:0] ty, input [9:0] len);
    dw0 = {fmt, ty, 14'h0, len};
  endfunction
  function [2:0] lo_of(input [3:0] be);
    lo_of = be[0] ? 3'd0 : be[1] ? 3'd1 : be[2] ? 3'd2 : 3'd3;
  endfunction
  function [2:0] hi_of(input [3:0] be);
    hi_of = be[3] ? 3'd3 : be[2] ? 3'd2 : be[1] ? 3'd1 : 3'd0;
  endfunction
  function [12:0] req_bytes(input [10:0] ndw, input [3:0] fbe, input [3:0] lbe);
    if (ndw == 11'd1) req_bytes = (fbe == 4'h0) ? 13'd1 : {10'd0, hi_of(fbe)} - {10'd0, lo_of(fbe)} + 13'd1;
    else req_bytes = {ndw, 2'b00} - {10'd0, lo_of(fbe)} - (13'd3 - {10'd0, hi_of(lbe)});
  endfunction
  function [31:0] be_merge(input [31:0] old, input [31:0] nw, input [3:0] be);
    be_merge = {be[3] ? nw[31:24] : old[31:24], be[2] ? nw[23:16] : old[23:16], be[1] ? nw[15:8] : old[15:8], be[0] ? nw[7:0] : old[7:0]};
  endfunction
  // PIO view of a context's BAR0 dword: the register window and the PBA overlay the RAM
  function [31:0] pio_view(input [7:0] c, input [13:0] i);
    if (i >= REG0 && i < REG0 + 14'd16) begin
      case (i - REG0)
        14'd0: pio_view = r_src_lo[c];
        14'd1: pio_view = r_src_hi[c];
        14'd2: pio_view = r_len[c];
        14'd3: pio_view = r_dst[c];
        14'd5: pio_view = {24'h0, st_ec[c], st_msifail[c], st_busy[c], st_err[c], st_done[c]};
        14'd6: pio_view = r_irq[c];
        14'd7: pio_view = {31'h0, irq_status[c]};
        default: pio_view = 32'h0;
      endcase
    end else if (PBA0 != 0 && i >= PBA0 && i < PBA0 + 14'd8) pio_view = pba[c*256 + 32*(i - PBA0) +: 32];
    else pio_view = ram[c*16384 + i];
  endfunction

  // ------------------------------------------------------------------ RX slot FIFO
  localparam integer RXD = 256;
  reg [255:0] f_data [0:RXD-1];
  reg [127:0] f_hdr  [0:RXD-1];
  reg [8:0]   f_flag [0:RXD-1];   // {bar[2:0], empty[2:0], eop, sop, 0}
  reg [7:0]   f_ctx  [0:RXD-1];
  reg [8:0]   f_wp, f_rp;
  wire [8:0]  f_cnt = f_wp - f_rp;

  integer s;
  reg [8:0] wp_v;
  always @(posedge clk) begin
    if (rst) begin
      f_wp <= 9'd0;
      rx_st_ready <= 1'b0;
    end else begin
      wp_v = f_wp;
      for (s = 0; s < NSEG; s = s + 1) begin
        if (rx_st_valid[s]) begin
          f_data[wp_v[7:0]] <= 256'(rx_st_data[s*SW +: SW]);
          f_hdr[wp_v[7:0]]  <= rx_st_hdr[s*128 +: 128];
          f_flag[wp_v[7:0]] <= {rx_st_bar_range[s*3 +: 3], 3'(rx_st_empty[s*EW +: EW]), rx_st_eop[s], rx_st_sop[s], 1'b0};
          f_ctx[wp_v[7:0]]  <= ctx_of(rx_st_func_num[s*3 +: 3], rx_st_vf_active[s], rx_st_vf_num[s*11 +: 11]);
          wp_v = wp_v + 9'd1;
        end
      end
      f_wp <= wp_v;
      rx_st_ready <= (wp_v - f_rp) < 9'd64;
    end
  end

  // ------------------------------------------------------------------ TX op FIFO (one TLP per op)
  // kind 0 header only, 1 data from raw RAM (DMA write-back), 2 one immediate DW (MSI), 3 data from the PIO view (read completion)
  localparam integer OPD = 32;
  reg [1:0]   o_kind [0:OPD-1];
  reg [127:0] o_hdr  [0:OPD-1];
  reg [13:0]  o_idx  [0:OPD-1];
  reg [10:0]  o_ndw  [0:OPD-1];
  reg [31:0]  o_imm  [0:OPD-1];
  reg [7:0]   o_ctx  [0:OPD-1];
  reg [5:0]   o_wp, o_rp;
  wire [5:0]  o_cnt = o_wp - o_rp;
  wire        o_room = o_cnt < 6'd28;
  reg         pushed;
  task automatic push(input [1:0] kind, input [127:0] hdr, input [13:0] idx, input [10:0] ndw, input [31:0] imm, input [7:0] ctx);
    begin
      o_kind[o_wp[4:0]] <= kind;
      o_hdr[o_wp[4:0]]  <= hdr;
      o_idx[o_wp[4:0]]  <= idx;
      o_ndw[o_wp[4:0]]  <= ndw;
      o_imm[o_wp[4:0]]  <= imm;
      o_ctx[o_wp[4:0]]  <= ctx;
      o_wp <= o_wp + 6'd1;
      pushed = 1'b1;
    end
  endtask

  // ------------------------------------------------------------------ RX processor: one slot per cycle
  localparam [1:0] K_IGN = 2'd0, K_MWR = 2'd1, K_CPL = 2'd2, K_MRD = 2'd3;
  reg [63:0] q_addr [0:7];
  reg [10:0] q_ndw  [0:7];
  reg [3:0]  q_fbe  [0:7];
  reg [3:0]  q_lbe  [0:7];
  reg [7:0]  q_tag  [0:7];
  reg [15:0] q_rid  [0:7];
  reg [7:0]  q_ctx  [0:7];
  reg [3:0]  q_wp, q_rp;
  wire       q_room = (q_wp - q_rp) < 4'd7;

  reg [13:0] tg_ptr [0:31];
  reg [10:0] tg_rem [0:31];
  reg [31:0] tg_act;

  reg [1:0]  x_kind;
  reg        x_open;
  reg [63:0] x_addr;
  reg [10:0] x_len, x_dwi;
  reg [3:0]  x_fbe, x_lbe;
  reg [4:0]  x_tag;
  reg [11:0] x_bc;
  reg [7:0]  x_ctx;

  reg        go_pulse, clr_done, clr_err, clr_msifail, clr_irq;
  reg [7:0]  pulse_ctx;
  reg        err_set;
  reg [3:0]  err_code;
  reg        cpl_end;
  reg [4:0]  cpl_end_tag;
  reg [11:0] cpl_end_bc;
  reg [10:0] cpl_end_len;

  reg [7:0]  d_ctx;            // the context the DMA engine is serving

  wire [255:0] cur_data = f_data[f_rp[7:0]];
  wire [127:0] cur_hdr  = f_hdr[f_rp[7:0]];
  wire [8:0]   cur_flag = f_flag[f_rp[7:0]];
  wire [7:0]   cur_ctx  = f_ctx[f_rp[7:0]];
  wire         cur_sop = cur_flag[1];
  wire         cur_eop = cur_flag[2];
  wire [2:0]   cur_empty = cur_flag[5:3];
  wire [2:0]   cur_bar = cur_flag[8:6];
  wire [2:0]   h_fmt = cur_hdr[127:125];
  wire [4:0]   h_type = cur_hdr[124:120];
  wire [10:0]  h_len = (cur_hdr[105:96] == 10'd0) ? 11'd1024 : {1'b0, cur_hdr[105:96]};
  wire [63:0]  h_addr = h_fmt[0] ? {cur_hdr[63:32], cur_hdr[31:0]} : {32'h0, cur_hdr[63:32]};
  wire [1:0]   h_kind = (h_type == 5'b00000 && cur_bar == 3'd0) ? (h_fmt[1] ? K_MWR : K_MRD) :
                        (h_type == 5'b01010) ? K_CPL : K_IGN;
  wire [1:0]   e_kind = cur_sop ? h_kind : x_kind;
  wire [63:0]  e_addr = cur_sop ? h_addr : x_addr;
  wire [10:0]  e_len  = cur_sop ? h_len : x_len;
  wire [10:0]  e_dwi  = cur_sop ? 11'd0 : x_dwi;
  wire [3:0]   e_fbe  = cur_sop ? cur_hdr[67:64] : x_fbe;
  wire [3:0]   e_lbe  = cur_sop ? cur_hdr[71:68] : x_lbe;
  wire [4:0]   e_tag  = cur_sop ? cur_hdr[44:40] : x_tag;
  wire [7:0]   e_ctx  = cur_sop ? cur_ctx : x_ctx;
  wire         has_slot = (f_cnt != 9'd0);
  wire         take = has_slot && !(cur_sop && h_kind == K_MRD && !h_fmt[1] && !q_room);
  wire [10:0]  nvalid = cur_eop ? (SDW - {8'd0, cur_empty}) : SDW;
  wire         has_data = (e_kind == K_MWR) || (e_kind == K_CPL && (cur_sop ? h_fmt[1] : (x_open)));

  integer k;
  reg [13:0] widx;
  reg [13:0] idx_v;
  reg [3:0]  wbe;
  reg [31:0] dwv;
  reg [13:0] ptr_v;
  reg [10:0] rem_v;

  always @(posedge clk) begin
    go_pulse <= 1'b0; clr_done <= 1'b0; clr_err <= 1'b0; clr_msifail <= 1'b0; clr_irq <= 1'b0;
    err_set <= 1'b0; cpl_end <= 1'b0;
    if (rst) begin
      f_rp <= 9'd0; x_open <= 1'b0; q_wp <= 4'd0; x_kind <= K_IGN; x_ctx <= 8'd0;
    end else if (take) begin
      f_rp <= f_rp + 9'd1;
      if (cur_sop) begin
        x_kind <= h_kind; x_addr <= h_addr; x_len <= h_len; x_fbe <= cur_hdr[67:64]; x_lbe <= cur_hdr[71:68];
        x_tag <= cur_hdr[44:40]; x_bc <= cur_hdr[75:64]; x_ctx <= cur_ctx;
        x_open <= !cur_eop; x_dwi <= 11'd0;
        if (h_kind == K_MRD) begin
          q_addr[q_wp[2:0]] <= h_addr; q_ndw[q_wp[2:0]] <= h_len;
          q_fbe[q_wp[2:0]] <= cur_hdr[67:64]; q_lbe[q_wp[2:0]] <= cur_hdr[71:68];
          q_tag[q_wp[2:0]] <= cur_hdr[79:72]; q_rid[q_wp[2:0]] <= cur_hdr[95:80]; q_ctx[q_wp[2:0]] <= cur_ctx;
          q_wp <= q_wp + 4'd1;
        end
        if (h_kind == K_CPL) begin
          if (!tg_act[cur_hdr[44:40]]) begin err_set <= 1'b1; err_code <= 4'h6; end
          else if (cur_ctx != d_ctx) begin err_set <= 1'b1; err_code <= 4'h8; end   // a completion for another function's request
          else if ((WIDE == 1 && !cur_hdr[115]) || (WIDE == 2 && !cur_hdr[119])) begin err_set <= 1'b1; err_code <= 4'h7; end
          else if (cur_hdr[79:77] != 3'b000) begin err_set <= 1'b1; err_code <= 4'h1; end
        end
      end else begin
        x_open <= !cur_eop;
      end
      x_dwi <= e_dwi + nvalid;
      // ---- data DWs of this slot
      if (e_kind == K_MWR) begin
        for (k = 0; k < SDW; k = k + 1) begin
          if (k < nvalid) begin
            idx_v = {3'b0, e_dwi} + k[13:0];
            widx = e_addr[15:2] + idx_v;
            wbe = (idx_v == 14'd0) ? e_fbe : ((idx_v + 14'd1 == {3'b0, e_len}) ? e_lbe : 4'hf);
            dwv = cur_data[32*k +: 32];
            if (widx >= REG0 && widx < REG0 + 14'd16) begin
              if (wbe != 4'h0) begin
                case (widx - REG0)
                  14'd0: if (!st_busy[e_ctx]) r_src_lo[e_ctx] <= dwv;
                  14'd1: if (!st_busy[e_ctx]) r_src_hi[e_ctx] <= dwv;
                  14'd2: if (!st_busy[e_ctx]) r_len[e_ctx] <= dwv;
                  14'd3: if (!st_busy[e_ctx]) r_dst[e_ctx] <= dwv;
                  14'd4: if (dwv[0] && !st_busy[e_ctx]) begin go_pulse <= 1'b1; pulse_ctx <= e_ctx; end
                  14'd5: begin pulse_ctx <= e_ctx; if (dwv[0]) clr_done <= 1'b1; if (dwv[1]) clr_err <= 1'b1; if (dwv[3]) clr_msifail <= 1'b1; end
                  14'd6: if (!st_busy[e_ctx]) r_irq[e_ctx] <= dwv;
                  14'd7: if (dwv[0]) begin clr_irq <= 1'b1; pulse_ctx <= e_ctx; end
                  default: ;
                endcase
              end
            end else if (PBA0 != 0 && widx >= PBA0 && widx < PBA0 + 14'd8) begin
              // the PBA is read-only
            end else begin
              ram[e_ctx*16384 + widx] <= be_merge(ram[e_ctx*16384 + widx], dwv, wbe);
            end
          end
        end
      end
      if (e_kind == K_CPL && tg_act[e_tag] && (cur_sop ? (h_fmt[1] && cur_hdr[79:77] == 3'b000) : x_open)) begin
        // completion data of a DMA read goes to the tag's running pointer of the context being served
        ptr_v = tg_ptr[e_tag];
        rem_v = tg_rem[e_tag];
        for (k = 0; k < SDW; k = k + 1) begin
          if (k < nvalid) begin
            if (rem_v == 11'd0) begin err_set <= 1'b1; err_code <= 4'hF; end
            else begin
              ram[d_ctx*16384 + ptr_v] <= cur_data[32*k +: 32];
              ptr_v = ptr_v + 14'd1;
              rem_v = rem_v - 11'd1;
            end
          end
        end
        tg_ptr[e_tag] <= ptr_v;
        tg_rem[e_tag] <= rem_v;
      end
      if (e_kind == K_CPL && cur_eop) begin
        cpl_end <= 1'b1; cpl_end_tag <= e_tag; cpl_end_bc <= cur_sop ? cur_hdr[75:64] : x_bc; cpl_end_len <= e_len;
      end
    end
  end

  // ------------------------------------------------------------------ completion generator (PIO reads), DMA engine, interrupts
  reg        cg_busy;
  reg [63:0] cg_addr;
  reg [12:0] cg_rem;
  reg [7:0]  cg_tag;
  reg [15:0] cg_rid;
  reg [7:0]  cg_ctx;
  reg [12:0] c_bytes, c_to_bound, c_ndw;
  reg [127:0] h;

  localparam [2:0] D_IDLE = 3'd0, D_READ = 3'd1, D_DRAIN = 3'd2, D_WRITE = 3'd3, D_IRQ = 3'd4, D_IRQW = 3'd5, D_GOCFG = 3'd6;
  reg [15:0] sw_mark;
  reg        d_ec_pend;
  initial d_ec_pend = 1'b0;
  reg [2:0]  d_state;
  reg [63:0] d_addr, d_waddr;
  reg [31:0] d_rem, d_off, d_wrem, d_woff, d_chunk;
  reg        d_err;
  reg [4:0]  d_tag;
  reg        d_tag_ok;
  integer    t;
  reg        irq_go;
  reg [7:0]  irq_vec;
  reg [7:0]  irq_ctx;
  reg [3:0]  int_cnt;
  reg        flr_ext;
  reg [7:0]  irq_wait;
  reg [8:0]  scan;
  reg [7:0]  sctx;
  reg [7:0]  flr_prev;
  reg [31:0] tb_lo, tb_hi, tb_data, tb_ctl;
  reg [7:0]  dpf;
  reg [15:0] cf12;
  reg [15:0] cvm;
  reg [NCTX-1:0] fmask;
  reg        flr_pend_vf;
  reg [2:0]  flr_pend_pfn;
  reg [10:0] flr_pend_vfn;
  reg [7:0]  flr_pend_pf;
  reg [6:0]  dead_cnt;
  reg        selv;
  reg [7:0]  sel;
  integer    fi;

  always @(posedge clk) begin
    pushed = 1'b0;
    if (rst) begin
      o_wp <= 6'd0; q_rp <= 4'd0; cg_busy <= 1'b0; d_ec_pend <= 1'b0; d_state <= D_IDLE; tg_act <= 32'h0; d_err <= 1'b0; d_ctx <= 8'd0;
      st_done <= {NCTX{1'b0}}; st_err <= {NCTX{1'b0}}; st_busy <= {NCTX{1'b0}}; st_msifail <= {NCTX{1'b0}}; irq_status <= {NCTX{1'b0}};
      go_pend <= {NCTX{1'b0}}; dead <= {NCTX{1'b0}}; dead_cnt <= 7'd0; irq_ctx <= 8'd0; cg_ctx <= 8'd0;
      for (fi = 0; fi < NCTX; fi = fi + 1) begin
        st_ec[fi] <= 4'h0; r_src_lo[fi] <= 32'h0; r_src_hi[fi] <= 32'h0; r_len[fi] <= 32'h0; r_dst[fi] <= 32'h0; r_irq[fi] <= 32'h0;
        pba[fi*256 +: 256] <= 256'h0;
      end
      app_int <= 8'h0; irq_go <= 1'b0; scan <= 9'd0; sctx <= 8'd0;
      flr_completed_pf <= 8'h0; flr_prev <= 8'h0; flr_completed_vf <= 1'b0; flr_pend_vf <= 1'b0; flr_pend_pf <= 8'h0;
    end else begin
      if (clr_done) st_done[pulse_ctx] <= 1'b0;
      if (clr_err) begin st_err[pulse_ctx] <= 1'b0; st_ec[pulse_ctx] <= 4'h0; end
      if (clr_msifail) st_msifail[pulse_ctx] <= 1'b0;
      if (clr_irq) begin irq_status[pulse_ctx] <= 1'b0; if (pulse_ctx < NPF) app_int[pulse_ctx[2:0]] <= 1'b0; end
      if (go_pulse) begin
        // a GO is accepted: the context is busy until its DMA and interrupt are done
        go_pend[pulse_ctx] <= 1'b1; st_busy[pulse_ctx] <= 1'b1;
        st_done[pulse_ctx] <= 1'b0; st_err[pulse_ctx] <= 1'b0; st_msifail[pulse_ctx] <= 1'b0; st_ec[pulse_ctx] <= 4'h0; irq_status[pulse_ctx] <= 1'b0;
      end
      if (err_set && !d_err && st_busy[d_ctx] && d_state != D_IDLE) begin d_err <= 1'b1; st_err[d_ctx] <= 1'b1; st_ec[d_ctx] <= err_code; end
      if (cpl_end && tg_act[cpl_end_tag]) begin
        if (tg_rem[cpl_end_tag] == 11'd0) tg_act[cpl_end_tag] <= 1'b0;
        else if (cpl_end_bc == {cpl_end_len[9:0], 2'b00} && !d_err) begin d_err <= 1'b1; st_err[d_ctx] <= 1'b1; st_ec[d_ctx] <= 4'hE; end
      end

      // ---- completion generator for PIO reads: one chunk per cycle, split at the Read Completion Boundary / MPS
      if (!cg_busy) begin
        if (q_wp != q_rp) begin
          if (dead[q_ctx[q_rp[2:0]]]) q_rp <= q_rp + 4'd1;   // the function is in FLR: its queued reads are dropped
          else begin
            cg_addr <= q_addr[q_rp[2:0]] + {61'd0, lo_of(q_fbe[q_rp[2:0]])};
            cg_rem <= req_bytes(q_ndw[q_rp[2:0]], q_fbe[q_rp[2:0]], q_lbe[q_rp[2:0]]);
            cg_tag <= q_tag[q_rp[2:0]]; cg_rid <= q_rid[q_rp[2:0]]; cg_ctx <= q_ctx[q_rp[2:0]];
            q_rp <= q_rp + 4'd1;
            cg_busy <= 1'b1;
          end
        end
      end else if (o_room && !pushed) begin
        c_to_bound = rcb_b - {6'd0, cg_addr[6:0]} % rcb_b;
        if (({6'd0, cg_addr[6:0]} % rcb_b) != 13'd0) c_bytes = (cg_rem <= c_to_bound) ? cg_rem : c_to_bound;
        else c_bytes = (cg_rem <= mps_b) ? cg_rem : mps_b;
        c_ndw = ((cg_addr[11:0] + c_bytes - 13'd1) >> 2) - (cg_addr[11:0] >> 2) + 13'd1;
        h = 128'h0;
        h[127:96] = dw0(3'b010, 5'b01010, c_ndw[9:0]);
        h[95:64]  = {ctx_id(cg_ctx), 3'b000, 1'b0, cg_rem[11:0]};
        h[63:32]  = {cg_rid, cg_tag, 1'b0, cg_addr[6:0]};
        if (FAULT == 9) h[82:80] = 3'd7;   // FAULT 9: a function that does not exist
        push(2'd3, h, cg_addr[15:2], c_ndw[10:0], 32'h0, cg_ctx);
        cg_addr <= cg_addr + {51'd0, c_bytes};
        cg_rem <= cg_rem - c_bytes;
        if (cg_rem == c_bytes) cg_busy <= 1'b0;
      end

      // ---- DMA engine
      dpf = ctx_pf(d_ctx);
      case (d_state)
        D_IDLE: begin
          // the lowest context with a GO pending (a function in FLR has none: its GO was dropped)
          selv = 1'b0; sel = 8'd0;
          for (fi = NCTX - 1; fi >= 0; fi = fi - 1) if (go_pend[fi] && !dead[fi]) begin selv = 1'b1; sel = fi[7:0]; end
          if (selv && CFGSYNC != 0) begin
            d_ctx <= sel; go_pend[sel] <= 1'b0; d_err <= 1'b0; sw_mark <= cfg_sweeps; d_state <= D_GOCFG;   // Command, MPS and MRRS as of now: two complete reads of the configuration first
          end else if (selv) begin
            d_ctx <= sel; go_pend[sel] <= 1'b0; d_err <= 1'b0;
            if (r_len[sel] == 32'h0 || r_len[sel][1:0] != 2'b00 || r_src_lo[sel][1:0] != 2'b00 || r_dst[sel][1:0] != 2'b00 || (r_dst[sel] + r_len[sel]) > 32'h10000 || !bme_of(sel)) begin
              st_err[sel] <= 1'b1; st_ec[sel] <= 4'hD; d_err <= 1'b1; irq_wait <= 8'(IRQW); sw_mark <= cfg_sweeps; d_state <= D_IRQW;
            end else begin
              d_addr <= {r_src_hi[sel], r_src_lo[sel]}; d_rem <= r_len[sel]; d_off <= 32'h0;
              d_waddr <= {r_src_hi[sel], r_src_lo[sel]} + {32'd0, r_len[sel]}; d_wrem <= r_len[sel]; d_woff <= 32'h0;
              d_state <= D_READ;
            end
          end
        end
        D_GOCFG: if (cfg_sweeps >= sw_mark + 16'd2) begin
          if (r_len[d_ctx] == 32'h0 || r_len[d_ctx][1:0] != 2'b00 || r_src_lo[d_ctx][1:0] != 2'b00 || r_dst[d_ctx][1:0] != 2'b00 || (r_dst[d_ctx] + r_len[d_ctx]) > 32'h10000 || !bme_of(d_ctx)) begin
            // (the error is reported with DONE, at the end of the wait for the configuration: a host that sees ERROR must not see DONE a long time after)
            d_ec_pend <= 1'b1; d_err <= 1'b1; irq_wait <= 8'(IRQW); sw_mark <= cfg_sweeps; d_state <= D_IRQW;
          end else begin
            d_addr <= {r_src_hi[d_ctx], r_src_lo[d_ctx]}; d_rem <= r_len[d_ctx]; d_off <= 32'h0;
            d_waddr <= {r_src_hi[d_ctx], r_src_lo[d_ctx]} + {32'd0, r_len[d_ctx]}; d_wrem <= r_len[d_ctx]; d_woff <= 32'h0;
            d_state <= D_READ;
          end
        end
        D_READ: begin
          if (d_rem != 32'h0 && !d_err) begin
            d_tag_ok = 1'b0; d_tag = 5'd0;
            for (t = 31; t >= 0; t = t - 1) if (!tg_act[t]) begin d_tag_ok = 1'b1; d_tag = t[4:0]; end
            if (FAULT == 5) begin d_tag_ok = 1'b1; d_tag = 5'd0; end   // FAULT 5: tag 0 for every read
            if (d_tag_ok && o_room && !pushed) begin
              d_chunk = (d_rem < {19'd0, mrrs_b}) ? d_rem : {19'd0, mrrs_b};
              if (d_chunk > 32'd4096 - {20'd0, d_addr[11:0]}) d_chunk = 32'd4096 - {20'd0, d_addr[11:0]};
              h = 128'h0;
              h[127:96] = dw0((|d_addr[63:32]) ? 3'b001 : 3'b000, 5'b00000, d_chunk[11:2]);
              h[95:64]  = {ctx_id(d_ctx), 3'b000, d_tag, (d_chunk == 32'd4) ? 4'h0 : 4'hf, 4'hf};
              if (WIDE == 1 || FAULT == 16) h[115] = 1'b1;
              if (WIDE == 2) h[119] = 1'b1;
              if (FAULT == 20 && d_ctx == FCTX) h[95:84] = 12'd9 + h[95:84];   // FAULT 20: a VF number beyond TotalVFs
              if (FAULT == 21 && d_ctx == FCTX) h[95:84] = 12'd3;               // FAULT 21: a VF that exists but is not enabled (the host enables fewer)
              if (|d_addr[63:32]) begin h[63:32] = d_addr[63:32]; h[31:0] = d_addr[31:0]; end
              else begin h[63:32] = d_addr[31:0]; end
              push(2'd0, h, 14'h0, 11'd0, 32'h0, d_ctx);
              tg_act[d_tag] <= 1'b1;
              tg_ptr[d_tag] <= r_dst[d_ctx][15:2] + d_off[15:2];
              tg_rem[d_tag] <= d_chunk[12:2];
              d_addr <= d_addr + {32'd0, d_chunk}; d_rem <= d_rem - d_chunk; d_off <= d_off + d_chunk;
            end
          end else d_state <= D_DRAIN;
        end
        D_DRAIN: if (tg_act == 32'h0 && !cpl_end) begin irq_wait <= 8'(IRQW); sw_mark <= cfg_sweeps; d_state <= d_err ? D_IRQW : D_WRITE; end
        D_WRITE: begin
          if (d_wrem != 32'h0) begin
            if (o_room && !pushed) begin
              d_chunk = (d_wrem < {19'd0, mps_b}) ? d_wrem : {19'd0, mps_b};
              if (FAULT == 4 && d_wrem > {18'd0, mps_b, 1'b0}) d_chunk = {18'd0, mps_b, 1'b0};   // FAULT 4: a write above Max Payload Size
              if (d_chunk > 32'd4096 - {20'd0, d_waddr[11:0]}) d_chunk = 32'd4096 - {20'd0, d_waddr[11:0]};
              h = 128'h0;
              h[127:96] = dw0((|d_waddr[63:32]) ? 3'b011 : 3'b010, 5'b00000, d_chunk[11:2]);
              h[95:64]  = {ctx_id(d_ctx), 8'h0, (d_chunk == 32'd4) ? 4'h0 : 4'hf, 4'hf};
              if (|d_waddr[63:32]) begin h[63:32] = d_waddr[63:32]; h[31:0] = d_waddr[31:0]; end
              else begin h[63:32] = d_waddr[31:0]; end
              push(2'd1, h, r_dst[d_ctx][15:2] + d_woff[15:2], d_chunk[12:2], 32'h0, d_ctx);
              d_waddr <= d_waddr + {32'd0, d_chunk}; d_wrem <= d_wrem - d_chunk; d_woff <= d_woff + d_chunk;
            end
          end else begin irq_wait <= 8'(IRQW); sw_mark <= cfg_sweeps; d_state <= D_IRQW; end
        end
        D_IRQW: begin
          // tl_cfg is time-multiplexed: wait one and a half sweeps (30 addresses per PF) so the enable / mask bits seen below are current
          if (CFGSYNC != 0 ? (cfg_sweeps >= sw_mark + 16'd2) : (irq_wait == 8'd0)) d_state <= D_IRQ; else irq_wait <= irq_wait - 8'd1;
        end
        D_IRQ: begin
          if (d_ec_pend) begin st_err[d_ctx] <= 1'b1; st_ec[d_ctx] <= 4'hD; d_ec_pend <= 1'b0; end
          st_done[d_ctx] <= 1'b1; st_busy[d_ctx] <= 1'b0; irq_status[d_ctx] <= 1'b1;
          cf12 = (d_ctx < NPF) ? cfv(dpf[2:0], 5'd12) : 16'h0;
          cvm = (16'h1 << cf12[4:2]) - 16'h1;
          if (FAULT == 12) app_int[0] <= 1'b1;   // FAULT 12: legacy INTx on top of the MSI (MSI enabled)
          if (r_irq[d_ctx][1]) begin
            if (d_ctx < NPF) begin app_int[d_ctx[2:0]] <= 1'b1; int_cnt <= 4'd0; end
            else st_msifail[d_ctx] <= 1'b1;   // a VF has no INTx
          end else if (r_irq[d_ctx][0]) begin
            if (!mxen_of(d_ctx) || r_irq[d_ctx][15:8] >= MSIX_NV) st_msifail[d_ctx] <= 1'b1;
            else pba[d_ctx*256 + r_irq[d_ctx][15:8]] <= 1'b1;
          end else begin
            // the refusal is decided here, with DONE (a host that reads STATUS right after DONE must see MSI_FAIL too); a VF has no MSI
            irq_vec <= r_irq[d_ctx][23:16]; irq_ctx <= d_ctx;
            if (d_ctx >= NPF || (!cf12[0] && FAULT != 15) || ({8'h0, r_irq[d_ctx][23:16]} > {1'b0, cvm[14:0]} && FAULT != 13)) st_msifail[d_ctx] <= 1'b1;
            else irq_go <= 1'b1;
          end
          d_state <= D_IDLE;
        end
        default: d_state <= D_IDLE;
      endcase

      // ---- MSI write (PF contexts), built from the configuration output; it goes behind everything the DMA queued
      if (irq_go && !pushed && o_room) begin
        begin
          dpf = ctx_pf(irq_ctx);
          cf12 = cfv(dpf[2:0], 5'd12);
          cvm = (16'h1 << cf12[4:2]) - 16'h1;
          tb_lo = {cfv(dpf[2:0], 5'd7), cfv(dpf[2:0], 5'd6)};
          tb_hi = {cfv(dpf[2:0], 5'd9), cfv(dpf[2:0], 5'd8)};
          h = 128'h0;
          h[127:96] = dw0((|tb_hi) ? 3'b011 : 3'b010, 5'b00000, 10'd1);
          h[95:64]  = {ctx_id(irq_ctx), 8'h0, 4'h0, 4'hf};
          if (|tb_hi) begin h[63:32] = tb_hi; h[31:0] = tb_lo & 32'hfffffffc; end
          else h[63:32] = tb_lo & 32'hfffffffc;
          push(2'd2, h, 14'h0, 11'd1, {16'h0, (FAULT == 13) ? (cfv(dpf[2:0], 5'd13) | 16'h3) : ((cfv(dpf[2:0], 5'd13) & ~cvm) | ({8'h0, irq_vec} & cvm))}, irq_ctx);
        end
        irq_go <= 1'b0;
      end

      // ---- MSI-X: scan one (context, vector) per cycle; a pending vector whose table entry and function are unmasked is sent
      begin
        scan <= (scan + 9'd1 >= MSIX_NV) ? 9'd0 : scan + 9'd1;
        if (scan + 9'd1 >= MSIX_NV) sctx <= (sctx + 8'd1 >= NCTX) ? 8'd0 : sctx + 8'd1;
        tb_lo = ram[sctx*16384 + TBL0 + 4*scan]; tb_hi = ram[sctx*16384 + TBL0 + 4*scan + 1]; tb_data = ram[sctx*16384 + TBL0 + 4*scan + 2]; tb_ctl = ram[sctx*16384 + TBL0 + 4*scan + 3];
        if (mxen_of(sctx) && pba[sctx*256 + scan[7:0]] && !mxmask_of(sctx) && !tb_ctl[0] && !pushed && o_room && !dead[sctx]) begin
          h = 128'h0;
          h[127:96] = dw0((|tb_hi) ? 3'b011 : 3'b010, 5'b00000, 10'd1);
          h[95:64]  = {ctx_id(sctx), 8'h0, 4'h0, 4'hf};
          if (|tb_hi) begin h[63:32] = tb_hi; h[31:0] = tb_lo & 32'hfffffffc; end
          else h[63:32] = tb_lo & 32'hfffffffc;
          push(2'd2, h, 14'h0, 11'd1, tb_data, sctx);
          pba[sctx*256 + scan[7:0]] <= 1'b0;
        end
      end

      // FAULT 11: the INTx level is dropped after 3 cycles (the guide: hold at least 8)
      if (FAULT == 11 && app_int[0]) begin
        int_cnt <= int_cnt + 4'd1;
        if (int_cnt == 4'd2) app_int[0] <= 1'b0;
      end
      // FAULT 44: the same for PF1 (app_int_i[1]) - the PF INTx of the PFs beyond PF0
      if (FAULT == 44 && NPF > 1 && app_int[1]) begin
        int_cnt <= int_cnt + 4'd1;
        if (int_cnt == 4'd2) app_int[1] <= 1'b0;
      end
      // ---- function-level reset: forget the DMA of the function (and of a PF's VFs), answer the next cycle
      flr_completed_pf <= 8'h0;
      flr_completed_vf <= 1'b0;
      flr_ext <= 1'b0;
      if (FAULT == 14 && flr_completed_pf[0] && !flr_ext) begin flr_completed_pf <= 8'h1; flr_ext <= 1'b1; end   // FAULT 14: the completion held for two cycles
      flr_prev <= flr_rcvd_pf;
      fmask = {NCTX{1'b0}};
      for (fi = 0; fi < NPF; fi = fi + 1) begin
        if (flr_rcvd_pf[fi] && !flr_prev[fi]) begin   // one reset and one completed pulse per FLR, on the rising edge of flr_rcvd_pf_o[pf]
          flr_completed_pf[fi] <= 1'b1;
          for (k = 0; k < NCTX; k = k + 1) if (ctx_pf(k[7:0]) == fi) fmask[k] = 1'b1;
        end
      end
      if (flr_rcvd_vf) begin
        fmask[ctx_of(flr_rcvd_pf_num, 1'b1, flr_rcvd_vf_num)] = 1'b1;
        // the answer, a cycle later (FAULT 22: never; FAULT 23: the wrong VF number)
        flr_pend_vf <= (FAULT != 22);
        flr_pend_pfn <= flr_rcvd_pf_num;
        flr_pend_vfn <= (FAULT == 23) ? flr_rcvd_vf_num + 11'd1 : flr_rcvd_vf_num;
      end else flr_pend_vf <= 1'b0;
      if (flr_pend_vf) begin
        flr_completed_vf <= 1'b1; flr_completed_pf_num <= flr_pend_pfn; flr_completed_vf_num <= flr_pend_vfn;
      end
      // a function in FLR: what it had queued is dropped while it is dead (8 cycles after the FLR; the IP discards its traffic meanwhile)
      if (dead_cnt != 7'd0) begin
        dead_cnt <= dead_cnt - 7'd1;
        if (dead_cnt == 7'd1) dead <= {NCTX{1'b0}};
      end
      if (fmask != {NCTX{1'b0}}) begin
        dead <= dead | fmask; dead_cnt <= 7'd8;
        for (fi = 0; fi < NCTX; fi = fi + 1) if (fmask[fi]) begin   // every register; the RAM (memory) is kept
          r_src_lo[fi] <= 32'h0; r_src_hi[fi] <= 32'h0; r_len[fi] <= 32'h0; r_dst[fi] <= 32'h0; r_irq[fi] <= 32'h0; st_ec[fi] <= 4'h0;
          st_done[fi] <= 1'b0; st_err[fi] <= 1'b0; st_busy[fi] <= 1'b0; st_msifail[fi] <= 1'b0; irq_status[fi] <= 1'b0; go_pend[fi] <= 1'b0;
          pba[fi*256 +: 256] <= 256'h0;
          if (fi < NPF) app_int[fi] <= 1'b0;
          if (CII != 0 && fi >= NPF) begin vf_bme[fi] <= 1'b0; vf_mxen[fi] <= 1'b0; vf_mxmask[fi] <= 1'b0; end
        end
        if (fmask[d_ctx]) begin d_state <= D_IDLE; tg_act <= 32'h0; d_err <= 1'b0; d_ec_pend <= 1'b0; end
        if (fmask[cg_ctx]) cg_busy <= 1'b0;
        if (fmask[irq_ctx]) irq_go <= 1'b0;
      end
    end
  end

  // ------------------------------------------------------------------ configuration intercept interface (CII = 1)
  // The configuration writes of the VFs are the only way this application learns a VF's bus master / MSI-X state (guide 3.2.1.2). What it does with the
  // interface (registers of the Intel VSEC window, config 0xD00.., 16 DWs; VSEC = 1):
  //   0xD00 BLOCK_BME   bit 0: every VF write to the Command register has its bus-master bit cleared (the override replaces the write data)
  //   0xD04 HALT        cycles cii_halt_i is held when a request that is not a VSEC access arrives (the controller waits)
  //   0xD08.. scratch   plain registers (a read returns what a write stored: the read completion data is the override)
  // FAULT 30: cii_halt_i is never released; FAULT 31: cii_override_en_i is raised with no request.
  reg        cii_prev;
  reg [7:0]  cii_c;
  reg [31:0] cii_halt_cnt;
  initial begin cii_override_en = 1'b0; cii_override_din = 32'h0; cii_halt = 1'b0; cii_prev = 1'b0; cii_halt_cnt = 32'h0; end
  always @(posedge clk) begin
    cii_prev <= cii_req;
    if (rst || CII == 0) begin
      cii_override_en <= 1'b0; cii_halt <= 1'b0; cii_halt_cnt <= 32'h0;
    end else begin
      cii_c = ctx_of(cii_func_num, cii_wr_vf_active, cii_vf_num);
      if (cii_halt_cnt != 32'h0) begin
        cii_halt_cnt <= cii_halt_cnt - 32'h1;
        if (cii_halt_cnt == 32'h1 && FAULT != 30) cii_halt <= 1'b0;
      end
      if (cii_req && !cii_prev) begin
        // a request: its fields are valid now
        if (VSEC != 0 && cii_addr >= 10'h340 && cii_addr < 10'h350) begin
          if (cii_wr) vsec[cii_addr[3:0]] <= cii_dout;
          else begin cii_override_en <= 1'b1; cii_override_din <= vsec[cii_addr[3:0]]; end
        end else begin
          if (VSEC != 0 && vsec[1] != 32'h0) begin cii_halt <= 1'b1; cii_halt_cnt <= vsec[1]; end
          if (FAULT == 30) cii_halt <= 1'b1;
          if (cii_wr && cii_wr_vf_active && cii_c < NCTX) begin
            // VF configuration writes: Command (0x04 = dword 1: bus master bit 2), MSI-X Message Control (0xA0 = dword 40, bits 31:30)
            if (cii_addr == 10'd1 && cii_hdr_first_be[0]) begin
              if (VSEC != 0 && vsec[0][0]) begin
                cii_override_en <= 1'b1; cii_override_din <= cii_dout & ~32'h4; vf_bme[cii_c] <= 1'b0;
              end else vf_bme[cii_c] <= cii_dout[2];
            end
            if (cii_addr == 10'd40 && cii_hdr_first_be[3]) begin vf_mxen[cii_c] <= cii_dout[31]; vf_mxmask[cii_c] <= cii_dout[30]; end
          end
        end
      end
      if (!cii_req) cii_override_en <= 1'b0;
      if (FAULT == 31) cii_override_en <= 1'b1;
    end
  end

  // ------------------------------------------------------------------ TX slot generator
  // Slots are laid out sequentially in segments 0, 1: a TLP's data slots continue in the next segment / cycle and a TLP that ends in
  // segment 0 is followed in segment 1 by the next op (PT-FR-03/04). Valid only in ready cycles: tx_st_ready_o three cycles ago.
  reg [2:0]   rdy_sh;
  reg         cur_v, cur_sopp;
  reg [1:0]   cur_kind;
  reg [127:0] cur_h;
  reg [13:0]  cur_idx;
  reg [10:0]  cur_ndw, cur_done;
  reg [31:0]  cur_imm;
  reg [7:0]   cur_xctx;
  integer     sg, kk;
  reg [5:0]   rp_v;
  reg         cv_v, sp_v;
  reg [1:0]   ck_v;
  reg [127:0] ch_v;
  reg [13:0]  ci_v;
  reg [10:0]  cn_v, cd_v, left;
  reg [31:0]  cm_v;
  reg [7:0]   cx_v;
  reg [255:0] sd;
  reg [13:0]  xi;
  reg         gap_t;
  initial gap_t = 1'b0;

  always @(posedge clk) begin
    rdy_sh <= {rdy_sh[1:0], tx_st_ready};
    if (rst) begin
      o_rp <= 6'd0; cur_v <= 1'b0; tx_st_valid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      rdy_sh <= 3'b0;
    end else begin
      tx_st_valid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}}; tx_st_tlp_prfx <= {NSEG*32{1'b0}};
      if (rdy_sh[1] || FAULT == 2) begin   // FAULT 2: valid in cycles that are not ready cycles
        rp_v = o_rp; cv_v = cur_v; ck_v = cur_kind; ch_v = cur_h; ci_v = cur_idx; cn_v = cur_ndw; cd_v = cur_done; cm_v = cur_imm; sp_v = cur_sopp; cx_v = cur_xctx;
        for (sg = 0; sg < NSEG; sg = sg + 1) begin
          // ops of a function in FLR are not sent
          while (!cv_v && (o_wp != rp_v) && dead[o_ctx[rp_v[4:0]]]) rp_v = rp_v + 6'd1;
          if (!cv_v && (o_wp != rp_v)) begin
            cv_v = 1'b1; ck_v = o_kind[rp_v[4:0]]; ch_v = o_hdr[rp_v[4:0]]; ci_v = o_idx[rp_v[4:0]]; cn_v = o_ndw[rp_v[4:0]]; cm_v = o_imm[rp_v[4:0]]; cx_v = o_ctx[rp_v[4:0]];
            cd_v = 11'd0; sp_v = 1'b1; rp_v = rp_v + 6'd1;
          end
          if (cv_v && FAULT == 3 && !sp_v && gap_t == 1'b0 && cd_v != 11'd0) begin gap_t = 1'b1; end   // FAULT 3: a pause inside a TLP
          else if (cv_v) begin
            gap_t = 1'b0;
            left = (ck_v == 2'd0) ? 11'd0 : (cn_v - cd_v);
            if (FAULT == 1 && ck_v == 2'd1) left = left + SDW;   // FAULT 1: one data cycle too many
            sd = 256'h0;
            for (kk = 0; kk < SDW; kk = kk + 1) begin
              xi = ci_v + {3'b0, cd_v} + kk[13:0];
              if (kk < left && ck_v == 2'd1) sd[32*kk +: 32] = ram[cx_v*16384 + xi];
              if (kk < left && ck_v == 2'd3) sd[32*kk +: 32] = pio_view(cx_v, xi);
            end
            if (ck_v == 2'd2) sd[31:0] = cm_v;
            tx_st_data[sg*SW +: SW] <= sd[SW-1:0];
            tx_st_tlp_prfx[sg*32 +: 32] <= (sp_v && PREFIX != 0 && ck_v == 2'd1) ? ((PREFIX == 2) ? 32'h1234_5678 : (32'h9100_0000 | 32'h000a_bcde)) : 32'h0;   // PREFIX 2: not a prefix (Fmt 000)
            tx_st_valid[sg] <= 1'b1;
            tx_st_sop[sg] <= sp_v;
            tx_st_hdr[sg*128 +: 128] <= sp_v ? ch_v : 128'h0;
            sp_v = 1'b0;
            if (left <= SDW) begin
              tx_st_eop[sg] <= 1'b1;
              cv_v = 1'b0;
            end else cd_v = cd_v + SDW;
          end
        end
        o_rp <= rp_v; cur_v <= cv_v; cur_kind <= ck_v; cur_h <= ch_v; cur_idx <= ci_v; cur_ndw <= cn_v; cur_done <= cd_v; cur_imm <= cm_v; cur_sopp <= sp_v; cur_xctx <= cx_v;
      end
    end
  end
endmodule
