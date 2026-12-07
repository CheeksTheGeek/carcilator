// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-ins for two Xilinx IP the design uses, written from the public product guides' port lists and function (no vendor
// simulation model, no generated IP output product):
//
//  qdma_subsystem_c2h_ecc: the ECC IP (PG092) as the design configures it (`vivado_ip/qdma_subsystem_c2h_ecc.tcl`: C_ECC_MODE Encoder,
//  C_DATA_WIDTH 57, C_CHK_BIT_WIDTH 7, C_USE_CLK_ENABLE true, C_REG_OUTPUT true, C_REG_INPUT false). The encoder produces the check bits of
//  a single-error-correcting, double-error-detecting (extended Hamming) code over the data word: 6 Hamming bits + 1 overall parity bit for
//  57 data bits, registered on `ecc_clk` while `ecc_clken` is high; `ecc_reset` (synchronous) clears the output registers. `ecc_data_out`
//  repeats the data word (registered with the check bits). [I] Which data bit sits at which code position, and the polarity of the overall
//  bit, are not specified by the guide's port description; here data bit k goes to the k-th non-power-of-two position of the Hamming code
//  (position 3, 5, 6, 7, 9, ...), the check bit i covers the positions with bit i set, and the overall bit is the parity of data and the
//  six Hamming bits. The QDMA shell of this repository does not check the ECC sideband, so the exact code cannot change a result.
//
//  axi_stream_pipeline: the AXI4-Stream Register Slice (PG085) as configured by `src/utility/vivado_ip/axi_stream_pipeline.tcl`
//  (TDATA_NUM_BYTES 64, TUSER_WIDTH 48, HAS_TKEEP, HAS_TLAST, REG_CONFIG 16 = the SLR-crossing pipeline). Function: a fully registered
//  slice (a skid buffer, one transfer per cycle, valid and ready both registered); the extra pipeline stages of the SLR-crossing
//  configuration add latency only, which an AXI4-Stream design cannot depend on.
`timescale 1ns/1ps

module qdma_subsystem_c2h_ecc (
  input  wire [56:0] ecc_data_in,
  output wire [56:0] ecc_data_out,
  output wire [6:0]  ecc_chkbits_out,
  input  wire        ecc_clk,
  input  wire        ecc_clken,
  input  wire        ecc_reset
);
  // Hamming positions 1..63: powers of two are check bits, the other 57 positions carry the data in order
  function automatic [6:0] encode(input [56:0] d);
    integer pos, k, i;
    reg [5:0] c;
    reg       par;
    begin
      c = 6'd0; k = 0; par = 1'b0;
      for (pos = 1; pos <= 63; pos = pos + 1) begin
        if ((pos & (pos - 1)) != 0) begin
          if (d[k]) begin
            for (i = 0; i < 6; i = i + 1) if (pos[i]) c[i] = ~c[i];
            par = ~par;
          end
          k = k + 1;
        end
      end
      encode = {par ^ (^c), c};
    end
  endfunction

  reg [56:0] d_q = 57'd0;
  reg [6:0]  c_q = 7'd0;
  always @(posedge ecc_clk) begin
    if (ecc_reset) begin d_q <= 57'd0; c_q <= 7'd0; end
    else if (ecc_clken) begin d_q <= ecc_data_in; c_q <= encode(ecc_data_in); end
  end
  assign ecc_data_out    = d_q;
  assign ecc_chkbits_out = c_q;
endmodule

module axi_stream_pipeline (
  input  wire          s_axis_tvalid,
  input  wire [511:0]  s_axis_tdata,
  input  wire [63:0]   s_axis_tkeep,
  input  wire          s_axis_tlast,
  input  wire [47:0]   s_axis_tuser,
  output wire          s_axis_tready,
  output wire          m_axis_tvalid,
  output wire [511:0]  m_axis_tdata,
  output wire [63:0]   m_axis_tkeep,
  output wire          m_axis_tlast,
  output wire [47:0]   m_axis_tuser,
  input  wire          m_axis_tready,
  input  wire          aclk,
  input  wire          aresetn
);
  localparam int W = 512 + 64 + 1 + 48;
  // skid buffer: the main register feeds the output; the skid register holds the beat that arrived while the output was stalled
  reg [W-1:0] main_q, skid_q;
  reg         main_v, skid_v;
  wire [W-1:0] in = {s_axis_tuser, s_axis_tlast, s_axis_tkeep, s_axis_tdata};
  assign s_axis_tready = !skid_v;               // registered ready (a function of state only)
  assign m_axis_tvalid = main_v;
  assign {m_axis_tuser, m_axis_tlast, m_axis_tkeep, m_axis_tdata} = main_q;
  always @(posedge aclk) begin
    if (!aresetn) begin
      main_v <= 1'b0; skid_v <= 1'b0;
    end else begin
      if (main_v && m_axis_tready) begin
        // the output beat leaves: refill from the skid register, else from the input
        if (skid_v) begin main_q <= skid_q; main_v <= 1'b1; skid_v <= 1'b0;
          if (s_axis_tvalid && s_axis_tready) begin skid_q <= in; skid_v <= 1'b1; end
        end else if (s_axis_tvalid && s_axis_tready) begin main_q <= in; main_v <= 1'b1; end
        else main_v <= 1'b0;
      end else if (!main_v) begin
        if (skid_v) begin main_q <= skid_q; main_v <= 1'b1; skid_v <= 1'b0; end
        else if (s_axis_tvalid && s_axis_tready) begin main_q <= in; main_v <= 1'b1; end
      end else begin
        // output stalled: park an arriving beat in the skid register
        if (s_axis_tvalid && s_axis_tready) begin skid_q <= in; skid_v <= 1'b1; end
      end
    end
  end
endmodule
