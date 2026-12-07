// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// pcie4_ref_ep: reference endpoint application (PIO target + DMA engine) for the user interface of the
// AMD UltraScale+ Integrated Block for PCI Express (pcie4_uscale_plus, PG213). Port names are the block's
// with directions reversed (the block's m_axis_cq_* are this module's inputs, and so on).
// See README.md for the register map, the supported widths and the GAP list. The straddle helper modules (ep_rx_strad,
// ep_tx_strad) are in ep_strad.sv: compile it together with this file.
//
// Style: one beat register + dword iterator on the receive side (CQ, RC), a whole-packet buffer on the
// transmit side (CC, RQ) so that tvalid is never dropped inside a packet (PG213: a user-driven interface
// that drops tvalid mid-packet nullifies the TLP). Throughput is not a goal; correctness is.

// ---------------------------------------------------------------------------------------------------
// ep_rx_deser: AXI4-Stream packet -> dword stream (descriptor dwords, payload dwords, end of packet).
// ---------------------------------------------------------------------------------------------------
module ep_rx_deser #(
  parameter int W = 64,
  parameter int ND = 4,            // descriptor dwords (CQ 4, RC 3)
  parameter bit ADDR_ALIGN = 1'b0  // payload placement: 0 = right after the descriptor, 1 = new beat, lane A mod W
) (
  input  logic            clk,
  input  logic            rst,
  input  logic [W-1:0]    s_tdata,
  input  logic [W/32-1:0] s_tkeep,
  input  logic            s_tlast,
  input  logic            s_tvalid,
  output logic            s_tready,
  input  logic [3:0]      s_fbe,
  input  logic [3:0]      s_lbe,
  input  logic            s_disc,
  input  logic [3:0]      poff,        // address-aligned: dword offset of the first payload dword in its beat
  output logic            o_valid,
  input  logic            o_ready,
  output logic            o_pay,       // 0: descriptor dword, 1: payload dword
  output logic [11:0]     o_idx,       // descriptor dword index or payload dword index
  output logic [31:0]     o_data,
  output logic            o_done,      // all dwords of the packet delivered; hold until o_done_ready
  input  logic            o_done_ready,
  output logic [3:0]      o_fbe,       // first/last BE of the packet (first beat)
  output logic [3:0]      o_lbe,
  output logic            o_disc       // discontinue seen on any beat of the packet
);
  localparam int DPB = W / 32;
  localparam int HB  = (ND + DPB - 1) / DPB;

  logic            beat_v;
  logic [W-1:0]    b_data;
  logic [DPB-1:0]  b_keep;
  logic            b_last;
  logic [11:0]     b_no;
  logic [11:0]     cnt;
  logic [4:0]      slot;

  logic [15:0]     sdw, pstart;
  logic            cur_keep, is_hdr, is_pay, item;
  logic [DPB-1:0]  keep_sh;
  logic [W-1:0]    data_sh;

  always_comb begin
    sdw      = 16'(b_no) * 16'(DPB) + 16'(slot);
    // address-aligned (PG213 3.1): below 512 bits the payload starts in the beat after the descriptor, at dword `poff`; at 512
    // bits (128-bit address-aligned) it starts in the same beat, after the descriptor's 128-bit sub-beat, at 4 + poff
    pstart   = ADDR_ALIGN ? ((W == 512) ? (16'd4 + 16'(poff)) : (16'(HB * DPB) + 16'(poff))) : 16'(ND);
    is_hdr   = (sdw < 16'(ND));
    is_pay   = !is_hdr && (sdw >= pstart);
    keep_sh  = b_keep >> slot;
    data_sh  = b_data >> (32 * int'(slot));
    cur_keep = (slot < 5'(DPB)) && keep_sh[0];
    item     = beat_v && cur_keep && (is_hdr || is_pay);
  end

  assign s_tready = !beat_v;
  assign o_valid  = item;
  assign o_pay    = is_pay;
  assign o_idx    = is_hdr ? sdw[11:0] : 12'(sdw - pstart);
  assign o_data   = data_sh[31:0];
  assign o_done   = beat_v && (slot == 5'(DPB)) && b_last;

  always_ff @(posedge clk) begin
    if (rst) begin
      beat_v <= 1'b0;
      b_data <= '0;
      b_keep <= '0;
      b_last <= 1'b0;
      b_no   <= '0;
      cnt    <= '0;
      slot   <= '0;
      o_fbe  <= '0;
      o_lbe  <= '0;
      o_disc <= 1'b0;
    end else begin
      if (s_tvalid && s_tready) begin
        beat_v <= 1'b1;
        b_data <= s_tdata;
        b_keep <= s_tkeep;
        b_last <= s_tlast;
        b_no   <= cnt;
        slot   <= '0;
        cnt    <= s_tlast ? 12'd0 : cnt + 12'd1;
        if (cnt == 12'd0) begin
          o_fbe  <= s_fbe;
          o_lbe  <= s_lbe;
          o_disc <= s_disc;
        end else begin
          o_disc <= o_disc | s_disc;
        end
      end else if (beat_v) begin
        if (slot < 5'(DPB)) begin
          if (!item || o_ready) slot <= slot + 5'd1;
        end else if (!b_last || o_done_ready) begin
          beat_v <= 1'b0;
        end
      end
    end
  end
endmodule

// ---------------------------------------------------------------------------------------------------
// ep_tx_pkt: builds one complete TLP packet in a buffer (header dwords, optional gap, payload dwords read
// from the RAM or taken from an "extra" vector), then streams it at full rate with tvalid held.
// ---------------------------------------------------------------------------------------------------
module ep_tx_pkt #(
  parameter int W = 64,
  parameter bit ADDR_ALIGN = 1'b0,
  parameter int NDW_MAX = 320
) (
  input  logic            clk,
  input  logic            rst,
  input  logic            start,        // one-cycle pulse while !busy; parameters sampled on this cycle
  input  logic [3:0]      nd,           // header dwords (3 or 4)
  input  logic [10:0]     np,           // payload dwords (0 = header only)
  input  logic [3:0]      poff,         // address-aligned: dword offset of first payload dword in its beat
  input  logic [127:0]    hdr,
  input  logic [159:0]    extra,        // payload source when use_extra
  input  logic            use_extra,
  input  logic [13:0]     base_dw,      // RAM dword address of payload dword 0
  input  logic [3:0]      mf,           // byte mask applied to the first payload dword
  input  logic [3:0]      ml,           // byte mask applied to the last payload dword
  output logic            busy,
  output logic            accept,       // `start` is taken this cycle (idle)
  output logic            done,         // one-cycle pulse, the cycle after the last beat transferred
  output logic            rd_req,
  output logic [13:0]     rd_addr,
  input  logic            rd_gnt,
  input  logic            rd_vld,
  input  logic [31:0]     rd_data,
  output logic [W-1:0]    m_tdata,
  output logic [W/32-1:0] m_tkeep,
  output logic            m_tlast,
  output logic            m_tvalid,
  input  logic            m_tready,
  output logic            m_first,
  output logic [3:0]      m_eop_ptr
);
  localparam int DPB = W / 32;
  localparam logic [2:0] S_IDLE = 3'd0, S_PREP = 3'd1, S_FILL = 3'd2, S_REQ = 3'd3, S_WAIT = 3'd4, S_STREAM = 3'd5;

  logic [2:0]   st;
  logic [3:0]   r_nd, r_poff, r_mf, r_ml;
  logic [10:0]  r_np;
  logic [127:0] r_hdr;
  logic [159:0] r_extra;
  logic         r_use_extra;
  logic [13:0]  r_base;
  logic [11:0]  r_ps, r_total, r_nbeats, r_slots;
  logic [11:0]  s;
  logic [11:0]  sb;

  logic [31:0]  pbuf [0:NDW_MAX-1];
  initial begin
    for (int i = 0; i < NDW_MAX; i++) pbuf[i] = 32'h0;
  end

  // ---- per-dword fill decision ----
  logic        in_total, in_hdr, is_pay;
  logic [11:0] p;
  logic [3:0]  pm;
  logic [31:0] hdr_w, ext_w, fill_val;
  logic [127:0] hdr_sh;
  logic [159:0] ext_sh;

  always_comb begin
    in_total = (s < r_total);
    in_hdr   = (s < 12'(r_nd));
    is_pay   = in_total && !in_hdr && (s >= r_ps);
    p        = s - r_ps;
    pm       = ((p == 12'd0) ? r_mf : 4'hF) & ((p == 12'(r_np) - 12'd1) ? r_ml : 4'hF);
    hdr_sh   = r_hdr >> (32 * int'(s[2:0]));
    hdr_w    = hdr_sh[31:0];
    ext_sh   = r_extra >> (32 * int'(p[2:0]));
    ext_w    = ext_sh[31:0];
    if (!in_total)      fill_val = 32'h0;
    else if (in_hdr)    fill_val = hdr_w;
    else if (!is_pay)   fill_val = 32'h0;
    else                fill_val = ext_w;
  end

  logic need_rd;
  assign need_rd = is_pay && !r_use_extra;

  function automatic logic [31:0] maskw(input logic [31:0] d, input logic [3:0] m);
    maskw = {m[3] ? d[31:24] : 8'h0, m[2] ? d[23:16] : 8'h0, m[1] ? d[15:8] : 8'h0, m[0] ? d[7:0] : 8'h0};
  endfunction

  assign busy    = (st != S_IDLE);
  assign accept  = start && (st == S_IDLE);
  assign rd_req  = (st == S_REQ);
  assign rd_addr = r_base + 14'(p);

  // ---- stream side ----
  logic last_beat;
  assign last_beat = (sb == r_nbeats - 12'd1);
  assign m_tvalid  = (st == S_STREAM);
  assign m_tlast   = m_tvalid && last_beat;
  assign m_first   = m_tvalid && (sb == 12'd0);

  always_comb begin
    m_tdata = '0;
    m_tkeep = '0;
    if (st == S_STREAM) begin
      for (int i = 0; i < DPB; i++) begin
        m_tdata[i*32 +: 32] = pbuf[int'(sb) * DPB + i];
        m_tkeep[i]          = ((int'(sb) * DPB + i) < int'(r_total));
      end
    end
  end
  assign m_eop_ptr = (m_tvalid && last_beat) ? 4'((r_total - 12'd1) % 12'(DPB)) : 4'd0;

  logic [11:0] hb_c, ps_c, total_c;
  always_comb begin
    hb_c    = (12'(r_nd) + 12'(DPB) - 12'd1) / 12'(DPB);
    // address-aligned payload start: next beat + offset below 512 bits, DW 4 + offset (same beat) at 512 bits
    ps_c    = (r_np == 11'd0) ? 12'(r_nd) :
              (ADDR_ALIGN ? ((W == 512) ? (12'd4 + 12'(r_poff)) : (hb_c * 12'(DPB) + 12'(r_poff))) : 12'(r_nd));
    total_c = (r_np == 11'd0) ? 12'(r_nd) : (ps_c + 12'(r_np));
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      st          <= S_IDLE;
      done        <= 1'b0;
      r_nd        <= '0;
      r_poff      <= '0;
      r_mf        <= '0;
      r_ml        <= '0;
      r_np        <= '0;
      r_hdr       <= '0;
      r_extra     <= '0;
      r_use_extra <= 1'b0;
      r_base      <= '0;
      r_ps        <= '0;
      r_total     <= '0;
      r_nbeats    <= '0;
      r_slots     <= '0;
      s           <= '0;
      sb          <= '0;
    end else begin
      done <= 1'b0;
      case (st)
        S_IDLE: begin
          if (start) begin
            r_nd        <= nd;
            r_np        <= np;
            r_poff      <= poff;
            r_hdr       <= hdr;
            r_extra     <= extra;
            r_use_extra <= use_extra;
            r_base      <= base_dw;
            r_mf        <= mf;
            r_ml        <= ml;
            st          <= S_PREP;
          end
        end
        S_PREP: begin
          r_ps     <= ps_c;
          r_total  <= total_c;
          r_nbeats <= (total_c + 12'(DPB) - 12'd1) / 12'(DPB);
          r_slots  <= ((total_c + 12'(DPB) - 12'd1) / 12'(DPB)) * 12'(DPB);
          s        <= 12'd0;
          sb       <= 12'd0;
          st       <= S_FILL;
        end
        S_FILL: begin
          if (need_rd) begin
            st <= S_REQ;
          end else begin
            pbuf[s] <= fill_val;
            s       <= s + 12'd1;
            if (s + 12'd1 >= r_slots) st <= S_STREAM;
          end
        end
        S_REQ: begin
          if (rd_gnt) st <= S_WAIT;
        end
        S_WAIT: begin
          if (rd_vld) begin
            pbuf[s] <= maskw(rd_data, pm);
            s       <= s + 12'd1;
            st      <= (s + 12'd1 >= r_slots) ? S_STREAM : S_FILL;
          end
        end
        S_STREAM: begin
          if (m_tready) begin
            if (last_beat) begin
              st   <= S_IDLE;
              done <= 1'b1;
            end else begin
              sb <= sb + 12'd1;
            end
          end
        end
        default: st <= S_IDLE;
      endcase
    end
  end
endmodule

// ---------------------------------------------------------------------------------------------------
// ep_pio: CQ request consumer (BAR0 memory writes, memory reads -> CC completion jobs, UR for the rest).
// ---------------------------------------------------------------------------------------------------
module ep_pio #(
  parameter int OFFM = 2,              // payload offsets of address-aligned mode are taken modulo this many dwords (DPB; 4 at 512)
  parameter bit ADDR_ALIGN = 1'b0
) (
  input  logic         clk,
  input  logic         rst,
  input  logic [1:0]   cfg_mps,
  // CQ dword stream
  input  logic         i_valid,
  output logic         i_ready,
  input  logic         i_pay,
  input  logic [11:0]  i_idx,
  input  logic [31:0]  i_data,
  input  logic         i_done,
  output logic         i_done_ready,
  input  logic [3:0]   i_fbe,
  input  logic [3:0]   i_lbe,
  input  logic         i_disc,
  output logic [3:0]   poff,
  // RAM write port A
  output logic         wr_req,
  output logic [13:0]  wr_addr,
  output logic [31:0]  wr_data,
  output logic [3:0]   wr_be,
  input  logic         wr_gnt,
  // register window write
  output logic         reg_we,
  output logic [3:0]   reg_waddr,
  output logic [31:0]  reg_wdata,
  output logic [3:0]   reg_wbe,
  // CC packet engine
  output logic         tx_start,
  output logic [3:0]   tx_nd,
  output logic [10:0]  tx_np,
  output logic [3:0]   tx_poff,
  output logic [127:0] tx_hdr,
  output logic [159:0] tx_extra,
  output logic         tx_use_extra,
  output logic [13:0]  tx_base,
  output logic [3:0]   tx_mf,
  output logic [3:0]   tx_ml,
  input  logic         tx_busy,
  input  logic         tx_done
);
  localparam int LDPB = (OFFM > 1) ? $clog2(OFFM) : 1;
  localparam logic [3:0] T_MRD = 4'd0, T_MWR = 4'd1;

  function automatic logic [2:0] ctz4(input logic [3:0] be);
    ctz4 = be[0] ? 3'd0 : be[1] ? 3'd1 : be[2] ? 3'd2 : 3'd3;
  endfunction
  function automatic logic [2:0] clz4(input logic [3:0] be);
    clz4 = be[3] ? 3'd0 : be[2] ? 3'd1 : be[1] ? 3'd2 : be[0] ? 3'd3 : 3'd0;
  endfunction

  // ---- request descriptor ----
  logic [31:0] d0, d1, d2, d3;
  logic [3:0]  rtype;
  logic [10:0] ndw;
  logic [61:0] addr_dw;
  logic [2:0]  bar;
  assign rtype   = d2[14:11];
  assign ndw     = d2[10:0];
  assign addr_dw = {d1, d0[31:2]};
  assign bar     = d3[18:16];

  assign poff = ADDR_ALIGN ? 4'(d0[2 +: LDPB]) : 4'd0;

  // ---- memory write path ----
  // A memory write is buffered until its TLP ends and committed only if it was not discontinued (PG213: `discontinue` on the
  // last beat nullifies the TLP): the payload dwords go into wbuf as they arrive; when the TLP is complete and not discontinued
  // they are replayed, one dword per cycle with the byte enables, into the RAM / the register window (so a discontinued write to
  // the register window cannot start a DMA either). i_done_ready stays low until the replay is over, so the next TLP is not
  // consumed meanwhile (the deserialisers hold first_be/last_be/discontinue until then).
  logic [31:0] wbuf [0:255];
  initial begin
    for (int i = 0; i < 256; i++) wbuf[i] = 32'h0;
  end
  logic        rp_run, rp_fin, is_wr, wr_job, in_win, last_dw;
  logic [11:0] r_idx;
  logic [13:0] waddr;
  logic [3:0]  be;
  always_comb begin
    is_wr   = (rtype == T_MWR) && (bar == 3'd0);
    wr_job  = is_wr && !i_disc;
    waddr   = addr_dw[13:0] + 14'(r_idx);
    in_win  = (waddr[13:4] == 10'h3C0);
    last_dw = (12'(ndw) <= r_idx + 12'd1) || (r_idx >= 12'd255);
    be      = ((r_idx == 12'd0) ? i_fbe : 4'hF) & ((last_dw && ndw != 11'd1) ? i_lbe : 4'hF);
  end
  logic pay_wr;
  assign pay_wr    = rp_run && (be != 4'h0);
  assign wr_req    = pay_wr && !in_win;
  assign wr_addr   = waddr;
  assign wr_data   = wbuf[r_idx[7:0]];
  assign wr_be     = be;
  assign reg_we    = pay_wr && in_win;
  assign reg_waddr = waddr[3:0];
  assign reg_wdata = wbuf[r_idx[7:0]];
  assign reg_wbe   = be;
  assign i_ready   = 1'b1;

  // ---- completion job ----
  logic need_rd, need_ur;
  always_comb begin
    need_rd = (rtype == T_MRD) && (bar == 3'd0);
    need_ur = ((rtype == T_MRD) && (bar != 3'd0)) || (rtype == 4'd2) || (rtype == 4'd3) ||
              (rtype == 4'd4) || (rtype == 4'd5) || (rtype == 4'd6) || (rtype == 4'd7);
  end

  localparam logic [1:0] C_IDLE = 2'd0, C_START = 2'd1, C_WAIT = 2'd2;
  logic [1:0]  c_st;
  assign i_done_ready = wr_job ? rp_fin : (!(need_rd || need_ur) || (c_st == C_IDLE));

  // byte extent of the request (first_be/last_be)
  logic        zero_len;
  logic [3:0]  lb;
  logic [12:0] req_len, end_off;
  logic [2:0]  s_off;
  always_comb begin
    zero_len = (ndw == 11'd1) && (i_fbe == 4'h0);
    lb       = (i_lbe == 4'h0) ? 4'hF : i_lbe;
    s_off    = zero_len ? 3'd0 : ctz4(i_fbe);
    if (ndw == 11'd1) end_off = 13'd4 - 13'(clz4(i_fbe));
    else              end_off = {ndw - 11'd1, 2'b00} + 13'd4 - 13'(clz4(lb));
    req_len  = zero_len ? 13'd1 : (end_off - 13'(s_off));
  end

  logic        j_ur, j_zero;
  logic [15:0] j_addr;
  logic [12:0] j_rem;
  logic [15:0] j_rid;
  logic [7:0]  j_tag, j_func;
  logic [2:0]  j_tc, j_attr;
  logic [1:0]  j_at;
  logic [3:0]  j_fbe, j_lbe;
  logic [31:0] j_d0, j_d1, j_d2, j_d3;

  logic [12:0] mps_b;
  logic [16:0] c_lim, c_alig, c_fin, c_end;
  logic [12:0] c_len;
  logic [10:0] c_ndw;
  logic [1:0]  ce;
  logic [3:0]  c_mf, c_ml;
  always_comb begin
    mps_b  = 13'd128 << cfg_mps;
    c_lim  = {1'b0, j_addr} + 17'(mps_b);
    c_alig = c_lim & 17'h1FFC0;                 // floor to the 64 B read completion boundary
    c_fin  = {1'b0, j_addr} + 17'(j_rem);
    c_end  = (c_fin < c_alig) ? c_fin : c_alig;
    c_len  = 13'(c_end - {1'b0, j_addr});
    c_ndw  = 11'(((c_end + 17'd3) >> 2) - ({1'b0, j_addr} >> 2));
    ce     = c_end[1:0];
    c_mf   = j_zero ? 4'h0 : 4'(4'hF << j_addr[1:0]);
    c_ml   = (ce == 2'd0) ? 4'hF : 4'((4'h1 << ce) - 4'h1);
  end

  logic [31:0] cw0, cw1, cw2;
  always_comb begin
    if (j_ur) begin
      cw0 = {3'b0, 13'd4, 6'b0, 2'b00, 1'b0, 7'b0};
      cw1 = {j_rid, 1'b0, 1'b0, 3'b001, 11'd0};
    end else begin
      cw0 = {3'b0, j_rem, 6'b0, j_at, 1'b0, j_addr[6:0]};
      cw1 = {j_rid, 1'b0, 1'b0, 3'b000, c_ndw};
    end
    cw2 = {1'b0, j_attr, j_tc, 1'b0, 8'h00, j_func, j_tag};
  end

  // the job is offered until the packet engine takes it (a straddling engine is busy while it streams)
  assign tx_start     = (c_st == C_START) && !tx_busy;
  assign tx_nd        = 4'd3;
  assign tx_hdr       = {32'h0, cw2, cw1, cw0};
  assign tx_use_extra = j_ur;
  assign tx_np        = j_ur ? 11'd5 : c_ndw;
  assign tx_poff      = (ADDR_ALIGN && !j_ur) ? 4'(j_addr[2 +: LDPB]) : 4'd0;
  // GAP: UR completion dword 4 layout assumed {tph_st_tag, tph_type, tph_present, last_be, first_be}, tph = 0.
  // GAP: in address-aligned mode the 5 trailing UR dwords are placed in a new beat at lane 0 (PG213 3.1: non-read completions
  // use lane 0); the doc only says "one packet of 8 Dwords".
  assign tx_extra     = {j_d3, j_d2, j_d1, j_d0, 24'h0, j_lbe, j_fbe};
  assign tx_base      = j_addr[15:2];
  assign tx_mf        = c_mf;
  assign tx_ml        = c_ml;

  always_ff @(posedge clk) begin
    if (rst) begin
      d0 <= '0; d1 <= '0; d2 <= '0; d3 <= '0;
      c_st   <= C_IDLE;
      j_ur   <= 1'b0; j_zero <= 1'b0; j_addr <= '0; j_rem <= '0; j_rid <= '0;
      j_tag  <= '0; j_func <= '0; j_tc <= '0; j_attr <= '0; j_at <= '0;
      j_fbe  <= '0; j_lbe <= '0; j_d0 <= '0; j_d1 <= '0; j_d2 <= '0; j_d3 <= '0;
      rp_run <= 1'b0; rp_fin <= 1'b0; r_idx <= '0;
    end else begin
      if (i_valid && i_ready && !i_pay) begin
        case (i_idx[1:0])
          2'd0: d0 <= i_data;
          2'd1: d1 <= i_data;
          2'd2: d2 <= i_data;
          default: d3 <= i_data;
        endcase
      end
      // write buffer and its replay
      if (i_valid && i_pay && is_wr) wbuf[i_idx[7:0]] <= i_data;
      rp_fin <= 1'b0;
      if (rp_run) begin
        if (!wr_req || wr_gnt) begin
          r_idx <= r_idx + 12'd1;
          if (last_dw) begin rp_run <= 1'b0; rp_fin <= 1'b1; end
        end
      end else if (i_done && wr_job && !rp_fin && c_st == C_IDLE) begin   // (not while an earlier read is still filling its completion from the RAM)
        rp_run <= 1'b1; r_idx <= 12'd0;
      end
      case (c_st)
        C_IDLE: begin
          if (i_done && i_done_ready && (need_rd || need_ur)) begin
            j_ur   <= need_ur;
            j_zero <= zero_len;
            j_addr <= {addr_dw[13:0], 2'b00} + 16'(s_off);
            j_rem  <= need_ur ? 13'd4 : req_len;
            j_rid  <= d2[31:16];
            j_tag  <= d3[7:0];
            j_func <= d3[15:8];
            j_tc   <= d3[27:25];
            j_attr <= d3[30:28];
            j_at   <= d0[1:0];
            j_fbe  <= i_fbe;
            j_lbe  <= i_lbe;
            j_d0   <= d0; j_d1 <= d1; j_d2 <= d2; j_d3 <= d3;
            c_st   <= C_START;
          end
        end
        C_START: if (!tx_busy) c_st <= C_WAIT;
        C_WAIT: begin
          if (tx_done) begin
            if (j_ur || (c_len == j_rem)) begin
              c_st <= C_IDLE;
            end else begin
              j_addr <= c_end[15:0];
              j_rem  <= j_rem - c_len;
              c_st   <= C_START;
            end
          end
        end
        default: c_st <= C_IDLE;
      endcase
    end
  end
endmodule

// ---------------------------------------------------------------------------------------------------
// ep_msix: MSI-X pending bit array (PBA) and message delivery. A request sets the vector's pending bit; a scan over the vectors
// delivers every pending vector whose table entry is unmasked (vector control bit 0 clear), with MSI-X enabled and the function
// mask clear: cfg_interrupt_msix_int pulses with the entry's address / data and the bit is cleared when the message is sent
// (`sent`); on `fail` the message is retried up to 16 times, then given up (the bit is cleared, `give_up` pulses). A masked
// vector or function keeps its bit set until it is unmasked, which is when the scan delivers it (PCI 3.0 6.8.2: PBA).
// ---------------------------------------------------------------------------------------------------
module ep_msix #(
  parameter int NV = 16
) (
  input  logic         clk,
  input  logic         rst,
  input  logic         en,
  input  logic         fmask,
  input  logic         req,
  input  logic [7:0]   req_vec,
  output logic [255:0] pba,
  output logic [7:0]   scan_vec,        // the table entry of this vector is read from `scan_entry` {control, data, addr hi, addr lo}
  input  logic [127:0] scan_entry,
  output logic         msix_int,
  output logic [63:0]  msix_addr,
  output logic [31:0]  msix_data,
  input  logic         sent,
  input  logic         fail,
  output logic         give_up
);
  localparam logic [1:0] M_SCAN = 2'd0, M_PULSE = 2'd1, M_WAIT = 2'd2;
  logic [1:0] st;
  logic [7:0] sc;
  logic [3:0] retries;
  assign scan_vec = sc;
  logic deliverable;
  assign deliverable = pba[sc] && en && !fmask && !scan_entry[96];

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= M_SCAN; sc <= '0; retries <= '0; pba <= '0; msix_int <= 1'b0; msix_addr <= '0; msix_data <= '0; give_up <= 1'b0;
    end else begin
      msix_int <= 1'b0;
      give_up  <= 1'b0;
      case (st)
        M_SCAN: begin
          if (deliverable) begin
            msix_addr <= scan_entry[63:0];
            msix_data <= scan_entry[95:64];
            msix_int  <= 1'b1;
            retries   <= '0;
            st        <= M_WAIT;
          end else begin
            sc <= (int'(sc) + 1 >= NV) ? 8'd0 : sc + 8'd1;
          end
        end
        M_PULSE: begin
          msix_int <= 1'b1;
          st       <= M_WAIT;
        end
        M_WAIT: begin
          if (sent) begin
            pba[sc] <= 1'b0;
            st      <= M_SCAN;
          end else if (fail) begin
            if (retries == 4'd15) begin
              pba[sc] <= 1'b0; give_up <= 1'b1; st <= M_SCAN;
            end else begin
              retries <= retries + 4'd1; st <= M_PULSE;
            end
          end
        end
        default: st <= M_SCAN;
      endcase
      if (req && int'(req_vec) < NV) pba[req_vec] <= 1'b1;   // (wins over a clear of the same bit in this cycle)
    end
  end
endmodule

// ---------------------------------------------------------------------------------------------------
// ep_dma: register file, DMA sequencer (read from host -> RAM -> write back to host), RC completion
// reassembly with a 32-entry client tag pool, and the single-vector MSI.
// ---------------------------------------------------------------------------------------------------
module ep_dma #(
  parameter bit USE_SEQ_NUM = 1'b0,
  parameter int OFFM = 2               // RQ address-aligned: payload offset of a write = (host address >> 2) mod OFFM
) (
  input  logic         clk,
  input  logic         rst,
  input  logic [1:0]   cfg_mps,
  input  logic [2:0]   cfg_mrrs,
  // register window (dword index within 0xF000)
  input  logic         reg_we,
  input  logic [3:0]   reg_waddr,
  input  logic [31:0]  reg_wdata,
  input  logic [3:0]   reg_wbe,
  input  logic [3:0]   reg_raddr,
  output logic [31:0]  reg_rdata,
  // RC dword stream
  input  logic         i_valid,
  output logic         i_ready,
  input  logic         i_pay,
  input  logic [11:0]  i_idx,
  input  logic [31:0]  i_data,
  input  logic         i_done,
  output logic         i_done_ready,
  input  logic         i_disc,
  // RAM write port B
  output logic         wr_req,
  output logic [13:0]  wr_addr,
  output logic [31:0]  wr_data,
  input  logic         wr_gnt,
  // RQ packet engine
  output logic         tx_start,
  output logic [127:0] tx_hdr,
  output logic [10:0]  tx_np,
  output logic [13:0]  tx_base,
  output logic [3:0]   tx_fbe,
  output logic [3:0]   tx_lbe,
  output logic [5:0]   tx_seq,
  output logic [3:0]   tx_poff,
  input  logic         tx_busy,
  input  logic         tx_idle,
  input  logic         tx_acc,        // the packet engine took the job (tx_start is held until then: a straddling engine can leave
                                      // its held-open beat for the stream in the very cycle a registered pulse would arrive)
  input  logic         tx_done,
  // sequence number echo
  input  logic [5:0]   seq0,
  input  logic         seq_v0,
  input  logic [5:0]   seq1,
  input  logic         seq_v1,
  // MSI
  output logic [31:0]  msi_int,
  input  logic         msi_sent,
  input  logic         msi_fail,
  // MSI-X: a completion raises a request for vector `msix_vec` (one pulse); ep_msix owns the pending bit, the table lookup, the
  // vector / function mask and the message (a masked vector stays pending in the PBA until it is unmasked). `msix_ok` = MSI-X is
  // enabled and the vector is in the table (otherwise MSI_FAIL); `msix_fail` pulses when a message is given up after retries.
  output logic         msix_req,
  output logic [7:0]   msix_vec,
  input  logic         msix_ok,
  input  logic         msix_fail,
  // legacy interrupt: level while the interrupt-pending bit is set and INTx is selected
  output logic         intx_level,
  output logic         irq_pending
);
  localparam logic [2:0] D_IDLE = 3'd0, D_RD = 3'd1, D_WR_ISSUE = 3'd2, D_WR_WAIT = 3'd3,
                         D_SEQ = 3'd4, D_MSI_P = 3'd5, D_MSI_W = 3'd6, D_FLUSH = 3'd7;
  localparam int LOFF = (OFFM > 1) ? $clog2(OFFM) : 1;

  logic [2:0]  st;
  logic [63:0] r_src;
  logic [31:0] r_len, r_dst;
  logic        s_done, s_err, s_msifail;
  logic [3:0]  s_ec;
  logic        irq_msix_sel, irq_intx_sel;   // IRQ_CTRL: 0 = MSI (default), MSI-X, or INTx
  logic [7:0]  irq_vec;                      // MSI-X vector the completion raises
  assign msix_vec    = irq_vec;
  assign intx_level  = irq_pending && irq_intx_sel;
  logic        busy;
  assign busy = (st != D_IDLE);

  function automatic logic [31:0] mrg(input logic [31:0] o, input logic [31:0] n, input logic [3:0] b);
    mrg = {b[3] ? n[31:24] : o[31:24], b[2] ? n[23:16] : o[23:16], b[1] ? n[15:8] : o[15:8], b[0] ? n[7:0] : o[7:0]};
  endfunction

  always_comb begin
    case (reg_raddr)
      4'd0:    reg_rdata = r_src[31:0];
      4'd1:    reg_rdata = r_src[63:32];
      4'd2:    reg_rdata = r_len;
      4'd3:    reg_rdata = r_dst;
      4'd5:    reg_rdata = {24'h0, s_ec, s_msifail, busy, s_err, s_done};
      4'd6:    reg_rdata = {16'h0, irq_vec, 6'h0, irq_intx_sel, irq_msix_sel};
      4'd7:    reg_rdata = {31'h0, irq_pending};
      default: reg_rdata = 32'h0;
    endcase
  end

  // ---- tag table ----
  logic [31:0] tag_busy;
  logic [14:0] t_ptr [0:31];
  logic [14:0] t_end [0:31];

  logic [4:0] free_idx;
  logic       tag_full;
  always_comb begin
    free_idx = 5'd0;
    for (int i = 31; i >= 0; i--) if (!tag_busy[i]) free_idx = 5'(i);
    tag_full = &tag_busy;
  end

  // ---- RC consumer decode ----
  logic [31:0] rc0, rc1, rc2;
  logic [7:0]  rc_tag;
  logic [4:0]  t5;
  logic        tag_ok, rc_clean, pay_ok, rc_over;
  logic [3:0]  rc_ec;
  logic        rc_compl;
  logic [2:0]  rc_stat;
  logic        rc_poison;
  always_comb begin
    rc_tag    = rc2[7:0];
    t5        = rc_tag[4:0];
    rc_ec     = rc0[15:12];
    rc_compl  = rc0[30];
    rc_stat   = rc1[13:11];
    rc_poison = rc1[14];
    tag_ok    = (rc_tag < 8'd32) && tag_busy[t5];
    rc_clean  = (rc_ec == 4'd0) && (rc_stat == 3'd0) && !rc_poison;
    pay_ok    = tag_ok && rc_clean && (t_ptr[t5] < t_end[t5]);
  end
  assign wr_req       = i_valid && i_pay && pay_ok;
  assign wr_addr      = t_ptr[t5][13:0];
  assign wr_data      = i_data;
  assign i_ready      = !(i_pay && pay_ok) || wr_gnt;
  assign i_done_ready = 1'b1;

  // ---- request chunking ----
  logic [12:0] mps_b, mrrs_b;
  always_comb begin
    mps_b  = 13'd128 << cfg_mps;
    mrrs_b = (cfg_mrrs > 3'd5) ? 13'd4096 : (13'd128 << cfg_mrrs);
  end

  logic [31:0] rd_off, wr_off;
  logic [63:0] rd_addr_c, wr_addr_c;
  logic [31:0] rd_rem, wr_rem;
  logic [12:0] to4k_r, to4k_w, rd_clen, wr_clen;
  logic [31:0] wr_clen_q;
  logic [31:0] ptr0_w;
  always_comb begin
    rd_addr_c = r_src + 64'(rd_off);
    wr_addr_c = r_src + 64'(r_len) + 64'(wr_off);
    rd_rem    = r_len - rd_off;
    wr_rem    = r_len - wr_off;
    to4k_r    = 13'd4096 - 13'(rd_addr_c[11:0]);
    to4k_w    = 13'd4096 - 13'(wr_addr_c[11:0]);
    rd_clen   = 13'(rd_rem);
    if (rd_rem > 32'(mrrs_b)) rd_clen = mrrs_b;
    if (rd_clen > to4k_r)     rd_clen = to4k_r;
    wr_clen   = 13'(wr_rem);
    if (wr_rem > 32'(mps_b))  wr_clen = mps_b;
    if (wr_clen > to4k_w)     wr_clen = to4k_w;
    ptr0_w    = (r_dst + rd_off) >> 2;
  end

  logic [10:0] rd_ndw, wr_ndw;
  assign rd_ndw = 11'(rd_clen >> 2);
  assign wr_ndw = 11'(wr_clen >> 2);

  logic [3:0]  retries;
  logic [5:0]  wcnt;
  logic        seq_seen;
  logic [5:0]  cur_seq;
  logic [32:0] dst_end;
  logic        bad_cfg;
  logic        go;
  logic        can_issue, rd_idle;
  assign dst_end = {1'b0, r_dst} + {1'b0, r_len};
  assign bad_cfg = (r_len == 32'h0) || (r_len[1:0] != 2'b00) || (r_src[1:0] != 2'b00) ||
                   (r_dst[1:0] != 2'b00) || (dst_end > 33'h10000);
  assign go = reg_we && (reg_waddr == 4'd4) && reg_wbe[0] && reg_wdata[0] && (st == D_IDLE);
  assign can_issue = (st == D_RD) && !s_err && (rd_off < r_len) && !tag_full && !tx_busy && !tx_start;
  assign rd_idle   = (rd_off >= r_len) || s_err;

  assign tx_seq = wcnt;

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= D_IDLE;
      r_src <= '0; r_len <= '0; r_dst <= '0;
      s_done <= 1'b0; s_err <= 1'b0; s_msifail <= 1'b0; s_ec <= '0;
      tag_busy <= '0;
      for (int i = 0; i < 32; i++) begin t_ptr[i] <= '0; t_end[i] <= '0; end
      rc0 <= '0; rc1 <= '0; rc2 <= '0; rc_over <= 1'b0;
      rd_off <= '0; wr_off <= '0; wr_clen_q <= '0;
      retries <= '0; wcnt <= '0; seq_seen <= 1'b0; cur_seq <= '0;
      tx_start <= 1'b0; tx_hdr <= '0; tx_np <= '0; tx_base <= '0; tx_fbe <= '0; tx_lbe <= '0;
      msi_int <= '0;
      irq_msix_sel <= 1'b0; irq_intx_sel <= 1'b0; irq_vec <= '0; irq_pending <= 1'b0;
      msix_req <= 1'b0; tx_poff <= '0;
    end else begin
      tx_start <= tx_start && !tx_acc;
      msix_req <= 1'b0;
      if (msix_fail) s_msifail <= 1'b1;

      // ---------------- register file ----------------
      if (reg_we) begin
        if (!busy) begin
          case (reg_waddr)
            4'd0: r_src[31:0]  <= mrg(r_src[31:0], reg_wdata, reg_wbe);
            4'd1: r_src[63:32] <= mrg(r_src[63:32], reg_wdata, reg_wbe);
            4'd2: r_len        <= mrg(r_len, reg_wdata, reg_wbe);
            4'd3: r_dst        <= mrg(r_dst, reg_wdata, reg_wbe);
            4'd6: begin
              if (reg_wbe[0]) begin irq_msix_sel <= reg_wdata[0]; irq_intx_sel <= reg_wdata[1]; end
              if (reg_wbe[1]) irq_vec <= reg_wdata[15:8];
            end
            default: ;
          endcase
        end
        if (reg_waddr == 4'd7 && reg_wbe[0] && reg_wdata[0]) irq_pending <= 1'b0;   // IRQ_STATUS: write 1 to clear
        if (reg_waddr == 4'd5 && reg_wbe[0]) begin   // STATUS: write 1 to clear DONE / ERROR / MSI_FAIL
          if (reg_wdata[0]) s_done    <= 1'b0;
          if (reg_wdata[1]) begin s_err <= 1'b0; s_ec <= 4'h0; end
          if (reg_wdata[3]) s_msifail <= 1'b0;
        end
      end

      // ---------------- RC completion consumer ----------------
      if (i_valid && i_ready && !i_pay) begin
        case (i_idx[1:0])
          2'd0: rc0 <= i_data;
          2'd1: rc1 <= i_data;
          default: rc2 <= i_data;
        endcase
      end
      if (i_valid && i_ready && i_pay) begin
        if (pay_ok) t_ptr[t5] <= t_ptr[t5] + 15'd1;
        else if (tag_ok && rc_clean) rc_over <= 1'b1;   // more payload than requested
      end
      if (i_done) begin
        rc_over <= 1'b0;
        if (!tag_ok) begin
          s_err <= 1'b1;
          if (s_ec == 4'h0) s_ec <= (rc_ec != 4'h0) ? rc_ec : 4'h6;
        end else begin
          if (!rc_clean || i_disc || rc_over) begin
            s_err <= 1'b1;
            if (s_ec == 4'h0) s_ec <= (rc_ec != 4'h0) ? rc_ec : 4'hF;
          end
          if (rc_compl) begin
            tag_busy[t5] <= 1'b0;
            if (rc_clean && (t_ptr[t5] != t_end[t5])) begin
              s_err <= 1'b1;
              if (s_ec == 4'h0) s_ec <= 4'hE;
            end
          end
        end
      end

      // ---------------- DMA sequencer ----------------
      case (st)
        D_IDLE: begin
          if (go) begin
            s_done <= 1'b0; s_err <= 1'b0; s_msifail <= 1'b0; s_ec <= 4'h0; irq_pending <= 1'b0;
            retries <= '0; rd_off <= '0; wr_off <= '0; wcnt <= '0;
            if (bad_cfg) begin
              s_err <= 1'b1; s_ec <= 4'hD;
              st    <= D_MSI_P;
            end else begin
              st <= D_RD;
            end
          end
        end
        D_RD: begin
          if (can_issue) begin
            tag_busy[free_idx] <= 1'b1;
            t_ptr[free_idx]    <= ptr0_w[14:0];
            t_end[free_idx]    <= ptr0_w[14:0] + 15'(rd_ndw);
            // RQ descriptor: memory read, client tag = free_idx
            tx_hdr   <= {24'h0, 3'b000, free_idx, 8'h00, 8'h00, 1'b0, 4'b0000, rd_ndw, rd_addr_c[63:32], rd_addr_c[31:2], 2'b00};
            tx_np    <= 11'd0;
            tx_base  <= '0;
            tx_poff  <= 4'd0;
            tx_fbe   <= 4'hF;
            tx_lbe   <= (rd_ndw == 11'd1) ? 4'h0 : 4'hF;
            tx_start <= 1'b1;
            rd_off   <= rd_off + 32'(rd_clen);
          end else if (rd_idle && (tag_busy == 32'h0) && !tx_busy && !tx_start) begin
            if (s_err) st <= D_MSI_P;
            else       st <= D_WR_ISSUE;
          end
        end
        D_WR_ISSUE: begin
          if (!tx_busy && !tx_start) begin
            // RQ descriptor: memory write (posted), tag unused
            tx_hdr   <= {32'h0, 8'h00, 8'h00, 1'b0, 4'b0001, wr_ndw, wr_addr_c[63:32], wr_addr_c[31:2], 2'b00};
            tx_np    <= wr_ndw;
            tx_base  <= 14'((r_dst + wr_off) >> 2);
            tx_poff  <= 4'(wr_addr_c[2 +: LOFF]);   // address-aligned RQ: payload offset = host address dword mod OFFM
            tx_fbe   <= 4'hF;
            tx_lbe   <= (wr_ndw == 11'd1) ? 4'h0 : 4'hF;
            tx_start <= 1'b1;
            wr_clen_q <= 32'(wr_clen);
            cur_seq  <= wcnt;
            seq_seen <= 1'b0;
            st       <= D_WR_WAIT;
          end
        end
        D_WR_WAIT: begin
          if ((seq_v0 && seq0 == cur_seq) || (seq_v1 && seq1 == cur_seq)) seq_seen <= 1'b1;
          if (tx_done) begin
            wr_off <= wr_off + wr_clen_q;
            wcnt   <= wcnt + 6'd1;
            if (wr_off + wr_clen_q >= r_len) st <= USE_SEQ_NUM ? D_SEQ : D_FLUSH;
            else                              st <= D_WR_ISSUE;
          end
        end
        D_FLUSH: begin
          // no sequence-number echo to wait for: the interrupt follows the last write-back once the packet engine has sent it all
          if (tx_idle && !tx_start) st <= D_MSI_P;
        end
        D_SEQ: begin
          if (seq_seen || (seq_v0 && seq0 == cur_seq) || (seq_v1 && seq1 == cur_seq)) st <= D_MSI_P;
        end
        D_MSI_P: begin
          s_done      <= 1'b1;
          irq_pending <= 1'b1;
          if (irq_intx_sel) begin
            st <= D_IDLE;                      // the level of cfg_interrupt_int follows irq_pending
          end else if (irq_msix_sel) begin
            // MSI-X: ep_msix takes the request (its pending bit is set; the message goes out as soon as the vector and the function
            // are unmasked); MSI-X disabled or the vector outside the table: MSI_FAIL
            if (msix_ok) msix_req <= 1'b1;
            else         s_msifail <= 1'b1;
            st <= D_IDLE;
          end else begin
            msi_int <= 32'h1;
            st      <= D_MSI_W;
          end
        end
        D_MSI_W: begin
          msi_int  <= 32'h0;
          if (msi_sent) begin
            st <= D_IDLE;
          end else if (msi_fail) begin
            if (retries == 4'd15) begin s_msifail <= 1'b1; st <= D_IDLE; end
            else begin retries <= retries + 4'd1; st <= D_MSI_P; end
          end
        end
        default: st <= D_IDLE;
      endcase
    end
  end
endmodule

// ---------------------------------------------------------------------------------------------------
// pcie4_ref_ep: top level.
// ---------------------------------------------------------------------------------------------------
module pcie4_ref_ep #(
  parameter int AXI_W = 64,
  parameter     ALIGN = "DWORD",          // CQ/CC data alignment: "DWORD" or "ADDRESS" (at 512 bits: 128-bit address-aligned)
  parameter     RQ_ALIGN = "DWORD",       // RQ/RC data alignment: "DWORD" or "ADDRESS" (PG213 lets the two pairs differ)
  parameter bit USE_SEQ_NUM = 1'b0,       // wait for pcie_rq_seq_num echo before raising the MSI
  parameter bit CQ_STRADDLE = 1'b0,       // CQ input straddle (512 bits only): up to 2 TLPs per beat, tlast/tkeep ignored
  parameter bit CC_STRADDLE = 1'b0,       // CC output straddle (512 bits only): TLPs share beats, tkeep all ones / tlast 0
  parameter bit RQ_STRADDLE = 1'b0,       // RQ output straddle (512 bits only)
  parameter bit RC_STRADDLE = 1'b0,       // RC input straddle (256: 2 TLPs, 512: up to 4); ignored at 64/128
  parameter bit RC_4TLP     = 1'b0,       // RC 512 4-TLP mode (the decode is the same as the 2-TLP mode; informational)
  parameter int MSIX_NV      = 1,           // MSI-X table entries mirrored from BAR0 writes (the shell's table size, up to 256)
  parameter int MSIX_TBL_OFF = 'hE000,      // byte offset of the MSI-X table in BAR0 (the shell's PF0_MSIX_CAP_TABLE_OFFSET)
  parameter int MSIX_PBA_OFF = 0,           // byte offset of the MSI-X PBA in BAR0 (PF0_MSIX_CAP_PBA_OFFSET); 0 = no PBA window
  parameter logic [63:0] DSN = 64'h0123_4567_89AB_CDEF  // cfg_dsn
) (
  input  logic                 user_clk,
  input  logic                 user_reset,
  input  logic                 user_lnk_up,

  // Completer reQuest (block -> user)
  input  logic [AXI_W-1:0]     m_axis_cq_tdata,
  input  logic [AXI_W/32-1:0]  m_axis_cq_tkeep,
  input  logic                 m_axis_cq_tlast,
  output logic                 m_axis_cq_tready,
  input  logic [((AXI_W==512)?183:88)-1:0] m_axis_cq_tuser,
  input  logic                 m_axis_cq_tvalid,

  // Completer Completion (user -> block)
  output logic [AXI_W-1:0]     s_axis_cc_tdata,
  output logic [AXI_W/32-1:0]  s_axis_cc_tkeep,
  output logic                 s_axis_cc_tlast,
  input  logic [3:0]           s_axis_cc_tready,
  output logic [((AXI_W==512)?81:33)-1:0]  s_axis_cc_tuser,
  output logic                 s_axis_cc_tvalid,

  // Requester reQuest (user -> block)
  output logic [AXI_W-1:0]     s_axis_rq_tdata,
  output logic [AXI_W/32-1:0]  s_axis_rq_tkeep,
  output logic                 s_axis_rq_tlast,
  input  logic [3:0]           s_axis_rq_tready,
  output logic [((AXI_W==512)?137:62)-1:0] s_axis_rq_tuser,
  output logic                 s_axis_rq_tvalid,

  // Requester Completion (block -> user)
  input  logic [AXI_W-1:0]     m_axis_rc_tdata,
  input  logic [AXI_W/32-1:0]  m_axis_rc_tkeep,
  input  logic                 m_axis_rc_tlast,
  output logic                 m_axis_rc_tready,
  input  logic [((AXI_W==512)?161:75)-1:0] m_axis_rc_tuser,
  input  logic                 m_axis_rc_tvalid,

  // RQ tag / sequence / flow-control status (block -> user)
  input  logic [5:0]           pcie_rq_seq_num0,
  input  logic                 pcie_rq_seq_num_vld0,
  input  logic [5:0]           pcie_rq_seq_num1,
  input  logic                 pcie_rq_seq_num_vld1,
  input  logic [7:0]           pcie_rq_tag0,
  input  logic [7:0]           pcie_rq_tag1,
  input  logic [3:0]           pcie_rq_tag_av,
  input  logic                 pcie_rq_tag_vld0,
  input  logic                 pcie_rq_tag_vld1,
  input  logic [3:0]           pcie_tfc_nph_av,
  input  logic [3:0]           pcie_tfc_npd_av,
  output logic [1:0]           pcie_cq_np_req,
  input  logic [5:0]           pcie_cq_np_req_count,

  // configuration status used by a PIO/DMA application
  input  logic [1:0]           cfg_max_payload,
  input  logic [2:0]           cfg_max_read_req,

  // MSI, one vector (function 0)
  input  logic [3:0]           cfg_interrupt_msi_enable,
  input  logic [11:0]          cfg_interrupt_msi_mmenable,
  input  logic                 cfg_interrupt_msi_mask_update,
  input  logic [31:0]          cfg_interrupt_msi_data,
  output logic [1:0]           cfg_interrupt_msi_select,
  output logic [31:0]          cfg_interrupt_msi_int,
  output logic [31:0]          cfg_interrupt_msi_pending_status,
  output logic                 cfg_interrupt_msi_pending_status_data_enable,
  output logic [1:0]           cfg_interrupt_msi_pending_status_function_num,
  input  logic                 cfg_interrupt_msi_sent,
  input  logic                 cfg_interrupt_msi_fail,
  output logic [2:0]           cfg_interrupt_msi_attr,
  output logic                 cfg_interrupt_msi_tph_present,
  output logic [1:0]           cfg_interrupt_msi_tph_type,
  output logic [7:0]           cfg_interrupt_msi_tph_st_tag,
  output logic [7:0]           cfg_interrupt_msi_function_number,

  // legacy INTx (INTA), function-level reset, MSI-X (external table), device serial number
  output logic [3:0]           cfg_interrupt_int,
  output logic [3:0]           cfg_interrupt_pending,
  input  logic                 cfg_interrupt_sent,
  input  logic [3:0]           cfg_flr_in_process,
  output logic [3:0]           cfg_flr_done,
  input  logic [3:0]           cfg_interrupt_msix_enable,
  input  logic [3:0]           cfg_interrupt_msix_mask,
  output logic [63:0]          cfg_interrupt_msix_address,
  output logic [31:0]          cfg_interrupt_msix_data,
  output logic                 cfg_interrupt_msix_int,
  output logic [63:0]          cfg_dsn
);
  localparam int  W    = AXI_W;
  localparam int  DPB  = W / 32;
  localparam bit  W512 = (W == 512);
  // Supported: 64, 128, 256, 512. Straddle (512 bits: CQ, CC, RQ; 256/512: RC) needs Dword-aligned payloads (PG213 3.4): an
  // interface with straddle enabled whose pair is address-aligned is a configuration error.
  localparam bit  CQ_ST = CQ_STRADDLE && W512;
  localparam bit  CC_ST = CC_STRADDLE && W512;
  localparam bit  RQ_ST = RQ_STRADDLE && W512;
  localparam bit  RC_ST = RC_STRADDLE && (W == 256 || W == 512);
  // address-aligned pairs: CQ/CC and RQ/RC (at 512 bits: 128-bit address-aligned, the payload follows the descriptor's
  // 128-bit sub-beat in the same beat; below 512 bits it starts in the next beat; the offset is taken modulo OFFM dwords)
  localparam bit  ADDR_ALIGN = (ALIGN == "ADDRESS") || (ALIGN == "ADDRESS_ALIGNED");
  localparam bit  RQ_ADDR_ALIGN = (RQ_ALIGN == "ADDRESS") || (RQ_ALIGN == "ADDRESS_ALIGNED");
  localparam int  OFFM = W512 ? 4 : DPB;
  localparam int  LOFF = $clog2(OFFM);
  if ((CQ_ST || CC_ST) && ADDR_ALIGN) $fatal(1, "pcie4_ref_ep: CQ/CC straddle needs DWORD alignment (PG213 3.4)");
  if ((RQ_ST || RC_ST) && RQ_ADDR_ALIGN) $fatal(1, "pcie4_ref_ep: RQ/RC straddle needs DWORD alignment (PG213 3.4)");
  localparam int  PBA_DW  = MSIX_PBA_OFF / 4;
  localparam int  PBA_N   = (MSIX_NV + 31) / 32;       // PBA dwords

  // Function-level reset: while cfg_flr_in_process[0] is high every register and state machine of the function is reset
  // (the RAM, being memory, is not); cfg_flr_done[0] pulses once per FLR, after 8 cycles in reset.
  logic       rst;
  logic [3:0] flr_cnt;
  assign rst = user_reset | cfg_flr_in_process[0];
  always_ff @(posedge user_clk) begin
    if (user_reset) begin
      flr_cnt <= 4'd0;
      cfg_flr_done <= 4'b0000;
    end else begin
      cfg_flr_done <= 4'b0000;
      if (cfg_flr_in_process[0]) begin
        if (flr_cnt != 4'd8) flr_cnt <= flr_cnt + 4'd1;
        if (flr_cnt == 4'd7) cfg_flr_done <= 4'b0001;
      end else begin
        flr_cnt <= 4'd0;
      end
    end
  end
  assign cfg_dsn = DSN;

  // ---------------- tie-offs ----------------
  assign pcie_cq_np_req = 2'b11;    // no selective non-posted backpressure
  assign cfg_interrupt_msi_select = 2'b00;
  assign cfg_interrupt_msi_pending_status = 32'h0;
  assign cfg_interrupt_msi_pending_status_data_enable = 1'b0;
  assign cfg_interrupt_msi_pending_status_function_num = 2'b00;
  assign cfg_interrupt_msi_attr = 3'b000;
  assign cfg_interrupt_msi_tph_present = 1'b0;
  assign cfg_interrupt_msi_tph_type = 2'b00;
  assign cfg_interrupt_msi_tph_st_tag = 8'h00;
  assign cfg_interrupt_msi_function_number = 8'h00;

  // ---------------- RAM (64 KiB, BAR0) with shared ports ----------------
  logic [31:0] ram [0:16383];
  initial begin
    for (int i = 0; i < 16384; i++) ram[i] = 32'h0;
  end

  function automatic logic [31:0] mrg(input logic [31:0] o, input logic [31:0] n, input logic [3:0] b);
    mrg = {b[3] ? n[31:24] : o[31:24], b[2] ? n[23:16] : o[23:16], b[1] ? n[15:8] : o[15:8], b[0] ? n[7:0] : o[7:0]};
  endfunction

  // write ports: A = PIO (priority), B = DMA reassembly
  logic        wa_req, wb_req, wa_gnt, wb_gnt;
  logic [13:0] wa_addr, wb_addr;
  logic [31:0] wa_data, wb_data;
  logic [3:0]  wa_be;
  assign wa_gnt = wa_req;
  assign wb_gnt = wb_req && !wa_req;

  // the PBA window (BAR0 + MSIX_PBA_OFF) is read only: PIO writes there are dropped
  logic pba_wr;
  assign pba_wr = (MSIX_PBA_OFF != 0) && (wa_addr >= 14'(PBA_DW)) && (wa_addr < 14'(PBA_DW + PBA_N));
  always_ff @(posedge user_clk) begin
    if (wa_req) begin
      if (!pba_wr) ram[wa_addr] <= mrg(ram[wa_addr], wa_data, wa_be);
    end else if (wb_req) begin
      ram[wb_addr] <= wb_data;
    end
  end

  // MSI-X table mirror: the host writes the table through BAR0 (PIO writes to RAM); the mirror holds the entries the
  // function raises MSI-X from, {vector control, data, address hi, address lo}. The PBA is not modelled.
  localparam int TBL_DW = MSIX_TBL_OFF / 4;
  logic [127:0] msix_tbl [0:MSIX_NV-1];
  initial begin
    for (int i = 0; i < MSIX_NV; i++) msix_tbl[i] = 128'h0;
  end
  logic [13:0] tbl_rel;
  assign tbl_rel = wa_addr - 14'(TBL_DW);
  always_ff @(posedge user_clk) begin
    if (wa_req && wa_addr >= 14'(TBL_DW) && int'(tbl_rel) < 4 * MSIX_NV) begin
      for (int b = 0; b < 4; b++) begin
        if (wa_be[b]) msix_tbl[tbl_rel[13:2]][32 * int'(tbl_rel[1:0]) + 8 * b +: 8] <= wa_data[8 * b +: 8];
      end
    end
  end

  // read port: CC engine (overlay of the register window, priority) and RQ engine (raw RAM)
  logic        cc_rd_req, rq_rd_req, cc_rd_gnt, rq_rd_gnt, cc_rd_vld, rq_rd_vld;
  logic [13:0] cc_rd_addr, rq_rd_addr;
  logic [31:0] rd_data_r, reg_rdata;
  logic        rd_overlay;
  logic [13:0] rd_sel;
  assign cc_rd_gnt  = cc_rd_req;
  assign rq_rd_gnt  = rq_rd_req && !cc_rd_req;
  assign rd_sel     = cc_rd_req ? cc_rd_addr : rq_rd_addr;
  assign rd_overlay = cc_rd_req && (cc_rd_addr[13:4] == 10'h3C0);
  logic        rd_pba;
  logic [255:0] pba_bits;
  logic [31:0] pba_dw;
  assign rd_pba = cc_rd_req && (MSIX_PBA_OFF != 0) && (cc_rd_addr >= 14'(PBA_DW)) && (cc_rd_addr < 14'(PBA_DW + PBA_N));
  always_comb begin
    pba_dw = pba_bits[32 * int'(cc_rd_addr - 14'(PBA_DW)) +: 32];
  end
  always_ff @(posedge user_clk) begin
    if (rst) begin
      rd_data_r <= 32'h0;
      cc_rd_vld <= 1'b0;
      rq_rd_vld <= 1'b0;
    end else begin
      rd_data_r <= rd_overlay ? reg_rdata : rd_pba ? pba_dw : ram[rd_sel];
      cc_rd_vld <= cc_rd_gnt;
      rq_rd_vld <= rq_rd_gnt;
    end
  end

  // ---------------- CQ receive ----------------
  logic [3:0] cq_fbe, cq_lbe;
  logic       cq_disc;
  generate
    if (W512) begin : g_cq512
      assign cq_fbe  = m_axis_cq_tuser[3:0];
      assign cq_lbe  = m_axis_cq_tuser[11:8];
      assign cq_disc = m_axis_cq_tuser[96];
    end else begin : g_cq
      // GAP: m_axis_cq_tuser is 88 bits wide at 64/128/256 but PG213 defines only bits 84:0; bits 87:85 are ignored.
      // Only first_be[3:0], last_be[7:4] and discontinue[41] are used; byte_en, sop, tph_* and parity are not.
      assign cq_fbe  = m_axis_cq_tuser[3:0];
      assign cq_lbe  = m_axis_cq_tuser[7:4];
      assign cq_disc = m_axis_cq_tuser[41];
    end
  endgenerate

  logic        cq_o_valid, cq_o_ready, cq_o_pay, cq_o_done, cq_o_done_ready;
  logic [11:0] cq_o_idx;
  logic [31:0] cq_o_data;
  logic [3:0]  cq_o_fbe, cq_o_lbe, cq_poff;
  logic        cq_o_disc;

  generate
    if (CQ_ST) begin : g_cq_st
      ep_rx_strad #(.W(W), .ND(4), .MODE(0), .TUW(183)) u_cq (
        .clk(user_clk), .rst(rst),
        .s_tdata(m_axis_cq_tdata), .s_tuser(m_axis_cq_tuser), .s_tvalid(m_axis_cq_tvalid), .s_tready(m_axis_cq_tready),
        .o_valid(cq_o_valid), .o_ready(cq_o_ready), .o_pay(cq_o_pay), .o_idx(cq_o_idx), .o_data(cq_o_data),
        .o_done(cq_o_done), .o_done_ready(cq_o_done_ready),
        .o_fbe(cq_o_fbe), .o_lbe(cq_o_lbe), .o_disc(cq_o_disc)
      );
    end else begin : g_cq_ns
      ep_rx_deser #(.W(W), .ND(4), .ADDR_ALIGN(ADDR_ALIGN)) u_cq (
        .clk(user_clk), .rst(rst),
        .s_tdata(m_axis_cq_tdata), .s_tkeep(m_axis_cq_tkeep), .s_tlast(m_axis_cq_tlast),
        .s_tvalid(m_axis_cq_tvalid), .s_tready(m_axis_cq_tready),
        .s_fbe(cq_fbe), .s_lbe(cq_lbe), .s_disc(cq_disc), .poff(cq_poff),
        .o_valid(cq_o_valid), .o_ready(cq_o_ready), .o_pay(cq_o_pay), .o_idx(cq_o_idx), .o_data(cq_o_data),
        .o_done(cq_o_done), .o_done_ready(cq_o_done_ready),
        .o_fbe(cq_o_fbe), .o_lbe(cq_o_lbe), .o_disc(cq_o_disc)
      );
    end
  endgenerate

  // ---------------- PIO + CC ----------------
  logic         reg_we;
  logic [3:0]   reg_waddr, reg_wbe;
  logic [31:0]  reg_wdata;
  logic         cc_start, cc_use_extra, cc_busy, cc_done;
  logic [3:0]   cc_nd, cc_poff, cc_mf, cc_ml;
  logic [10:0]  cc_np;
  logic [127:0] cc_hdr;
  logic [159:0] cc_extra;
  logic [13:0]  cc_base;

  ep_pio #(.OFFM(OFFM), .ADDR_ALIGN(ADDR_ALIGN)) u_pio (
    .clk(user_clk), .rst(rst), .cfg_mps(cfg_max_payload),
    .i_valid(cq_o_valid), .i_ready(cq_o_ready), .i_pay(cq_o_pay), .i_idx(cq_o_idx), .i_data(cq_o_data),
    .i_done(cq_o_done), .i_done_ready(cq_o_done_ready), .i_fbe(cq_o_fbe), .i_lbe(cq_o_lbe), .i_disc(cq_o_disc),
    .poff(cq_poff),
    .wr_req(wa_req), .wr_addr(wa_addr), .wr_data(wa_data), .wr_be(wa_be), .wr_gnt(wa_gnt),
    .reg_we(reg_we), .reg_waddr(reg_waddr), .reg_wdata(reg_wdata), .reg_wbe(reg_wbe),
    .tx_start(cc_start), .tx_nd(cc_nd), .tx_np(cc_np), .tx_poff(cc_poff), .tx_hdr(cc_hdr),
    .tx_extra(cc_extra), .tx_use_extra(cc_use_extra), .tx_base(cc_base), .tx_mf(cc_mf), .tx_ml(cc_ml),
    .tx_busy(cc_busy), .tx_done(cc_done)
  );

  logic [W-1:0]    cc_tdata;
  logic [DPB-1:0]  cc_tkeep;
  logic            cc_tlast, cc_tvalid, cc_tready, cc_first;
  logic [3:0]      cc_eop;
  assign cc_tready = &s_axis_cc_tready;

  logic [1:0] cc_sn, cc_sp0, cc_sp1, cc_en;
  logic [3:0] cc_ep0, cc_ep1;
  generate
    if (CC_ST) begin : g_cc_st
      logic [7:0] cc_fbe_unused, cc_lbe_unused;
      logic [5:0] cc_sq0_unused, cc_sq1_unused;
      ep_tx_strad u_cc (
        .clk(user_clk), .rst(rst), .start(cc_start), .nd(cc_nd), .np(cc_np), .hdr(cc_hdr),
        .extra(cc_extra), .use_extra(cc_use_extra), .base_dw(cc_base), .mf(cc_mf), .ml(cc_ml),
        .j_fbe(4'h0), .j_lbe(4'h0), .j_seq(6'h0),
        .busy(cc_busy), .idle(), .accept(), .done(cc_done),
        .rd_req(cc_rd_req), .rd_addr(cc_rd_addr), .rd_gnt(cc_rd_gnt), .rd_vld(cc_rd_vld), .rd_data(rd_data_r),
        .m_tdata(cc_tdata), .m_tkeep(cc_tkeep), .m_tlast(cc_tlast), .m_tvalid(cc_tvalid), .m_tready(cc_tready),
        .m_sn(cc_sn), .m_sp0(cc_sp0), .m_sp1(cc_sp1), .m_en(cc_en), .m_ep0(cc_ep0), .m_ep1(cc_ep1),
        .m_fbe(cc_fbe_unused), .m_lbe(cc_lbe_unused), .m_seq0(cc_sq0_unused), .m_seq1(cc_sq1_unused)
      );
      assign cc_first = 1'b0;
      assign cc_eop   = 4'd0;
    end else begin : g_cc_pkt
      assign {cc_sn, cc_sp0, cc_sp1, cc_en, cc_ep0, cc_ep1} = '0;
      ep_tx_pkt #(.W(W), .ADDR_ALIGN(ADDR_ALIGN)) u_cc (
        .clk(user_clk), .rst(rst), .start(cc_start), .nd(cc_nd), .np(cc_np), .poff(cc_poff), .hdr(cc_hdr),
        .extra(cc_extra), .use_extra(cc_use_extra), .base_dw(cc_base), .mf(cc_mf), .ml(cc_ml),
        .busy(cc_busy), .accept(), .done(cc_done),
        .rd_req(cc_rd_req), .rd_addr(cc_rd_addr), .rd_gnt(cc_rd_gnt), .rd_vld(cc_rd_vld), .rd_data(rd_data_r),
        .m_tdata(cc_tdata), .m_tkeep(cc_tkeep), .m_tlast(cc_tlast), .m_tvalid(cc_tvalid), .m_tready(cc_tready),
        .m_first(cc_first), .m_eop_ptr(cc_eop)
      );
    end
  endgenerate
  assign s_axis_cc_tdata  = cc_tdata;
  assign s_axis_cc_tkeep  = cc_tkeep;
  assign s_axis_cc_tlast  = cc_tlast;
  assign s_axis_cc_tvalid = cc_tvalid;
  // CC tuser: discontinue = 0, parity = 0. 512: is_sop/is_eop (a single TLP per packet, or the markers of the straddled stream).
  // GAP: parity bits are not generated (PG213: held 0 when core parity checking is off); CC descriptor bit 47 is undocumented, driven 0.
  generate
    if (W512) begin : g_cc_tuser512
      always_comb begin
        s_axis_cc_tuser = '0;
        if (CC_ST) begin
          s_axis_cc_tuser[1:0]   = {cc_sn == 2'd2, cc_sn != 2'd0};
          s_axis_cc_tuser[3:2]   = cc_sp0;
          s_axis_cc_tuser[5:4]   = cc_sp1;
          s_axis_cc_tuser[7:6]   = {cc_en == 2'd2, cc_en != 2'd0};
          s_axis_cc_tuser[11:8]  = cc_ep0;
          s_axis_cc_tuser[15:12] = cc_ep1;
        end else begin
          s_axis_cc_tuser[1:0]  = cc_first ? 2'b01 : 2'b00;
          s_axis_cc_tuser[7:6]  = cc_tlast ? 2'b01 : 2'b00;
          s_axis_cc_tuser[11:8] = cc_tlast ? cc_eop : 4'd0;
        end
      end
    end else begin : g_cc_tuser
      assign s_axis_cc_tuser = '0;
    end
  endgenerate

  // ---------------- RC receive + DMA ----------------
  // GAP: RC tuser byte_en, parity, is_sof_*/is_eof_* and descriptor bits 31/47 (undocumented) are ignored; only discontinue is used.
  logic       rc_disc;
  generate
    if (W512) begin : g_rc512
      assign rc_disc = m_axis_rc_tuser[96];
    end else begin : g_rc
      assign rc_disc = m_axis_rc_tuser[42];
    end
  endgenerate

  logic        rc_o_valid, rc_o_ready, rc_o_pay, rc_o_done, rc_o_done_ready, rc_o_disc;
  logic [3:0]  rc_poff;
  logic [31:0] rc_d0;       // first descriptor dword of the completion being received: lower address in bits 11:0
  always_ff @(posedge user_clk) begin
    if (rst) rc_d0 <= 32'h0;
    else if (rc_o_valid && rc_o_ready && !rc_o_pay && rc_o_idx == 12'd0) rc_d0 <= rc_o_data;
  end
  // address-aligned RC: the payload sits at the offset of the completion's lower address (dword, modulo OFFM)
  assign rc_poff = RQ_ADDR_ALIGN ? 4'(rc_d0[2 +: LOFF]) : 4'd0;
  logic [11:0] rc_o_idx;
  logic [31:0] rc_o_data;
  logic [3:0]  rc_o_fbe_unused, rc_o_lbe_unused;

  generate
    if (RC_ST) begin : g_rc_st
      ep_rx_strad #(.W(W), .ND(3), .MODE(W512 ? 2 : 1), .TUW(W512 ? 161 : 75)) u_rc (
        .clk(user_clk), .rst(rst),
        .s_tdata(m_axis_rc_tdata), .s_tuser(m_axis_rc_tuser), .s_tvalid(m_axis_rc_tvalid), .s_tready(m_axis_rc_tready),
        .o_valid(rc_o_valid), .o_ready(rc_o_ready), .o_pay(rc_o_pay), .o_idx(rc_o_idx), .o_data(rc_o_data),
        .o_done(rc_o_done), .o_done_ready(rc_o_done_ready),
        .o_fbe(rc_o_fbe_unused), .o_lbe(rc_o_lbe_unused), .o_disc(rc_o_disc)
      );
    end else begin : g_rc_ns
      ep_rx_deser #(.W(W), .ND(3), .ADDR_ALIGN(RQ_ADDR_ALIGN)) u_rc (
        .clk(user_clk), .rst(rst),
        .s_tdata(m_axis_rc_tdata), .s_tkeep(m_axis_rc_tkeep), .s_tlast(m_axis_rc_tlast),
        .s_tvalid(m_axis_rc_tvalid), .s_tready(m_axis_rc_tready),
        .s_fbe(4'h0), .s_lbe(4'h0), .s_disc(rc_disc), .poff(rc_poff),
        .o_valid(rc_o_valid), .o_ready(rc_o_ready), .o_pay(rc_o_pay), .o_idx(rc_o_idx), .o_data(rc_o_data),
        .o_done(rc_o_done), .o_done_ready(rc_o_done_ready),
        .o_fbe(rc_o_fbe_unused), .o_lbe(rc_o_lbe_unused), .o_disc(rc_o_disc)
      );
    end
  endgenerate

  logic         rq_start, rq_busy, rq_done;
  logic [127:0] rq_hdr;
  logic [10:0]  rq_np;
  logic [13:0]  rq_base;
  logic [3:0]   rq_fbe, rq_lbe;
  logic [5:0]   rq_seq;
  logic [31:0]  msi_int_w;
  logic [7:0]   msix_vec;
  logic         intx_level, irq_pend;
  logic         msix_int_w, msix_req, msix_ok, msix_giveup;
  logic [63:0]  msix_addr_w;
  logic [31:0]  msix_data_w;
  logic [127:0] msix_entry;
  logic [7:0]   scan_vec;
  logic [3:0]   rq_poff;
  logic         rq_idle, rq_acc;
  assign msix_ok    = cfg_interrupt_msix_enable[0] && (int'(msix_vec) < MSIX_NV);
  assign msix_entry = msix_tbl[scan_vec % MSIX_NV];
  ep_msix #(.NV(MSIX_NV)) u_msix (
    .clk(user_clk), .rst(rst), .en(cfg_interrupt_msix_enable[0]), .fmask(cfg_interrupt_msix_mask[0]),
    .req(msix_req), .req_vec(msix_vec), .pba(pba_bits), .scan_vec(scan_vec), .scan_entry(msix_entry),
    .msix_int(msix_int_w), .msix_addr(msix_addr_w), .msix_data(msix_data_w),
    .sent(cfg_interrupt_msi_sent), .fail(cfg_interrupt_msi_fail), .give_up(msix_giveup)
  );

  ep_dma #(.USE_SEQ_NUM(USE_SEQ_NUM), .OFFM(OFFM)) u_dma (
    .clk(user_clk), .rst(rst), .cfg_mps(cfg_max_payload), .cfg_mrrs(cfg_max_read_req),
    .reg_we(reg_we), .reg_waddr(reg_waddr), .reg_wdata(reg_wdata), .reg_wbe(reg_wbe),
    .reg_raddr(cc_rd_addr[3:0]), .reg_rdata(reg_rdata),
    .i_valid(rc_o_valid), .i_ready(rc_o_ready), .i_pay(rc_o_pay), .i_idx(rc_o_idx), .i_data(rc_o_data),
    .i_done(rc_o_done), .i_done_ready(rc_o_done_ready), .i_disc(rc_o_disc),
    .wr_req(wb_req), .wr_addr(wb_addr), .wr_data(wb_data), .wr_gnt(wb_gnt),
    .tx_start(rq_start), .tx_hdr(rq_hdr), .tx_np(rq_np), .tx_base(rq_base), .tx_fbe(rq_fbe), .tx_lbe(rq_lbe),
    .tx_seq(rq_seq), .tx_poff(rq_poff), .tx_busy(rq_busy), .tx_idle(rq_idle), .tx_acc(rq_acc), .tx_done(rq_done),
    .seq0(pcie_rq_seq_num0), .seq_v0(pcie_rq_seq_num_vld0), .seq1(pcie_rq_seq_num1), .seq_v1(pcie_rq_seq_num_vld1),
    .msi_int(msi_int_w), .msi_sent(cfg_interrupt_msi_sent), .msi_fail(cfg_interrupt_msi_fail),
    .msix_req(msix_req), .msix_vec(msix_vec), .msix_ok(msix_ok), .msix_fail(msix_giveup),
    .intx_level(intx_level), .irq_pending(irq_pend)
  );
  assign cfg_interrupt_msi_int = msi_int_w;
  assign cfg_interrupt_msix_int     = msix_int_w;
  assign cfg_interrupt_msix_address = msix_addr_w;
  assign cfg_interrupt_msix_data    = msix_data_w;
  assign cfg_interrupt_int          = {3'b000, intx_level};
  assign cfg_interrupt_pending      = {3'b000, intx_level};

  logic [W-1:0]    rq_tdata;
  logic [DPB-1:0]  rq_tkeep;
  logic            rq_tlast, rq_tvalid, rq_tready, rq_first;
  logic [3:0]      rq_eop;
  assign rq_tready = &s_axis_rq_tready;

  logic [1:0] rq_sn, rq_sp0, rq_sp1, rq_en;
  logic [3:0] rq_ep0, rq_ep1;
  logic [7:0] rq_mfbe, rq_mlbe;
  logic [5:0] rq_sq0, rq_sq1;
  generate
    if (RQ_ST) begin : g_rq_st
      ep_tx_strad u_rq (
        .clk(user_clk), .rst(rst), .start(rq_start), .nd(4'd4), .np(rq_np), .hdr(rq_hdr),
        .extra(160'h0), .use_extra(1'b0), .base_dw(rq_base), .mf(4'hF), .ml(4'hF),
        .j_fbe(rq_fbe), .j_lbe(rq_lbe), .j_seq(rq_seq),
        .busy(rq_busy), .idle(rq_idle), .accept(rq_acc), .done(rq_done),
        .rd_req(rq_rd_req), .rd_addr(rq_rd_addr), .rd_gnt(rq_rd_gnt), .rd_vld(rq_rd_vld), .rd_data(rd_data_r),
        .m_tdata(rq_tdata), .m_tkeep(rq_tkeep), .m_tlast(rq_tlast), .m_tvalid(rq_tvalid), .m_tready(rq_tready),
        .m_sn(rq_sn), .m_sp0(rq_sp0), .m_sp1(rq_sp1), .m_en(rq_en), .m_ep0(rq_ep0), .m_ep1(rq_ep1),
        .m_fbe(rq_mfbe), .m_lbe(rq_mlbe), .m_seq0(rq_sq0), .m_seq1(rq_sq1)
      );
      assign rq_first = 1'b0;
      assign rq_eop   = 4'd0;
    end else begin : g_rq_pkt
      assign {rq_sn, rq_sp0, rq_sp1, rq_en, rq_ep0, rq_ep1, rq_mfbe, rq_mlbe, rq_sq0, rq_sq1} = '0;
      ep_tx_pkt #(.W(W), .ADDR_ALIGN(RQ_ADDR_ALIGN)) u_rq (
        .clk(user_clk), .rst(rst), .start(rq_start), .nd(4'd4), .np(rq_np), .poff(rq_poff), .hdr(rq_hdr),
        .extra(160'h0), .use_extra(1'b0), .base_dw(rq_base), .mf(4'hF), .ml(4'hF),
        .busy(rq_busy), .accept(rq_acc), .done(rq_done),
        .rd_req(rq_rd_req), .rd_addr(rq_rd_addr), .rd_gnt(rq_rd_gnt), .rd_vld(rq_rd_vld), .rd_data(rd_data_r),
        .m_tdata(rq_tdata), .m_tkeep(rq_tkeep), .m_tlast(rq_tlast), .m_tvalid(rq_tvalid), .m_tready(rq_tready),
        .m_first(rq_first), .m_eop_ptr(rq_eop)
      );
      assign rq_idle = !rq_busy;
    end
  endgenerate
  assign s_axis_rq_tdata  = rq_tdata;
  assign s_axis_rq_tkeep  = rq_tkeep;
  assign s_axis_rq_tlast  = rq_tlast;
  assign s_axis_rq_tvalid = rq_tvalid;

  // The RQ sequence number and byte enables are constant for the whole (non-straddled) packet; addr_offset (address-aligned RQ)
  // is the payload offset of the packet, constant as well.
  logic [5:0] rq_seq_l;
  logic [3:0] rq_fbe_l, rq_lbe_l, rq_poff_l;
  always_ff @(posedge user_clk) begin
    if (rst) begin
      rq_seq_l <= 6'h0; rq_fbe_l <= 4'h0; rq_lbe_l <= 4'h0; rq_poff_l <= 4'h0;
    end else if (rq_start) begin
      rq_seq_l <= rq_seq; rq_fbe_l <= rq_fbe; rq_lbe_l <= rq_lbe; rq_poff_l <= RQ_ADDR_ALIGN ? rq_poff : 4'h0;
    end
  end
  generate
    if (W512) begin : g_rq_tuser512
      always_comb begin
        s_axis_rq_tuser = '0;
        if (RQ_ST) begin
          s_axis_rq_tuser[7:0]    = rq_mfbe;
          s_axis_rq_tuser[15:8]   = rq_mlbe;
          s_axis_rq_tuser[21:20]  = {rq_sn == 2'd2, rq_sn != 2'd0};
          s_axis_rq_tuser[23:22]  = rq_sp0;
          s_axis_rq_tuser[25:24]  = rq_sp1;
          s_axis_rq_tuser[27:26]  = {rq_en == 2'd2, rq_en != 2'd0};
          s_axis_rq_tuser[31:28]  = rq_ep0;
          s_axis_rq_tuser[35:32]  = rq_ep1;
          s_axis_rq_tuser[66:61]  = rq_sq0;
          s_axis_rq_tuser[72:67]  = rq_sq1;
        end else begin
          s_axis_rq_tuser[3:0]    = rq_fbe_l;
          s_axis_rq_tuser[11:8]   = rq_lbe_l;
          s_axis_rq_tuser[19:16]  = rq_poff_l;
          s_axis_rq_tuser[21:20]  = rq_first ? 2'b01 : 2'b00;
          s_axis_rq_tuser[27:26]  = rq_tlast ? 2'b01 : 2'b00;
          s_axis_rq_tuser[31:28]  = rq_tlast ? rq_eop : 4'd0;
          s_axis_rq_tuser[66:61]  = rq_seq_l;
        end
      end
    end else begin : g_rq_tuser
      always_comb begin
        s_axis_rq_tuser = '0;
        s_axis_rq_tuser[3:0]    = rq_fbe_l;
        s_axis_rq_tuser[7:4]    = rq_lbe_l;
        s_axis_rq_tuser[10:8]   = rq_poff_l[2:0];
        s_axis_rq_tuser[27:24]  = rq_seq_l[3:0];
        s_axis_rq_tuser[61:60]  = rq_seq_l[5:4];
      end
    end
  endgenerate

  // unused inputs (documented in README): lint hint only
  logic unused_ok;
  assign unused_ok = &{1'b0, user_lnk_up, pcie_rq_tag0, pcie_rq_tag1, pcie_rq_tag_av, pcie_rq_tag_vld0, pcie_rq_tag_vld1,
                       pcie_tfc_nph_av, pcie_tfc_npd_av, pcie_cq_np_req_count, cfg_interrupt_msi_enable,
                       cfg_interrupt_msi_mmenable, cfg_interrupt_msi_mask_update, cfg_interrupt_msi_data,
                       cc_busy, RC_4TLP, cfg_interrupt_sent, cfg_flr_in_process[3:1],
                       cfg_interrupt_msix_enable[3:1], cfg_interrupt_msix_mask[3:1]};
endmodule
