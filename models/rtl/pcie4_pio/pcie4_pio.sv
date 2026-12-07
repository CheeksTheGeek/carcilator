// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// pcie4_pio: the shell smoke test's tiny PIO application on the pcie4_uscale_plus CQ/CC interfaces (64/128/256/512 bits,
// DWORD-aligned). BAR0 is a 4 KB RAM: a CQ memory write stores its bytes (first/last byte enables), a CQ memory read is
// answered with one CplD on CC (the host keeps max read request <= max payload, so no completion splitting is needed).
// Every other request is dropped. A packet is collected whole and processed in one cycle.
//
// Straddle (512 bits, parameters CQ_STRADDLE / CC_STRADDLE = the block's AXISTEN_IF_EXT_512_CQ/CC_STRADDLE): the CQ stream is
// decoded by ep_rx_strad (ep_strad.sv: compile it with this file) from the is_sop/is_eop markers into the same whole-TLP
// collector; the CC stream is built by ep_tx_strad, so completions that follow each other closely share beats (the job takes its
// payload from the RAM through a one-cycle read port). Without straddle the completion is streamed from a buffer, one beat per
// cycle, with tlast framing.

module pcie4_pio #(
  parameter int W = 64,
  parameter bit CQ_STRADDLE = 1'b0,
  parameter bit CC_STRADDLE = 1'b0,
  localparam int TU_CQ = (W == 512) ? 183 : 88,
  localparam int TU_CC = (W == 512) ? 81 : 33
) (
  input  logic              user_clk,
  input  logic              user_reset,
  input  logic [W-1:0]      m_axis_cq_tdata,
  input  logic [W/32-1:0]   m_axis_cq_tkeep,
  input  logic              m_axis_cq_tlast,
  input  logic [TU_CQ-1:0]  m_axis_cq_tuser,
  input  logic              m_axis_cq_tvalid,
  output logic              m_axis_cq_tready,
  output logic [W-1:0]      s_axis_cc_tdata,
  output logic [W/32-1:0]   s_axis_cc_tkeep,
  output logic              s_axis_cc_tlast,
  output logic [TU_CC-1:0]  s_axis_cc_tuser,
  output logic              s_axis_cc_tvalid,
  input  logic [3:0]        s_axis_cc_tready
);
  localparam bit CQ_ST = CQ_STRADDLE && (W == 512);
  localparam bit CC_ST = CC_STRADDLE && (W == 512);
  localparam int N = W / 32;          // DWs per beat
  localparam int MAXDW = 4 + 256 + N;  // descriptor + 1 KB payload + one beat of slack

  logic [31:0] rx [0:MAXDW-1];
  logic [31:0] tx [0:MAXDW-1];
  logic [31:0] ram [0:1023];
  logic [10:0] wp, tx_n, tx_p;
  logic [3:0]  fbe, lbe;
  logic [1:0]  st;                    // 0 receive, 1 process, 2 transmit

  initial for (int k = 0; k < 1024; k++) ram[k] = 32'h0;

  function automatic logic [1:0] lead(input logic [3:0] be);   // index of the first enabled byte
    return be[0] ? 2'd0 : be[1] ? 2'd1 : be[2] ? 2'd2 : 2'd3;
  endfunction
  function automatic logic [1:0] top(input logic [3:0] be);    // index of the last enabled byte
    return be[3] ? 2'd3 : be[2] ? 2'd2 : be[1] ? 2'd1 : 2'd0;
  endfunction

  logic [10:0] dc;
  logic [3:0]  rt;
  logic [9:0]  widx;
  logic [12:0] bc;
  logic [6:0]  la;
  assign dc   = rx[2][10:0];
  assign rt   = rx[2][14:11];
  assign widx = rx[0][11:2];
  assign la   = {rx[0][6:2], (fbe == 4'h0) ? 2'd0 : lead(fbe)};
  always_comb begin
    if (dc == 11'd1) bc = (fbe == 4'h0) ? 13'd1 : 13'(top(fbe)) - 13'(lead(fbe)) + 13'd1;
    else             bc = 13'(dc) * 13'd4 - 13'(lead(fbe)) - 13'(3 - top(lbe));
  end
  // the completion's three descriptor dwords
  logic [31:0] c0, c1, c2;
  assign c0 = {3'b000, bc, 8'h00, 1'b0, la};
  assign c1 = {rx[2][31:16], 2'b00, 3'b000, dc};
  assign c2 = {1'b0, rx[3][30:28], rx[3][27:25], 1'b0, 8'h00, 8'h00, rx[3][7:0]};

  // ---- CQ receive: one whole TLP at a time (collected in rx[]), either from tlast-framed beats or from the straddled stream ----
  logic        rx_ready, rx_valid, rx_pay, rx_done, rx_tready;
  logic [11:0] rx_idx;
  logic [31:0] rx_data;
  logic [3:0]  rx_fbe, rx_lbe;
  assign rx_ready = (st == 2'd0);
  generate
    if (CQ_ST) begin : g_cq_st
      logic rx_disc;
      ep_rx_strad #(.W(W), .ND(4), .MODE(0), .TUW(TU_CQ)) u_rx (
        .clk(user_clk), .rst(user_reset),
        .s_tdata(m_axis_cq_tdata), .s_tuser(m_axis_cq_tuser), .s_tvalid(m_axis_cq_tvalid), .s_tready(rx_tready),
        .o_valid(rx_valid), .o_ready(rx_ready), .o_pay(rx_pay), .o_idx(rx_idx), .o_data(rx_data),
        .o_done(rx_done), .o_done_ready(rx_ready), .o_fbe(rx_fbe), .o_lbe(rx_lbe), .o_disc(rx_disc)
      );
      assign m_axis_cq_tready = rx_tready && !user_reset;
    end else begin : g_cq
      assign {rx_valid, rx_pay, rx_idx, rx_data, rx_done, rx_fbe, rx_lbe} = '0;
      assign rx_tready = 1'b0;
      assign m_axis_cq_tready = (st == 2'd0) && !user_reset;
    end
  endgenerate

  // ---- CC transmit ----
  logic        tx_busy, tx_start;
  logic [511:0] cc_sdata;
  logic [15:0]  cc_skeep;
  logic         cc_svalid, cc_slast;
  logic [1:0]   cc_sn, cc_sp0, cc_sp1, cc_en;
  logic [3:0]   cc_ep0, cc_ep1;
  logic         t_rd_req, t_rd_vld;
  logic [13:0]  t_rd_addr;
  logic [31:0]  t_rd_data;
  generate
    if (CC_ST) begin : g_cc_st
      logic [7:0] fbe_u, lbe_u;
      logic [5:0] sq0_u, sq1_u;
      ep_tx_strad u_tx (
        .clk(user_clk), .rst(user_reset), .start(tx_start), .nd(4'd3), .np(dc), .hdr({32'h0, c2, c1, c0}),
        .extra(160'h0), .use_extra(1'b0), .base_dw(14'(widx)), .mf(4'hF), .ml(4'hF),
        .j_fbe(4'h0), .j_lbe(4'h0), .j_seq(6'h0),
        .busy(tx_busy), .idle(), .accept(), .done(),
        .rd_req(t_rd_req), .rd_addr(t_rd_addr), .rd_gnt(t_rd_req), .rd_vld(t_rd_vld), .rd_data(t_rd_data),
        .m_tdata(cc_sdata), .m_tkeep(cc_skeep), .m_tlast(cc_slast), .m_tvalid(cc_svalid), .m_tready(s_axis_cc_tready[0]),
        .m_sn(cc_sn), .m_sp0(cc_sp0), .m_sp1(cc_sp1), .m_en(cc_en), .m_ep0(cc_ep0), .m_ep1(cc_ep1),
        .m_fbe(fbe_u), .m_lbe(lbe_u), .m_seq0(sq0_u), .m_seq1(sq1_u)
      );
      assign tx_start = (st == 2'd1) && (rt == 4'd0) && !tx_busy;
      // one-cycle RAM read port for the job
      always @(posedge user_clk) begin
        t_rd_data <= ram[t_rd_addr[9:0]];
        t_rd_vld  <= t_rd_req;
      end
      assign s_axis_cc_tdata  = cc_sdata[W-1:0];
      assign s_axis_cc_tkeep  = cc_skeep[N-1:0];
      assign s_axis_cc_tlast  = cc_slast;
      assign s_axis_cc_tvalid = cc_svalid;
      always_comb begin
        s_axis_cc_tuser = '0;
        s_axis_cc_tuser[1:0]   = {cc_sn == 2'd2, cc_sn != 2'd0};
        s_axis_cc_tuser[3:2]   = cc_sp0;
        s_axis_cc_tuser[5:4]   = cc_sp1;
        s_axis_cc_tuser[7:6]   = {cc_en == 2'd2, cc_en != 2'd0};
        s_axis_cc_tuser[11:8]  = cc_ep0;
        s_axis_cc_tuser[15:12] = cc_ep1;
      end
    end else begin : g_cc
      assign {tx_busy, tx_start, cc_sdata, cc_skeep, cc_svalid, cc_slast, cc_sn, cc_sp0, cc_sp1, cc_en, cc_ep0, cc_ep1} = '0;
      assign {t_rd_req, t_rd_vld, t_rd_addr, t_rd_data} = '0;
      assign s_axis_cc_tvalid = (st == 2'd2);
      assign s_axis_cc_tuser  = '0;   // (512 without straddle: the core frames by tlast/tkeep)
      assign s_axis_cc_tlast  = (st == 2'd2) && (tx_p + N >= tx_n);
      always_comb begin
        for (int j = 0; j < N; j++) begin
          s_axis_cc_tdata[32*j +: 32] = (st == 2'd2 && tx_p + j < tx_n) ? tx[tx_p + j] : 32'h0;
          s_axis_cc_tkeep[j]          = (st == 2'd2 && tx_p + j < tx_n);
        end
      end
    end
  endgenerate

  always @(posedge user_clk) begin  // (not always_ff: the initial block also writes ram)
    if (user_reset) begin
      st <= 2'd0;
      wp <= 11'd0;
      tx_n <= 11'd0;
      tx_p <= 11'd0;
      fbe <= 4'h0;
      lbe <= 4'h0;
    end else begin
      case (st)
        2'd0: begin
          if (CQ_ST) begin
            // straddled stream: one dword per cycle from ep_rx_strad (descriptor dwords 0..3, payload from index 4), then done
            if (rx_valid && rx_idx < 12'(MAXDW - 4)) rx[rx_pay ? 12'd4 + rx_idx : rx_idx] <= rx_data;
            if (rx_done) begin
              fbe <= rx_fbe;
              lbe <= rx_lbe;
              st  <= 2'd1;
            end
          end else if (m_axis_cq_tvalid) begin
            for (int j = 0; j < N; j++)
              if (m_axis_cq_tkeep[j] && wp + j < MAXDW) rx[wp + j] <= m_axis_cq_tdata[32*j +: 32];
            if (wp == 11'd0) begin
              fbe <= m_axis_cq_tuser[3:0];
              lbe <= (W == 512) ? m_axis_cq_tuser[11:8] : m_axis_cq_tuser[7:4];
            end
            wp <= wp + 11'($countones(m_axis_cq_tkeep));
            if (m_axis_cq_tlast) st <= 2'd1;
          end
        end
        2'd1: begin
          if (CC_ST && tx_busy) begin
            // the completion engine is filling / streaming: wait (a read job reads the RAM, a write must not overtake it)
          end else begin
            wp <= 11'd0;
            st <= 2'd0;
            if (rt == 4'd1) begin
              for (int k = 0; k < 256; k++) begin
                if (k < dc) begin
                  for (int b = 0; b < 4; b++) begin
                    if (k == 0 ? fbe[b] : (k == dc - 1) ? lbe[b] : 1'b1)
                      ram[10'(widx + k)][8*b +: 8] <= rx[4 + k][8*b +: 8];
                  end
                end
              end
            end else if (rt == 4'd0 && !CC_ST) begin
              tx[0] <= c0;
              tx[1] <= c1;
              tx[2] <= c2;
              for (int k = 0; k < 256; k++)
                if (k < dc) tx[3 + k] <= ram[10'(widx + k)];
              tx_n <= 11'd3 + dc;
              tx_p <= 11'd0;
              st <= 2'd2;
            end
            // (rt == 0 with straddle: the job was started by tx_start in this cycle)
          end
        end
        2'd2: if (s_axis_cc_tready[0]) begin
          tx_p <= tx_p + 11'(N);
          if (tx_p + N >= tx_n) st <= 2'd0;
        end
        default: st <= 2'd0;
      endcase
    end
  end

  logic unused_ok;
  assign unused_ok = &{1'b0, cc_sdata[0], t_rd_vld, tx_start};
endmodule
