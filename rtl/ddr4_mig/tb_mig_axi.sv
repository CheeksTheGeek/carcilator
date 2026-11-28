// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the MIG-shaped shell with the AXI4 slave option (mig_x64_axi): a user-style AXI4 master issues random write and
// read bursts (FIXED / INCR / WRAP, 8..64 byte beats, partial write strobes) and checks every read byte against a byte model.
// Run with +DDR4_UNINIT=zero (the model's never-written bytes are 0). The DRAM side is eight x8 DDR4 components (ddr4_comp); with
// +DDR4_PATH=fast the pins are not used.
// Prints   AXI: PASS (<bursts> bursts, <beats> read beats, <ui cycles> ui cycles)   or   AXI: FAIL ...
// Plusargs: +NOPS=<n>, +SEED=<n>, +MIG_NEG=<1..10>, +MISUSE=<1..5> (fault runs, once after the traffic has started: an X on arvalid, awaddr
// of a valid write address, wstrb of a valid beat, bready, rready; the slave must report MIG-X-2 and the run ends 300 cycles later with
// "AXI: MISUSE run <n> finished"), +XDATA=1 (random unknown bytes in the write data: they must be carried through the DRAM and read back
// as X, the byte model is four-state and compared with !==; run with +DDR4_UNINIT=zero as usual).
`timescale 1ps/1ps
module tb;
  parameter int NOPS = 300;
  parameter int SEED = 1;
  parameter int RESET_PS = 2000000;
  parameter int CKE_PS = 2000000;
  parameter int TCK_PS = 750;
  parameter int MAXUI = 2000000;
  localparam int LANES = 8;

  logic sys_clk_p = 0, sys_clk_n = 1;
  initial forever begin #1667 sys_clk_p = ~sys_clk_p; sys_clk_n = ~sys_clk_n; end
  logic sys_rst = 1;
  initial begin #200000 sys_rst = 0; end

  wire [16:0] adr;
  wire [1:0] ba, bg;
  wire cke, cs_n, odt, reset_n, act_n, ck_c, ck_t;
  wire [LANES-1:0] dm, dqs_c, dqs_t;
  wire [8*LANES-1:0] dq;
  wire ui, ui_rst, calib;

  logic [3:0] awid = 0, arid = 0;
  logic [31:0] awaddr = 0, araddr = 0;
  logic [7:0] awlen = 0, arlen = 0;
  logic [2:0] awsize = 0, arsize = 0;
  logic [1:0] awburst = 0, arburst = 0;
  logic awvalid = 0, arvalid = 0, wvalid = 0, wlast = 0, bready = 0, rready = 0;
  logic [511:0] wdata = 0;
  logic [63:0] wstrb = 0;
  wire awready, wready, bvalid, arready, rvalid, rlast;
  wire [3:0] bid, rid;
  wire [1:0] bresp, rresp;
  wire [511:0] rdata;

  ddr4_0 #(.RESET_PS(RESET_PS), .CKE_PS(CKE_PS), .TCK_PS(TCK_PS)) dut (
    .c0_init_calib_complete(calib), .dbg_clk(), .c0_sys_clk_p(sys_clk_p), .c0_sys_clk_n(sys_clk_n), .dbg_bus(),
    .c0_ddr4_adr(adr), .c0_ddr4_ba(ba), .c0_ddr4_cke(cke), .c0_ddr4_cs_n(cs_n), .c0_ddr4_dm_dbi_n(dm), .c0_ddr4_dq(dq),
    .c0_ddr4_dqs_c(dqs_c), .c0_ddr4_dqs_t(dqs_t), .c0_ddr4_odt(odt), .c0_ddr4_bg(bg), .c0_ddr4_reset_n(reset_n),
    .c0_ddr4_act_n(act_n), .c0_ddr4_ck_c(ck_c), .c0_ddr4_ck_t(ck_t), .c0_ddr4_ui_clk(ui), .c0_ddr4_ui_clk_sync_rst(ui_rst),
    .c0_ddr4_aresetn(1'b1),
    .c0_ddr4_s_axi_awid(awid), .c0_ddr4_s_axi_awaddr(awaddr), .c0_ddr4_s_axi_awlen(awlen), .c0_ddr4_s_axi_awsize(awsize),
    .c0_ddr4_s_axi_awburst(awburst), .c0_ddr4_s_axi_awlock(1'b0), .c0_ddr4_s_axi_awcache(4'b0), .c0_ddr4_s_axi_awprot(3'b0),
    .c0_ddr4_s_axi_awqos(4'b0), .c0_ddr4_s_axi_awvalid(awvalid), .c0_ddr4_s_axi_awready(awready),
    .c0_ddr4_s_axi_wdata(wdata), .c0_ddr4_s_axi_wstrb(wstrb), .c0_ddr4_s_axi_wlast(wlast), .c0_ddr4_s_axi_wvalid(wvalid),
    .c0_ddr4_s_axi_wready(wready), .c0_ddr4_s_axi_bready(bready), .c0_ddr4_s_axi_bid(bid), .c0_ddr4_s_axi_bresp(bresp),
    .c0_ddr4_s_axi_bvalid(bvalid),
    .c0_ddr4_s_axi_arid(arid), .c0_ddr4_s_axi_araddr(araddr), .c0_ddr4_s_axi_arlen(arlen), .c0_ddr4_s_axi_arsize(arsize),
    .c0_ddr4_s_axi_arburst(arburst), .c0_ddr4_s_axi_arlock(1'b0), .c0_ddr4_s_axi_arcache(4'b0), .c0_ddr4_s_axi_arprot(3'b0),
    .c0_ddr4_s_axi_arqos(4'b0), .c0_ddr4_s_axi_arvalid(arvalid), .c0_ddr4_s_axi_arready(arready),
    .c0_ddr4_s_axi_rready(rready), .c0_ddr4_s_axi_rlast(rlast), .c0_ddr4_s_axi_rvalid(rvalid), .c0_ddr4_s_axi_rresp(rresp),
    .c0_ddr4_s_axi_rid(rid), .c0_ddr4_s_axi_rdata(rdata), .sys_rst(sys_rst));

  wire alert_bus;
  genvar c;
  generate
    for (c = 0; c < LANES; c++) begin : g_dev
      wire tdqs_c_nc;
      ddr4_comp #(.GRADE("DDR4-2666U"), .TCK_PS(TCK_PS), .FAST_RESET_PS(RESET_PS), .FAST_CKE_PS(CKE_PS)) dev (
        .CK_t(ck_t), .CK_c(ck_c), .CKE(cke), .CS_n(cs_n), .ODT(odt), .ACT_n(act_n),
        .RAS_n_A16(adr[16]), .CAS_n_A15(adr[15]), .WE_n_A14(adr[14]), .BG(bg), .BA(ba),
        .A({adr[13], adr[11], adr[9:0]}), .A10_AP(adr[10]), .A12_BC_n(adr[12]), .RESET_n(reset_n),
        .DQ(dq[8*c+7:8*c]), .DQS_t(dqs_t[c]), .DQS_c(dqs_c[c]), .DM_n_DBI_n_TDQS_t(dm[c]), .TDQS_c(tdqs_c_nc),
        .PAR(1'b0), .ALERT_n(alert_bus), .TEN(1'b0), .TEMP_C(8'd255), .ODT_STATE());
    end
  endgenerate

  // ---------------------------------------------------------------- the AXI master
  logic [31:0] xs = 32'h2545f491 ^ SEED;
  function automatic logic [31:0] rnd();
    xs ^= xs << 13; xs ^= xs >> 17; xs ^= xs << 5;
    return xs;
  endfunction

  int nops = NOPS;
  logic [7:0] bm [0:32767];
  logic [511:0] wd_beat [0:15];
  logic [63:0] ws_beat [0:15];
  int state = 0;       // 0 idle, 1 aw, 2 w, 3 b, 4 ar, 5 r
  int id = 0, len = 0, size = 6, burst = 1, beat = 0;
  logic [31:0] base = 0;
  int xbytes = 0;
  int bursts = 0, beats = 0, errs = 0, ui_cycles = 0, ops_left = 0;
  logic done = 0;
  int misuse = 0, misused = 0, xdata = 0;

  initial begin
    int v;
    if ($value$plusargs("NOPS=%d", v)) nops = v;
    if ($value$plusargs("SEED=%d", v)) xs = 32'h2545f491 ^ v;
    if ($value$plusargs("MISUSE=%d", v)) misuse = v;
    if ($value$plusargs("XDATA=%d", v)) xdata = v;
    ops_left = nops;
    for (int i = 0; i < 32768; i++) bm[i] = 8'h00;
  end

  function automatic logic [31:0] beat_addr(input logic [31:0] a0, input int ln, input int sz_log, input int bt, input int k);
    logic [31:0] sz, total, lo, a;
    sz = 32'd1 << sz_log;
    total = sz * (ln + 1);
    case (bt)
      0: return a0;
      2: begin
        lo = (a0 / total) * total;
        a = a0 + k * sz;
        if (a >= lo + total) a = a - total;
        return a;
      end
      default: return (k == 0) ? a0 : ((a0 / sz) * sz + k * sz);
    endcase
  endfunction

  function automatic int lane_lo(input logic [31:0] a, input int sz_log);
    int sz;
    sz = 1 << sz_log;
    return ((a % 64) / sz) * sz;
  endfunction

  always @(posedge ui) if (!ui_rst) begin
    ui_cycles <= ui_cycles + 1;
    if (ui_cycles > MAXUI) begin
      $display("AXI: FAIL (timeout after %0d ui cycles, state %0d, %0d ops left)", ui_cycles, state, ops_left);
      $finish;
    end
    // handshakes of the previous cycle
    case (state)
      1: if (awvalid && awready) state = 2;
      2: if (wvalid && wready) begin
        logic [31:0] ad;
        ad = beat_addr(base, len, size, burst, beat);
        for (int i = 0; i < 64; i++) if (wstrb[i]) bm[((ad / 64) * 64 + i) % 32768] = wdata[8*i +: 8];
        beat++;
        if (beat == len + 1) state = 3;
      end
      3: if (bvalid) begin
        if (bid !== id[3:0]) begin errs++; $display("AXI: FAIL bid %0d want %0d", bid, id); end
        state = 0;
      end
      4: if (arvalid && arready) begin state = 5; beat = 0; end
      5: if (rready && rvalid) begin
        logic [31:0] ad;
        int lo, st, hi;
        ad = beat_addr(base, len, size, burst, beat);
        lo = lane_lo(ad, size);
        st = (ad % 64 > lo) ? ad % 64 : lo;
        hi = lo + (1 << size);
        for (int i = 0; i < 64; i++) if (i >= st && i < hi) begin
          if ($isunknown(bm[((ad / 64) * 64 + i) % 32768])) xbytes++;
          if (rdata[8*i +: 8] !== bm[((ad / 64) * 64 + i) % 32768]) begin
            errs++;
            if (errs < 5) $display("AXI: FAIL read beat %0d byte %0d: got %h want %h", beat, i, rdata[8*i +: 8], bm[((ad / 64) * 64 + i) % 32768]);
          end
        end
        if (rid !== id[3:0] || rlast !== (beat == len)) begin errs++; $display("AXI: FAIL rid/rlast at beat %0d", beat); end
        beat++;
        beats++;
        if (beat == len + 1) state = 0;
      end
      default: ;
    endcase
    if (state == 0 && ops_left > 0 && calib) begin
      logic [31:0] r;
      int span;
      ops_left--;
      bursts++;
      size = 3 + rnd() % 4;
      r = rnd() % 4;
      burst = (r == 0) ? 0 : (r == 3) ? 2 : 1;
      len = (burst == 2) ? ((rnd() % 3 == 0) ? 1 : (rnd() % 2) ? 3 : 7) : rnd() % 8;
      base = (rnd() % 400) * 64 + ((burst == 1) ? rnd() % 64 : ((rnd() % (64 >> size)) << size));
      if (burst != 1) base = (base >> size) << size;
      id = rnd() % 16;
      beat = 0;
      state = (rnd() % 2) ? 1 : 4;
    end
    awvalid <= 0; wvalid <= 0; bready <= 0; arvalid <= 0; rready <= 0; wlast <= 0;
    case (state)
      1: begin awvalid <= 1; awid <= id; awaddr <= base; awlen <= len; awsize <= size; awburst <= burst; end
      2: begin
        logic [31:0] ad;
        logic [511:0] d;
        logic [63:0] s;
        int lo, st, hi;
        ad = beat_addr(base, len, size, burst, beat);
        lo = lane_lo(ad, size);
        st = (ad % 64 > lo) ? ad % 64 : lo;
        hi = lo + (1 << size);
        d = 0; s = 0;
        for (int i = 0; i < 64; i++) if (i >= st && i < hi) begin
          d[8*i +: 8] = (xdata != 0 && (rnd() % 5) == 0) ? 8'bx : rnd();
          if ((rnd() % 4) != 0) s[i] = 1;
        end
        if (s == 0) s[st] = 1;
        wvalid <= 1; wdata <= d; wstrb <= s; wlast <= (beat == len);
      end
      3: bready <= 1;
      4: begin arvalid <= 1; arid <= id; araddr <= base; arlen <= len; arsize <= size; arburst <= burst; end
      5: rready <= ((rnd() % 4) != 0);
      default: ;
    endcase
    // application protocol misuse (fault runs): once, after the traffic has started
    if (misuse != 0 && misused == 0 && bursts > 8) begin
      case (misuse)
        1: if (state == 4) begin misused = ui_cycles; arvalid <= 1'bx; end
        2: if (state == 1) begin misused = ui_cycles; awaddr <= 32'bx; end
        3: if (state == 2) begin misused = ui_cycles; wstrb <= 64'bx; end
        4: if (state == 3) begin misused = ui_cycles; bready <= 1'bx; end
        5: if (state == 5) begin misused = ui_cycles; rready <= 1'bx; end
        default: ;
      endcase
    end
    if (misuse != 0 && misused != 0 && ui_cycles > misused + 300 && !done) begin
      done = 1;
      $display("AXI: MISUSE run %0d finished (%0d ui cycles)", misuse, ui_cycles);
      $finish;
    end
    if (ops_left == 0 && state == 0 && !done && misuse == 0) begin
      done = 1;
      if (errs == 0 && beats > 0) $display("AXI: PASS (%0d bursts, %0d read beats, %0d unknown bytes read back as X, %0d ui cycles)", bursts, beats, xbytes, ui_cycles);
      else $display("AXI: FAIL (%0d errors, %0d read beats)", errs, beats);
      $finish;
    end
  end
endmodule
