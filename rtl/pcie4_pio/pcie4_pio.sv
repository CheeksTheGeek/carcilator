// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// pcie4_pio: the shell smoke test's tiny PIO application on the pcie4_uscale_plus CQ/CC interfaces (64/128/256/512 bits,
// DWORD-aligned). BAR0 is a 4 KB RAM: a CQ memory write stores its bytes (first/last byte enables), a CQ memory read is
// answered with one CplD on CC (the host keeps max read request <= max payload, so no completion splitting is needed).
// Every other request is dropped. A packet is collected whole, processed in one cycle, and (for a read) the completion
// is streamed from a buffer one beat per cycle.

module pcie4_pio #(
  parameter int W = 64,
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
  localparam int N = W / 32;          // DWs per beat
  localparam int MAXDW = 4 + 256 + N;  // descriptor + 1 KB payload + one beat of slack

  logic [31:0] rx [0:MAXDW-1];
  logic [31:0] tx [0:MAXDW-1];
  logic [31:0] ram [0:1023];
  logic [10:0] wp, tx_n, tx_p;
  logic [3:0]  fbe, lbe;
  logic [1:0]  st;                    // 0 receive, 1 process, 2 transmit

  initial for (int k = 0; k < 1024; k++) ram[k] = 32'h0;

  assign m_axis_cq_tready = (st == 2'd0) && !user_reset;
  assign s_axis_cc_tvalid = (st == 2'd2);
  assign s_axis_cc_tuser  = '0;   // (512 without straddle: the core frames by tlast/tkeep)
  assign s_axis_cc_tlast  = (st == 2'd2) && (tx_p + N >= tx_n);
  always_comb begin
    for (int j = 0; j < N; j++) begin
      s_axis_cc_tdata[32*j +: 32] = (st == 2'd2 && tx_p + j < tx_n) ? tx[tx_p + j] : 32'h0;
      s_axis_cc_tkeep[j]          = (st == 2'd2 && tx_p + j < tx_n);
    end
  end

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
        2'd0: if (m_axis_cq_tvalid) begin
          for (int j = 0; j < N; j++)
            if (m_axis_cq_tkeep[j] && wp + j < MAXDW) rx[wp + j] <= m_axis_cq_tdata[32*j +: 32];
          if (wp == 11'd0) begin
            fbe <= m_axis_cq_tuser[3:0];
            lbe <= (W == 512) ? m_axis_cq_tuser[11:8] : m_axis_cq_tuser[7:4];
          end
          wp <= wp + 11'($countones(m_axis_cq_tkeep));
          if (m_axis_cq_tlast) st <= 2'd1;
        end
        2'd1: begin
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
          end else if (rt == 4'd0) begin
            tx[0] <= {3'b000, bc, 8'h00, 1'b0, la};
            tx[1] <= {rx[2][31:16], 2'b00, 3'b000, dc};
            tx[2] <= {1'b0, rx[3][30:28], rx[3][27:25], 1'b0, 8'h00, 8'h00, rx[3][7:0]};
            for (int k = 0; k < 256; k++)
              if (k < dc) tx[3 + k] <= ram[10'(widx + k)];
            tx_n <= 11'd3 + dc;
            tx_p <= 11'd0;
            st <= 2'd2;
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
endmodule
