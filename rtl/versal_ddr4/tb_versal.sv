// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the Versal Soft DDR4 shell (versal_x72_axi, PG353) and its independent SV reference: an AXI4 + AXI4-Lite master that runs
//   1. the directed ECC / control port scenario (the same sequence as crates/versal-ddr4/src/scenario.rs `ecc_script`), every register read and every read
//      response checked against values derived by hand from the guide (the expectation of each read is written next to it), a byte model for the data,
//   2. random AXI4 traffic (FIXED / INCR / WRAP / the reserved burst type, 8..64 byte beats, partial strobes) against the byte model; FIXED and the reserved
//      type are executed as INCR (Table 32).
// The DRAM side is nine x8 DDR4 components (ddr4_comp); with +DDR4_PATH=fast the pins are not used. Run with +DDR4_UNINIT=zero.
// Prints   V4REF: PASS (...)   or   V4REF: FAIL (n errors)   and the first failures; plusargs +NOPS=<n> (random bursts), +SEED=<n>, +CNT=<n> (reads of the
// correctable word, default 300), +NODIRECTED=1.
`timescale 1ps/1ps
module tb;
  parameter int RESET_PS = 2000000;
  parameter int CKE_PS = 2000000;
  parameter int TCK_PS = 750;
  parameter int MAXUI = 4000000;
  localparam int LANES = 9;

  logic sys_clk_p = 0, sys_clk_n = 1;
  initial forever begin #1667 sys_clk_p = ~sys_clk_p; sys_clk_n = ~sys_clk_n; end
  logic sys_rst = 1;
  initial begin #200000 sys_rst = 0; end

  wire [16:0] adr;
  wire [1:0] ba, bg;
  wire cke, cs_n, odt, reset_n, act_n, ck_c, ck_t;
  wire [LANES-1:0] dm, dqs_c, dqs_t;
  wire [8*LANES-1:0] dq;
  wire ui, ui_rst, calib, irq;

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
  logic [31:0] lawaddr = 0, lwdata = 0, laraddr = 0;
  logic lawvalid = 0, lwvalid = 0, lbready = 0, larvalid = 0, lrready = 0;
  wire lawready, lwready, lbvalid, larready, lrvalid;
  wire [1:0] lbresp, lrresp;
  wire [31:0] lrdata;

  ddr4_0 #(.RESET_PS(RESET_PS), .CKE_PS(CKE_PS), .TCK_PS(TCK_PS)) dut (
    .ui_clk(ui), .ui_clk_sync_rst(ui_rst), .aresetn(1'b1), .dbg_clk(), .init_calib_complete(calib), .interrupt(irq),
    .c0_sys_clk_p(sys_clk_p), .c0_sys_clk_n(sys_clk_n), .sys_rst(sys_rst),
    .c0_ddr4_adr(adr), .c0_ddr4_ba(ba), .c0_ddr4_cke(cke), .c0_ddr4_cs_n(cs_n), .c0_ddr4_dm_dbi_n(dm), .c0_ddr4_dq(dq),
    .c0_ddr4_dqs_c(dqs_c), .c0_ddr4_dqs_t(dqs_t), .c0_ddr4_odt(odt), .c0_ddr4_bg(bg), .c0_ddr4_reset_n(reset_n),
    .c0_ddr4_act_n(act_n), .c0_ddr4_ck_c(ck_c), .c0_ddr4_ck_t(ck_t),
    .s_axi_awid(awid), .s_axi_awaddr(awaddr), .s_axi_awlen(awlen), .s_axi_awsize(awsize),
    .s_axi_awburst(awburst), .s_axi_awlock(1'b0), .s_axi_awcache(4'b0), .s_axi_awprot(3'b0),
    .s_axi_awqos(4'b0), .s_axi_awvalid(awvalid), .s_axi_awready(awready),
    .s_axi_wdata(wdata), .s_axi_wstrb(wstrb), .s_axi_wlast(wlast), .s_axi_wvalid(wvalid),
    .s_axi_wready(wready), .s_axi_bready(bready), .s_axi_bid(bid), .s_axi_bresp(bresp), .s_axi_bvalid(bvalid),
    .s_axi_arid(arid), .s_axi_araddr(araddr), .s_axi_arlen(arlen), .s_axi_arsize(arsize),
    .s_axi_arburst(arburst), .s_axi_arlock(1'b0), .s_axi_arcache(4'b0), .s_axi_arprot(3'b0),
    .s_axi_arqos(4'b0), .s_axi_arvalid(arvalid), .s_axi_arready(arready),
    .s_axi_rready(rready), .s_axi_rlast(rlast), .s_axi_rvalid(rvalid), .s_axi_rresp(rresp), .s_axi_rid(rid), .s_axi_rdata(rdata),
    .s_axi_ctrl_awaddr(lawaddr), .s_axi_ctrl_awvalid(lawvalid), .s_axi_ctrl_awready(lawready),
    .s_axi_ctrl_wdata(lwdata), .s_axi_ctrl_wvalid(lwvalid), .s_axi_ctrl_wready(lwready),
    .s_axi_ctrl_bvalid(lbvalid), .s_axi_ctrl_bresp(lbresp), .s_axi_ctrl_bready(lbready),
    .s_axi_ctrl_araddr(laraddr), .s_axi_ctrl_arvalid(larvalid), .s_axi_ctrl_arready(larready),
    .s_axi_ctrl_rdata(lrdata), .s_axi_ctrl_rresp(lrresp), .s_axi_ctrl_rvalid(lrvalid), .s_axi_ctrl_rready(lrready));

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

  // ---------------------------------------------------------------- the reference
  int errs = 0, checks = 0, ui_cycles = 0;
  logic [31:0] xs = 32'h2545f491;
  function automatic logic [31:0] rnd();
    xs ^= xs << 13; xs ^= xs >> 17; xs ^= xs << 5;
    return xs;
  endfunction
  task automatic fail(input string what);
    errs++;
    if (errs <= 12) $display("V4REF: FAIL %s (ui cycle %0d)", what, ui_cycles);
  endtask

  // the SECDED(72,64) check byte (docs/design/ddr4-mig.md layout): data bits on the positions 1..71 that are not powers of two, Hamming bits at the powers of two
  function automatic logic [7:0] secded(input logic [63:0] d);
    int pos [64];
    int n = 0, ones = 0;
    logic [6:0] ch = 0;
    for (int p = 1; p < 72; p++) if ((p & (p - 1)) != 0) begin pos[n] = p; n++; end
    for (int i = 0; i < 64; i++) if (d[i]) begin
      ones++;
      for (int b = 0; b < 7; b++) if ((pos[i] >> b) & 1) ch[b] = ~ch[b];
    end
    return {1'((ones + $countones(ch)) & 1), ch};
  endfunction

  function automatic logic [7:0] pat(input int seed, input int beat, input int i);
    logic [63:0] x;
    x = 64'(seed) * 64'h9e3779b97f4a7c15 ^ (64'(beat) << 20) ^ (64'(i) * 64'h2545f4914f6cdd1d);
    x ^= x >> 29;
    x *= 64'hbf58476d1ce4e5b9;
    return x[39:32];
  endfunction

  logic [7:0] bm [longint];                // the byte model (INCR semantics for every burst type)
  function automatic logic [7:0] bmget(input longint a);
    return bm.exists(a) ? bm[a] : 8'h00;
  endfunction

  function automatic longint beat_addr(input longint a0, input int ln, input int sz_log, input int bt, input int k);
    longint sz, total, lo, a;
    sz = 64'd1 << sz_log;
    total = sz * (ln + 1);
    case (bt)
      2: begin
        lo = (a0 / total) * total;
        a = a0 + k * sz;
        if (a >= lo + total) a = a - total;
        return a;
      end
      default: return (k == 0) ? a0 : ((a0 / sz) * sz + k * sz);   // FIXED (0) and the reserved type (3) are INCR (Table 32)
    endcase
  endfunction

  task automatic tick();
    @(posedge ui);
    ui_cycles++;
    if (ui_cycles > MAXUI) begin $display("V4REF: FAIL timeout after %0d ui cycles", ui_cycles); $finish; end
  endtask

  // ---- AXI4 write: mode 0 = all 64 strobes (size 6), 1 = the lane window, 2 = the lane window without its lowest byte (a partial write)
  task automatic axi_wr(input longint addr, input int ln, input int sz_log, input int bt, input int mode, input int seed);
    longint ad;
    int lo, st, hi, sz = 1 << sz_log;
    logic [63:0] s;
    logic [511:0] d;
    bit aw_done = 0;
    awvalid <= 1; awid <= 1; awaddr <= addr[31:0]; awlen <= ln[7:0]; awsize <= sz_log[2:0]; awburst <= bt[1:0];
    do begin tick(); if (awvalid && awready) aw_done = 1; end while (!aw_done);
    awvalid <= 0;
    for (int k = 0; k <= ln; k++) begin
      ad = beat_addr(addr, ln, sz_log, bt, k);
      lo = (ad % 64) / sz * sz;
      st = ((ad % 64) > lo) ? int'(ad % 64) : lo;
      hi = lo + sz;
      d = 0; s = 0;
      for (int i = 0; i < 64; i++) begin
        d[8*i +: 8] = pat(seed, k, i);
        // strobes only on valid byte lanes (AXI4: the lanes below the start address of an unaligned first beat are not valid); mode 0 = every valid lane
        if (i >= st && i < hi && (mode <= 1 || i != st)) s[i] = 1;
      end
      wvalid <= 1; wdata <= d; wstrb <= s; wlast <= (k == ln);
      do tick(); while (!(wvalid && wready));
      for (int i = 0; i < 64; i++) if (s[i]) bm[(ad / 64) * 64 + i] = d[8*i +: 8];
    end
    wvalid <= 0; wlast <= 0;
    bready <= 1;
    do tick(); while (!(bvalid && bready));
    bready <= 0;
    if (bresp !== 2'b00) fail("bresp not OKAY");
    checks++;
    tick();
  endtask

  // ---- AXI4 read: every beat's lane window against the byte model; `xr` = bits flipped in the first 8 bytes of every word read (what an uncorrected
  // word returns), `want` = the response of every beat (0 OKAY, 2 SLVERR)
  task automatic axi_rd(input longint addr, input int ln, input int sz_log, input int bt, input int want, input logic [63:0] xr);
    longint ad;
    int lo, st, hi, sz = 1 << sz_log;
    logic [7:0] e;
    bit ar_done = 0;
    arvalid <= 1; arid <= 2; araddr <= addr[31:0]; arlen <= ln[7:0]; arsize <= sz_log[2:0]; arburst <= bt[1:0];
    do begin tick(); if (arvalid && arready) ar_done = 1; end while (!ar_done);
    arvalid <= 0;
    for (int k = 0; k <= ln; k++) begin
      do begin rready <= ((rnd() % 4) != 0); tick(); end while (!(rvalid && rready));
      ad = beat_addr(addr, ln, sz_log, bt, k);
      lo = (ad % 64) / sz * sz;
      st = ((ad % 64) > lo) ? int'(ad % 64) : lo;
      hi = lo + sz;
      for (int i = st; i < hi; i++) begin
        e = bmget((ad / 64) * 64 + i);
        if (i < 8) e = e ^ xr[8*i +: 8];
        if (rdata[8*i +: 8] !== e) fail($sformatf("read %h byte %0d: got %h want %h", addr, i, rdata[8*i +: 8], e));
      end
      if (rresp !== want[1:0]) fail($sformatf("rresp %0d want %0d at %h", rresp, want, ad));
      if (rid !== 4'd2 || rlast !== (k == ln)) fail("rid / rlast");
      checks++;
    end
    rready <= 0;
    tick();
  endtask

  // ---- AXI4-Lite
  task automatic lite_wr(input logic [31:0] off, input logic [31:0] v, input int skew);
    int t = 0, aw_at = (skew >= 0) ? 0 : -skew, w_at = (skew >= 0) ? skew : 0, wait_b;
    bit aw_done = 0, w_done = 0, got = 0;
    while (!(aw_done && w_done)) begin
      lawvalid <= !aw_done && t >= aw_at; lawaddr <= off;
      lwvalid <= !w_done && t >= w_at; lwdata <= v;
      tick();
      if (lawvalid && lawready) aw_done = 1;
      if (lwvalid && lwready) w_done = 1;
      t++;
    end
    lawvalid <= 0; lwvalid <= 0;
    wait_b = rnd() % 4;
    for (int i = 0; i < wait_b; i++) tick();
    lbready <= 1;
    for (int i = 0; i < 60 && !got; i++) begin tick(); if (lbvalid && lbready) got = 1; end
    lbready <= 0;
    if (!got) fail($sformatf("no write response for %h", off));
    else if (lbresp !== 2'b00) fail("control bresp not OKAY");
    checks++;
    tick();
  endtask

  // `exp` is the value the guide's tables give at this point of the scenario; `irq_want` (-1 = not checked) is the interrupt output while reading it
  task automatic lite_rd(input logic [31:0] off, input logic [31:0] exp, input int irq_want);
    int wait_r;
    bit got = 0;
    larvalid <= 1; laraddr <= off;
    do tick(); while (!(larvalid && larready));
    larvalid <= 0;
    wait_r = rnd() % 4;
    for (int i = 0; i < wait_r; i++) tick();
    lrready <= 1;
    for (int i = 0; i < 60 && !got; i++) begin tick(); if (lrvalid && lrready) got = 1; end
    lrready <= 0;
    if (!got) fail($sformatf("no read response for %h", off));
    else begin
      if (lrdata !== exp) fail($sformatf("control read %h: got %h want %h", off, lrdata, exp));
      if (lrresp !== 2'b00) fail("control rresp not OKAY");
      if (irq_want >= 0 && irq !== irq_want[0]) fail($sformatf("interrupt %b want %0d at read of %h", irq, irq_want, off));
    end
    checks++;
    tick();
  endtask

  task automatic settle(); repeat (400) tick(); endtask
  task automatic fi(input logic [31:0] d, input logic [31:0] e);
    lite_wr(32'h300, d, 0); lite_wr(32'h304, 0, 0); lite_wr(32'h380, e, 0);
  endtask
  function automatic logic [63:0] w64(input int seed, input int beat);
    logic [63:0] x;
    for (int i = 0; i < 8; i++) x[8*i +: 8] = pat(seed, beat, i);
    return x;
  endfunction
  localparam logic [31:0] DEAD = 32'hdeaddead;

  int nops = 300, ncnt = 300, nodirected = 0, seedv = 0;
  initial begin
    int v;
    if ($value$plusargs("NOPS=%d", v)) nops = v;
    if ($value$plusargs("CNT=%d", v)) ncnt = v;
    if ($value$plusargs("NODIRECTED=%d", v)) nodirected = v;
    if ($value$plusargs("SEED=%d", v)) begin seedv = v; xs = 32'h2545f491 ^ v; end
  end

  initial begin
    logic [63:0] o2000, o2080, o3000, o3040;
    wait (calib === 1'b1);
    repeat (20) tick();
    if (!nodirected) begin
      // reset values, reserved and write-only registers (Table 35), control port handshakes with AW first, W first and together
      lite_rd(32'h00, 0, 0); lite_rd(32'h04, 0, -1); lite_rd(32'h08, 1, -1); lite_rd(32'h0c, 0, -1);
      lite_rd(32'h10, DEAD, -1); lite_rd(32'h300, DEAD, -1); lite_rd(32'h380, DEAD, -1); lite_rd(32'h1ff, DEAD, -1);
      lite_wr(32'h04, 3, 4); lite_rd(32'h04, 3, -1); lite_wr(32'h04, 2, -4); lite_rd(32'h04, 2, -1); lite_wr(32'h04, 0, 0); lite_rd(32'h04, 0, -1);
      // data: FIXED and the reserved burst type walk up the addresses (Table 32), WRAP, narrow beats, partial strobes
      axi_wr(64'h0, 3, 6, 0, 0, 11); axi_wr(64'h400, 1, 6, 3, 0, 12); axi_wr(64'h805, 3, 3, 1, 1, 13); axi_wr(64'h1040, 3, 6, 2, 0, 14); axi_wr(64'h1800, 1, 6, 1, 2, 15);
      axi_rd(64'h0, 3, 6, 1, 0, 0); axi_rd(64'h0, 3, 6, 0, 0, 0); axi_rd(64'h400, 1, 6, 3, 0, 0); axi_rd(64'h805, 3, 3, 1, 0, 0);
      axi_rd(64'h1040, 3, 6, 2, 0, 0); axi_rd(64'h1800, 1, 6, 1, 0, 0);
      // a correctable error: one flipped data bit after the encoding; read corrected and OKAY, the registers log it (first beat: ecc_single bit 0)
      fi(32'h100, 0); axi_wr(64'h2000, 0, 6, 1, 0, 21); axi_rd(64'h2000, 0, 6, 1, 0, 0); axi_rd(64'h2000, 0, 6, 1, 0, 0); settle();
      o2000 = w64(21, 0);
      lite_rd(32'h00, 2, -1); lite_rd(32'h0c, 2, -1); lite_rd(32'h1c0, 32'h2000, -1); lite_rd(32'h1c4, 32'h01000000, -1);
      lite_rd(32'h100, o2000[31:0], -1); lite_rd(32'h104, o2000[63:32], -1); lite_rd(32'h180, 32'(secded(o2000)), -1);
      // a second one (a check bit): the first stays captured, the counter counts, a write of 0 to the status clears nothing
      fi(0, 8); axi_wr(64'h2040, 0, 6, 1, 0, 22); axi_rd(64'h2040, 0, 6, 1, 0, 0); settle(); lite_wr(32'h00, 0, 0);
      lite_rd(32'h00, 2, -1); lite_rd(32'h0c, 3, -1); lite_rd(32'h1c0, 32'h2000, -1); lite_rd(32'h1c4, 32'h01000000, -1); lite_rd(32'h180, 32'(secded(o2000)), -1);
      lite_wr(32'h04, 2, 0); lite_rd(32'h00, 2, 1);
      // the interrupt follows status and enable; clearing the status re-arms the capture
      lite_wr(32'h04, 0, 0); lite_rd(32'h00, 2, 0);
      lite_wr(32'h00, 2, 0); lite_rd(32'h00, 0, 0);
      fi(32'h2, 0); axi_wr(64'h2080, 0, 6, 1, 0, 23); axi_rd(64'h2080, 0, 6, 1, 0, 0); settle(); o2080 = w64(23, 0);
      lite_rd(32'h00, 2, -1); lite_rd(32'h1c0, 32'h2080, -1); lite_rd(32'h1c4, 32'h01000000, -1); lite_rd(32'h100, o2080[31:0], -1); lite_rd(32'h0c, 4, -1);
      // an uncorrectable error: two flipped bits; SLVERR, the data as read (not modified), status, capture of the first only
      fi(32'h6, 0); axi_wr(64'h3000, 0, 6, 1, 0, 31); axi_rd(64'h3000, 0, 6, 1, 2, 64'h6); settle(); o3000 = w64(31, 0);
      lite_rd(32'h00, 3, -1); lite_rd(32'h2c0, 32'h3000, -1); lite_rd(32'h2c4, 32'h01000000, -1);
      lite_rd(32'h200, o3000[31:0] ^ 32'h6, -1); lite_rd(32'h204, o3000[63:32], -1); lite_rd(32'h280, 32'(secded(o3000)), -1);
      fi(1, 1); axi_wr(64'h3040, 0, 6, 1, 0, 32); axi_rd(64'h3040, 0, 6, 1, 2, 64'h1); settle();
      lite_rd(32'h2c0, 32'h3000, -1); lite_rd(32'h2c4, 32'h01000000, -1); lite_rd(32'h00, 3, -1);
      lite_wr(32'h00, 1, 0); lite_rd(32'h00, 2, -1);
      // a write after the injection is clean
      axi_wr(64'h3080, 0, 6, 1, 0, 33); axi_rd(64'h3080, 0, 6, 1, 0, 0); settle(); lite_rd(32'h00, 2, -1); lite_rd(32'h0c, 4, -1);
      // the read phase of a read-modify-write reports the error of the old word (no data returned), then the word is clean
      lite_wr(32'h00, 3, 0); lite_wr(32'h0c, 0, 0); lite_rd(32'h00, 0, -1);
      fi(32'h10, 0); axi_wr(64'h4000, 0, 6, 1, 0, 41); axi_wr(64'h4000, 0, 6, 1, 2, 42); settle(); lite_rd(32'h00, 2, -1); lite_rd(32'h0c, 1, -1);
      axi_rd(64'h4000, 0, 6, 1, 0, 0); settle(); lite_rd(32'h0c, 1, -1);
      // ECC off: data as read from the DRAM, nothing recorded, FI_D not writable
      lite_wr(32'h00, 3, 0); lite_wr(32'h0c, 0, 0);
      fi(32'h20, 0); axi_wr(64'h5000, 0, 6, 1, 0, 51); fi(32'h30, 0); axi_wr(64'h5040, 0, 6, 1, 0, 52);
      settle(); lite_wr(32'h08, 0, 0); lite_rd(32'h08, 0, -1);
      axi_rd(64'h5000, 0, 6, 1, 0, 64'h20); axi_rd(64'h5040, 0, 6, 1, 0, 64'h30);
      fi(32'h40, 0); axi_wr(64'h5080, 0, 6, 1, 0, 53); axi_rd(64'h5080, 0, 6, 1, 0, 0); settle();
      lite_wr(32'h08, 1, 0); lite_rd(32'h08, 1, -1); lite_rd(32'h00, 0, -1); lite_rd(32'h0c, 0, -1);
      // many correctable reads of one word: CE_CNT saturates at 255 and does not wrap
      lite_wr(32'h00, 3, 0); lite_wr(32'h0c, 0, 0); fi(1, 0); axi_wr(64'h6000, 0, 6, 1, 0, 61);
      for (int i = 0; i < ncnt; i++) axi_rd(64'h6000, 0, 6, 1, 0, 0);
      settle(); lite_rd(32'h0c, (ncnt > 255) ? 255 : ncnt, -1);
      lite_wr(32'h0c, 32'h7f, 0); axi_rd(64'h6000, 0, 6, 1, 0, 0); settle(); lite_rd(32'h0c, 32'h80, -1);
    end
    // random traffic
    for (int k = 0; k < nops; k++) begin
      int bt, sz, ln, ex;
      longint base;
      bt = rnd() % 5; bt = (bt == 0) ? 0 : (bt == 1 || bt == 2) ? 1 : (bt == 3) ? 2 : 3;
      sz = 3 + rnd() % 4;
      ln = (bt == 2) ? ((rnd() % 3 == 0) ? 1 : (rnd() % 2) ? 3 : 7) : rnd() % 6;
      base = 64'h100000 + (rnd() % 200) * 64 + ((bt == 1) ? rnd() % 64 : ((rnd() % (64 >> sz)) << sz));
      if (bt != 1) base = (base >> sz) << sz;
      if (rnd() % 2) axi_wr(base, ln, sz, bt, (sz == 6) ? rnd() % 3 : 1 + rnd() % 2, k + 1);
      else axi_rd(base, ln, sz, bt, 0, 0);
    end
    if (errs == 0 && checks > 0) $display("V4REF: PASS (%0d checks, %0d ui cycles)", checks, ui_cycles);
    else $display("V4REF: FAIL (%0d errors in %0d checks)", errs, checks);
    $finish;
  end
endmodule
