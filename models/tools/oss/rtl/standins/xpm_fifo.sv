// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-ins for the Xilinx Parameterized Macros xpm_fifo_sync, xpm_fifo_async and xpm_fifo_axis, written from the port,
// parameter and behaviour description of the public "UltraScale Architecture Libraries Guide" (UG974, sections "XPM_FIFO_SYNC",
// "XPM_FIFO_ASYNC", "XPM_FIFO_AXIS"). No vendor simulation model (the xpm_fifo.sv of a Vivado installation) was read or copied.
//
// What is modelled (the function a design can rely on):
//  * write when `wr_en` and not `full` (and not in reset); a write into a full FIFO sets `overflow` and is dropped; read when `rd_en`
//    and not `empty`; a read from an empty FIFO sets `underflow`;
//  * READ_MODE "fwft": `dout` shows the head word whenever `empty` is low; "std": `dout` is registered, valid FIFO_READ_LATENCY
//    cycles after `rd_en` (`data_valid` marks it); reading a word needs `rd_en`;
//  * `full` / `empty` are exact for the FIFO's depth (usable depth = FIFO_WRITE_DEPTH words), `almost_*` flag one word from full / empty,
//    `prog_full` = (words >= PROG_FULL_THRESH), `prog_empty` = (words <= PROG_EMPTY_THRESH), `wr_data_count` / `rd_data_count` = words,
//    `wr_ack` pulses with an accepted write;
//  * reset: `rst` (synchronous to wr_clk) empties the FIFO; `wr_rst_busy` / `rd_rst_busy` are high during it and two clocks after it,
//    writes are ignored while busy, `full` shows FULL_RESET_VALUE and `empty` is high;
//  * the asynchronous FIFO moves its pointers across the domains in Gray code through CDC_SYNC_STAGES flops, so every flag is
//    conservative exactly as in hardware (a write becomes visible to the reader CDC_SYNC_STAGES read clocks later, a freed word to
//    the writer CDC_SYNC_STAGES write clocks later); its depth must be a power of two (UG974).
// Not modelled: ECC (ECC_MODE is accepted, no error is injected: sbiterr / dbiterr are 0), `sleep`, memory-type mapping, asymmetric
// widths (READ_DATA_WIDTH must equal WRITE_DATA_WIDTH: checked), DOUT_RESET_VALUE other than 0 (dout is 0 in reset).
`timescale 1ns/1ps

module xpm_fifo_sync #(
  parameter string DOUT_RESET_VALUE  = "0",
  parameter string ECC_MODE          = "no_ecc",
  parameter string FIFO_MEMORY_TYPE  = "auto",
  parameter int    FIFO_READ_LATENCY = 1,
  parameter int    FIFO_WRITE_DEPTH  = 2048,
  parameter int    FULL_RESET_VALUE  = 0,
  parameter int    PROG_EMPTY_THRESH = 10,
  parameter int    PROG_FULL_THRESH  = 10,
  parameter int    RD_DATA_COUNT_WIDTH = 1,
  parameter int    READ_DATA_WIDTH   = 32,
  parameter string READ_MODE         = "std",
  parameter int    SIM_ASSERT_CHK    = 0,
  parameter string USE_ADV_FEATURES  = "0707",
  parameter string WAKEUP_TIME       = "disable_sleep",
  parameter int    WRITE_DATA_WIDTH  = 32,
  parameter int    WR_DATA_COUNT_WIDTH = 1,
  parameter int    CASCADE_HEIGHT    = 0
) (
  output wire                           almost_empty,
  output wire                           almost_full,
  output wire                           data_valid,
  output wire                           dbiterr,
  output wire [READ_DATA_WIDTH-1:0]     dout,
  output wire                           empty,
  output wire                           full,
  output wire                           overflow,
  output wire                           prog_empty,
  output wire                           prog_full,
  output wire [RD_DATA_COUNT_WIDTH-1:0] rd_data_count,
  output wire                           rd_rst_busy,
  output wire                           sbiterr,
  output wire                           underflow,
  output wire                           wr_ack,
  output wire [WR_DATA_COUNT_WIDTH-1:0] wr_data_count,
  output wire                           wr_rst_busy,
  input  wire [WRITE_DATA_WIDTH-1:0]    din,
  input  wire                           injectdbiterr,
  input  wire                           injectsbiterr,
  input  wire                           rd_en,
  input  wire                           rst,
  input  wire                           sleep,
  input  wire                           wr_clk,
  input  wire                           wr_en
);
  initial begin
    if (READ_DATA_WIDTH != WRITE_DATA_WIDTH) $fatal(1, "[%m] xpm_fifo_sync stand-in: asymmetric widths are not modelled");
    if (READ_MODE != "fwft" && READ_MODE != "std") $fatal(1, "[%m] xpm_fifo_sync stand-in: READ_MODE %s", READ_MODE);
  end
  localparam int D  = FIFO_WRITE_DEPTH;
  localparam int AW = (D > 1) ? $clog2(D) : 1;
  localparam int L  = (FIFO_READ_LATENCY < 1) ? 1 : FIFO_READ_LATENCY;
  localparam bit FWFT = (READ_MODE == "fwft");

  reg [WRITE_DATA_WIDTH-1:0] mem [0:D-1];
  reg [AW-1:0] wi = '0, ri = '0;
  reg [31:0]   cnt = 32'd0;
  reg [2:0]    rst_q = 3'b111;                 // reset history: busy while rst and for two clocks after
  wire         busy = rst | rst_q[0] | rst_q[1];
  reg          ovf = 1'b0, unf = 1'b0, ack = 1'b0;
  reg [READ_DATA_WIDTH-1:0] pipe [0:L-1];
  reg [L-1:0]  pipe_v = '0;

  wire full_i  = (cnt >= D);
  wire empty_i = (cnt == 0);
  wire do_wr = wr_en && !full_i && !busy;
  wire do_rd = rd_en && !empty_i && !busy;

  integer k;
  always @(posedge wr_clk) begin
    rst_q <= {rst_q[1:0], rst};
    ovf <= 1'b0; unf <= 1'b0; ack <= 1'b0;
    if (rst) begin
      wi <= '0; ri <= '0; cnt <= 32'd0; pipe_v <= '0;
      for (k = 0; k < L; k = k + 1) pipe[k] <= '0;
    end else begin
      if (do_wr) begin
        mem[wi] <= din;
        wi <= (wi == D - 1) ? '0 : wi + 1'b1;
        ack <= 1'b1;
      end
      if (wr_en && full_i && !busy) ovf <= 1'b1;
      if (do_rd) ri <= (ri == D - 1) ? '0 : ri + 1'b1;
      if (rd_en && empty_i && !busy) unf <= 1'b1;
      cnt <= cnt + (do_wr ? 1 : 0) - (do_rd ? 1 : 0);
      // standard mode: registered output, FIFO_READ_LATENCY stages
      pipe[0]   <= do_rd ? mem[ri] : pipe[0];
      pipe_v[0] <= do_rd;
      for (k = 1; k < L; k = k + 1) begin
        pipe[k]   <= pipe_v[k-1] ? pipe[k-1] : pipe[k];
        pipe_v[k] <= pipe_v[k-1];
      end
    end
  end

  assign dout          = busy ? '0 : FWFT ? (empty_i ? '0 : mem[ri]) : pipe[L-1];
  assign data_valid    = FWFT ? !empty_i : pipe_v[L-1];
  assign empty         = busy | empty_i;
  assign full          = busy ? (FULL_RESET_VALUE != 0) : full_i;
  assign almost_empty  = busy | (cnt <= 1);
  assign almost_full   = !busy & (cnt >= D - 1);
  assign prog_full     = !busy & (cnt >= PROG_FULL_THRESH);
  assign prog_empty    = busy | (cnt <= PROG_EMPTY_THRESH);
  assign wr_data_count = cnt[WR_DATA_COUNT_WIDTH-1:0];
  assign rd_data_count = cnt[RD_DATA_COUNT_WIDTH-1:0];
  assign overflow      = ovf;
  assign underflow     = unf;
  assign wr_ack        = ack;
  assign wr_rst_busy   = busy;
  assign rd_rst_busy   = busy;
  assign sbiterr       = 1'b0;
  assign dbiterr       = 1'b0;
endmodule

module xpm_fifo_async #(
  parameter string DOUT_RESET_VALUE  = "0",
  parameter string ECC_MODE          = "no_ecc",
  parameter string FIFO_MEMORY_TYPE  = "auto",
  parameter int    FIFO_READ_LATENCY = 1,
  parameter int    FIFO_WRITE_DEPTH  = 2048,
  parameter int    FULL_RESET_VALUE  = 0,
  parameter int    PROG_EMPTY_THRESH = 10,
  parameter int    PROG_FULL_THRESH  = 10,
  parameter int    RD_DATA_COUNT_WIDTH = 1,
  parameter int    READ_DATA_WIDTH   = 32,
  parameter string READ_MODE         = "std",
  parameter int    RELATED_CLOCKS    = 0,
  parameter int    SIM_ASSERT_CHK    = 0,
  parameter string USE_ADV_FEATURES  = "0707",
  parameter string WAKEUP_TIME       = "disable_sleep",
  parameter int    WRITE_DATA_WIDTH  = 32,
  parameter int    WR_DATA_COUNT_WIDTH = 1,
  parameter int    CDC_SYNC_STAGES   = 2,
  parameter int    CASCADE_HEIGHT    = 0
) (
  output wire                           almost_empty,
  output wire                           almost_full,
  output wire                           data_valid,
  output wire                           dbiterr,
  output wire [READ_DATA_WIDTH-1:0]     dout,
  output wire                           empty,
  output wire                           full,
  output wire                           overflow,
  output wire                           prog_empty,
  output wire                           prog_full,
  output wire [RD_DATA_COUNT_WIDTH-1:0] rd_data_count,
  output wire                           rd_rst_busy,
  output wire                           sbiterr,
  output wire                           underflow,
  output wire                           wr_ack,
  output wire [WR_DATA_COUNT_WIDTH-1:0] wr_data_count,
  output wire                           wr_rst_busy,
  input  wire [WRITE_DATA_WIDTH-1:0]    din,
  input  wire                           injectdbiterr,
  input  wire                           injectsbiterr,
  input  wire                           rd_clk,
  input  wire                           rd_en,
  input  wire                           rst,
  input  wire                           sleep,
  input  wire                           wr_clk,
  input  wire                           wr_en
);
  initial begin
    if (READ_DATA_WIDTH != WRITE_DATA_WIDTH) $fatal(1, "[%m] xpm_fifo_async stand-in: asymmetric widths are not modelled");
    if (READ_MODE != "fwft" && READ_MODE != "std") $fatal(1, "[%m] xpm_fifo_async stand-in: READ_MODE %s", READ_MODE);
    if (FIFO_WRITE_DEPTH & (FIFO_WRITE_DEPTH - 1)) $fatal(1, "[%m] xpm_fifo_async: FIFO_WRITE_DEPTH %0d is not a power of two (UG974)", FIFO_WRITE_DEPTH);
  end
  localparam int D  = FIFO_WRITE_DEPTH;
  localparam int AW = $clog2(D);
  localparam int S  = (CDC_SYNC_STAGES < 2) ? 2 : CDC_SYNC_STAGES;
  localparam int L  = (FIFO_READ_LATENCY < 1) ? 1 : FIFO_READ_LATENCY;
  localparam bit FWFT = (READ_MODE == "fwft");

  function automatic [AW:0] g2b(input [AW:0] g);
    integer i;
    begin
      g2b[AW] = g[AW];
      for (i = AW - 1; i >= 0; i = i - 1) g2b[i] = g2b[i+1] ^ g[i];
    end
  endfunction

  reg [WRITE_DATA_WIDTH-1:0] mem [0:D-1];

  // ---- write domain
  reg [AW:0]   wbin = '0, wgray = '0;
  reg [AW:0]   rgray_w [0:S-1];                 // read pointer (Gray) synchronised into wr_clk
  reg [2:0]    wrst_q = 3'b111;
  wire         wbusy = rst | wrst_q[0] | wrst_q[1];
  reg          ovf = 1'b0, ack = 1'b0;
  wire [AW:0]  rbin_w  = g2b(rgray_w[S-1]);
  wire [AW:0]  wcount  = wbin - rbin_w;
  wire         full_i  = (wcount >= D);
  wire         do_wr   = wr_en && !full_i && !wbusy;
  integer k;
  always @(posedge wr_clk) begin
    wrst_q <= {wrst_q[1:0], rst};
    ovf <= 1'b0; ack <= 1'b0;
    if (rst) begin
      wbin <= '0; wgray <= '0;
      for (k = 0; k < S; k = k + 1) rgray_w[k] <= '0;
    end else begin
      rgray_w[0] <= rgray;
      for (k = 1; k < S; k = k + 1) rgray_w[k] <= rgray_w[k-1];
      if (do_wr) begin
        mem[wbin[AW-1:0]] <= din;
        wbin  <= wbin + 1'b1;
        wgray <= (wbin + 1'b1) ^ ((wbin + 1'b1) >> 1);
        ack   <= 1'b1;
      end
      if (wr_en && full_i && !wbusy) ovf <= 1'b1;
    end
  end

  // ---- read domain (its reset is `rst` synchronised into rd_clk)
  reg [AW:0]   rbin = '0, rgray = '0;
  reg [AW:0]   wgray_r [0:S-1];                 // write pointer (Gray) synchronised into rd_clk
  reg [S-1:0]  rrst_s = {S{1'b1}};
  reg [2:0]    rrst_q = 3'b111;
  wire         rrst  = rrst_s[S-1];
  wire         rbusy = rrst | rrst_q[0] | rrst_q[1];
  reg          unf = 1'b0;
  wire [AW:0]  wbin_r  = g2b(wgray_r[S-1]);
  wire [AW:0]  rcount  = wbin_r - rbin;
  wire         empty_i = (rcount == 0);
  wire         do_rd   = rd_en && !empty_i && !rbusy;
  reg [READ_DATA_WIDTH-1:0] pipe [0:L-1];
  reg [L-1:0]  pipe_v = '0;
  integer j;
  always @(posedge rd_clk) begin
    rrst_s <= {rrst_s[S-2:0], rst};
    rrst_q <= {rrst_q[1:0], rrst};
    unf <= 1'b0;
    if (rrst) begin
      rbin <= '0; rgray <= '0; pipe_v <= '0;
      for (j = 0; j < S; j = j + 1) wgray_r[j] <= '0;
      for (j = 0; j < L; j = j + 1) pipe[j] <= '0;
    end else begin
      wgray_r[0] <= wgray;
      for (j = 1; j < S; j = j + 1) wgray_r[j] <= wgray_r[j-1];
      if (do_rd) begin
        rbin  <= rbin + 1'b1;
        rgray <= (rbin + 1'b1) ^ ((rbin + 1'b1) >> 1);
      end
      if (rd_en && empty_i && !rbusy) unf <= 1'b1;
      pipe[0]   <= do_rd ? mem[rbin[AW-1:0]] : pipe[0];
      pipe_v[0] <= do_rd;
      for (j = 1; j < L; j = j + 1) begin
        pipe[j]   <= pipe_v[j-1] ? pipe[j-1] : pipe[j];
        pipe_v[j] <= pipe_v[j-1];
      end
    end
  end

  assign dout          = rbusy ? '0 : FWFT ? (empty_i ? '0 : mem[rbin[AW-1:0]]) : pipe[L-1];
  assign data_valid    = FWFT ? !empty_i : pipe_v[L-1];
  assign empty         = rbusy | empty_i;
  assign full          = wbusy ? (FULL_RESET_VALUE != 0) : full_i;
  assign almost_empty  = rbusy | (rcount <= 1);
  assign almost_full   = !wbusy & (wcount >= D - 1);
  assign prog_full     = !wbusy & (wcount >= PROG_FULL_THRESH);
  assign prog_empty    = rbusy | (rcount <= PROG_EMPTY_THRESH);
  assign wr_data_count = wcount[WR_DATA_COUNT_WIDTH-1:0];
  assign rd_data_count = rcount[RD_DATA_COUNT_WIDTH-1:0];
  assign overflow      = ovf;
  assign underflow     = unf;
  assign wr_ack        = ack;
  assign wr_rst_busy   = wbusy;
  assign rd_rst_busy   = rbusy;
  assign sbiterr       = 1'b0;
  assign dbiterr       = 1'b0;
endmodule

// UG974 "XPM_FIFO_AXIS": an AXI4-Stream FIFO. The channel signals (tdata, tstrb, tkeep, tlast, tid, tdest, tuser) are stored together in a
// FIFO of FIFO_DEPTH words; `s_axis_tready` is "not full", `m_axis_tvalid` is "not empty". PACKET_FIFO "true" (store-and-forward) is not
// modelled: the stand-in stops the simulation if it is asked for.
module xpm_fifo_axis #(
  parameter int    CDC_SYNC_STAGES     = 2,
  parameter string CLOCKING_MODE       = "common_clock",
  parameter string ECC_MODE            = "no_ecc",
  parameter int    FIFO_DEPTH          = 2048,
  parameter string FIFO_MEMORY_TYPE    = "auto",
  parameter int    CASCADE_HEIGHT      = 0,
  parameter string PACKET_FIFO         = "false",
  parameter int    PROG_EMPTY_THRESH   = 10,
  parameter int    PROG_FULL_THRESH    = 10,
  parameter int    RD_DATA_COUNT_WIDTH = 1,
  parameter int    RELATED_CLOCKS      = 0,
  parameter int    SIM_ASSERT_CHK      = 0,
  parameter int    TDATA_WIDTH         = 32,
  parameter int    TDEST_WIDTH         = 1,
  parameter int    TID_WIDTH           = 1,
  parameter int    TUSER_WIDTH         = 1,
  parameter string USE_ADV_FEATURES    = "1000",
  parameter int    WR_DATA_COUNT_WIDTH = 1
) (
  output wire                           almost_empty_axis,
  output wire                           almost_full_axis,
  output wire                           dbiterr_axis,
  output wire [TDATA_WIDTH-1:0]         m_axis_tdata,
  output wire [TDEST_WIDTH-1:0]         m_axis_tdest,
  output wire [TID_WIDTH-1:0]           m_axis_tid,
  output wire [TDATA_WIDTH/8-1:0]       m_axis_tkeep,
  output wire                           m_axis_tlast,
  output wire [TDATA_WIDTH/8-1:0]       m_axis_tstrb,
  output wire [TUSER_WIDTH-1:0]         m_axis_tuser,
  output wire                           m_axis_tvalid,
  output wire                           prog_empty_axis,
  output wire                           prog_full_axis,
  output wire [RD_DATA_COUNT_WIDTH-1:0] rd_data_count_axis,
  output wire                           s_axis_tready,
  output wire                           sbiterr_axis,
  output wire [WR_DATA_COUNT_WIDTH-1:0] wr_data_count_axis,
  input  wire                           injectdbiterr_axis,
  input  wire                           injectsbiterr_axis,
  input  wire                           m_aclk,
  input  wire                           m_axis_tready,
  input  wire                           s_aclk,
  input  wire                           s_aresetn,
  input  wire [TDATA_WIDTH-1:0]         s_axis_tdata,
  input  wire [TDEST_WIDTH-1:0]         s_axis_tdest,
  input  wire [TID_WIDTH-1:0]           s_axis_tid,
  input  wire [TDATA_WIDTH/8-1:0]       s_axis_tkeep,
  input  wire                           s_axis_tlast,
  input  wire [TDATA_WIDTH/8-1:0]       s_axis_tstrb,
  input  wire [TUSER_WIDTH-1:0]         s_axis_tuser,
  input  wire                           s_axis_tvalid
);
  initial if (PACKET_FIFO != "false") $fatal(1, "[%m] xpm_fifo_axis stand-in: PACKET_FIFO \"true\" is not modelled");
  localparam int KW = TDATA_WIDTH / 8;
  localparam int W  = TDATA_WIDTH + 2 * KW + 1 + TID_WIDTH + TDEST_WIDTH + TUSER_WIDTH;
  wire [W-1:0] din  = {s_axis_tuser, s_axis_tdest, s_axis_tid, s_axis_tlast, s_axis_tkeep, s_axis_tstrb, s_axis_tdata};
  wire [W-1:0] dout;
  wire full, empty;
  wire wr_busy;
  assign s_axis_tready = !full && !wr_busy;
  assign m_axis_tvalid = !empty;
  assign {m_axis_tuser, m_axis_tdest, m_axis_tid, m_axis_tlast, m_axis_tkeep, m_axis_tstrb, m_axis_tdata} = dout;
  assign sbiterr_axis = 1'b0;
  assign dbiterr_axis = 1'b0;
  generate if (CLOCKING_MODE == "independent_clock") begin : g_async
    xpm_fifo_async #(
      .FIFO_WRITE_DEPTH(FIFO_DEPTH), .WRITE_DATA_WIDTH(W), .READ_DATA_WIDTH(W), .READ_MODE("fwft"), .FIFO_READ_LATENCY(0),
      .PROG_FULL_THRESH(PROG_FULL_THRESH), .PROG_EMPTY_THRESH(PROG_EMPTY_THRESH), .CDC_SYNC_STAGES(CDC_SYNC_STAGES),
      .WR_DATA_COUNT_WIDTH(WR_DATA_COUNT_WIDTH), .RD_DATA_COUNT_WIDTH(RD_DATA_COUNT_WIDTH)
    ) f (
      .almost_empty(almost_empty_axis), .almost_full(almost_full_axis), .data_valid(), .dbiterr(), .dout(dout), .empty(empty), .full(full),
      .overflow(), .prog_empty(prog_empty_axis), .prog_full(prog_full_axis), .rd_data_count(rd_data_count_axis), .rd_rst_busy(),
      .sbiterr(), .underflow(), .wr_ack(), .wr_data_count(wr_data_count_axis), .wr_rst_busy(wr_busy), .din(din),
      .injectdbiterr(1'b0), .injectsbiterr(1'b0), .rd_clk(m_aclk), .rd_en(m_axis_tready && !empty), .rst(!s_aresetn), .sleep(1'b0),
      .wr_clk(s_aclk), .wr_en(s_axis_tvalid && !full && !wr_busy)
    );
  end else begin : g_sync
    xpm_fifo_sync #(
      .FIFO_WRITE_DEPTH(FIFO_DEPTH), .WRITE_DATA_WIDTH(W), .READ_DATA_WIDTH(W), .READ_MODE("fwft"), .FIFO_READ_LATENCY(0),
      .PROG_FULL_THRESH(PROG_FULL_THRESH), .PROG_EMPTY_THRESH(PROG_EMPTY_THRESH),
      .WR_DATA_COUNT_WIDTH(WR_DATA_COUNT_WIDTH), .RD_DATA_COUNT_WIDTH(RD_DATA_COUNT_WIDTH)
    ) f (
      .almost_empty(almost_empty_axis), .almost_full(almost_full_axis), .data_valid(), .dbiterr(), .dout(dout), .empty(empty), .full(full),
      .overflow(), .prog_empty(prog_empty_axis), .prog_full(prog_full_axis), .rd_data_count(rd_data_count_axis), .rd_rst_busy(),
      .sbiterr(), .underflow(), .wr_ack(), .wr_data_count(wr_data_count_axis), .wr_rst_busy(wr_busy), .din(din),
      .injectdbiterr(1'b0), .injectsbiterr(1'b0), .rd_en(m_axis_tready && !empty), .rst(!s_aresetn), .sleep(1'b0),
      .wr_clk(s_aclk), .wr_en(s_axis_tvalid && !full && !wr_busy)
    );
  end endgenerate
endmodule
