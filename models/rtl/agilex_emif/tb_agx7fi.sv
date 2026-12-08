// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the Agilex 7 F-Series / I-Series EMIF shell (tools/agilexemif/gen_shell.py agx7fi_ddr4) and its independent SV reference: a 256-bit Avalon-MM master with
// its own byte model and expectations derived by hand from the guide (UG-683216 Tables 21, 28, 29) and the Avalon specification, checking per clock: no amm_ready before
// local_cal_success, local_cal_fail low, amm_early_ready(t) == amm_ready(t+1), per read beat: a readdatavalid only with a read pending, data against the byte model as it was when
// the read was accepted (so command order), at the end every read answered.
// Plusargs: +SEED +NOPS (random ops) +NODM=1 (data masking disabled: even addresses, full byteenables; the core runs +AGX_DM=0) +MFAULT=<n> (a master fault, agilex_emif::avl_rules::
// AvlMFault::ALL order: 1 command withdrawn while not ready, 2 burstcount 0, 3 read and write together, 4 read inside a write burst, 5 odd address (NODM), 6 partial byteenable
// (NODM), 7 byteenable with a gap, 8 beginbursttransfer held two clocks).
// Prints AGXREF: PASS (...) or AGXREF: FAIL (n errors). Run with +DDR4_PATH=fast +DDR4_UNINIT=zero.
`timescale 1ps/1ps
module tb;
`include "tb_wires.svh"
  wire uclk = emif_usr_clk;
  wire calw = local_cal_success;
  initial begin local_reset_req = 1; #200000 local_reset_req = 0; end
  always #5000 pll_ref_clk = ~pll_ref_clk;
`include "tb_inst.svh"

  localparam int LANES = 8;
  wire alert_bus;
  genvar c;
  generate
    for (c = 0; c < LANES; c++) begin : g_dev
      wire tdqs_c_nc;
      ddr4_comp #(.GRADE("DDR4-2666U"), .TCK_PS(750), .FAST_RESET_PS(2000000), .FAST_CKE_PS(2000000)) dev (
        .CK_t(mem_ck), .CK_c(mem_ck_n), .CKE(mem_cke), .CS_n(mem_cs_n), .ODT(mem_odt), .ACT_n(mem_act_n),
        .RAS_n_A16(mem_a[16]), .CAS_n_A15(mem_a[15]), .WE_n_A14(mem_a[14]), .BG(mem_bg), .BA(mem_ba),
        .A({mem_a[13], mem_a[11], mem_a[9:0]}), .A10_AP(mem_a[10]), .A12_BC_n(mem_a[12]), .RESET_n(mem_reset_n),
        .DQ(mem_dq[8*c+7:8*c]), .DQS_t(mem_dqs[c]), .DQS_c(mem_dqs_n[c]), .DM_n_DBI_n_TDQS_t(mem_dbi_n[c]), .TDQS_c(tdqs_c_nc),
        .PAR(1'b0), .ALERT_n(alert_bus), .TEN(1'b0), .TEMP_C(8'd255), .ODT_STATE());
    end
  endgenerate

  // ---------------------------------------------------------------- the reference
  int errs = 0, checks = 0, cyc = 0;
  int seed = 1, nops = 120, mfault = 0, nodm = 0;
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
    if (cyc > 6000000) begin $display("AGXREF: FAIL timeout after %0d cycles", cyc); $finish; end
  endtask
  function automatic logic [7:0] pat(input int sd, input int beat, input int i);
    logic [63:0] x;
    x = 64'(sd) * 64'h9e3779b97f4a7c15 ^ (64'(beat) << 20) ^ (64'(i) * 64'h2545f4914f6cdd1d);
    x ^= x >> 29;
    x *= 64'hbf58476d1ce4e5b9;
    return x[39:32];
  endfunction

  logic [7:0] bm [longint];
  // expectation ring: one entry per read beat accepted, snapshotted at the acceptance
  localparam int RQ = 16384;
  logic [255:0] eq_d [RQ];
  logic [31:0] eq_m [RQ];
  int eq_h = 0, eq_t = 0;
  logic p_early = 0;
  bit p_have = 0;
  int wleft = 0;
  longint waddr = 0;
  always @(posedge uclk) begin
    int n;
    logic [255:0] dd;
    logic [31:0] mm;
    if ($isunknown(amm_ready) || $isunknown(amm_early_ready)) p_have <= 0;
    else begin
      if (!calw && amm_ready) fail("amm_ready asserted while local_cal_success is low");
      if (p_have && p_early !== amm_ready) fail("amm_early_ready is not the amm_ready of the next clock");
      p_early <= amm_early_ready; p_have <= 1;
    end
    if (local_cal_fail === 1'b1) fail("local_cal_fail asserted");
    if (amm_readdatavalid === 1'b1) begin
      if (eq_h == eq_t) fail("readdatavalid with no read pending");
      else begin
        for (int i = 0; i < 32; i++)
          if (eq_m[eq_h % RQ][i] && amm_readdata[8*i +: 8] !== eq_d[eq_h % RQ][8*i +: 8])
            fail($sformatf("read beat lane %0d: got %h want %h", i, amm_readdata[8*i +: 8], eq_d[eq_h % RQ][8*i +: 8]));
        eq_h++; checks++;
      end
    end
    if (calw && (amm_read || amm_write) && amm_ready) begin
      if (amm_write) begin
        if (wleft == 0) begin waddr = amm_address; wleft = (amm_burstcount == 0) ? 1 : int'(amm_burstcount); end
        for (int i = 0; i < 32; i++) if (amm_byteenable[i]) bm[waddr * 32 + i] = amm_writedata[8*i +: 8];
        waddr++; wleft--;
      end else begin
        n = (amm_burstcount == 0) ? 1 : int'(amm_burstcount);
        for (int k = 0; k < n; k++) begin
          dd = 0; mm = 0;
          for (int i = 0; i < 32; i++) if (bm.exists((64'(amm_address) + k) * 32 + i)) begin dd[8*i +: 8] = bm[(64'(amm_address) + k) * 32 + i]; mm[i] = 1; end
          eq_d[eq_t % RQ] = dd; eq_m[eq_t % RQ] = mm; eq_t++;
        end
      end
    end
  end

  // ---------------------------------------------------------------- the master
  bit fresh = 1, last_acc = 1;
  function automatic logic [31:0] bemask(input int mode);
    case (mode)
      1: return 32'hfffffffe;
      2: return 32'h0000ffff;
      3: return 32'h00000ff0;
      4: return 32'h0;
      5: return 32'h0f0f0f0f;
      default: return 32'hffffffff;
    endcase
  endfunction
  // a write burst of bc words: the first beat carries address and burstcount, the later beats junk (ignored by the agent, AVL 3.5.5)
  task automatic wr(input longint addr, input int bc, input int bemode, input int sd, input bit both, input bit bbtlong, input bit midread, input bit gaps);
    int k = 0;
    bit midd = 0;
    logic [255:0] d;
    while (k < bc) begin
      if (midread && k == 1 && !midd) begin
        amm_write <= 0; amm_read <= 1; amm_address <= 27'(addr + 40); amm_burstcount <= 1; amm_beginbursttransfer <= 0;
        tick();
        if (amm_read && amm_ready) midd = 1;
        continue;
      end
      if (gaps && k > 0 && last_acc && (rnd() % 3) == 0) begin
        amm_write <= 0; amm_read <= 0; amm_beginbursttransfer <= 0;
        tick(); last_acc = 1; continue;
      end
      for (int i = 0; i < 32; i++) d[8*i +: 8] = pat(sd, k, i);
      amm_write <= 1; amm_read <= both && k == 0; amm_writedata <= d; amm_byteenable <= bemask(bemode);
      if (k == 0) begin amm_address <= 27'(addr); amm_burstcount <= 7'(bc); amm_beginbursttransfer <= fresh; end
      else begin amm_address <= 27'(addr ^ 64'h2aa5 ^ (k * 7)); amm_burstcount <= 7'(1 + (sd + 13 * k) % 127); amm_beginbursttransfer <= bbtlong && k == 1; end
      tick();
      last_acc = (amm_write && amm_ready);
      if (last_acc) begin k++; fresh = 1; end else fresh = 0;
    end
    amm_write <= 0; amm_read <= 0; amm_beginbursttransfer <= 0;
    tick(); fresh = 1; last_acc = 1;
  endtask
  // one read command; returns when it is accepted
  task automatic rd(input longint addr, input int bc);
    bit acc = 0;
    while (!acc) begin
      amm_read <= 1; amm_write <= 0; amm_address <= 27'(addr); amm_burstcount <= 7'(bc); amm_beginbursttransfer <= fresh;
      tick();
      acc = (amm_read && amm_ready);
      fresh = acc;
    end
    amm_read <= 0; amm_beginbursttransfer <= 0;
    tick(); fresh = 1; last_acc = 1;
  endtask
  task automatic drain();
    int t = 0;
    while (eq_h != eq_t && t < 200000) begin tick(); t++; end
    if (eq_h != eq_t) fail($sformatf("%0d read beat(s) never returned", eq_t - eq_h));
  endtask

  localparam longint BASE = 64'h400;
  localparam int NB = 256;
  initial begin
    int v, id, ln, bt, st, kind, nq, bm_, nr;
    longint a;
    longint ad [4];
    int lens [4];
    amm_burstcount = 1; amm_byteenable = 32'hffffffff;
    if ($value$plusargs("SEED=%d", v)) seed = v;
    if ($value$plusargs("NOPS=%d", v)) nops = v;
    if ($value$plusargs("MFAULT=%d", v)) mfault = v;
    if ($test$plusargs("NODM=1")) nodm = 1;
    xs = 32'h2545f491 ^ (32'(seed) * 32'h9e3779b1);
    if (xs == 0) xs = 1;
    // master fault 1: a read presented for one clock while amm_ready is low (before calibration), then withdrawn
    if (mfault == 1) begin
      repeat (200) tick();
      amm_read <= 1; amm_address <= 27'(BASE); amm_burstcount <= 1;
      tick(); amm_read <= 0;
    end
    while (!calw) tick();
    repeat (4) tick();
    // fill the region
    for (int i = 0; i < NB; i += 16) wr(BASE + i, 16, 0, seed * 1000 + i, 0, 0, 0, 0);
    for (int op = 0; op < nops; op++) begin
      kind = int'(rnd() % 12);
      if (op == 2 && mfault >= 2) begin
        case (mfault)
          2: begin rd(BASE, 0); drain(); end
          3: wr(BASE + 8, 4, 0, 91, 1, 0, 0, 0);
          4: begin wr(BASE + 8, 4, 0, 92, 0, 0, 1, 0); drain(); end
          5: wr(BASE + 9, 4, 0, 93, 0, 0, 0, 0);
          6: wr(BASE + 8, 4, 2, 94, 0, 0, 0, 0);
          7: wr(BASE + 8, 4, 5, 95, 0, 0, 0, 0);
          8: wr(BASE + 8, 4, 0, 96, 0, 1, 0, 0);
          default: ;
        endcase
      end else if (kind <= 4) begin
        ln = 1 + int'(rnd() % 16);
        a = BASE + (rnd() % (NB - ln));
        if (nodm != 0) a = a & ~64'd1;
        bm_ = (nodm != 0) ? 0 : int'(rnd() % 5);
        wr(a, ln, bm_, seed * 1000 + op + 100, 0, 0, 0, int'(rnd() % 2));
      end else if (kind <= 9) begin
        nq = 1 + int'(rnd() % 3);
        for (int j = 0; j < nq; j++) begin
          ln = ((rnd() % 10) == 0) ? 127 : (((rnd() % 10) == 0) ? 64 : 1 + int'(rnd() % 16));
          a = BASE + (rnd() % (NB - ln));
          if (nodm != 0) a = a & ~64'd1;
          rd(a, ln);
        end
        drain();
      end else repeat (int'(rnd() % 6)) tick();
    end
    // three bursts of equal length back to back (the order of the data), then the whole region
    for (int k = 0; k < 3; k++) begin
      rd(BASE + 64 * k, 4); rd(BASE + 32 + 64 * k, 4); rd(BASE + 16 + 64 * k, 4);
      drain();
    end
    for (int i = 0; i < NB; i += 16) begin rd(BASE + i, 16); drain(); end
    repeat (40) tick();
    drain();
    if (errs == 0) $display("AGXREF: PASS (%0d checks, seed %0d, %0d ops)", checks, seed, nops);
    else $display("AGXREF: FAIL (%0d errors, %0d checks)", errs, checks);
    $finish;
  end
endmodule
