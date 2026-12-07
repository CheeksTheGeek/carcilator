// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Straddled-stream helpers shared by pcie4_ref_ep and pcie4_pio (compile this file with either): ep_rx_strad decodes a
// straddled CQ / RC stream into a dword stream, ep_tx_strad builds a straddled CC / RQ stream. Rules: crates/pcie4-axis/STRADDLE.md.

// ---------------------------------------------------------------------------------------------------
// ep_rx_strad: straddled AXI4-Stream (continuous stream: tkeep all ones, tlast 0, both ignored) -> the same dword
// stream as ep_rx_deser. TLP boundaries come only from the tuser start/end markers (crates/pcie4-axis/STRADDLE.md):
//   MODE 0: CQ at 512 bits  is_sop 81:80, ptrs 83:82/85:84, is_eop 87:86, ptrs 91:88/95:92, first_be 7:0, last_be 15:8, disc 96
//   MODE 1: RC at 256 bits  is_sof_0/1 = 32/33 (no pointer: lane 0, or lane 16 behind a TLP continuing into the beat),
//                           is_eof_0/1 = 37:34/41:38 ({offset, valid}), disc 42
//   MODE 2: RC at 512 bits  is_sop 67:64, ptrs 69:68..75:74, is_eop 79:76, ptrs 83:80..95:92, disc 96 (2- and 4-TLP decode alike)
// One dword per cycle in ascending position order; every TLP ends with an o_done (held until o_done_ready).
// ---------------------------------------------------------------------------------------------------
module ep_rx_strad #(
  parameter int W    = 512,
  parameter int ND   = 4,            // descriptor dwords (CQ 4, RC 3)
  parameter int MODE = 0,
  parameter int TUW  = 183
) (
  input  logic            clk,
  input  logic            rst,
  input  logic [W-1:0]    s_tdata,
  input  logic [TUW-1:0]  s_tuser,
  input  logic            s_tvalid,
  output logic            s_tready,
  output logic            o_valid,
  input  logic            o_ready,
  output logic            o_pay,
  output logic [11:0]     o_idx,
  output logic [31:0]     o_data,
  output logic            o_done,
  input  logic            o_done_ready,
  output logic [3:0]      o_fbe,
  output logic [3:0]      o_lbe,
  output logic            o_disc
);
  localparam int DPB = W / 32;

  // ---- decode of the arriving beat ----
  logic [DPB-1:0] n_sm, n_em, n_le;    // start / end / last-end position masks
  logic [7:0]     n_fbe, n_lbe;
  logic           n_disc;
  logic           open_r;              // a TLP continues into the next beat

  generate
    if (MODE == 0) begin : g_dec
      always_comb begin
        n_sm = '0; n_em = '0;
        if (s_tuser[80]) n_sm[{s_tuser[83:82], 2'b00}] = 1'b1;
        if (s_tuser[81]) n_sm[{s_tuser[85:84], 2'b00}] = 1'b1;
        if (s_tuser[86]) n_em[s_tuser[91:88]] = 1'b1;
        if (s_tuser[87]) n_em[s_tuser[95:92]] = 1'b1;
        n_fbe = s_tuser[7:0]; n_lbe = s_tuser[15:8]; n_disc = s_tuser[96];
      end
    end else if (MODE == 2) begin : g_dec
      always_comb begin
        n_sm = '0; n_em = '0;
        if (s_tuser[64]) n_sm[{s_tuser[69:68], 2'b00}] = 1'b1;
        if (s_tuser[65]) n_sm[{s_tuser[71:70], 2'b00}] = 1'b1;
        if (s_tuser[66]) n_sm[{s_tuser[73:72], 2'b00}] = 1'b1;
        if (s_tuser[67]) n_sm[{s_tuser[75:74], 2'b00}] = 1'b1;
        if (s_tuser[76]) n_em[s_tuser[83:80]] = 1'b1;
        if (s_tuser[77]) n_em[s_tuser[87:84]] = 1'b1;
        if (s_tuser[78]) n_em[s_tuser[91:88]] = 1'b1;
        if (s_tuser[79]) n_em[s_tuser[95:92]] = 1'b1;
        n_fbe = 8'h00; n_lbe = 8'h00; n_disc = s_tuser[96];
      end
    end else begin : g_dec
      always_comb begin
        n_sm = '0; n_em = '0;
        if (s_tuser[33]) begin                 // two starts: lane 0 and lane 16
          n_sm[0] = 1'b1; n_sm[4] = 1'b1;
        end else if (s_tuser[32]) begin        // one start: lane 16 behind a continuing TLP, else lane 0
          if (open_r) n_sm[4] = 1'b1; else n_sm[0] = 1'b1;
        end
        if (s_tuser[34]) n_em[s_tuser[37:35]] = 1'b1;
        if (s_tuser[38]) n_em[s_tuser[41:39]] = 1'b1;
        n_fbe = 8'h00; n_lbe = 8'h00; n_disc = s_tuser[42];
      end
    end
  endgenerate

  always_comb begin
    n_le = '0;                                 // the TLP that ends last in the beat (discontinue refers to it)
    for (int p = 0; p < DPB; p++) begin
      n_le[p] = n_em[p];
      for (int q = p + 1; q < DPB; q++) if (n_em[q]) n_le[p] = 1'b0;
    end
  end

  // ---- beat register and per-position walker ----
  logic            beat_v, pend;
  logic [W-1:0]    b_data;
  logic [DPB-1:0]  b_sm, b_em, b_le;
  logic [7:0]      b_fbe, b_lbe;
  logic            b_disc;
  logic [4:0]      slot;
  logic [11:0]     tcnt;                     // index of the next dword of the open TLP
  logic            start_here, end_here, last_here, active, item, k1;
  logic [11:0]     cur_idx;
  logic [W-1:0]    data_sh;

  always_comb begin
    start_here = 1'b0; end_here = 1'b0; last_here = 1'b0; k1 = 1'b0;
    for (int i = 0; i < DPB; i++) begin
      if (5'(i) == slot) begin
        start_here = b_sm[i]; end_here = b_em[i]; last_here = b_le[i];
      end
      if (5'(i) < slot && b_sm[i]) k1 = 1'b1;   // an earlier start in this beat: this is the second
    end
    active  = open_r || start_here;
    cur_idx = start_here ? 12'd0 : tcnt;
    item    = beat_v && !pend && (slot < 5'(DPB)) && active;
    data_sh = b_data >> (32 * int'(slot));
  end

  assign s_tready = !beat_v;
  assign o_valid  = item;
  assign o_pay    = (cur_idx >= 12'(ND));
  assign o_idx    = (cur_idx >= 12'(ND)) ? (cur_idx - 12'(ND)) : cur_idx;
  assign o_data   = data_sh[31:0];
  assign o_done   = pend;

  always_ff @(posedge clk) begin
    if (rst) begin
      beat_v <= 1'b0; pend <= 1'b0; b_data <= '0; b_sm <= '0; b_em <= '0; b_le <= '0;
      b_fbe <= '0; b_lbe <= '0; b_disc <= 1'b0; slot <= '0; tcnt <= '0; open_r <= 1'b0;
      o_fbe <= '0; o_lbe <= '0; o_disc <= 1'b0;
    end else begin
      if (s_tvalid && s_tready) begin
        beat_v <= 1'b1;
        b_data <= s_tdata; b_sm <= n_sm; b_em <= n_em; b_le <= n_le;
        b_fbe  <= n_fbe;   b_lbe <= n_lbe; b_disc <= n_disc;
        slot   <= '0;
      end else if (pend) begin
        if (o_done_ready) pend <= 1'b0;
      end else if (beat_v) begin
        if (slot < 5'(DPB)) begin
          if (!item || o_ready) slot <= slot + 5'd1;
          if (item && o_ready) begin
            if (start_here) begin
              o_fbe  <= k1 ? b_fbe[7:4] : b_fbe[3:0];
              o_lbe  <= k1 ? b_lbe[7:4] : b_lbe[3:0];
              o_disc <= 1'b0;
            end
            if (end_here) begin
              open_r <= 1'b0; tcnt <= '0; pend <= 1'b1;
              o_disc <= (start_here ? 1'b0 : o_disc) | (b_disc && last_here);
            end else begin
              open_r <= 1'b1; tcnt <= cur_idx + 12'd1;
            end
          end
        end else begin
          beat_v <= 1'b0;
        end
      end
    end
  end
endmodule

// ---------------------------------------------------------------------------------------------------
// ep_tx_strad: the straddled transmit stream of CC / RQ at 512 bits (crates/pcie4-axis/STRADDLE.md S2-S7, S11, S12). TLPs are
// built dword by dword (same job interface as ep_tx_pkt, Dword-aligned) into a 64-beat ring and placed greedily: each starts at
// the first 8-dword granule at or after the end of the previous one (lane 0 or lane 32 of a beat, the latter only behind a TLP
// that ends in the same beat at dword <= 7). A beat whose last TLP ends at dword <= 7 is "open" (a following TLP could still
// start in its upper half): it is held back until the next job starts or HOLD cycles pass, so two TLPs that follow each other
// closely share a beat. The stream is driven with tkeep all ones, tlast 0 and the markers of the per-beat meta; dwords outside
// any TLP are 0 (a valid bit per dword, the buffer is never cleared). `done` pulses when the TLP is in the ring (the next job
// may start at once); `busy` is low while a beat is held open.
// ---------------------------------------------------------------------------------------------------
module ep_tx_strad #(
  parameter int HOLD = 32,
  parameter int FLUSH_BEATS = 20     // an open beat is held only while at most this many beats are queued
) (
  input  logic            clk,
  input  logic            rst,
  input  logic            start,        // one-cycle pulse while !busy
  input  logic [3:0]      nd,
  input  logic [10:0]     np,
  input  logic [127:0]    hdr,
  input  logic [159:0]    extra,
  input  logic            use_extra,
  input  logic [13:0]     base_dw,
  input  logic [3:0]      mf,
  input  logic [3:0]      ml,
  input  logic [3:0]      j_fbe,        // RQ: first/last byte enables and sequence number of the TLP (tuser nibble of its slot)
  input  logic [3:0]      j_lbe,
  input  logic [5:0]      j_seq,
  output logic            busy,
  output logic            idle,         // nothing queued or held (every TLP has been streamed)
  output logic            accept,       // `start` is taken this cycle (idle or holding an open beat)
  output logic            done,
  output logic            rd_req,
  output logic [13:0]     rd_addr,
  input  logic            rd_gnt,
  input  logic            rd_vld,
  input  logic [31:0]     rd_data,
  output logic [511:0]    m_tdata,
  output logic [15:0]     m_tkeep,
  output logic            m_tlast,
  output logic            m_tvalid,
  input  logic            m_tready,
  output logic [1:0]      m_sn,         // number of TLPs starting / ending in this beat and their markers
  output logic [1:0]      m_sp0,
  output logic [1:0]      m_sp1,
  output logic [1:0]      m_en,
  output logic [3:0]      m_ep0,
  output logic [3:0]      m_ep1,
  output logic [7:0]      m_fbe,
  output logic [7:0]      m_lbe,
  output logic [5:0]      m_seq0,
  output logic [5:0]      m_seq1
);
  localparam logic [2:0] S_IDLE = 3'd0, S_PREP = 3'd1, S_FILL = 3'd2, S_REQ = 3'd3, S_WAIT = 3'd4, S_HOLD = 3'd5, S_STREAM = 3'd6;

  logic [2:0]   st;
  logic [3:0]   r_nd, r_mf, r_ml, r_fbe, r_lbe;
  logic [5:0]   r_seq;
  logic [10:0]  r_np;
  logic [127:0] r_hdr;
  logic [159:0] r_extra;
  logic         r_use_extra, r_open;
  logic [13:0]  r_base;
  logic [11:0]  r_total, s;
  logic [9:0]   r_sg;           // ring dword index of the TLP's first dword
  logic [9:0]   tail;           // ring dword index after the last placed TLP (beat aligned when nothing is held)
  logic [5:0]   hd;             // ring beat index of the next beat to stream
  logic [5:0]   rem;            // beats left to stream
  logic [7:0]   hold_t;

  logic [31:0]   pbuf [0:1023];
  logic [1023:0] pv;            // dword holds a TLP dword
  initial begin
    for (int i = 0; i < 1024; i++) pbuf[i] = 32'h0;
  end

  // per-beat meta (ring of 64)
  logic [1:0] mt_sn  [0:63];
  logic [1:0] mt_sp0 [0:63];
  logic [1:0] mt_sp1 [0:63];
  logic [1:0] mt_en  [0:63];
  logic [3:0] mt_ep0 [0:63];
  logic [3:0] mt_ep1 [0:63];
  logic [3:0] mt_fb0 [0:63];
  logic [3:0] mt_fb1 [0:63];
  logic [3:0] mt_lb0 [0:63];
  logic [3:0] mt_lb1 [0:63];
  logic [5:0] mt_sq0 [0:63];
  logic [5:0] mt_sq1 [0:63];
  initial begin
    for (int i = 0; i < 64; i++) begin
      mt_sn[i] = 2'd0; mt_sp0[i] = 2'd0; mt_sp1[i] = 2'd0; mt_en[i] = 2'd0; mt_ep0[i] = 4'd0; mt_ep1[i] = 4'd0;
      mt_fb0[i] = 4'd0; mt_fb1[i] = 4'd0; mt_lb0[i] = 4'd0; mt_lb1[i] = 4'd0; mt_sq0[i] = 6'd0; mt_sq1[i] = 6'd0;
    end
  end

  // ---- per-dword fill decision (Dword-aligned: header dwords then payload) ----
  logic         in_hdr;
  logic [11:0]  p;
  logic [3:0]   pm;
  logic [31:0]  hdr_w, ext_w, fill_val;
  logic [127:0] hdr_sh;
  logic [159:0] ext_sh;
  always_comb begin
    in_hdr   = (s < 12'(r_nd));
    p        = s - 12'(r_nd);
    pm       = ((p == 12'd0) ? r_mf : 4'hF) & ((p == 12'(r_np) - 12'd1) ? r_ml : 4'hF);
    hdr_sh   = r_hdr >> (32 * int'(s[2:0]));
    hdr_w    = hdr_sh[31:0];
    ext_sh   = r_extra >> (32 * int'(p[2:0]));
    ext_w    = ext_sh[31:0];
    fill_val = in_hdr ? hdr_w : ext_w;
  end
  logic need_rd;
  assign need_rd = !in_hdr && !r_use_extra;

  function automatic logic [31:0] maskw(input logic [31:0] d, input logic [3:0] m);
    maskw = {m[3] ? d[31:24] : 8'h0, m[2] ? d[23:16] : 8'h0, m[1] ? d[15:8] : 8'h0, m[0] ? d[7:0] : 8'h0};
  endfunction

  assign rd_req  = (st == S_REQ);
  assign rd_addr = r_base + 14'(p);
  assign busy    = (st != S_IDLE) && (st != S_HOLD);
  assign idle    = (st == S_IDLE);
  assign accept  = start && (st == S_IDLE || st == S_HOLD);

  // ---- placement ----
  logic [9:0] sg_c, eg_c, last_c;
  logic [5:0] used_c;
  logic [1:0] ks_c, ke_c;
  logic       fill_last;
  always_comb begin
    sg_c      = (tail + 10'd7) & 10'h3F8;                       // first 8-dword granule at or after the end of the previous TLP
    eg_c      = r_sg + 10'(r_total) - 10'd1;                    // ring index of the last dword
    last_c    = tail - 10'd1;
    used_c    = last_c[9:4] - hd + 6'd1;                        // beats from hd up to the one holding the last placed dword
    ks_c      = mt_sn[sg_c[9:4]];
    ke_c      = mt_en[eg_c[9:4]];
    fill_last = (s + 12'd1 >= r_total);
  end

  // ---- stream side ----
  logic [9:0] sidx;
  assign sidx     = {hd, 4'b0000};
  assign m_tvalid = (st == S_STREAM);
  assign m_tlast  = 1'b0;
  assign m_tkeep  = m_tvalid ? 16'hFFFF : 16'h0000;
  always_comb begin
    m_tdata = '0;
    if (st == S_STREAM) begin
      for (int i = 0; i < 16; i++) m_tdata[i*32 +: 32] = pv[sidx + 10'(i)] ? pbuf[sidx + 10'(i)] : 32'h0;
    end
    m_sn   = (st == S_STREAM) ? mt_sn[hd] : 2'd0;
    m_sp0  = (st == S_STREAM) ? mt_sp0[hd] : 2'd0;
    m_sp1  = (st == S_STREAM && mt_sn[hd] == 2'd2) ? mt_sp1[hd] : 2'd0;
    m_en   = (st == S_STREAM) ? mt_en[hd] : 2'd0;
    m_ep0  = (st == S_STREAM) ? mt_ep0[hd] : 4'd0;
    m_ep1  = (st == S_STREAM && mt_en[hd] == 2'd2) ? mt_ep1[hd] : 4'd0;
    m_fbe  = (st == S_STREAM) ? {(mt_sn[hd] == 2'd2) ? mt_fb1[hd] : 4'h0, mt_fb0[hd]} : 8'h0;
    m_lbe  = (st == S_STREAM) ? {(mt_sn[hd] == 2'd2) ? mt_lb1[hd] : 4'h0, mt_lb0[hd]} : 8'h0;
    m_seq0 = (st == S_STREAM) ? mt_sq0[hd] : 6'd0;
    m_seq1 = (st == S_STREAM && mt_sn[hd] == 2'd2) ? mt_sq1[hd] : 6'd0;
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= S_IDLE; done <= 1'b0; r_nd <= '0; r_np <= '0; r_hdr <= '0; r_extra <= '0; r_use_extra <= 1'b0; r_base <= '0;
      r_mf <= '0; r_ml <= '0; r_fbe <= '0; r_lbe <= '0; r_seq <= '0; r_total <= '0; r_sg <= '0; r_open <= 1'b0; s <= '0;
      tail <= '0; hd <= '0; rem <= '0; hold_t <= '0; pv <= '0;
      for (int i = 0; i < 64; i++) begin mt_sn[i] <= 2'd0; mt_en[i] <= 2'd0; end
    end else begin
      done <= 1'b0;
      if (start && (st == S_IDLE || st == S_HOLD)) begin
        // a job starts from idle or from a held open beat
        r_nd <= nd; r_np <= np; r_hdr <= hdr; r_extra <= extra; r_use_extra <= use_extra; r_base <= base_dw;
        r_mf <= mf; r_ml <= ml; r_fbe <= j_fbe; r_lbe <= j_lbe; r_seq <= j_seq;
        st <= S_PREP;
      end else begin
        case (st)
          S_PREP: begin
            // place the TLP: record its start in the meta of its first beat
            r_total <= 12'(r_nd) + 12'(r_np);
            r_sg    <= sg_c;
            mt_sn[sg_c[9:4]] <= ks_c + 2'd1;
            if (ks_c == 2'd0) begin
              mt_sp0[sg_c[9:4]] <= sg_c[3:2]; mt_fb0[sg_c[9:4]] <= r_fbe; mt_lb0[sg_c[9:4]] <= r_lbe; mt_sq0[sg_c[9:4]] <= r_seq;
            end else begin
              mt_sp1[sg_c[9:4]] <= sg_c[3:2]; mt_fb1[sg_c[9:4]] <= r_fbe; mt_lb1[sg_c[9:4]] <= r_lbe; mt_sq1[sg_c[9:4]] <= r_seq;
            end
            s  <= 12'd0;
            st <= S_FILL;
          end
          S_FILL: begin
            if (s == 12'd0) begin
              // first cycle of the fill: the end of the TLP is known (r_sg, r_total): its end marker, the new tail
              mt_en[eg_c[9:4]] <= ke_c + 2'd1;
              if (ke_c == 2'd0) mt_ep0[eg_c[9:4]] <= eg_c[3:0]; else mt_ep1[eg_c[9:4]] <= eg_c[3:0];
              r_open <= (eg_c[3:0] <= 4'd7);
              tail   <= eg_c + 10'd1;
            end
            if (need_rd) begin
              st <= S_REQ;
            end else begin
              pbuf[r_sg + 10'(s)] <= fill_val;
              pv[r_sg + 10'(s)]   <= 1'b1;
              s <= s + 12'd1;
              if (fill_last) begin
                done <= 1'b1;
                if (r_open && (used_c <= 6'(FLUSH_BEATS))) begin
                  st <= S_HOLD; hold_t <= 8'(HOLD);
                end else begin
                  st <= S_STREAM; rem <= used_c;
                end
              end
            end
          end
          S_REQ: if (rd_gnt) st <= S_WAIT;
          S_WAIT: begin
            if (rd_vld) begin
              pbuf[r_sg + 10'(s)] <= maskw(rd_data, pm);
              pv[r_sg + 10'(s)]   <= 1'b1;
              s <= s + 12'd1;
              if (fill_last) begin
                done <= 1'b1;
                if (r_open && (used_c <= 6'(FLUSH_BEATS))) begin
                  st <= S_HOLD; hold_t <= 8'(HOLD);
                end else begin
                  st <= S_STREAM; rem <= used_c;
                end
              end else begin
                st <= S_FILL;
              end
            end
          end
          S_HOLD: begin
            if (hold_t == 8'd0) begin
              st <= S_STREAM; rem <= used_c;
            end else begin
              hold_t <= hold_t - 8'd1;
            end
          end
          S_STREAM: if (m_tready) begin
            for (int i = 0; i < 16; i++) pv[sidx + 10'(i)] <= 1'b0;
            mt_sn[hd] <= 2'd0;
            mt_en[hd] <= 2'd0;
            hd  <= hd + 6'd1;
            rem <= rem - 6'd1;
            if (rem == 6'd1) begin
              st   <= S_IDLE;
              tail <= {hd + 6'd1, 4'b0000};
            end
          end
          default: st <= S_IDLE;
        endcase
      end
    end
  end
endmodule

