// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the Agilex 5 / Agilex 7 M-Series EMIF shells (tools/agilexemif/gen_shell.py) and its independent SV reference: a 256-bit AXI4 master with its own
// byte model and expectations derived by hand from the guides (UG-817467 / UG-772538), checking per beat: data (known bytes, lane windows), responses, IDs, rlast,
// per-ID order, no ready before calibration, no response before the burst's last W beat, valid / payload held until ready.
// Build defines: AGX5 or AGX7M, DDR4 or DDR5. Plusargs: +SEED +NOPS (random ops) +MFAULT=<n> (a master fault, agilex_emif::MFault::ALL order: 1 unaligned, 2 narrow read,
// 3 reserved burst, 4 wlast early, 5 4 KB crossing, 6 WRAP of 3 beats, 7 transfer size too big, 8 qos 4, 9 awuser bit 2, 10 awvalid withdrawn before calibration),
// +RESV=1 (directed reserved-burst traffic, the core runs with +AGX_ALLOW=BTYPE-1), +NONARROW=1 (Agilex 5: no narrow reads; the core runs +AGX_NARROW=0).
// Prints AGXREF: PASS (...) or AGXREF: FAIL (n errors). Run with +DDR4_UNINIT=zero (DDR4).
`timescale 1ps/1ps
`ifdef AGX5
 `define M(n) mem_0_``n
 `define DMN mem_0_dm_dbi_n
`else
 `define M(n) mem_``n
 `define DMN mem_dbi_n
`endif
module tb;
`include "tb_wires.svh"
`ifdef AGX5
  localparam int FAM = 5;
  wire uclk = s0_axi4_clock_out;
  wire calw = s0_axi4_reset_n;
`else
  localparam int FAM = 7;
  wire uclk = usr_clk;
  wire calw = usr_rst_n;
`endif
`ifdef AGX7M
  // Table 31 lists s0_axi4_aruser as inout (a guide erratum, the shell follows the table): the master drives it through a net
  logic [13:0] aruser_drv = 0;
  assign s0_axi4_aruser = aruser_drv;
  `define ARUSER aruser_drv
`else
  `define ARUSER s0_axi4_aruser
`endif
  initial begin core_init_n = 0; #200000 core_init_n = 1; end
  always #5000 ref_clk = ~ref_clk;
`include "tb_inst.svh"

`ifdef DDR4
  localparam int LANES = 8;
  wire alert_bus;
  genvar c;
  generate
    for (c = 0; c < LANES; c++) begin : g_dev
      wire tdqs_c_nc;
      ddr4_comp #(.GRADE("DDR4-2666U"), .TCK_PS(750), .FAST_RESET_PS(2000000), .FAST_CKE_PS(2000000)) dev (
        .CK_t(`M(ck_t)), .CK_c(`M(ck_c)), .CKE(`M(cke)), .CS_n(`M(cs_n)), .ODT(`M(odt)), .ACT_n(`M(act_n)),
        .RAS_n_A16(`M(a)[16]), .CAS_n_A15(`M(a)[15]), .WE_n_A14(`M(a)[14]), .BG(`M(bg)), .BA(`M(ba)),
        .A({`M(a)[13], `M(a)[11], `M(a)[9:0]}), .A10_AP(`M(a)[10]), .A12_BC_n(`M(a)[12]), .RESET_n(`M(reset_n)),
        .DQ(`M(dq)[8*c+7:8*c]), .DQS_t(`M(dqs_t)[c]), .DQS_c(`M(dqs_c)[c]), .DM_n_DBI_n_TDQS_t(`DMN[c]), .TDQS_c(tdqs_c_nc),
        .PAR(1'b0), .ALERT_n(alert_bus), .TEN(1'b0), .TEMP_C(8'd255), .ODT_STATE());
    end
  endgenerate
`endif

  // ---------------------------------------------------------------- the reference
  int errs = 0, checks = 0, cyc = 0;
  int seed = 1, nops = 120, mfault = 0, resv = 0;
  logic [31:0] xs = 32'h2545f491;
  function automatic logic [31:0] rnd();
    xs ^= xs << 13; xs ^= xs >> 17; xs ^= xs << 5;
    return xs;
  endfunction
  task automatic fail(input string what);
    errs++;
    if (errs <= 12) $display("AGXREF: FAIL %s (cycle %0d)", what, cyc);
  endtask
  task automatic tick();
    @(posedge uclk);
    cyc++;
    if (cyc > 4000000) begin $display("AGXREF: FAIL timeout after %0d cycles", cyc); $finish; end
  endtask

  function automatic logic [7:0] pat(input int sd, input int beat, input int i);
    logic [63:0] x;
    x = 64'(sd) * 64'h9e3779b97f4a7c15 ^ (64'(beat) << 20) ^ (64'(i) * 64'h2545f4914f6cdd1d);
    x ^= x >> 29;
    x *= 64'hbf58476d1ce4e5b9;
    return x[39:32];
  endfunction

  logic [7:0] bm [longint];
  function automatic bit reserved(input int bt);
    return (FAM == 5) ? (bt == 3) : (bt == 0 || bt == 3);
  endfunction
  function automatic longint beat_addr(input longint a0, input int ln, input int sz_log, input int bt, input int k);
    longint sz, total, lo, a;
    sz = 64'd1 << ((sz_log > 6) ? 6 : sz_log);
    total = sz * (ln + 1);
    if (bt == 2) begin
      lo = (a0 / total) * total;
      a = a0 + k * sz;
      if (a >= lo + total) a = a - total;
      return a;
    end
    if (bt == 0) return a0;
    return (k == 0) ? a0 : ((a0 / sz) * sz + k * sz);
  endfunction
  // the byte lanes (lo, hi exclusive) of a transfer of 2**sz_log at beat k (address ad = the beat's own address)
  function automatic void lanes(input longint ad, input int sz_log, input int k, output int lo, output int hi);
    int sz = 1 << ((sz_log > 5) ? 5 : sz_log);
    int off = int'(ad % 32);
    lo = (k == 0) ? off : (off / sz) * sz;
    hi = (off / sz + 1) * sz;
  endfunction

  // ---- exclusive monitors (Agilex 7 M-Series)
  bit ex_v [4];
  longint ex_lo [4], ex_hi [4];
  function automatic void ex_clear(input longint lo, input longint hi);
    for (int i = 0; i < 4; i++) if (ex_v[i] && !(ex_hi[i] <= lo || ex_lo[i] >= hi)) ex_v[i] = 0;
  endfunction
  function automatic void range(input longint a0, input int ln, input int sz_log, input int bt, output longint lo, output longint hi);
    longint sz = 64'd1 << ((sz_log > 6) ? 6 : sz_log), a, mn = 64'hffffffffffff, mx = 0;
    for (int k = 0; k <= ln; k++) begin a = beat_addr(a0, ln, sz_log, bt, k); if (a < mn) mn = a; if (a > mx) mx = a; end
    lo = (mn / sz) * sz; hi = (mx / sz) * sz + sz;
  endfunction

  // ---- concurrent protocol checks on the pins
  logic p_rvalid = 0, p_rready = 0, p_bvalid = 0, p_bready = 0;
  logic [255:0] p_rdata; logic [7:0] p_rid, p_bid; logic [1:0] p_rresp, p_bresp; logic p_rlast;
  int w_sent = 0, b_hs = 0;
  always @(posedge uclk) begin
    if (!calw && (s0_axi4_awready || s0_axi4_wready || s0_axi4_arready)) fail("ready asserted while calibration is incomplete");
    if (p_rvalid && !p_rready && !(s0_axi4_rvalid && s0_axi4_rdata == p_rdata && s0_axi4_rid == p_rid && s0_axi4_rresp == p_rresp && s0_axi4_rlast == p_rlast)) fail("rvalid / R payload not held");
    if (p_bvalid && !p_bready && !(s0_axi4_bvalid && s0_axi4_bid == p_bid && s0_axi4_bresp == p_bresp)) fail("bvalid / B payload not held");
    if (s0_axi4_bvalid && b_hs >= w_sent) fail("bvalid before the burst's last W beat was accepted");
    p_rvalid <= s0_axi4_rvalid; p_rready <= s0_axi4_rready; p_rdata <= s0_axi4_rdata; p_rid <= s0_axi4_rid; p_rresp <= s0_axi4_rresp; p_rlast <= s0_axi4_rlast;
    p_bvalid <= s0_axi4_bvalid; p_bready <= s0_axi4_bready; p_bid <= s0_axi4_bid; p_bresp <= s0_axi4_bresp;
    if (s0_axi4_bvalid && s0_axi4_bready) b_hs++;
  end

  // ---- a write burst: AW and the W beats overlap (skew -1 .. 2 clocks), then the B response
  task automatic wr(input int id, input longint addr, input int ln, input int sz_log, input int bt, input int lock, input int strb_mode, input int sd,
                    input int qos, input int user, input bit wlast_early);
    longint ad, rlo, rhi;
    int lo, hi, skew = int'(rnd() % 4) - 1, t = 0, wk = 0, bresp_want = 0;
    bit aw_done = 0, b_done = 0, skip = 0;
    logic [255:0] d; logic [31:0] s;
    // expectations
    if (reserved(bt)) begin skip = 1; bresp_want = 2; end
    else if (FAM == 7) begin
      range(addr, ln, sz_log, bt, rlo, rhi);
      if (lock == 1) begin
        if (ex_v[id] && ex_lo[id] == rlo && ex_hi[id] == rhi) begin bresp_want = 1; ex_clear(rlo, rhi); end
        else skip = 1;
      end else ex_clear(rlo, rhi);
    end
    while (!(aw_done && wk > ln && b_done)) begin
      awvalid_n(!aw_done && t >= ((skew < 0) ? -skew : 0), id, addr, ln, sz_log, bt, lock, qos, user);
      if (wk <= ln && t >= ((skew > 0) ? skew : 0)) begin
        ad = beat_addr(addr, ln, sz_log, bt, wk);
        lanes(ad, sz_log, wk, lo, hi);
        d = 0; s = 0;
        for (int i = 0; i < 32; i++) begin
          d[8*i +: 8] = pat(sd, wk, i);
          if (i >= lo && i < hi && (strb_mode == 0 || (strb_mode == 1 && i != lo) || (strb_mode == 2 && i < 16))) s[i] = 1;
        end
        s0_axi4_wvalid <= 1; s0_axi4_wdata <= d; s0_axi4_wstrb <= s; s0_axi4_wlast <= wlast_early ? (wk + 2 == ln + 1) : (wk == ln);
      end else begin s0_axi4_wvalid <= 0; s0_axi4_wlast <= 0; end
      s0_axi4_bready <= (wk > ln && aw_done) ? ((rnd() % 3) != 0) : 0;
      tick();
      t++;
      if (s0_axi4_awvalid && s0_axi4_awready) aw_done = 1;
      if (s0_axi4_wvalid && s0_axi4_wready) begin
        if (!skip) for (int i = 0; i < 32; i++) if (s0_axi4_wstrb[i]) bm[(beat_addr(addr, ln, sz_log, bt, wk) / 32) * 32 + i] = s0_axi4_wdata[8*i +: 8];
        wk++;
        if (wk > ln) w_sent++;
      end
      if (s0_axi4_bvalid && s0_axi4_bready && wk > ln) begin
        b_done = 1;
        if (int'(s0_axi4_bid) != id) fail($sformatf("bid %0d want %0d", s0_axi4_bid, id));
        if (s0_axi4_bresp !== bresp_want[1:0]) fail($sformatf("bresp %0d want %0d (burst type %0d lock %0d)", s0_axi4_bresp, bresp_want, bt, lock));
        checks++;
      end
    end
    s0_axi4_awvalid <= 0; s0_axi4_wvalid <= 0; s0_axi4_bready <= 0;
    tick();
  endtask
  task automatic awvalid_n(input bit v, input int id, input longint addr, input int ln, input int sz_log, input int bt, input int lock, input int qos, input int user);
    s0_axi4_awvalid <= v; s0_axi4_awid <= id; s0_axi4_awaddr <= addr[31:0]; s0_axi4_awlen <= ln; s0_axi4_awsize <= sz_log; s0_axi4_awburst <= bt;
    s0_axi4_awlock <= lock; s0_axi4_awqos <= qos; s0_axi4_awuser <= user;
  endtask

  // ---- read bursts: up to 4 bursts issued back to back; their beats are matched by RID to the oldest unfinished burst of that ID
  int q_n = 0;
  int q_id [4], q_len [4], q_sz [4], q_bt [4], q_lock [4];
  longint q_addr [4];
  logic [255:0] e_d [4][16];
  logic [31:0] e_m [4][16];
  int e_resp [4], e_cnt [4];
  task automatic rds();
    int ai = 0, done = 0, lo, hi, b, k;
    longint ad, rlo, rhi;
    // expectations from the byte model now (nothing is written while reads are outstanding)
    for (int j = 0; j < q_n; j++) begin
      e_cnt[j] = 0;
      e_resp[j] = reserved(q_bt[j]) ? 2 : ((FAM == 7 && q_lock[j] == 1) ? 1 : 0);
      for (k = 0; k <= q_len[j]; k++) begin
        ad = beat_addr(q_addr[j], q_len[j], q_sz[j], q_bt[j], k);
        lanes(ad, q_sz[j], k, lo, hi);
        e_d[j][k] = 0; e_m[j][k] = 0;
        for (int i = lo; i < hi; i++) if (!reserved(q_bt[j]) && bm.exists((ad / 32) * 32 + i)) begin e_d[j][k][8*i +: 8] = bm[(ad / 32) * 32 + i]; e_m[j][k][i] = 1; end
      end
      if (FAM == 7 && q_lock[j] == 1 && !reserved(q_bt[j])) begin range(q_addr[j], q_len[j], q_sz[j], q_bt[j], rlo, rhi); ex_v[q_id[j]] = 1; ex_lo[q_id[j]] = rlo; ex_hi[q_id[j]] = rhi; end
    end
    while (done < q_n) begin
      if (ai < q_n) begin
        s0_axi4_arvalid <= 1; s0_axi4_arid <= q_id[ai]; s0_axi4_araddr <= q_addr[ai][31:0]; s0_axi4_arlen <= q_len[ai]; s0_axi4_arsize <= q_sz[ai]; s0_axi4_arburst <= q_bt[ai];
        s0_axi4_arlock <= q_lock[ai]; s0_axi4_arqos <= 0; `ARUSER <= 0;
      end else s0_axi4_arvalid <= 0;
      s0_axi4_rready <= ((rnd() % 4) != 0);
      tick();
      if (s0_axi4_arvalid && s0_axi4_arready) ai++;
      if (s0_axi4_rvalid && s0_axi4_rready) begin
        b = -1;
        for (int j = 0; j < q_n; j++) if (b < 0 && q_id[j] == int'(s0_axi4_rid) && e_cnt[j] <= q_len[j]) b = j;
        if (b < 0) fail($sformatf("rid %0d has no outstanding burst", s0_axi4_rid));
        else begin
          k = e_cnt[b];
          for (int i = 0; i < 32; i++) if (e_m[b][k][i] && s0_axi4_rdata[8*i +: 8] !== e_d[b][k][8*i +: 8])
            fail($sformatf("read burst %0d id %0d beat %0d lane %0d: got %h want %h", b, q_id[b], k, i, s0_axi4_rdata[8*i +: 8], e_d[b][k][8*i +: 8]));
          if (s0_axi4_rresp !== e_resp[b][1:0]) fail($sformatf("rresp %0d want %0d (id %0d beat %0d)", s0_axi4_rresp, e_resp[b], q_id[b], k));
          if (s0_axi4_rlast !== (k == q_len[b])) fail($sformatf("rlast %0d at beat %0d of %0d", s0_axi4_rlast, k + 1, q_len[b] + 1));
          e_cnt[b]++;
          if (e_cnt[b] > q_len[b]) done++;
          checks++;
        end
      end
    end
    s0_axi4_arvalid <= 0; s0_axi4_rready <= 0;
    tick();
    q_n = 0;
  endtask
  task automatic addq(input int id, input longint addr, input int ln, input int sz, input int bt, input int lock);
    q_id[q_n] = id; q_addr[q_n] = addr; q_len[q_n] = ln; q_sz[q_n] = sz; q_bt[q_n] = bt; q_lock[q_n] = lock; q_n++;
  endtask

  // ---- the run
  localparam longint BASE = 64'h1000;
  localparam int NB = 64;
  initial begin
    int v, k, id, ln, bt, st, kind, nq;
    longint a;
    if ($value$plusargs("SEED=%d", v)) seed = v;
    if ($value$plusargs("NOPS=%d", v)) nops = v;
    if ($value$plusargs("MFAULT=%d", v)) mfault = v;
    if ($test$plusargs("RESV=1")) resv = 1;
    xs = 32'h2545f491 ^ (32'(seed) * 32'h9e3779b1);
    if (xs == 0) xs = 1;
    // a master fault 10: awvalid raised for one clock before calibration, then withdrawn
    if (mfault == 10) begin
      repeat (200) tick();
      s0_axi4_awvalid <= 1; s0_axi4_awaddr <= BASE; s0_axi4_awlen <= 0; s0_axi4_awsize <= 5; s0_axi4_awburst <= 1;
      tick(); s0_axi4_awvalid <= 0;
    end
    while (!calw) tick();
    repeat (4) tick();
    // fill the region
    for (int i = 0; i < NB; i += 16) wr((i / 16) % 4, BASE + 32 * i, 15, 5, 1, 0, 0, seed * 1000 + i, 0, 0, 0);
    for (int op = 0; op < nops; op++) begin
      kind = int'(rnd() % 12);
      id = int'(rnd() % 4);
      if (op == 2 && mfault != 0) begin
        case (mfault)
          1: begin addq(1, BASE + 4, 0, 5, 1, 0); rds(); end
          2: begin addq(1, BASE, 3, 3, 1, 0); rds(); end
          3: wr(1, BASE, 1, 5, (FAM == 5) ? 3 : 0, 0, 0, 3, 0, 0, 0);
          4: wr(1, BASE, 3, 5, 1, 0, 0, 4, 0, 0, 1);
          5: wr(1, 64'h1fe0, 3, 5, 1, 0, 0, 5, 0, 0, 0);
          6: wr(1, BASE, 2, 5, 2, 0, 0, 6, 0, 0, 0);
          7: wr(1, BASE, 0, (FAM == 5) ? 6 : 4, 1, 0, 0, 7, 0, 0, 0);
          8: wr(1, BASE, 0, 5, 1, 0, 0, 8, 4, 0, 0);
          9: wr(1, BASE, 0, 5, 1, 0, 0, 9, 0, 4, 0);
          default: ;
        endcase
      end else if (op == 4 && resv) begin
        bt = (FAM == 5) ? 3 : 0;
        wr(1, BASE + 32, 1, 5, bt, 0, 0, 77, 0, 0, 0);
        addq(2, BASE + 32, 1, 5, bt, 0); rds();
        addq(3, BASE, 3, 5, 1, 0); rds();
      end else if (kind <= 4) begin
        ln = int'(rnd() % 16); bt = 1;
        st = int'(rnd() % 6);
        if (st == 0 && FAM == 5) begin bt = 0; ln = int'(rnd() % 8); end
        else if (st <= 2) begin bt = 2; ln = (1 << (1 + int'(rnd() % 4))) - 1; end
        a = BASE + 32 * (rnd() % (NB - 16));
        if (bt == 2) a = BASE + (((a - BASE) / (32 * (ln + 1))) * 32 * (ln + 1)) + 32 * (rnd() % (ln + 1));
        wr(id, a, ln, 5, bt, 0, int'(rnd() % 3), seed * 1000 + op + 100, 0, 0, 0);
      end else if (kind <= 9) begin
        nq = 1 + int'(rnd() % 3);
        for (int j = 0; j < nq; j++) begin
          ln = int'(rnd() % 16); bt = 1; st = int'(rnd() % 6);
          if (st == 0 && FAM == 5) begin bt = 0; ln = int'(rnd() % 8); end
          else if (st <= 2) begin bt = 2; ln = (1 << (1 + int'(rnd() % 4))) - 1; end
          a = BASE + 32 * (rnd() % (NB - 16));
          if (bt == 2) a = BASE + (((a - BASE) / (32 * (ln + 1))) * 32 * (ln + 1)) + 32 * (rnd() % (ln + 1));
          if (FAM == 5 && bt == 1 && !$test$plusargs("NONARROW=1") && (rnd() % 4) == 0) begin addq((rnd() % 2) ? id : (id + j) % 4, a, (ln % 4) * 2 + 1, 3 + int'(rnd() % 2), 1, 0); end
          else addq((rnd() % 2) ? id : (id + j) % 4, a, ln, 5, bt, 0);
        end
        rds();
      end else if (kind == 10 && FAM == 7) begin
        a = BASE + 32 * (rnd() % (NB - 4));
        addq(id, a, 1, 5, 1, 1); rds();
        if ((rnd() % 2) == 0) wr((id + 1) % 4, a + 32, 0, 5, 1, 0, 0, seed * 1000 + op + 500, 0, 0, 0);
        wr(id, a, 1, 5, 1, 1, 0, seed * 1000 + op + 700, 0, 0, 0);
        addq(id, a, 1, 5, 1, 0); rds();
      end else repeat (int'(rnd() % 6)) tick();
    end
    // read the whole region back
    for (int i = 0; i < NB; i += 16) begin addq((i / 16) % 4, BASE + 32 * i, 15, 5, 1, 0); rds(); end
    repeat (40) tick();
    if (b_hs != w_sent) fail($sformatf("%0d B handshakes for %0d write bursts", b_hs, w_sent));
    if (errs == 0) $display("AGXREF: PASS (%0d checks, seed %0d, %0d ops)", checks, seed, nops);
    else $display("AGXREF: FAIL (%0d errors, %0d checks)", errs, checks);
    $finish;
  end
endmodule
