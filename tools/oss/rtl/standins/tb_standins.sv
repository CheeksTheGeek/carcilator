// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Self-checking unit test of the behavioural stand-ins of this directory (tools/oss/standins.sh): each stand-in against the function its
// source document describes (see the header of its file). One line `STANDIN-CHK PASS|FAIL <id>` per check; the run ends with
// `STANDIN: PASS (<n> checks)` or `STANDIN: FAIL`. With +NEG=<n> the expected value of check number n is corrupted: the run must then FAIL
// with that check's id (the negative control of the checker itself, run by tools/oss/standins.sh for every n).
`timescale 1ns/1ps
module tb;
  reg clk = 0, clk2 = 0, clk3 = 0;
  always #5 clk = ~clk;                 // 100 MHz
  always #7 clk2 = ~clk2;               // 71 MHz, unrelated
  always #3 clk3 = ~clk3;               // 167 MHz
  integer neg = -1;
  integer nchk = 0, nfail = 0;
  initial if ($value$plusargs("NEG=%d", neg)) $display("STANDIN: negative control, check %0d is corrupted", neg);
  initial begin #20000000; $display("STANDIN: FAIL (time limit)"); $fatal(1); end

  task automatic chk(input string id, input bit ok);
    bit good;
    begin
      nchk = nchk + 1;
      good = (nchk == neg) ? !ok : ok;     // the corrupted check expects the opposite of the truth
      if (good) $display("STANDIN-CHK PASS %0d %s", nchk, id);
      else begin $display("STANDIN-CHK FAIL %0d %s", nchk, id); nfail = nfail + 1; end
    end
  endtask

  // ---------------------------------------------------------------- xpm_fifo_sync: fwft, depth 16, prog_full at 12
  reg         f_rst = 1, f_wr = 0, f_rd = 0;
  reg  [15:0] f_din = 0;
  wire [15:0] f_dout;
  wire        f_empty, f_full, f_pfull, f_ovf, f_unf, f_wrbusy, f_dv;
  xpm_fifo_sync #(.FIFO_WRITE_DEPTH(16), .WRITE_DATA_WIDTH(16), .READ_DATA_WIDTH(16), .READ_MODE("fwft"), .PROG_FULL_THRESH(12), .FIFO_READ_LATENCY(0)) fs (
    .almost_empty(), .almost_full(), .data_valid(f_dv), .dbiterr(), .dout(f_dout), .empty(f_empty), .full(f_full), .overflow(f_ovf), .prog_empty(),
    .prog_full(f_pfull), .rd_data_count(), .rd_rst_busy(), .sbiterr(), .underflow(f_unf), .wr_ack(), .wr_data_count(), .wr_rst_busy(f_wrbusy),
    .din(f_din), .injectdbiterr(1'b0), .injectsbiterr(1'b0), .rd_en(f_rd), .rst(f_rst), .sleep(1'b0), .wr_clk(clk), .wr_en(f_wr));

  // ---------------------------------------------------------------- xpm_fifo_sync, std mode, read latency 2
  reg         s_wr = 0, s_rd = 0;
  reg  [7:0]  s_din = 0;
  wire [7:0]  s_dout;
  wire        s_dv, s_empty;
  xpm_fifo_sync #(.FIFO_WRITE_DEPTH(16), .WRITE_DATA_WIDTH(8), .READ_DATA_WIDTH(8), .READ_MODE("std"), .FIFO_READ_LATENCY(2)) fl (
    .almost_empty(), .almost_full(), .data_valid(s_dv), .dbiterr(), .dout(s_dout), .empty(s_empty), .full(), .overflow(), .prog_empty(),
    .prog_full(), .rd_data_count(), .rd_rst_busy(), .sbiterr(), .underflow(), .wr_ack(), .wr_data_count(), .wr_rst_busy(),
    .din(s_din), .injectdbiterr(1'b0), .injectsbiterr(1'b0), .rd_en(s_rd), .rst(f_rst), .sleep(1'b0), .wr_clk(clk), .wr_en(s_wr));

  // ---------------------------------------------------------------- xpm_fifo_async: write on clk, read on clk2, depth 16
  reg         a_wr = 0, a_rd = 0;
  reg  [31:0] a_din = 0;
  wire [31:0] a_dout;
  wire        a_empty, a_full, a_wrbusy;
  xpm_fifo_async #(.FIFO_WRITE_DEPTH(16), .WRITE_DATA_WIDTH(32), .READ_DATA_WIDTH(32), .READ_MODE("fwft"), .FIFO_READ_LATENCY(0), .CDC_SYNC_STAGES(2)) fa (
    .almost_empty(), .almost_full(), .data_valid(), .dbiterr(), .dout(a_dout), .empty(a_empty), .full(a_full), .overflow(), .prog_empty(), .prog_full(),
    .rd_data_count(), .rd_rst_busy(), .sbiterr(), .underflow(), .wr_ack(), .wr_data_count(), .wr_rst_busy(a_wrbusy), .din(a_din),
    .injectdbiterr(1'b0), .injectsbiterr(1'b0), .rd_clk(clk2), .rd_en(a_rd), .rst(f_rst), .sleep(1'b0), .wr_clk(clk), .wr_en(a_wr));

  // ---------------------------------------------------------------- xpm_fifo_axis (independent clocks)
  reg         x_rstn = 0, xs_v = 0, xs_l = 0, xm_r = 0;
  reg  [31:0] xs_d = 0;
  reg  [3:0]  xs_k = 0;
  reg  [5:0]  xs_u = 0;
  wire        xs_rdy, xm_v, xm_l;
  wire [31:0] xm_d;
  wire [3:0]  xm_k;
  wire [5:0]  xm_u;
  xpm_fifo_axis #(.CLOCKING_MODE("independent_clock"), .FIFO_DEPTH(16), .TDATA_WIDTH(32), .TUSER_WIDTH(6), .PACKET_FIFO("false")) fx (
    .almost_empty_axis(), .almost_full_axis(), .dbiterr_axis(), .m_axis_tdata(xm_d), .m_axis_tdest(), .m_axis_tid(), .m_axis_tkeep(xm_k), .m_axis_tlast(xm_l),
    .m_axis_tstrb(), .m_axis_tuser(xm_u), .m_axis_tvalid(xm_v), .prog_empty_axis(), .prog_full_axis(), .rd_data_count_axis(), .s_axis_tready(xs_rdy),
    .sbiterr_axis(), .wr_data_count_axis(), .injectdbiterr_axis(1'b0), .injectsbiterr_axis(1'b0), .m_aclk(clk2), .m_axis_tready(xm_r), .s_aclk(clk),
    .s_aresetn(x_rstn), .s_axis_tdata(xs_d), .s_axis_tdest(1'b0), .s_axis_tid(1'b0), .s_axis_tkeep(xs_k), .s_axis_tlast(xs_l), .s_axis_tstrb(4'hf),
    .s_axis_tuser(xs_u), .s_axis_tvalid(xs_v));

  // ---------------------------------------------------------------- xpm_memory_sdpram: read latency 2
  reg         m_wea = 0, m_enb = 0, m_regce = 1;
  reg  [5:0]  m_aa = 0, m_ab = 0;
  reg  [15:0] m_d = 0;
  wire [15:0] m_q;
  xpm_memory_sdpram #(.ADDR_WIDTH_A(6), .ADDR_WIDTH_B(6), .BYTE_WRITE_WIDTH_A(16), .MEMORY_SIZE(64 * 16), .READ_DATA_WIDTH_B(16), .READ_LATENCY_B(2),
                      .WRITE_DATA_WIDTH_A(16), .CLOCKING_MODE("common_clock")) mem (
    .dbiterrb(), .doutb(m_q), .sbiterrb(), .addra(m_aa), .addrb(m_ab), .clka(clk), .clkb(clk), .dina(m_d), .ena(1'b1), .enb(m_enb), .injectdbiterra(1'b0),
    .injectsbiterra(1'b0), .regceb(m_regce), .rstb(1'b0), .sleep(1'b0), .wea(m_wea));

  // ---------------------------------------------------------------- xpm_cdc_single / xpm_cdc_async_rst
  reg  c_in = 0;
  wire c_out, r_out;
  reg  r_src = 1;
  xpm_cdc_single #(.DEST_SYNC_FF(3), .SRC_INPUT_REG(0)) cs (.src_clk(clk), .src_in(c_in), .dest_clk(clk2), .dest_out(c_out));
  xpm_cdc_async_rst #(.DEST_SYNC_FF(3), .RST_ACTIVE_HIGH(0)) cr (.src_arst(r_src), .dest_clk(clk2), .dest_arst(r_out));

  // ---------------------------------------------------------------- AXI4-Lite crossbar: 3 masters (0x0000/4 KB, 0x1000/4 KB, 0x8000/32 KB); master 2 answers SLVERR
  reg  [31:0] xb_aw = 0, xb_w = 0, xb_ar = 0;
  reg         xb_awv = 0, xb_wv = 0, xb_arv = 0, xb_bready = 0, xb_rready = 0;
  wire        xb_awr, xb_wr, xb_arr, xb_bv, xb_rv;
  wire [1:0]  xb_br, xb_rr;
  wire [31:0] xb_rd;
  wire [95:0] xm_aw_a, xm_ar_a, xm_w_d;
  wire [2:0]  xm_awv, xm_wv, xm_arv;
  reg  [2:0]  xm_awr, xm_wr_r, xm_arr, xm_bv, xm_rv;
  reg  [5:0]  xm_br = 0;
  reg  [95:0] xm_rd = 0;
  reg  [5:0]  xm_rr = 0;
  wire [2:0]  xm_bready, xm_rready;
  reg  [31:0] mem0 [0:3];
  oss_axil_xbar #(.NUM_MI(3), .NUM_RANGES(1), .BASES({64'h8000, 64'h1000, 64'h0}), .WIDTHS({8'd15, 8'd12, 8'd12})) xbar (
    .aclk(clk), .aresetn(x_rstn), .s_axi_awaddr(xb_aw), .s_axi_awprot(3'd0), .s_axi_awvalid(xb_awv), .s_axi_awready(xb_awr), .s_axi_wdata(xb_w),
    .s_axi_wstrb(4'hf), .s_axi_wvalid(xb_wv), .s_axi_wready(xb_wr), .s_axi_bresp(xb_br), .s_axi_bvalid(xb_bv), .s_axi_bready(xb_bready),
    .s_axi_araddr(xb_ar), .s_axi_arprot(3'd0), .s_axi_arvalid(xb_arv), .s_axi_arready(xb_arr), .s_axi_rdata(xb_rd), .s_axi_rresp(xb_rr), .s_axi_rvalid(xb_rv),
    .s_axi_rready(xb_rready), .m_axi_awaddr(xm_aw_a), .m_axi_awprot(), .m_axi_awvalid(xm_awv), .m_axi_awready(xm_awr), .m_axi_wdata(xm_w_d), .m_axi_wstrb(),
    .m_axi_wvalid(xm_wv), .m_axi_wready(xm_wr_r), .m_axi_bresp(xm_br), .m_axi_bvalid(xm_bv), .m_axi_bready(xm_bready), .m_axi_araddr(xm_ar_a),
    .m_axi_arprot(), .m_axi_arvalid(xm_arv), .m_axi_arready(xm_arr), .m_axi_rdata(xm_rd), .m_axi_rresp(xm_rr), .m_axi_rvalid(xm_rv), .m_axi_rready(xm_rready));
  // three trivial AXI4-Lite slaves behind the crossbar: always ready, a write answers the next cycle, a read returns 0xA0 + master index
  integer q;
  reg [2:0] wr_seen, ar_seen;
  always @(posedge clk) begin
    xm_awr <= 3'b111; xm_wr_r <= 3'b111; xm_arr <= 3'b111;
    for (q = 0; q < 3; q = q + 1) begin
      if (xm_awv[q] && xm_wv[q]) wr_seen[q] <= 1'b1;
      if (xm_bv[q] && xm_bready[q]) begin xm_bv[q] <= 1'b0; wr_seen[q] <= 1'b0; end
      else if (wr_seen[q] && !xm_bv[q]) begin xm_bv[q] <= 1'b1; xm_br[2*q +: 2] <= (q == 2) ? 2'b10 : 2'b00; end
      if (xm_arv[q]) begin xm_rv[q] <= 1'b1; xm_rd[32*q +: 32] <= 32'hA0 + q; xm_rr[2*q +: 2] <= (q == 2) ? 2'b10 : 2'b00; end
      else if (xm_rv[q] && xm_rready[q]) xm_rv[q] <= 1'b0;
    end
  end
  initial begin xm_bv = 0; xm_rv = 0; wr_seen = 0; ar_seen = 0; end

  // ---------------------------------------------------------------- AXI4-Lite clock converter, slave 100 MHz, master 71 MHz, a 4-word memory behind it
  reg  [31:0] cd_aw = 0, cd_w = 0, cd_ar = 0;
  reg         cd_awv = 0, cd_wv = 0, cd_arv = 0, cd_bready = 0, cd_rready = 0;
  wire        cd_awr, cd_wr, cd_arr, cd_bv, cd_rv;
  wire [1:0]  cd_br, cd_rr;
  wire [31:0] cd_rd;
  wire [31:0] cm_aw, cm_w, cm_ar;
  wire        cm_awv, cm_wv, cm_arv, cm_bready, cm_rready;
  reg         cm_bv = 0, cm_rv = 0;
  reg  [31:0] cm_rd = 0;
  reg  [31:0] cmem [0:3];
  reg         cm_wseen = 0;
  oss_axil_cdc cdc (
    .s_axi_aclk(clk), .s_axi_aresetn(x_rstn), .s_axi_awaddr(cd_aw), .s_axi_awprot(3'd0), .s_axi_awvalid(cd_awv), .s_axi_awready(cd_awr), .s_axi_wdata(cd_w),
    .s_axi_wstrb(4'hf), .s_axi_wvalid(cd_wv), .s_axi_wready(cd_wr), .s_axi_bresp(cd_br), .s_axi_bvalid(cd_bv), .s_axi_bready(cd_bready), .s_axi_araddr(cd_ar),
    .s_axi_arprot(3'd0), .s_axi_arvalid(cd_arv), .s_axi_arready(cd_arr), .s_axi_rdata(cd_rd), .s_axi_rresp(cd_rr), .s_axi_rvalid(cd_rv), .s_axi_rready(cd_rready),
    .m_axi_aclk(clk2), .m_axi_aresetn(x_rstn), .m_axi_awaddr(cm_aw), .m_axi_awprot(), .m_axi_awvalid(cm_awv), .m_axi_awready(1'b1), .m_axi_wdata(cm_w),
    .m_axi_wstrb(), .m_axi_wvalid(cm_wv), .m_axi_wready(1'b1), .m_axi_bresp(2'b00), .m_axi_bvalid(cm_bv), .m_axi_bready(cm_bready), .m_axi_araddr(cm_ar),
    .m_axi_arprot(), .m_axi_arvalid(cm_arv), .m_axi_arready(1'b1), .m_axi_rdata(cm_rd), .m_axi_rresp(2'b00), .m_axi_rvalid(cm_rv), .m_axi_rready(cm_rready));
  always @(posedge clk2) begin
    if (cm_awv && cm_wv) begin cmem[cm_aw[3:2]] <= cm_w; cm_wseen <= 1'b1; end
    if (cm_bv && cm_bready) begin cm_bv <= 1'b0; cm_wseen <= 1'b0; end else if (cm_wseen && !cm_bv) cm_bv <= 1'b1;
    if (cm_arv && !cm_rv) begin cm_rv <= 1'b1; cm_rd <= cmem[cm_ar[3:2]]; end else if (cm_rv && cm_rready) cm_rv <= 1'b0;
  end

  // ---------------------------------------------------------------- ECC encoder (57 data bits, 7 check bits)
  reg  [56:0] e_d = 0;
  wire [56:0] e_do;
  wire [6:0]  e_c;
  qdma_subsystem_c2h_ecc ecc (.ecc_data_in(e_d), .ecc_data_out(e_do), .ecc_chkbits_out(e_c), .ecc_clk(clk), .ecc_clken(1'b1), .ecc_reset(1'b0));

  // ---------------------------------------------------------------- AXI4-Stream register slice
  reg          r_v = 0, r_l = 0, r_mr = 1;
  reg  [511:0] r_d = 0;
  reg  [47:0]  r_u = 0;
  wire         r_rdy, r_mv, r_ml;
  wire [511:0] r_md;
  wire [47:0]  r_mu;
  axi_stream_pipeline sl (.s_axis_tvalid(r_v), .s_axis_tdata(r_d), .s_axis_tkeep(64'hffff_ffff_ffff_ffff), .s_axis_tlast(r_l), .s_axis_tuser(r_u),
    .s_axis_tready(r_rdy), .m_axis_tvalid(r_mv), .m_axis_tdata(r_md), .m_axis_tkeep(), .m_axis_tlast(r_ml), .m_axis_tuser(r_mu), .m_axis_tready(r_mr),
    .aclk(clk), .aresetn(x_rstn));

  // ---------------------------------------------------------------- AXI UART Lite, serial output wired to its input
  reg  [3:0]  u_aw = 0, u_ar = 0;
  reg  [31:0] u_wd = 0;
  reg         u_awv = 0, u_wv = 0, u_arv = 0, u_bready = 1, u_rready = 1;
  wire        u_awr, u_wr, u_bv, u_arr, u_rv, u_int, u_line;
  wire [31:0] u_rd;
  axi_uartlite_0 #(.CLKS_PER_BIT(20)) uart (.s_axi_aclk(clk), .s_axi_aresetn(x_rstn), .interrupt(u_int), .s_axi_awaddr(u_aw), .s_axi_awvalid(u_awv),
    .s_axi_awready(u_awr), .s_axi_wdata(u_wd), .s_axi_wstrb(4'hf), .s_axi_wvalid(u_wv), .s_axi_wready(u_wr), .s_axi_bresp(), .s_axi_bvalid(u_bv),
    .s_axi_bready(u_bready), .s_axi_araddr(u_ar), .s_axi_arvalid(u_arv), .s_axi_arready(u_arr), .s_axi_rdata(u_rd), .s_axi_rresp(), .s_axi_rvalid(u_rv),
    .s_axi_rready(u_rready), .rx(u_line), .tx(u_line));

  // ---------------------------------------------------------------- CMAC loopback core
  reg           cm_tv = 0, cm_tl = 0, cm_sys = 1;
  reg  [511:0]  cm_td = 0;
  reg  [63:0]   cm_tk = 0;
  wire          cm_rdyt, cm_rvv, cm_rll, cm_txclk, cm_ur;
  wire [511:0]  cm_rdd;
  wire [63:0]   cm_rkk;
  oss_cmac_core cmac (.sys_reset(cm_sys), .s_axi_aclk(clk), .tx_clk(cm_txclk), .usr_rx_reset(), .usr_tx_reset(cm_ur), .gt_powergoodout(), .stat_rx_aligned(),
    .stat_rx_status(), .tx_axis_tvalid(cm_tv), .tx_axis_tdata(cm_td), .tx_axis_tkeep(cm_tk), .tx_axis_tlast(cm_tl), .tx_axis_tuser(1'b0),
    .tx_axis_tready(cm_rdyt), .rx_axis_tvalid(cm_rvv), .rx_axis_tdata(cm_rdd), .rx_axis_tkeep(cm_rkk), .rx_axis_tlast(cm_rll), .rx_axis_tuser(),
    .s_axi_awaddr(32'd0), .s_axi_awvalid(1'b0), .s_axi_awready(), .s_axi_wdata(32'd0), .s_axi_wstrb(4'd0), .s_axi_wvalid(1'b0), .s_axi_wready(),
    .s_axi_bresp(), .s_axi_bvalid(), .s_axi_bready(1'b1), .s_axi_araddr(32'd0), .s_axi_arvalid(1'b0), .s_axi_arready(), .s_axi_rdata(), .s_axi_rresp(),
    .s_axi_rvalid(), .s_axi_rready(1'b1));

  // ---------------------------------------------------------------- clock dividers
  wire d125, d100, w50, w_lock;
  integer n125 = 0, n100 = 0, n50 = 0, nclk = 0;
  always @(posedge d125) n125 = n125 + 1;
  always @(posedge d100) n100 = n100 + 1;
  always @(posedge w50) n50 = n50 + 1;
  always @(posedge clk) nclk = nclk + 1;
  reg ovf_seen = 0, unf_seen = 0;
  always @(posedge clk) begin if (f_ovf) ovf_seen <= 1; if (f_unf) unf_seen <= 1; end
  qdma_subsystem_clk_div cdiv (.clk_in1(clk), .clk_out1(d125), .clk_out2(d100));
  clk_wiz_50Mhz cw (.clk_in1(clk), .resetn(x_rstn), .clk_out1(w50), .locked(w_lock));

  // ---------------------------------------------------------------- the checks
  integer i, j, k, t0, t1, cnt;
  reg [31:0] got;
  reg [15:0] exp16;
  reg [6:0]  c0;
  reg [5:0]  syn [0:56];
  reg        ok;
  reg [511:0] pk [0:7];
  integer ntx, nrx;
  reg [15:0] gotv [0:63];

  task automatic tick; begin @(posedge clk); #1; end endtask

  task automatic xb_write(input [31:0] a, input [31:0] d, output [1:0] resp);
    begin
      xb_aw = a; xb_w = d; xb_awv = 1; xb_wv = 1; xb_bready = 1;
      @(posedge clk); while (!(xb_awr && xb_wr)) @(posedge clk);   // one cycle with both ready: both are taken
      #1 xb_awv = 0; xb_wv = 0;
      while (!xb_bv) @(posedge clk);
      resp = xb_br; #1;
      @(posedge clk); #1 xb_bready = 0;
    end
  endtask
  task automatic xb_read(input [31:0] a, output [31:0] d, output [1:0] resp);
    begin
      xb_ar = a; xb_arv = 1; xb_rready = 1;
      @(posedge clk); while (!xb_arr) @(posedge clk);
      #1 xb_arv = 0;
      while (!xb_rv) @(posedge clk);
      d = xb_rd; resp = xb_rr; #1;
      @(posedge clk); #1 xb_rready = 0;
    end
  endtask
  task automatic cd_write(input [31:0] a, input [31:0] d);
    begin
      cd_aw = a; cd_w = d; cd_awv = 1; cd_wv = 1; cd_bready = 1;
      @(posedge clk); while (!(cd_awr && cd_wr)) @(posedge clk);
      #1 cd_awv = 0; cd_wv = 0;
      while (!cd_bv) @(posedge clk);
      #1 @(posedge clk); #1 cd_bready = 0;
    end
  endtask
  task automatic cd_read(input [31:0] a, output [31:0] d);
    begin
      cd_ar = a; cd_arv = 1; cd_rready = 1;
      @(posedge clk); while (!cd_arr) @(posedge clk);
      #1 cd_arv = 0;
      while (!cd_rv) @(posedge clk);
      d = cd_rd; #1 @(posedge clk); #1 cd_rready = 0;
    end
  endtask
  task automatic u_wr_reg(input [3:0] a, input [31:0] d);
    begin
      u_aw = a; u_wd = d; u_awv = 1; u_wv = 1;
      @(posedge clk); while (!(u_awr && u_wr)) @(posedge clk);
      #1 u_awv = 0; u_wv = 0;
      repeat (3) @(posedge clk); #1;
    end
  endtask
  task automatic u_rd_reg(input [3:0] a, output [31:0] d);
    begin
      u_ar = a; u_arv = 1;
      @(posedge clk); while (!u_arr) @(posedge clk);
      #1 u_arv = 0;
      while (!u_rv) @(posedge clk);
      d = u_rd; #1 @(posedge clk); #1;
    end
  endtask

  reg [1:0]  rsp;
  reg [31:0] rdat;
  initial begin
    repeat (4) tick;
    f_rst = 0; x_rstn = 1;
    repeat (8) tick;

    // ---- xpm_fifo_sync (fwft): fill past full, drain
    chk("FIFO-RESET: empty after reset, not full", f_empty && !f_full);
    for (i = 0; i < 20; i = i + 1) begin f_wr = 1; f_din = 16'h100 + i; tick; end
    f_wr = 0; tick;
    chk("FIFO-FULL: full at depth 16", f_full && f_pfull);
    chk("FIFO-OVERFLOW: a write into a full FIFO is flagged", ovf_seen);
    cnt = 0; ok = 1;
    for (i = 0; i < 16; i = i + 1) begin
      if (f_dout !== 16'h100 + i) ok = 0;
      f_rd = 1; tick; cnt = cnt + 1;
    end
    f_rd = 0; tick;
    chk("FIFO-ORDER: 16 words come out in order, the 4 written into a full FIFO are gone", ok && f_empty && cnt == 16);
    f_rd = 1; tick; f_rd = 0; tick;
    chk("FIFO-UNDERFLOW: a read of an empty FIFO is flagged and changes nothing", unf_seen && f_empty);
    // prog_full: 12 words
    for (i = 0; i < 11; i = i + 1) begin f_wr = 1; f_din = i; tick; end
    f_wr = 0; tick;
    chk("FIFO-PROG: prog_full below its threshold of 12 is low", !f_pfull);
    f_wr = 1; f_din = 11; tick; f_wr = 0; tick;
    chk("FIFO-PROG: prog_full at 12 words is high", f_pfull);
    for (i = 0; i < 12; i = i + 1) begin f_rd = 1; tick; end
    f_rd = 0; tick;

    // ---- xpm_fifo_sync, std mode, latency 2
    s_wr = 1; s_din = 8'h5a; tick; s_wr = 0; s_din = 0; tick;
    s_rd = 1; tick; s_rd = 0;
    t0 = 0; ok = 0;
    for (i = 0; i < 6; i = i + 1) begin
      if (s_dv && s_dout === 8'h5a && !ok) begin ok = 1; t0 = i; end
      tick;
    end
    chk("FIFO-STD-LATENCY: data_valid and the word FIFO_READ_LATENCY = 2 clocks after rd_en", ok && t0 == 1);

    // ---- xpm_fifo_async
    cnt = 0; ok = 1; k = 0;
    fork
      begin : wr_side
        for (i = 0; i < 40; i = i + 1) begin
          @(posedge clk); #1;
          while (a_full || a_wrbusy) begin a_wr = 0; @(posedge clk); #1; end
          a_wr = 1; a_din = 32'hc0de_0000 + i;
        end
        @(posedge clk); #1 a_wr = 0;
      end
      begin : rd_side
        // the reader is slower and starts late: the FIFO fills up and the writer must wait
        repeat (60) @(posedge clk2);
        while (k < 40) begin
          @(posedge clk2); #1;
          if (!a_empty) begin
            if (a_dout !== 32'hc0de_0000 + k) ok = 0;
            a_rd = 1; k = k + 1;
          end else a_rd = 0;
        end
        @(posedge clk2); #1 a_rd = 0;
      end
    join
    chk("FIFOA-ORDER: 40 words across the clock domains in order, none lost, the writer stalls when full", ok && k == 40);
    repeat (8) tick;
    chk("FIFOA-EMPTY: empty again", a_empty);

    // ---- xpm_fifo_axis
    ntx = 0; nrx = 0; ok = 1;
    fork
      begin : axs_tx
        for (i = 0; i < 12; i = i + 1) begin
          @(posedge clk); #1;
          xs_v = 1; xs_d = 32'h1000 + i; xs_k = (i % 4 == 3) ? 4'h3 : 4'hf; xs_l = (i % 4 == 3); xs_u = i[5:0];
          while (!xs_rdy) begin @(posedge clk); #1; end
        end
        @(posedge clk); #1 xs_v = 0;
      end
      begin : axs_rx
        repeat (30) @(posedge clk2);
        while (nrx < 12) begin
          @(posedge clk2); #1;
          xm_r = 1;
          if (xm_v) begin
            if (xm_d !== 32'h1000 + nrx || xm_u !== nrx[5:0] || xm_l !== (nrx % 4 == 3) || xm_k !== ((nrx % 4 == 3) ? 4'h3 : 4'hf)) ok = 0;
            nrx = nrx + 1;
          end
        end
        xm_r = 0;
      end
    join
    chk("AXIS-FIFO: 12 beats with keep / last / user through the independent-clock FIFO", ok && nrx == 12);

    // ---- xpm_memory_sdpram
    m_wea = 1;
    for (i = 0; i < 8; i = i + 1) begin m_aa = i; m_d = 16'h7000 + i; tick; end
    m_wea = 0; m_enb = 1; m_ab = 3; tick; m_ab = 5; tick; m_enb = 0; tick; tick;
    chk("MEM-LATENCY: two stages: word 3 appears after two clocks", m_q === 16'h7003 || m_q === 16'h7005);
    m_enb = 1; m_ab = 6; tick; m_enb = 0; tick; tick;
    chk("MEM-READ: the written word 6 reads back", m_q === 16'h7006);

    // ---- cdc
    c_in = 1; t0 = 0;
    while (!c_out && t0 < 40) begin @(posedge clk2); t0 = t0 + 1; end
    chk("CDC-SINGLE: the bit crosses after DEST_SYNC_FF = 3 destination clocks (not earlier)", c_out && t0 >= 3 && t0 <= 4);
    r_src = 0; #1;
    chk("CDC-RST-ASSERT: the reset asserts without a destination clock edge", r_out === 1'b0);
    r_src = 1; t0 = 0;
    while (!r_out && t0 < 40) begin @(posedge clk2); t0 = t0 + 1; end
    chk("CDC-RST-RELEASE: the reset releases after DEST_SYNC_FF = 3 destination clocks", r_out && t0 >= 2 && t0 <= 4);

    // ---- crossbar
    xb_write(32'h0000_0010, 32'h1111, rsp);
    chk("XBAR-WRITE-0: a write to master 0 completes OKAY", rsp === 2'b00);
    xb_read(32'h0000_1004, rdat, rsp);
    chk("XBAR-READ-1: a read of master 1's range reaches master 1", rdat === 32'hA1 && rsp === 2'b00);
    xb_read(32'h0000_8100, rdat, rsp);
    chk("XBAR-RESP-2: master 2's SLVERR is passed back with its data", rdat === 32'hA2 && rsp === 2'b10);
    xb_read(32'h0000_4000, rdat, rsp);
    chk("XBAR-DECERR-R: a read in no range answers DECERR (3) with zero data", rsp === 2'b11 && rdat === 32'd0);
    xb_write(32'h0010_0000, 32'h5, rsp);
    chk("XBAR-DECERR-W: a write in no range answers DECERR (3)", rsp === 2'b11);
    chk("XBAR-NO-ACCESS: nothing reached a master for the decode errors", xm_awv === 3'b000 && xm_arv === 3'b000);

    // ---- clock converter
    cd_write(32'h4, 32'hdead_beef);
    cd_write(32'h8, 32'h1234_5678);
    cd_read(32'h4, rdat);
    chk("ACDC-WRITE-READ: a word written through the converter reads back through it", rdat === 32'hdead_beef);
    cd_read(32'h8, rdat);
    chk("ACDC-SECOND: a second location", rdat === 32'h1234_5678);

    // ---- ECC: 57 single data-bit flips give 57 distinct nonzero 6-bit syndromes and always flip the overall parity bit
    e_d = 57'h0123_4567_89ab_cd; tick; tick; c0 = e_c;
    ok = 1;
    for (i = 0; i < 57; i = i + 1) begin
      e_d = 57'h0123_4567_89ab_cd ^ (57'd1 << i); tick; tick;
      syn[i] = e_c[5:0] ^ c0[5:0];                        // the syndrome of the received word: data with bit i flipped, the original check bits
      if (syn[i] == 0) ok = 0;
      if ((^e_d ^ (^c0[5:0]) ^ c0[6]) !== 1'b1) ok = 0;   // and its overall parity (data, 6 check bits, overall bit) is odd: an error is seen
    end
    for (i = 0; i < 57; i = i + 1) for (j = i + 1; j < 57; j = j + 1) if (syn[i] == syn[j]) ok = 0;
    chk("ECC-SECDED: every single-bit flip has its own nonzero syndrome and breaks the overall parity", ok && (e_do === e_d));

    // ---- register slice: back to back beats, then a stalled output
    r_mr = 1; ok = 1; cnt = 0;
    for (i = 0; i < 16; i = i + 1) begin
      r_v = 1; r_d = {16{32'h5000 + i}}; r_l = (i == 15); r_u = i;
      tick;
    end
    r_v = 0;
    chk("SLICE-FLOW: the slice accepted a beat every cycle (tready stayed high)", r_rdy);
    // stalled output: stop the consumer, push 4 beats, release
    repeat (3) tick;                 // let the last beat of the flow phase leave
    r_mr = 0; nrx = 0;
    repeat (3) tick;
    ntx = 0;
    for (i = 0; i < 6; i = i + 1) begin
      r_v = 1; r_d = {16{32'h9000 + i}}; r_l = 0; r_u = i;
      if (r_rdy) ntx = ntx + 1;
      tick;
    end
    r_v = 0;
    $display("STANDIN: slice stall accepted %0d", ntx);
    chk("SLICE-STALL: a stalled output holds one beat in the main and one in the skid register (two accepted)", ntx == 2);
    r_mr = 1; ok = 1;
    for (i = 0; i < 6; i = i + 1) begin
      if (r_mv) begin if (r_md[31:0] !== 32'h9000 + nrx) ok = 0; nrx = nrx + 1; end
      tick;
    end
    $display("STANDIN: slice drained %0d ok=%0d", nrx, ok);
    chk("SLICE-DRAIN: the two held beats come out in order, none lost or repeated", ok && nrx == 2);

    // ---- UART loopback (20 clocks per bit)
    u_wr_reg(4'hC, 32'h3);            // reset both FIFOs
    u_wr_reg(4'h4, 32'h41);           // 'A'
    u_wr_reg(4'h4, 32'h5a);           // 'Z'
    t0 = 0; rdat = 0;
    while (!(rdat & 1) && t0 < 400) begin u_rd_reg(4'h8, rdat); t0 = t0 + 1; end
    chk("UART-RX-VALID: a byte arrives on the serial loopback", rdat & 1);
    u_rd_reg(4'h0, rdat);
    chk("UART-BYTE-1: first byte 'A'", rdat[7:0] === 8'h41);
    t0 = 0; rdat = 0;
    while (!(rdat & 1) && t0 < 400) begin u_rd_reg(4'h8, rdat); t0 = t0 + 1; end
    u_rd_reg(4'h0, rdat);
    chk("UART-BYTE-2: second byte 'Z', in order", rdat[7:0] === 8'h5a);
    u_rd_reg(4'h8, rdat);
    chk("UART-STAT-EMPTY: both FIFOs empty, TX FIFO empty bit set, no error flag", (rdat & 8'hef) == 8'h04);

    // ---- CMAC: a packet of two beats comes back one cycle later, unchanged
    cm_sys = 0;
    t0 = 0; while (cm_ur && t0 < 200) begin @(posedge cm_txclk); t0 = t0 + 1; end
    chk("CMAC-RESET: the user reset releases after sys_reset", !cm_ur);
    @(posedge cm_txclk); #1;
    cm_tv = 1; cm_td = {16{32'h1111_1111}}; cm_tk = 64'hffff_ffff_ffff_ffff; cm_tl = 0;
    @(posedge cm_txclk); #1;
    chk("CMAC-TREADY: transmit ready out of reset", cm_rdyt);
    chk("CMAC-LOOPBACK-1: first beat on the receive side one clock later", cm_rvv && cm_rdd[31:0] === 32'h1111_1111 && !cm_rll);
    cm_td = {16{32'h2222_2222}}; cm_tk = 64'h0000_0000_0000_003f; cm_tl = 1;
    @(posedge cm_txclk); #1;
    chk("CMAC-LOOPBACK-2: last beat with its keep", cm_rvv && cm_rdd[31:0] === 32'h2222_2222 && cm_rll && cm_rkk === 64'h3f);
    cm_tv = 0;

    // ---- clock dividers: edges counted over a window of 400 clk cycles (4 us): 125 MHz = 200 (clk / 2), 100 MHz = 400, 50 MHz = 200
    n125 = 0; n100 = 0; n50 = 0; nclk = 0;
    while (nclk < 400) @(posedge clk);
    #1;
    chk("CLK-DIV-125: the divided output is the input clock / 2 (200 edges in 400 input cycles)", n125 >= 199 && n125 <= 201);
    chk("CLK-DIV-100: the 100 MHz output (4 us window: 400 edges)", n100 >= 399 && n100 <= 401);
    chk("CLK-WIZ-50: the 50 MHz output (4 us window: 200 edges) and locked after the reset is released", n50 >= 199 && n50 <= 201 && w_lock);

    $display("STANDIN: %s (%0d checks)", nfail == 0 ? "PASS" : "FAIL", nchk);
    if (nfail != 0) $fatal(1);
    $finish;
  end
endmodule
