// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// ptile_ref: reference endpoint for the Intel P-tile Avalon-ST IP for PCI Express user interface (docs/ref/intel_ptile_ports.md,
// rules docs/ref/intel_ptile_rules.md). Written from scratch from the guide's port and rule tables (Intel/Altera 683059 v26.1.1);
// no vendor model, example design or IP file was used. It is a SIMULATION reference: its BAR0 RAM is read and written 8 DWs a
// cycle (not a block-RAM structure).
//
// The same device as rtl/pcie4_ref_ep (so the host programs and the guest driver run unchanged): BAR0 is a 64 KiB RAM; a
// register window overlays 0xF000..0xF03F (PIO sees the registers, the DMA sees the RAM beneath):
//   0xF000 SRC_LO  0xF004 SRC_HI  0xF008 LEN  0xF00C DST_OFFSET (RW, ignored while BUSY)
//   0xF010 CTRL (W, bit0 GO)      0xF014 STATUS (bit0 DONE, bit1 ERROR, bit2 BUSY, bit3 MSI_FAIL, [7:4] error code; W1C bit0/1/3)
//   0xF018 IRQ_CTRL (bit0 MSI-X with vector in [15:8], bit1 INTx, both 0 = MSI with vector [23:16], 0 by default; a vector beyond the
//          enabled ones (Multiple Message Enable) sets MSI_FAIL; the MSI data is the base data with the vector in its low MME bits)   0xF01C IRQ_STATUS (bit0, W1C)
// DMA: read LEN bytes from host SRC into BAR0 RAM at DST_OFFSET (memory reads, tags 0..31, split at Max Read Request Size and
// 4 KiB), write them back to host SRC+LEN (memory writes split at Max Payload Size and 4 KiB), then raise the interrupt.
// MSI-X: table at MSIX_TBL_OFF in BAR0 RAM, PBA at MSIX_PBA_OFF (external, as the Xilinx reference).
//
// What is specific to the P-tile shape:
//  * the IP has no MSI request port: the MSI / MSI-X memory write is built here from the configuration output (tl_cfg 0x06..0x0D,
//    0x0C) and sent as a TLP; INTx is the level on app_int_i[0];
//  * TX valid is driven only in ready cycles (tx_st_ready_o three cycles ago was high, readyLatency 3); a TLP in progress simply
//    pauses in the cycles that are not ready cycles; there is no `empty` on TX: the header Length says where the data ends;
//  * RX: the IP may keep sending 27 cycles after rx_st_ready_i falls: the slot FIFO holds 256 slots and ready drops at 64;
//  * the header ID field hdr[95:80] is {vf_num, vf_active, func_num} = 0; the IP supplies the bus/device number.
// Port names are the IP's without the p0_ prefix, directions reversed. NSEG = 2 (x16) or 1 (x8).
`timescale 1ps/1ps

module ptile_ref #(
  parameter integer NSEG = 2,
  parameter integer MSIX_NV = 16,
  parameter integer MSIX_TBL_OFF = 32'hE000,
  parameter integer MSIX_PBA_OFF = 32'hF800
) (
  input  wire clk,
  input  wire reset_status_n,
  input  wire link_up,
  // RX (from the IP)
  input  wire [NSEG*256-1:0] rx_st_data,
  input  wire [NSEG*128-1:0] rx_st_hdr,
  input  wire [NSEG-1:0]     rx_st_sop,
  input  wire [NSEG-1:0]     rx_st_eop,
  input  wire [NSEG-1:0]     rx_st_valid,
  input  wire [NSEG*3-1:0]   rx_st_empty,
  input  wire [NSEG*3-1:0]   rx_st_bar_range,
  output reg                 rx_st_ready,
  // TX (to the IP)
  output reg  [NSEG*256-1:0] tx_st_data,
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
  output reg  [7:0]  flr_completed_pf
);
  // fault injection for the checker tests (+PTILE_FAULT=<n>, tools/ptile/faults.py); 0 = a correct application
  integer FAULT;
  initial if (!$value$plusargs("PTILE_FAULT=%d", FAULT)) FAULT = 0;

  assign tx_st_err = {NSEG{1'b0}};
  // +PTILE_WIDE_TAGS=1: the DMA's read requests use 10-bit tags (T8 = 1: tags 256..287); =2: T9 = 1 (512..543). The completions must come back
  // with the same T9/T8 (error code 7 otherwise). +PTILE_PREFIX=1: the DMA write-back carries a PASID TLP prefix (Fmt 100, Type 1_0001).
  integer WIDE, PREFIX;
  initial begin
    if (!$value$plusargs("PTILE_WIDE_TAGS=%d", WIDE)) WIDE = 0;
    if (!$value$plusargs("PTILE_PREFIX=%d", PREFIX)) PREFIX = 0;
    tx_st_tlp_prfx = {NSEG*32{1'b0}};
  end

  wire rst = ~reset_status_n | ~link_up;

  // ------------------------------------------------------------------ memories and registers
  reg [31:0] ram [0:16383];
  integer ri;
  initial for (ri = 0; ri < 16384; ri = ri + 1) ram[ri] = 32'h0;

  reg [15:0] cfgv [0:31];
  integer ci;
  initial for (ci = 0; ci < 32; ci = ci + 1) cfgv[ci] = 16'h0;
  always @(posedge clk) if (tl_cfg_func == 3'd0) cfgv[tl_cfg_add] <= tl_cfg_ctl;

  wire [12:0] mps_b  = 13'd128 << cfgv[0][2:0];
  wire [12:0] mrrs_b = 13'd128 << cfgv[0][5:3];
  wire [12:0] rcb_b  = cfgv[2][14] ? 13'd128 : 13'd64;
  wire        bus_master = cfgv[0][7];
  wire        msi_en = cfgv[12][0];
  wire        msix_en = cfgv[12][5];
  wire        msix_fmask = cfgv[12][6];
  wire [31:0] msi_lo = {cfgv[7], cfgv[6]};
  wire [31:0] msi_hi = {cfgv[9], cfgv[8]};
  wire [2:0]  msi_mme = cfgv[12][4:2];
  wire [15:0] msi_vmask = (16'h1 << msi_mme) - 16'h1;

  localparam [13:0] REG0 = 14'h3C00;     // dword index of 0xF000
  localparam [13:0] PBA0 = MSIX_PBA_OFF / 4;
  localparam [13:0] TBL0 = MSIX_TBL_OFF / 4;
  reg [31:0]  r_src_lo, r_src_hi, r_len, r_dst, r_irq_ctrl;
  reg         st_done, st_err, st_busy, st_msifail, irq_status;
  reg [3:0]   st_ec;
  reg [255:0] pba_bits;

  // header helpers (TLP DW0..DW3 at bus [127:96] .. [31:0])
  function [31:0] dw0(input [2:0] fmt, input [4:0] ty, input [9:0] len);
    dw0 = {fmt, ty, 14'h0, len};
  endfunction

  function [2:0] lo_of(input [3:0] be);   // index of the lowest enabled byte
    lo_of = be[0] ? 3'd0 : be[1] ? 3'd1 : be[2] ? 3'd2 : 3'd3;
  endfunction
  function [2:0] hi_of(input [3:0] be);   // index of the highest enabled byte
    hi_of = be[3] ? 3'd3 : be[2] ? 3'd2 : be[1] ? 3'd1 : 3'd0;
  endfunction
  function [12:0] req_bytes(input [10:0] ndw, input [3:0] fbe, input [3:0] lbe);
    if (ndw == 11'd1) req_bytes = (fbe == 4'h0) ? 13'd1 : {10'd0, hi_of(fbe)} - {10'd0, lo_of(fbe)} + 13'd1;
    else req_bytes = {ndw, 2'b00} - {10'd0, lo_of(fbe)} - (13'd3 - {10'd0, hi_of(lbe)});
  endfunction
  function [31:0] be_merge(input [31:0] old, input [31:0] nw, input [3:0] be);
    be_merge = {be[3] ? nw[31:24] : old[31:24], be[2] ? nw[23:16] : old[23:16], be[1] ? nw[15:8] : old[15:8], be[0] ? nw[7:0] : old[7:0]};
  endfunction
  // PIO view of a BAR0 dword: the register window and the PBA overlay the RAM
  function [31:0] pio_view(input [13:0] i);
    if (i >= REG0 && i < REG0 + 14'd16) begin
      case (i - REG0)
        14'd0: pio_view = r_src_lo;
        14'd1: pio_view = r_src_hi;
        14'd2: pio_view = r_len;
        14'd3: pio_view = r_dst;
        14'd5: pio_view = {24'h0, st_ec, st_msifail, st_busy, st_err, st_done};
        14'd6: pio_view = r_irq_ctrl;
        14'd7: pio_view = {31'h0, irq_status};
        default: pio_view = 32'h0;
      endcase
    end else if (PBA0 != 0 && i >= PBA0 && i < PBA0 + 14'd8) pio_view = pba_bits[32*(i - PBA0) +: 32];
    else pio_view = ram[i];
  endfunction

  // ------------------------------------------------------------------ RX slot FIFO
  localparam integer RXD = 256;
  reg [255:0] f_data [0:RXD-1];
  reg [127:0] f_hdr  [0:RXD-1];
  reg [8:0]   f_flag [0:RXD-1];   // {bar[2:0], empty[2:0], eop, sop, 0}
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
          f_data[wp_v[7:0]] <= rx_st_data[s*256 +: 256];
          f_hdr[wp_v[7:0]]  <= rx_st_hdr[s*128 +: 128];
          f_flag[wp_v[7:0]] <= {rx_st_bar_range[s*3 +: 3], rx_st_empty[s*3 +: 3], rx_st_eop[s], rx_st_sop[s], 1'b0};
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
  reg [5:0]   o_wp, o_rp;
  wire [5:0]  o_cnt = o_wp - o_rp;
  wire        o_room = o_cnt < 6'd28;
  reg         pushed;
  task automatic push(input [1:0] kind, input [127:0] hdr, input [13:0] idx, input [10:0] ndw, input [31:0] imm);
    begin
      o_kind[o_wp[4:0]] <= kind;
      o_hdr[o_wp[4:0]]  <= hdr;
      o_idx[o_wp[4:0]]  <= idx;
      o_ndw[o_wp[4:0]]  <= ndw;
      o_imm[o_wp[4:0]]  <= imm;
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

  reg        go_pulse, clr_done, clr_err, clr_msifail, clr_irq;
  reg        err_set;
  reg [3:0]  err_code;
  reg        cpl_end;
  reg [4:0]  cpl_end_tag;
  reg [11:0] cpl_end_bc;
  reg [10:0] cpl_end_len;

  wire [255:0] cur_data = f_data[f_rp[7:0]];
  wire [127:0] cur_hdr  = f_hdr[f_rp[7:0]];
  wire [8:0]   cur_flag = f_flag[f_rp[7:0]];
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
  // effective view of the TLP this slot belongs to (the header is only in the sop slot)
  wire [1:0]   e_kind = cur_sop ? h_kind : x_kind;
  wire [63:0]  e_addr = cur_sop ? h_addr : x_addr;
  wire [10:0]  e_len  = cur_sop ? h_len : x_len;
  wire [10:0]  e_dwi  = cur_sop ? 11'd0 : x_dwi;
  wire [3:0]   e_fbe  = cur_sop ? cur_hdr[67:64] : x_fbe;
  wire [3:0]   e_lbe  = cur_sop ? cur_hdr[71:68] : x_lbe;
  wire [4:0]   e_tag  = cur_sop ? cur_hdr[44:40] : x_tag;
  wire         has_slot = (f_cnt != 9'd0);
  wire         take = has_slot && !(cur_sop && h_kind == K_MRD && !h_fmt[1] && !q_room);
  wire [10:0]  nvalid = cur_eop ? (11'd8 - {8'd0, cur_empty}) : 11'd8;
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
      f_rp <= 9'd0; x_open <= 1'b0; q_wp <= 4'd0; x_kind <= K_IGN;
    end else if (take) begin
      f_rp <= f_rp + 9'd1;
      if (cur_sop) begin
        x_kind <= h_kind; x_addr <= h_addr; x_len <= h_len; x_fbe <= cur_hdr[67:64]; x_lbe <= cur_hdr[71:68];
        x_tag <= cur_hdr[44:40]; x_bc <= cur_hdr[75:64];
        x_open <= !cur_eop; x_dwi <= 11'd0;
        if (h_kind == K_MRD) begin
          q_addr[q_wp[2:0]] <= h_addr; q_ndw[q_wp[2:0]] <= h_len;
          q_fbe[q_wp[2:0]] <= cur_hdr[67:64]; q_lbe[q_wp[2:0]] <= cur_hdr[71:68];
          q_tag[q_wp[2:0]] <= cur_hdr[79:72]; q_rid[q_wp[2:0]] <= cur_hdr[95:80];
          q_wp <= q_wp + 4'd1;
        end
        if (h_kind == K_CPL) begin
          if (!tg_act[cur_hdr[44:40]]) begin err_set <= 1'b1; err_code <= 4'h6; end
          else if ((WIDE == 1 && !cur_hdr[115]) || (WIDE == 2 && !cur_hdr[119])) begin err_set <= 1'b1; err_code <= 4'h7; end
          else if (cur_hdr[79:77] != 3'b000) begin err_set <= 1'b1; err_code <= 4'h1; end
        end
      end else begin
        x_open <= !cur_eop;
      end
      x_dwi <= e_dwi + nvalid;
      // ---- data DWs of this slot
      if (e_kind == K_MWR) begin
        for (k = 0; k < 8; k = k + 1) begin
          if (k < nvalid) begin
            idx_v = {3'b0, e_dwi} + k[13:0];
            widx = e_addr[15:2] + idx_v;
            wbe = (idx_v == 14'd0) ? e_fbe : ((idx_v + 14'd1 == {3'b0, e_len}) ? e_lbe : 4'hf);
            dwv = cur_data[32*k +: 32];
            if (widx >= REG0 && widx < REG0 + 14'd16) begin
              if (wbe != 4'h0) begin
                case (widx - REG0)
                  14'd0: if (!st_busy) r_src_lo <= dwv;
                  14'd1: if (!st_busy) r_src_hi <= dwv;
                  14'd2: if (!st_busy) r_len <= dwv;
                  14'd3: if (!st_busy) r_dst <= dwv;
                  14'd4: if (dwv[0] && !st_busy) go_pulse <= 1'b1;
                  14'd5: begin if (dwv[0]) clr_done <= 1'b1; if (dwv[1]) clr_err <= 1'b1; if (dwv[3]) clr_msifail <= 1'b1; end
                  14'd6: if (!st_busy) r_irq_ctrl <= dwv;
                  14'd7: if (dwv[0]) clr_irq <= 1'b1;
                  default: ;
                endcase
              end
            end else if (PBA0 != 0 && widx >= PBA0 && widx < PBA0 + 14'd8) begin
              // the PBA is read-only
            end else begin
              ram[widx] <= be_merge(ram[widx], dwv, wbe);
            end
          end
        end
      end
      if (e_kind == K_CPL && tg_act[e_tag] && (cur_sop ? (h_fmt[1] && cur_hdr[79:77] == 3'b000) : x_open)) begin
        // completion data of a DMA read goes to the tag's running pointer
        ptr_v = tg_ptr[e_tag];
        rem_v = tg_rem[e_tag];
        for (k = 0; k < 8; k = k + 1) begin
          if (k < nvalid) begin
            if (rem_v == 11'd0) begin err_set <= 1'b1; err_code <= 4'hF; end
            else begin
              ram[ptr_v] <= cur_data[32*k +: 32];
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
  reg [63:0] cg_addr;       // byte address of the next byte to return
  reg [12:0] cg_rem;        // bytes still to return (the byte count field)
  reg [7:0]  cg_tag;
  reg [15:0] cg_rid;
  reg [12:0] c_bytes, c_to_bound, c_ndw;
  reg [127:0] h;

  localparam [2:0] D_IDLE = 3'd0, D_READ = 3'd1, D_DRAIN = 3'd2, D_WRITE = 3'd3, D_IRQ = 3'd4, D_IRQW = 3'd5;
  reg [2:0]  d_state;
  reg [63:0] d_addr, d_waddr;
  reg [31:0] d_rem, d_off, d_wrem, d_woff, d_chunk;
  reg        d_err;
  reg [4:0]  d_tag;
  reg        d_tag_ok;
  integer    t;
  reg        irq_go;
  reg [7:0]  irq_vec;
  reg [3:0]  int_cnt;
  reg        flr_ext;
  reg        flr_flush;
  reg        flr_flush_done;
  reg [6:0]  irq_wait;
  reg [8:0]  scan;
  reg        flr_prev;
  reg [31:0] tb_lo, tb_hi, tb_data, tb_ctl;

  always @(posedge clk) begin
    pushed = 1'b0;
    if (rst) begin
      o_wp <= 6'd0; q_rp <= 4'd0; cg_busy <= 1'b0; d_state <= D_IDLE; tg_act <= 32'h0; d_err <= 1'b0;
      st_done <= 1'b0; st_err <= 1'b0; st_busy <= 1'b0; st_msifail <= 1'b0; st_ec <= 4'h0;
      r_src_lo <= 32'h0; r_src_hi <= 32'h0; r_len <= 32'h0; r_dst <= 32'h0; r_irq_ctrl <= 32'h0;
      irq_status <= 1'b0; pba_bits <= 256'h0; app_int <= 8'h0; irq_go <= 1'b0; scan <= 9'd0;
      flr_completed_pf <= 8'h0; flr_prev <= 1'b0; flr_flush <= 1'b0;
    end else begin
      if (clr_done) st_done <= 1'b0;
      if (clr_err) begin st_err <= 1'b0; st_ec <= 4'h0; end
      if (clr_msifail) st_msifail <= 1'b0;
      if (clr_irq) begin irq_status <= 1'b0; app_int[0] <= 1'b0; end
      if (err_set && !d_err && st_busy) begin d_err <= 1'b1; st_err <= 1'b1; st_ec <= err_code; end
      if (cpl_end && tg_act[cpl_end_tag]) begin
        // the request is complete when every requested DW has arrived; a last completion that leaves DWs missing is an error
        if (tg_rem[cpl_end_tag] == 11'd0) tg_act[cpl_end_tag] <= 1'b0;
        else if (cpl_end_bc == {cpl_end_len[9:0], 2'b00} && !d_err) begin d_err <= 1'b1; st_err <= 1'b1; st_ec <= 4'hE; end
      end

      // ---- completion generator for PIO reads: one chunk per cycle, split at the Read Completion Boundary / MPS
      if (!cg_busy) begin
        if (q_wp != q_rp) begin
          cg_addr <= q_addr[q_rp[2:0]] + {61'd0, lo_of(q_fbe[q_rp[2:0]])};
          cg_rem <= req_bytes(q_ndw[q_rp[2:0]], q_fbe[q_rp[2:0]], q_lbe[q_rp[2:0]]);
          cg_tag <= q_tag[q_rp[2:0]]; cg_rid <= q_rid[q_rp[2:0]];
          q_rp <= q_rp + 4'd1;
          cg_busy <= 1'b1;
        end
      end else if (o_room && !pushed) begin
        c_to_bound = rcb_b - {6'd0, cg_addr[6:0]} % rcb_b;
        if (({6'd0, cg_addr[6:0]} % rcb_b) != 13'd0) c_bytes = (cg_rem <= c_to_bound) ? cg_rem : c_to_bound;
        else c_bytes = (cg_rem <= mps_b) ? cg_rem : mps_b;
        c_ndw = ((cg_addr[11:0] + c_bytes - 13'd1) >> 2) - (cg_addr[11:0] >> 2) + 13'd1;
        h = 128'h0;
        h[127:96] = dw0(3'b010, 5'b01010, c_ndw[9:0]);
        h[95:64]  = {16'h0, 3'b000, 1'b0, cg_rem[11:0]};
        h[63:32]  = {cg_rid, cg_tag, 1'b0, cg_addr[6:0]};
        if (FAULT == 9) h[82:80] = 3'd1;   // FAULT 9: a function that does not exist
        push(2'd3, h, cg_addr[15:2], c_ndw[10:0], 32'h0);
        cg_addr <= cg_addr + {51'd0, c_bytes};
        cg_rem <= cg_rem - c_bytes;
        if (cg_rem == c_bytes) cg_busy <= 1'b0;
      end

      // ---- DMA engine
      case (d_state)
        D_IDLE: if (go_pulse) begin
          st_done <= 1'b0; st_err <= 1'b0; st_msifail <= 1'b0; st_ec <= 4'h0; irq_status <= 1'b0; d_err <= 1'b0;
          st_busy <= 1'b1;
          if (r_len == 32'h0 || r_len[1:0] != 2'b00 || r_src_lo[1:0] != 2'b00 || r_dst[1:0] != 2'b00 || (r_dst + r_len) > 32'h10000 || !bus_master) begin
            st_err <= 1'b1; st_ec <= 4'hD; d_err <= 1'b1; irq_wait <= 7'd48; d_state <= D_IRQW;
          end else begin
            d_addr <= {r_src_hi, r_src_lo}; d_rem <= r_len; d_off <= 32'h0;
            d_waddr <= {r_src_hi, r_src_lo} + {32'd0, r_len}; d_wrem <= r_len; d_woff <= 32'h0;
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
              h[95:64]  = {16'h0, 3'b000, d_tag, (d_chunk == 32'd4) ? 4'h0 : 4'hf, 4'hf};
              if (WIDE == 1 || FAULT == 16) h[115] = 1'b1;
              if (WIDE == 2) h[119] = 1'b1;
              if (|d_addr[63:32]) begin h[63:32] = d_addr[63:32]; h[31:0] = d_addr[31:0]; end
              else begin h[63:32] = d_addr[31:0]; end
              push(2'd0, h, 14'h0, 11'd0, 32'h0);
              tg_act[d_tag] <= 1'b1;
              tg_ptr[d_tag] <= r_dst[15:2] + d_off[15:2];
              tg_rem[d_tag] <= d_chunk[12:2];
              d_addr <= d_addr + {32'd0, d_chunk}; d_rem <= d_rem - d_chunk; d_off <= d_off + d_chunk;
            end
          end else d_state <= D_DRAIN;
        end
        D_DRAIN: if (tg_act == 32'h0 && !cpl_end) begin irq_wait <= 7'd48; d_state <= d_err ? D_IRQW : D_WRITE; end
        D_WRITE: begin
          if (d_wrem != 32'h0) begin
            if (o_room && !pushed) begin
              d_chunk = (d_wrem < {19'd0, mps_b}) ? d_wrem : {19'd0, mps_b};
              if (FAULT == 4 && d_wrem > {18'd0, mps_b, 1'b0}) d_chunk = {18'd0, mps_b, 1'b0};   // FAULT 4: a write above Max Payload Size
              if (d_chunk > 32'd4096 - {20'd0, d_waddr[11:0]}) d_chunk = 32'd4096 - {20'd0, d_waddr[11:0]};
              h = 128'h0;
              h[127:96] = dw0((|d_waddr[63:32]) ? 3'b011 : 3'b010, 5'b00000, d_chunk[11:2]);
              h[95:64]  = {16'h0, 8'h0, (d_chunk == 32'd4) ? 4'h0 : 4'hf, 4'hf};
              if (|d_waddr[63:32]) begin h[63:32] = d_waddr[63:32]; h[31:0] = d_waddr[31:0]; end
              else begin h[63:32] = d_waddr[31:0]; end
              push(2'd1, h, r_dst[15:2] + d_woff[15:2], d_chunk[12:2], 32'h0);
              d_waddr <= d_waddr + {32'd0, d_chunk}; d_wrem <= d_wrem - d_chunk; d_woff <= d_woff + d_chunk;
            end
          end else begin irq_wait <= 7'd48; d_state <= D_IRQW; end
        end
        D_IRQW: begin
          // tl_cfg is time-multiplexed: wait one and a half sweeps (32 addresses) so the enable / mask bits seen below are current
          if (irq_wait == 7'd0) d_state <= D_IRQ; else irq_wait <= irq_wait - 7'd1;
        end
        D_IRQ: begin
          st_done <= 1'b1; st_busy <= 1'b0; irq_status <= 1'b1;
          if (FAULT == 12) app_int[0] <= 1'b1;   // FAULT 12: legacy INTx on top of the MSI (MSI enabled)
          if (r_irq_ctrl[1]) begin app_int[0] <= 1'b1; int_cnt <= 4'd0; end
          else if (r_irq_ctrl[0]) begin
            if (!msix_en || r_irq_ctrl[15:8] >= MSIX_NV) st_msifail <= 1'b1;
            else pba_bits[r_irq_ctrl[15:8]] <= 1'b1;
          end else begin
            // the refusal is decided here, with DONE (a host that reads STATUS right after DONE must see MSI_FAIL too)
            irq_vec <= r_irq_ctrl[23:16];
            if ((!msi_en && FAULT != 15) || ({8'h0, r_irq_ctrl[23:16]} > {1'b0, msi_vmask[14:0]} && FAULT != 13)) st_msifail <= 1'b1;   // FAULT 15: an MSI while MSI is disabled; FAULT 13: a vector beyond the enabled ones
            else irq_go <= 1'b1;
          end
          d_state <= D_IDLE;
        end
        default: d_state <= D_IDLE;
      endcase

      // ---- MSI write (vector 0), built from the configuration output; it goes behind everything the DMA queued
      if (irq_go && !pushed && o_room) begin
        begin
          h = 128'h0;
          h[127:96] = dw0((|msi_hi) ? 3'b011 : 3'b010, 5'b00000, 10'd1);
          h[95:64]  = {16'h0, 8'h0, 4'h0, 4'hf};
          if (|msi_hi) begin h[63:32] = msi_hi; h[31:0] = msi_lo & 32'hfffffffc; end
          else h[63:32] = msi_lo & 32'hfffffffc;
          push(2'd2, h, 14'h0, 11'd1, {16'h0, (FAULT == 13) ? (cfgv[13] | 16'h3) : ((cfgv[13] & ~msi_vmask) | ({8'h0, irq_vec} & msi_vmask))});
        end
        irq_go <= 1'b0;
      end

      // ---- MSI-X: scan the pending bits; a pending vector whose table entry and the function are unmasked is sent
      if (msix_en) begin
        scan <= (scan + 9'd1 >= MSIX_NV) ? 9'd0 : scan + 9'd1;
        tb_lo = ram[TBL0 + 4*scan]; tb_hi = ram[TBL0 + 4*scan + 1]; tb_data = ram[TBL0 + 4*scan + 2]; tb_ctl = ram[TBL0 + 4*scan + 3];
        if (pba_bits[scan[7:0]] && !msix_fmask && !tb_ctl[0] && !pushed && o_room) begin
          h = 128'h0;
          h[127:96] = dw0((|tb_hi) ? 3'b011 : 3'b010, 5'b00000, 10'd1);
          h[95:64]  = {16'h0, 8'h0, 4'h0, 4'hf};
          if (|tb_hi) begin h[63:32] = tb_hi; h[31:0] = tb_lo & 32'hfffffffc; end
          else h[63:32] = tb_lo & 32'hfffffffc;
          push(2'd2, h, 14'h0, 11'd1, tb_data);
          pba_bits[scan[7:0]] <= 1'b0;
        end
      end

      // FAULT 11: the INTx level is dropped after 3 cycles (the guide: hold at least 8)
      if (FAULT == 11 && app_int[0]) begin
        int_cnt <= int_cnt + 4'd1;
        if (int_cnt == 4'd2) app_int[0] <= 1'b0;
      end
      // ---- function-level reset: forget the DMA, answer the next cycle
      flr_completed_pf <= 8'h0;
      flr_ext <= 1'b0;
      if (FAULT == 14 && flr_completed_pf[0] && !flr_ext) begin flr_completed_pf <= 8'h1; flr_ext <= 1'b1; end   // FAULT 14: the completion held for two cycles
      flr_prev <= flr_rcvd_pf[0];
      if (flr_rcvd_pf[0] && !flr_prev) flr_flush <= 1'b1;   // queued TLPs of the dropped function are not sent (the one in progress finishes)
      if (flr_flush && flr_flush_done) flr_flush <= 1'b0;
      if (flr_rcvd_pf[0] && !flr_prev) begin   // one reset and one completed pulse per FLR, on the rising edge of flr_rcvd_pf_o
        d_state <= D_IDLE; st_busy <= 1'b0; tg_act <= 32'h0; cg_busy <= 1'b0; q_rp <= q_wp;
        irq_status <= 1'b0; app_int <= 8'h0; pba_bits <= 256'h0; irq_go <= 1'b0;
        r_src_lo <= 32'h0; r_src_hi <= 32'h0; r_len <= 32'h0; r_dst <= 32'h0; r_irq_ctrl <= 32'h0;   // every register; the RAM (memory) is kept
        st_done <= 1'b0; st_err <= 1'b0; st_msifail <= 1'b0; st_ec <= 4'h0; d_err <= 1'b0;
        flr_completed_pf <= 8'h1;
      end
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
  integer     sg, kk;
  reg [5:0]   rp_v;
  reg         cv_v, sp_v;
  reg [1:0]   ck_v;
  reg [127:0] ch_v;
  reg [13:0]  ci_v;
  reg [10:0]  cn_v, cd_v, left;
  reg [31:0]  cm_v;
  reg [255:0] sd;
  reg [13:0]  xi;
  reg         gap_t;
  initial gap_t = 1'b0;

  always @(posedge clk) begin
    rdy_sh <= {rdy_sh[1:0], tx_st_ready};
    if (rst) begin
      o_rp <= 6'd0; cur_v <= 1'b0; tx_st_valid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      rdy_sh <= 3'b0; flr_flush_done <= 1'b0;
    end else begin
      tx_st_valid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}}; tx_st_tlp_prfx <= {NSEG*32{1'b0}};
      if (rdy_sh[1] || FAULT == 2) begin   // FAULT 2: valid in cycles that are not ready cycles
        rp_v = o_rp; cv_v = cur_v; ck_v = cur_kind; ch_v = cur_h; ci_v = cur_idx; cn_v = cur_ndw; cd_v = cur_done; cm_v = cur_imm; sp_v = cur_sopp;
        flr_flush_done <= 1'b0;
        if (flr_flush && !cur_v) begin rp_v = o_wp; flr_flush_done <= 1'b1; end
        for (sg = 0; sg < NSEG; sg = sg + 1) begin
          if (!cv_v && (o_wp != rp_v)) begin
            cv_v = 1'b1; ck_v = o_kind[rp_v[4:0]]; ch_v = o_hdr[rp_v[4:0]]; ci_v = o_idx[rp_v[4:0]]; cn_v = o_ndw[rp_v[4:0]]; cm_v = o_imm[rp_v[4:0]];
            cd_v = 11'd0; sp_v = 1'b1; rp_v = rp_v + 6'd1;
          end
          if (cv_v && FAULT == 3 && !sp_v && gap_t == 1'b0 && cd_v != 11'd0) begin gap_t = 1'b1; end   // FAULT 3: a pause inside a TLP
          else if (cv_v) begin
            gap_t = 1'b0;
            left = (ck_v == 2'd0) ? 11'd0 : (cn_v - cd_v);
            if (FAULT == 1 && ck_v == 2'd1) left = left + 11'd8;   // FAULT 1: one data cycle too many
            sd = 256'h0;
            for (kk = 0; kk < 8; kk = kk + 1) begin
              xi = ci_v + {3'b0, cd_v} + kk[13:0];
              if (kk < left && ck_v == 2'd1) sd[32*kk +: 32] = ram[xi];
              if (kk < left && ck_v == 2'd3) sd[32*kk +: 32] = pio_view(xi);
            end
            if (ck_v == 2'd2) sd[31:0] = cm_v;
            tx_st_data[sg*256 +: 256] <= sd;
            tx_st_tlp_prfx[sg*32 +: 32] <= (sp_v && PREFIX != 0 && ck_v == 2'd1) ? ((PREFIX == 2) ? 32'h1234_5678 : (32'h9100_0000 | 32'h000a_bcde)) : 32'h0;   // PREFIX 2: not a prefix (Fmt 000)
            tx_st_valid[sg] <= 1'b1;
            tx_st_sop[sg] <= sp_v;
            tx_st_hdr[sg*128 +: 128] <= sp_v ? ch_v : 128'h0;
            sp_v = 1'b0;
            if (left <= 11'd8) begin
              tx_st_eop[sg] <= 1'b1;
              cv_v = 1'b0;
            end else cd_v = cd_v + 11'd8;
          end
        end
        o_rp <= rp_v; cur_v <= cv_v; cur_kind <= ck_v; cur_h <= ch_v; cur_idx <= ci_v; cur_ndw <= cn_v; cur_done <= cd_v; cur_imm <= cm_v; cur_sopp <= sp_v;
      end
    end
  end
endmodule
