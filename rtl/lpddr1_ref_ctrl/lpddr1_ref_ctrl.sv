// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference LPDDR1 (mobile DDR) controller + test sequencer for the E2E-LPDDR1 gate (docs/design/lpddr1.md), written from JESD209B. One instance
// drives one component: power-up and initialization (section 3.1), mode register changes (burst length, type, CAS latency, drive strength, PASR,
// TCSR), random traffic (every start column, sequential and interleaved bursts, data masks, auto precharge, burst terminate, read-to-read
// truncation, two banks interleaved) with a scoreboard that checks every beat of every read (a cell never written or lost must read X), auto
// refresh at the tREFI cadence (x0.25 above 85 degC), precharge and active power-down, self refresh with PASR and TCSR, deep power-down with
// re-initialization, clock stop, the status register read. +NEG=<n> instead runs one deliberate violation of one rule after the initialization
// (tools/lpddr1/run_all.sh lists the rule the component must report for each).
//
// Timing: one "slot" is one CK rising edge. A command is set up right after a rising edge, launched on the following falling edge and sampled by
// the component at the next rising edge. `et` is the time of the rising edge that sampled the latest command; every limit is kept as a time in ps
// (`t_*`) and a command waits (go_t) for the first rising edge at or after its earliest time. Write DQS/DQ/DM and the read capture run in an
// engine process (one step per clock edge) so commands overlap with the data bursts: the write DQS rises nominally at the clock edge one cycle
// after the WRITE (tDQSS = tCK) and the data is centred on the strobe edges; read data is sampled a quarter period after the component's
// edge-aligned strobe.
`timescale 1ps/1ps
module lpddr1_ref_ctrl #(
  parameter int W = 32,             // DQ width
  parameter int L = 4,              // byte lanes (DQS, DM)
  parameter int NTXN = 300,
  parameter int SEED = 1,
  parameter int PD_EVERY = 41,      // power-down every n transactions (0 = never)
  parameter int SR_EVERY = 67,      // self refresh
  parameter int DPD_EVERY = 149,    // deep power-down with re-initialization
  parameter int CS_EVERY = 53,      // clock stop
  parameter int MRS_EVERY = 29,     // mode register change
  parameter int SRR_EVERY = 59,     // status register read
  parameter int HOT_FROM = 100,     // transactions during which the case temperature is 90 degC (0 = never)
  parameter int HOT_LEN = 25,
  parameter int DQSS_D = 0,         // write strobe and data delayed by this many ps (0 .. tCK/4 - 1: tDQSS between 1.0 and 1.25 tCK)
  parameter int LONG = 0,           // 1: also wait the 2 ms of tTQ and check the TQ pin
  parameter int CL0 = 3,
  parameter int BL0 = 4,
  parameter int IO_1V2 = 0          // 1: the component has the 1.2 V I/O drive-strength codes (JESD209A-1): 001 half, 100 three-quarters
) (
  input  logic          ck,
  output logic          ck_stop,
  output logic          cke,
  output logic          cs_n,
  output logic          ras_n,
  output logic          cas_n,
  output logic          we_n,
  output logic [1:0]    ba,
  output logic [13:0]   a,
  inout  wire  [W-1:0]  dq,
  inout  wire  [L-1:0]  dqs,
  output logic [L-1:0]  dm,
  output logic [7:0]    temp_c,
  input  wire           tq,
  output logic          done,
  output int            n_fail,
  output int            n_checks,
  output int            n_reads,
  output int            n_writes,
  output int            n_refs,
  output int            n_lost
);
`include "lpddr1_params.svh"
  localparam int TCK = P_TCK_PS;
  localparam int Q = TCK / 4;
  localparam int LO = TCK / 2;
  localparam int HI = TCK - TCK / 2;
  localparam int NB = 4;
  localparam int SRR_MFR = 0;      // the shell's SRR_MFR / SRR_REV parameters (defaults)
  localparam int SRR_REV = 0;
  localparam int ROWMASK = (1 << P_ROWBITS) - 1;
  localparam int COLMASK = (1 << P_COLBITS) - 1;
  localparam logic [W-1:0] ALL1 = {W{1'b1}};
  localparam logic [L-1:0] LALL = {L{1'b1}};

  // ------------------------------------------------------------------ pins
  logic          n_cke, n_cs, n_ras, n_cas, n_we;
  logic [1:0]    n_ba;
  logic [13:0]   n_a;
  logic [W-1:0]  dq_r, dq_en;
  logic [L-1:0]  dqs_r, dqs_en;
  genvar gi;
  generate for (gi = 0; gi < W; gi++) begin : g_dq
    assign dq[gi] = dq_en[gi] ? dq_r[gi] : 1'bz;
  end endgenerate
  generate for (gi = 0; gi < L; gi++) begin : g_dqs
    assign dqs[gi] = dqs_en[gi] ? dqs_r[gi] : 1'bz;
  end endgenerate
  initial begin
    cke = 0; cs_n = 1; ras_n = 1; cas_n = 1; we_n = 1; ba = 0; a = 0; dm = 0; temp_c = 8'd25; ck_stop = 0; done = 0;
    n_cke = 1; n_cs = 1; n_ras = 1; n_cas = 1; n_we = 1; n_ba = 0; n_a = 0;
    dq_r = 0; dq_en = 0; dqs_r = 0; dqs_en = 0;
    n_fail = 0; n_checks = 0; n_reads = 0; n_writes = 0; n_refs = 0; n_lost = 0;
    #1 cke = 1;                       // CKE high before the first clock edge (section 3.1 step 1)
  end
  always @(negedge ck) begin
    cke <= n_cke; cs_n <= n_cs; ras_n <= n_ras; cas_n <= n_cas; we_n <= n_we; ba <= n_ba; a <= n_a;
  end

  // ------------------------------------------------------------------ bookkeeping
  int  neg = 0;
  int  ntxn = NTXN;
  int  trace = 0;
  logic [63:0] rng = 64'h9E3779B97F4A7C15 ^ (SEED * 64'h1234567);
  longint et = 0;                          // time of the rising edge that sampled the latest command
  longint skip_ps = 0;                     // total time the clock was stopped
  int  hc = 0;                             // half-edge counter of the engine (2 x rising edge index, +1 on the falling edge)
  function automatic int cycof(input longint t);
    return int'((t - LO - skip_ps) / TCK);
  endfunction
  function automatic logic [63:0] nxt(input logic [63:0] s);
    logic [63:0] x = s;
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    return x;
  endfunction
  function automatic int rnd(input int n);
    rng = nxt(rng);
    return int'(rng[40:8] % n);
  endfunction
  function automatic longint mx(input longint x, input longint y);
    return x > y ? x : y;
  endfunction
  task automatic say(input string s);
    if (trace != 0) $display("%0t cyc %0d: %s", $time, cycof(et), s);
  endtask
  task automatic chk(input bit ok, input string what);
    n_checks++;
    if (!ok) begin
      n_fail++;
      if (n_fail <= 20) $display("LPDDR1: CHECK FAILED at %0t: %s", $time, what);
    end
  endtask

  // the current mode register image
  int cur_cl = CL0, cur_bl = BL0, cur_ilv = 0;
  int emr_pasr = 0, emr_tcsr = 0, emr_ds = (IO_1V2 != 0) ? 4 : 0;

  // ------------------------------------------------------------------ the clock edge step: write data engine and read capture
  // write slots (one per WRITE, 16 beats each), read slots (one per READ)
  bit            ws_v [0:7];
  int            ws_h0 [0:7];
  int            ws_n [0:7];
  logic [31:0]   ws_d [0:127];
  logic [3:0]    ws_m [0:127];
  bit            rs_v [0:7];
  int            rs_h0 [0:7];
  int            rs_n [0:7];
  int            rs_nchk [0:7];
  bit            rs_bad [0:7];
  logic [31:0]   rs_d [0:127];
  int ws_next = 0, rs_next = 0;
  initial for (int s = 0; s < 8; s++) begin ws_v[s] = 0; rs_v[s] = 0; ws_h0[s] = 0; ws_n[s] = 0; rs_h0[s] = 0; rs_n[s] = 0; rs_nchk[s] = 0; rs_bad[s] = 0; end

  function automatic int wfind(input int h);
    for (int s = 0; s < 8; s++)
      if (ws_v[s] && h >= ws_h0[s] && h < ws_h0[s] + ws_n[s]) return s * 16 + (h - ws_h0[s]);
    return -1;
  endfunction

  always @(posedge ck or negedge ck) begin : eng
    int h, f0, f1, k;
    h = hc;
    hc = hc + 1;
    if (DQSS_D > 0) #(DQSS_D);
    f0 = wfind(h);
    if (f0 >= 0) begin
      dqs_en = LALL;
      dqs_r = (((f0 % 16) % 2) == 0) ? LALL : '0;
    end else if (wfind(h + 1) >= 0) begin
      dqs_en = LALL; dqs_r = '0;                                  // write preamble
    end else if (wfind(h - 1) >= 0) begin
      dqs_en = '0;                                                // after the postamble
    end
    #(Q - DQSS_D);
    for (int s = 0; s < 8; s++) begin
      if (rs_v[s] && h >= rs_h0[s] && h < rs_h0[s] + rs_n[s]) begin
        k = h - rs_h0[s];
        rs_d[s * 16 + k] = 32'(dq);
        if (k < rs_nchk[s] && dqs !== (((k % 2) == 0) ? LALL : '0)) rs_bad[s] = 1;
      end
    end
    #(DQSS_D);
    f1 = wfind(h + 1);
    if (f1 >= 0) begin
      dq_en = ALL1; dq_r = ws_d[f1][W-1:0]; dm = ws_m[f1][L-1:0];
    end else if (wfind(h) >= 0) begin
      dq_en = '0;                                                 // data held a quarter period after the last strobe edge
    end
  end

  // ------------------------------------------------------------------ command bus
  task automatic put(input bit cs, input bit ras, input bit cas, input bit we, input int bank, input int addr);
    n_cs = cs; n_ras = ras; n_cas = cas; n_we = we; n_ba = bank[1:0]; n_a = addr[13:0];
    @(posedge ck);
    et = $time;
  endtask
  task automatic nop();
    if (rnd(5) == 0) put(1, 1, 1, 1, 0, 0);     // DESELECT
    else put(0, 1, 1, 1, 0, 0);                 // NOP
  endtask
  task automatic idle(input int n);
    for (int i = 0; i < n; i++) nop();
  endtask
  // idle until the next edge to be sampled is at or after `t`
  task automatic go_t(input longint t);
    while (et + TCK < t) nop();
  endtask

  // ------------------------------------------------------------------ bank / global timing state (ps)
  bit      open_b [0:NB-1];
  int      row_b [0:NB-1];
  longint  t_act [0:NB-1], act_ok [0:NB-1], cas_ok [0:NB-1], pre_ok [0:NB-1], ap_st [0:NB-1];
  longint  t_ref_ok = 0, t_mrs_ok = 0, t_any_ok = 0, t_actlast = -1000000000, t_wr2rd = 0, t_rd2wr = 0, t_wrwr = 0, t_rdrd = 0, t_busy = 0;
  longint  last_ref_t = 0, next_ref_t = 0;
  int      hot = 0;
  initial for (int b = 0; b < NB; b++) begin
    open_b[b] = 0; row_b[b] = 0; t_act[b] = -1000000000; act_ok[b] = 0; cas_ok[b] = 0; pre_ok[b] = 0; ap_st[b] = 0;
  end
  function automatic longint ncl(input int n);
    return longint'(n) * TCK;
  endfunction

  // ------------------------------------------------------------------ scoreboard (per byte; a never written or lost byte reads X)
  logic [31:0] sb_v [bit [31:0]];
  logic [3:0]  sb_m [bit [31:0]];
  bit          sb_p [bit [31:0]];                         // the cell was written and then lost (PASR, deep power-down)
  bit [31:0]   wlog [0:131071];
  int          wn = 0;
  function automatic bit [31:0] key(input int b, input int row, input int col);
    return {b[1:0], row[15:0], col[11:0], 2'b00};
  endfunction
  function automatic int bo(input int bl, input int start, input int ilv, input int k);
    return ilv != 0 ? ((start ^ k) & (bl - 1)) : ((start + k) & (bl - 1));
  endfunction
  task automatic sb_write(input int b, input int row, input int col, input logic [31:0] d, input logic [3:0] mask);
    bit [31:0] kk = key(b, row, col);
    logic [31:0] v;
    logic [3:0]  m;
    if (sb_m.exists(kk)) begin v = sb_v[kk]; m = sb_m[kk]; end else begin v = 0; m = 0; wlog[wn % 131072] = kk; wn++; end
    for (int l = 0; l < L; l++)
      if (!mask[l]) begin v[8*l +: 8] = d[8*l +: 8]; m[l] = 1; end
    sb_v[kk] = v; sb_m[kk] = m; sb_p[kk] = 0;
  endtask
  // is (b, row) inside the part of the array a self refresh with PASR code p keeps
  function automatic bit kept(input int p, input int b, input int row);
    case (p)
      1: return b < 2;
      2: return b == 0;
      5: return b == 0 && row[P_ROWBITS-1] == 0;
      6: return b == 0 && row[P_ROWBITS-1 -: 2] == 0;
      default: return 1;
    endcase
  endfunction
  task automatic sb_purge(input int p, input bit all);
    for (int i = 0; i < wn && i < 131072; i++) begin
      bit [31:0] kk = wlog[i];
      if ((all || !kept(p, int'(kk[31:30]), int'(kk[29:14]))) && sb_m[kk] != 0) begin sb_m[kk] = 0; sb_p[kk] = 1; end
    end
  endtask

  // compare the beats of read slot s against the scoreboard: `pairs` pairs expected, the rest of the burst must be undriven
  task automatic compare(input int s, input int b, input int row, input int col, input int pairs, input string what);
    int bl = cur_bl;
    int base = col & ~(bl - 1);
    int st = col & (bl - 1);
    for (int k = 0; k < bl; k++) begin
      logic [31:0] d = rs_d[s * 16 + k];
      if (k >= rs_n[s]) begin
        // not sampled: the burst was cut short by a following command
      end else if (k >= 2 * pairs) begin
        chk(d[W-1:0] === {W{1'bz}}, $sformatf("%s b%0d row %0d col %0d beat %0d: the burst was truncated but DQ is driven (%h)", what, b, row, col, k, d[W-1:0]));
      end else begin
        bit [31:0] kk = key(b, row, base + bo(bl, st, cur_ilv, k));
        for (int l = 0; l < L; l++) begin
          if (sb_m.exists(kk) && sb_m[kk][l])
            chk(d[8*l +: 8] === sb_v[kk][8*l +: 8], $sformatf("%s b%0d row %0d col %0d beat %0d lane %0d: read %h expected %h", what, b, row, base + bo(bl, st, cur_ilv, k), k, l, d[8*l +: 8], sb_v[kk][8*l +: 8]));
          else begin
            if (sb_p.exists(kk) && sb_p[kk]) n_lost++;
            chk(d[8*l +: 8] === 8'bxxxxxxxx, $sformatf("%s b%0d row %0d col %0d beat %0d lane %0d: a cell never written or lost reads %h, expected X", what, b, row, base + bo(bl, st, cur_ilv, k), k, l, d[8*l +: 8]));
          end
        end
      end
    end
    chk(!rs_bad[s], $sformatf("%s: DQS of the read burst is not an edge aligned strobe", what));
    n_reads++;
  endtask

  // ------------------------------------------------------------------ commands (each waits for its earliest time; `et` is its sampling edge afterwards)
  function automatic int ca_of(input int col, input bit ap);
    int c = col & COLMASK;
    int v = c & 10'h3ff;
    if (P_COLA11 != 0) v |= ((c >> (P_COLBITS - 1)) & 1) << 11;
    v |= (ap ? 1 : 0) << 10;
    return v;
  endfunction

  task automatic c_act(input int b, input int row);
    longint e = mx(mx(t_act[b] + P_TRC_PS, act_ok[b]), mx(t_actlast + P_TRRD_PS, mx(t_ref_ok, mx(t_mrs_ok, t_any_ok))));
    go_t(e);
    put(0, 0, 1, 1, b, row & ROWMASK);
    t_act[b] = et; t_actlast = et; open_b[b] = 1; row_b[b] = row & ROWMASK;
    cas_ok[b] = et + P_TRCD_PS; pre_ok[b] = et + P_TRAS_PS; ap_st[b] = 0;
    t_busy = mx(t_busy, et + P_TRCD_PS);
    say($sformatf("ACT b%0d row %0d", b, row));
  endtask

  task automatic c_pre(input int b);
    longint e = mx(pre_ok[b], mx(t_mrs_ok, t_any_ok));
    go_t(e);
    put(0, 0, 1, 0, b, 0);
    open_b[b] = 0; act_ok[b] = mx(act_ok[b], et + P_TRP_PS); t_busy = mx(t_busy, et + P_TRP_PS);
    say($sformatf("PRE b%0d", b));
  endtask

  task automatic c_prea();
    longint e = mx(t_mrs_ok, t_any_ok);
    for (int b = 0; b < NB; b++) e = mx(e, open_b[b] ? pre_ok[b] : ap_st[b]);
    go_t(e);
    put(0, 0, 1, 0, 0, 1 << 10);
    for (int b = 0; b < NB; b++) begin open_b[b] = 0; act_ok[b] = mx(act_ok[b], et + P_TRP_PS); end
    t_busy = mx(t_busy, et + P_TRP_PS);
    say("PREA");
  endtask

  // earliest time of a READ / WRITE to bank b
  function automatic longint col_ready(input int b, input bit wr);
    longint e = mx(cas_ok[b], mx(t_mrs_ok, mx(t_ref_ok, t_any_ok)));
    e = mx(e, wr ? mx(t_rd2wr, t_wrwr) : mx(t_wr2rd, t_rdrd));
    for (int j = 0; j < NB; j++) if (j != b) e = mx(e, ap_st[j]);
    return e;
  endfunction

  // WRITE with `bl` beats of random data; `mmode`: 0 no mask, 1 random masks, 2 everything masked
  task automatic c_wr(input int b, input int col, input bit ap, input int mmode);
    int bl = cur_bl, s, n, st, base;
    longint e = col_ready(b, 1);
    go_t(e);
    put(0, 1, 0, 0, b, ca_of(col, ap));
    n = cycof(et);
    s = ws_next; ws_next = (ws_next + 1) % 8;
    ws_v[s] = 0;
    base = col & ~(bl - 1); st = col & (bl - 1);
    for (int k = 0; k < bl; k++) begin
      logic [31:0] d;
      logic [3:0] m;
      rng = nxt(rng); d = rng[47:16];
      m = (mmode == 2) ? 4'hf : (mmode == 1 && rnd(3) == 0) ? 4'(rnd(16)) : 4'h0;
      ws_d[s * 16 + k] = d; ws_m[s * 16 + k] = m;
      sb_write(b, row_b[b], base + bo(bl, st, cur_ilv, k), d, m);
    end
    ws_h0[s] = 2 * (n + 1); ws_n[s] = bl; ws_v[s] = 1;
    begin
      longint wend = et + ncl(1 + bl / 2);                      // the clock edge after the last data pair
      pre_ok[b] = mx(pre_ok[b], wend + P_TWR_PS);
      t_wr2rd = mx(t_wr2rd, wend + ncl(P_TWTR));
      t_wrwr = et + ncl(bl / 2);
      t_busy = mx(t_busy, wend + TCK);
      if (ap) begin
        ap_st[b] = mx(wend + P_TWR_PS, t_act[b] + P_TRAS_PS);
        act_ok[b] = mx(ap_st[b] + P_TRP_PS, wend + ncl(P_TDAL));
        open_b[b] = 0; t_busy = mx(t_busy, act_ok[b]);
      end
    end
    n_writes++;
    say($sformatf("WR b%0d col %0d ap %0d bl %0d", b, col, ap, bl));
  endtask

  // READ; `x` = 0: the whole burst; x > 0: BURST TERMINATE x clocks after the READ (burst of x pairs); `chain` > 0: the next READ is issued `chain` clocks later (the caller)
  // returns the read slot; the data is captured by the engine
  int last_rs = 0;
  task automatic c_rd(input int b, input int col, input bit ap, input int x);
    int bl = cur_bl, s, n, pairs;
    longint e = col_ready(b, 0);
    go_t(e);
    put(0, 1, 0, 1, b, ca_of(col, ap));
    n = cycof(et);
    s = rs_next; rs_next = (rs_next + 1) % 8;
    rs_v[s] = 0; rs_bad[s] = 0;
    for (int k = 0; k < 16; k++) rs_d[s * 16 + k] = 32'hxxxxxxxx;
    rs_h0[s] = 2 * (n + cur_cl - 1); rs_n[s] = bl; rs_nchk[s] = bl; rs_v[s] = 1;
    pairs = bl / 2;
    if (x > 0) begin
      idle(x - 1);
      put(0, 1, 1, 0, 0, 0);                                   // BURST TERMINATE x clocks after the READ
      rs_nchk[s] = 2 * x; pairs = x;
      say($sformatf("BST after %0d", x));
    end
    t_rd2wr = mx(t_rd2wr, (et - ncl(x)) + ncl(cur_cl + pairs));
    t_rdrd = (et - ncl(x)) + ncl(pairs);
    pre_ok[b] = mx(pre_ok[b], (et - ncl(x)) + ncl(pairs));
    t_busy = mx(t_busy, (et - ncl(x)) + ncl(cur_cl + pairs) + TCK);
    if (ap) begin
      ap_st[b] = mx(et + ncl(bl / 2), t_act[b] + P_TRAS_PS);
      act_ok[b] = ap_st[b] + P_TRP_PS;
      open_b[b] = 0; t_busy = mx(t_busy, act_ok[b]);
    end
    last_rs = s;
    say($sformatf("RD b%0d col %0d ap %0d bl %0d", b, col, ap, bl));
  endtask

  // wait until the data of read slot s has been captured
  task automatic rd_wait(input int s);
    int hend = rs_h0[s] + rs_n[s];
    while (hc < hend + 2) nop();
    rs_v[s] = 0;
  endtask

  task automatic c_ref();
    longint e = mx(t_ref_ok, mx(t_mrs_ok, t_any_ok));
    for (int b = 0; b < NB; b++) e = mx(e, act_ok[b]);
    e = mx(e, mx(t_busy, mx(t_wr2rd, t_rd2wr)));
    go_t(e);
    put(0, 0, 0, 1, 0, 0);
    t_ref_ok = et + P_TRFC_PS; last_ref_t = et; t_busy = mx(t_busy, t_ref_ok);
    n_refs++;
    say("REF");
  endtask

  task automatic c_mrs(input int bank, input int op);
    longint e = mx(t_ref_ok, mx(t_mrs_ok, t_any_ok));
    for (int b = 0; b < NB; b++) e = mx(e, act_ok[b]);
    e = mx(e, mx(t_busy, mx(t_wr2rd, t_rd2wr)));
    go_t(e);
    put(0, 0, 0, 0, bank, op);
    t_mrs_ok = et + ncl(P_TMRD); t_busy = mx(t_busy, t_mrs_ok);
    say($sformatf("MRS ba %0d op %h", bank, op));
  endtask

  // everything idle and finished: no bank open, no burst, nothing precharging
  task automatic quiesce();
    bit any_open = 0;
    for (int b = 0; b < NB; b++) any_open |= open_b[b];
    if (any_open) c_prea();
    go_t(mx(t_busy, mx(t_ref_ok, t_mrs_ok)) + 2 * TCK);
  endtask

  function automatic int mr_op(input int bl, input int ilv, input int cl);
    int blc = (bl == 2) ? 1 : (bl == 4) ? 2 : (bl == 8) ? 3 : 4;
    return blc | (ilv << 3) | (cl << 4);
  endfunction
  function automatic int emr_op();
    return emr_pasr | (emr_tcsr << 3) | (emr_ds << 5);
  endfunction

  task automatic do_mrs();
    quiesce();
    c_mrs(0, mr_op(cur_bl, cur_ilv, cur_cl));
  endtask
  task automatic do_emrs();
    quiesce();
    c_mrs(2, emr_op());
  endtask

  // ------------------------------------------------------------------ refresh
  function automatic longint refi();
    return hot != 0 ? P_TREFI_PS / 4 : P_TREFI_PS;
  endfunction
  task automatic do_refresh();
    quiesce();
    c_ref();
    next_ref_t = et + refi() - 4 * TCK;
  endtask
  task automatic refresh_if_due();
    if ($time + 400 * TCK >= next_ref_t) do_refresh();
  endtask

  // ------------------------------------------------------------------ initialization (section 3.1) and power-down variants
  task automatic init_seq();
    longint t0;
    // 200 us of valid clocks with NOP / DESELECT (counted from the first rising edge with CKE high)
    t0 = $time;
    go_t(t0 + P_INIT_WAIT_PS + 4 * TCK);
    t_busy = 0; t_ref_ok = 0; t_mrs_ok = 0; t_any_ok = 0;
    for (int b = 0; b < NB; b++) begin open_b[b] = 0; act_ok[b] = 0; ap_st[b] = 0; pre_ok[b] = 0; cas_ok[b] = 0; t_act[b] = -1000000000; end
    put(0, 0, 1, 0, 0, 1 << 10);                       // PRECHARGE ALL
    go_t(et + P_TRP_PS);
    put(0, 0, 0, 1, 0, 0); t_ref_ok = et + P_TRFC_PS; last_ref_t = et; n_refs++;
    go_t(t_ref_ok);
    put(0, 0, 0, 1, 0, 0); t_ref_ok = et + P_TRFC_PS; last_ref_t = et; n_refs++;
    go_t(t_ref_ok);
    put(0, 0, 0, 0, 0, mr_op(cur_bl, cur_ilv, cur_cl)); t_mrs_ok = et + ncl(P_TMRD);
    go_t(t_mrs_ok);
    put(0, 0, 0, 0, 2, emr_op()); t_mrs_ok = et + ncl(P_TMRD);
    go_t(t_mrs_ok);
    next_ref_t = last_ref_t + refi() - 4 * TCK;
  endtask

  // precharge power-down (all banks idle) or active power-down (a bank open) for `n` clocks
  task automatic do_pd(input bit active, input int n);
    int b = rnd(NB), row = rnd(8);
    if (active) begin
      quiesce();
      c_act(b, row);
      go_t(cas_ok[b]);
    end else quiesce();
    n_cke = 0;
    put(0, 1, 1, 1, 0, 0);                              // NOP with CKE low: power-down entry
    idle(n);
    n_cke = 1;
    put(0, 1, 1, 1, 0, 0);                              // NOP with CKE high: exit
    t_any_ok = et + P_TXP_PS;
    t_busy = mx(t_busy, t_any_ok);
    if (active) c_pre(b);
    say("PD");
  endtask

  // self refresh for `n` clocks; `stopck`: the clock is stopped while the component is in self refresh
  task automatic do_sr(input int n, input bit stopck);
    longint tr;
    quiesce();
    n_cke = 0;
    put(0, 0, 0, 1, 0, 0);                              // AUTO REFRESH with CKE low: self refresh entry
    t_busy = 0;
    idle(P_TRFC + n);
    if (stopck) clock_stop_for(40);
    n_cke = 1;                                          // asynchronous exit: CKE rises at the next falling edge
    @(negedge ck);
    #1 tr = $time;
    put(0, 1, 1, 1, 0, 0);
    t_any_ok = tr + P_TXSR_PS;
    t_busy = mx(t_busy, t_any_ok);
    // the standard recommends one AUTO REFRESH after the exit
    do_refresh();
    sb_purge(emr_pasr, 0);
    say("SR");
  endtask

  // stop the clock (held low) for `ncyc` clock periods and restart it
  // (a gap shorter than tCK(max) = 100 ns is a slow clock, not a clock stop: the stop lasts at least 100 ns + 4 clocks)
  task automatic clock_stop_for(input int ncyc);
    longint t_last = et;
    ck_stop = 1;
    @(negedge ck);
    #((ncyc + 100000 / TCK + 4) * TCK);
    ck_stop = 0;
    @(posedge ck);
    skip_ps += $time - (t_last + TCK);
    et = $time;
  endtask
  // a clock stop whose first rising edge after the restart samples an ACTIVE command (the pins are set while the clock is stopped)
  task automatic clock_stop_act(input int ncyc);
    longint t_last = et;
    ck_stop = 1;
    @(negedge ck);
    #((ncyc + 100000 / TCK + 4) * TCK);
    cs_n = 0; ras_n = 0; cas_n = 1; we_n = 1; ba = 0; a = 1;
    #(10 * TCK);                                         // the command has been on the pins long before the clock restarts (tIS)
    ck_stop = 0;
    @(posedge ck);
    skip_ps += $time - (t_last + TCK);
    et = $time;
  endtask
  task automatic do_cstop(input int ncyc);
    quiesce();
    put(0, 1, 1, 1, 0, 0);
    clock_stop_for(ncyc);
    idle(2);                                            // at least one NOP before the next access command
    say("CLOCK STOP");
  endtask

  // deep power-down: BURST TERMINATE with CKE low, CKE low for `n` clocks, exit, 200 us of NOP, re-initialization
  task automatic do_dpd(input int n);
    quiesce();
    n_cke = 0;
    put(0, 1, 1, 0, 0, 0);
    idle(n);
    n_cke = 1;
    put(0, 1, 1, 1, 0, 0);
    sb_purge(0, 1);
    emr_pasr = 0; emr_tcsr = 0; emr_ds = (IO_1V2 != 0) ? 4 : 0;
    init_seq();
    say("DPD");
  endtask

  // ------------------------------------------------------------------ status register read (section 3.2.3)
  task automatic do_srr();
    int s, exp_rate;
    logic [15:0] want;
    quiesce();
    c_mrs(1, 0);
    go_t(et + ncl(P_TSRR));
    c_rd(0, 0, 0, 0);                                   // any bank, no ACTIVE needed; BL fixed at 2
    s = last_rs;
    rs_n[s] = 2; rs_nchk[s] = 2;
    t_any_ok = et + ncl(cur_cl + 1);
    t_busy = mx(t_busy, t_any_ok);
    // c_rd tracked a burst of cur_bl: the status read is one pair
    t_rd2wr = et + ncl(cur_cl + 1); t_rdrd = et + ncl(1); pre_ok[0] = 0;
    rd_wait(s);
    exp_rate = (hot != 0) ? 6 : 2;
    want = (SRR_MFR) | (SRR_REV << 4) | (exp_rate << 8) | ((P_WIDTH == 32) ? (1 << 11) : 0) |
           (((P_DENS_MB == 64) ? 7 : (P_DENS_MB == 128) ? 0 : (P_DENS_MB == 256) ? 1 : (P_DENS_MB == 512) ? 2 : (P_DENS_MB == 1024) ? 3 : 4) << 13);
    chk(rs_d[s * 16][15:0] === want, $sformatf("SRR: read %h expected %h", rs_d[s * 16][15:0], want));
    chk(!rs_bad[s], "SRR: DQS is not an edge aligned strobe");
    n_reads++;
  endtask

  // ------------------------------------------------------------------ traffic
  function automatic int pick_row();
    return rnd(8) | (rnd(4) << (P_ROWBITS - 2));
  endfunction
  function automatic int pick_col();
    int c = rnd(24);
    if (rnd(4) == 0) c |= 1 << (P_COLBITS - 1);
    return c;
  endfunction

  // read-only retention probe: `n` cells written earlier are read back (a cell lost to PASR or deep power-down must read X, the others their data)
  task automatic probe(input int n);
    for (int i = 0; i < n && wn > 0; i++) begin
      bit [31:0] kk = wlog[rnd(wn < 131072 ? wn : 131072)];
      int b = int'(kk[31:30]), row = int'(kk[29:14]), col = int'(kk[13:2]), s;
      c_act(b, row);
      c_rd(b, col, 0, 0); s = last_rs;
      rd_wait(s);
      compare(s, b, row, col, cur_bl / 2, "retention probe");
      c_pre(b);
    end
  endtask

  // one bank: ACTIVE, WRITE (maybe masked), READ back, close
  task automatic txn_a();
    int b = rnd(NB), row = pick_row(), col = pick_col();
    bit wap = (rnd(4) == 0), rap = (rnd(4) == 0);
    int s;
    c_act(b, row);
    c_wr(b, col, wap, rnd(3) == 0 ? 1 : 0);
    if (wap) begin
      c_act(b, row);
    end
    c_rd(b, col, rap, 0);
    s = last_rs;
    rd_wait(s);
    compare(s, b, row, col, cur_bl / 2, "read back");
    if (open_b[b]) c_pre(b);
  endtask

  // two banks interleaved
  task automatic txn_b();
    int b1 = rnd(NB), b2 = (b1 + 1 + rnd(NB - 1)) % NB;
    int row1 = pick_row(), row2 = pick_row(), col1 = pick_col(), col2 = pick_col();
    int s1, s2;
    c_act(b1, row1);
    c_act(b2, row2);
    c_wr(b1, col1, 0, 1);
    c_wr(b2, col2, 0, 0);
    c_rd(b1, col1, 0, 0); s1 = last_rs;
    c_rd(b2, col2, 0, 0); s2 = last_rs;
    rd_wait(s1); rd_wait(s2);
    compare(s1, b1, row1, col1, cur_bl / 2, "two banks b1");
    compare(s2, b2, row2, col2, cur_bl / 2, "two banks b2");
    c_pre(b1);
    c_pre(b2);
  endtask

  // read truncated by BURST TERMINATE, and two reads where the second cuts the first
  task automatic txn_c();
    int b = rnd(NB), row = pick_row(), col = pick_col(), s, x, pairs = cur_bl / 2;
    c_act(b, row);
    c_wr(b, col, 0, 0);
    if (pairs >= 2) begin
      x = 1 + rnd(pairs - 1);
      c_rd(b, col, 0, x); s = last_rs;
      rd_wait(s);
      compare(s, b, row, col, x, "burst terminate");
      if (rnd(2) == 0) begin                            // READ x clocks after a READ: the first burst is cut to x pairs
        x = 1 + rnd(pairs - 1);
        t_rdrd = 0;
        begin
          int s1, n1, col2 = col ^ cur_bl;
          longint e = col_ready(b, 0);
          go_t(e);
          put(0, 1, 0, 1, b, ca_of(col, 0));
          n1 = cycof(et);
          s1 = rs_next; rs_next = (rs_next + 1) % 8;
          for (int k = 0; k < 16; k++) rs_d[s1 * 16 + k] = 32'hxxxxxxxx;
          rs_bad[s1] = 0; rs_h0[s1] = 2 * (n1 + cur_cl - 1); rs_n[s1] = 2 * x; rs_nchk[s1] = 2 * x; rs_v[s1] = 1;
          idle(x - 1);
          c_rd_nowait(b, col2);
          rd_wait(s1);
          compare(s1, b, row, col, x, "read cut by a read");
          rd_wait(last_rs);
          compare(last_rs, b, row, col2, cur_bl / 2, "second read after a cut");
        end
      end
    end
    if (open_b[b]) c_pre(b);
  endtask
  // a READ that follows a READ before its data is complete (the caller set up the first slot); no earliest-time wait except the rest
  task automatic c_rd_nowait(input int b, input int col);
    int s, n;
    put(0, 1, 0, 1, b, ca_of(col, 0));
    n = cycof(et);
    s = rs_next; rs_next = (rs_next + 1) % 8;
    for (int k = 0; k < 16; k++) rs_d[s * 16 + k] = 32'hxxxxxxxx;
    rs_bad[s] = 0; rs_h0[s] = 2 * (n + cur_cl - 1); rs_n[s] = cur_bl; rs_nchk[s] = cur_bl; rs_v[s] = 1;
    t_rd2wr = et + ncl(cur_cl + cur_bl / 2);
    t_rdrd = et + ncl(cur_bl / 2);
    pre_ok[b] = mx(pre_ok[b], et + ncl(cur_bl / 2));
    t_busy = mx(t_busy, et + ncl(cur_cl + cur_bl / 2) + TCK);
    last_rs = s;
  endtask

  // data mask: every beat of every lane masked, then one lane
  task automatic txn_d();
    int b = rnd(NB), row = pick_row(), col = pick_col(), s;
    c_act(b, row);
    c_wr(b, col, 0, 0);
    c_wr(b, col, 0, 2);                                 // fully masked rewrite: the stored data must survive
    c_rd(b, col, 0, 0); s = last_rs;
    rd_wait(s);
    compare(s, b, row, col, cur_bl / 2, "masked rewrite");
    c_pre(b);
  endtask

  // a new mode register image
  task automatic new_mrs();
    int c, bl, k;
    int cls [0:2];
    int ncl_ = 0;
    for (int i = 2; i <= 4; i++) if ((P_CLMASK >> i) & 1) begin cls[ncl_] = i; ncl_++; end
    c = cls[rnd(ncl_)];
    k = rnd(P_BL16 != 0 ? 4 : 3);
    bl = (k == 0) ? 2 : (k == 1) ? 4 : (k == 2) ? 8 : 16;
    cur_cl = c; cur_bl = bl; cur_ilv = rnd(2);
    do_mrs();
    // extended mode register: PASR, TCSR (no 15 degC setting at 25 degC), drive strength
    k = rnd(5);
    emr_pasr = (k == 0) ? 0 : (k == 1 && P_OPT_PASR != 0) ? 1 : (k == 2 && P_OPT_PASR != 0) ? 2 : (k == 3 && P_OPT_PASRF != 0) ? 5 : (k == 4 && P_OPT_PASRF != 0) ? 6 : 0;
    k = rnd(3);
    emr_tcsr = (P_OPT_TCSR == 0) ? 0 : (k == 0) ? 0 : (k == 1) ? 1 : 3;
    k = rnd(5);
    emr_ds = (k == 0) ? 0 : (k == 1) ? 1 : (k == 2 && P_OPT_DSS != 0) ? 2 : (k == 3 && P_OPT_DSS != 0) ? 3 : (k == 4 && P_OPT_DS34 != 0) ? 4 : 1;
    if (IO_1V2 != 0) emr_ds = (k < 2) ? 1 : 4;                // 1.2 V I/O: only half (optional) and three-quarters
    do_emrs();
    say($sformatf("MRS: CL %0d BL %0d ilv %0d PASR %0d TCSR %0d DS %0d", cur_cl, cur_bl, cur_ilv, emr_pasr, emr_tcsr, emr_ds));
  endtask

  // ------------------------------------------------------------------ deliberate violations: +NEG=<n>
  // each case violates one rule by one step (one clock; picoseconds for the pin level rules); run_all.sh lists the rules the component must report
  task automatic raw_act(input int b, input int row);
    put(0, 0, 1, 1, b, row & ROWMASK);
    t_act[b] = et; open_b[b] = 1; row_b[b] = row & ROWMASK;
  endtask
  task automatic raw_rd(input int b, input int col, input bit ap);
    put(0, 1, 0, 1, b, ca_of(col, ap));
  endtask
  task automatic raw_pre(input int b, input bit all);
    put(0, 0, 1, 0, b, all ? (1 << 10) : 0);
  endtask
  task automatic raw_wr(input int b, input int col, input bit ap, input int nb);
    int n, s, bl = cur_bl;
    put(0, 1, 0, 0, b, ca_of(col, ap));
    n = cycof(et);
    s = ws_next; ws_next = (ws_next + 1) % 8;
    ws_v[s] = 0;
    for (int k = 0; k < bl; k++) begin rng = nxt(rng); ws_d[s * 16 + k] = rng[47:16]; ws_m[s * 16 + k] = 0; end
    ws_h0[s] = 2 * (n + 1); ws_n[s] = nb; ws_v[s] = 1;
  endtask

  // a WRITE whose DQS / DQ / DM waveform is driven directly (no engine slot) with the given deviations, in ps: `off` moves the first rising strobe edge
  // from its nominal place (one clock after the WRITE), `pre` is the time the strobe is low before it, `post` the time it stays low after the last
  // falling edge, `lead` / `hold` the DQ / DM setup before and hold after the strobe edge, `lastfall` moves the last falling edge, `hi1` shortens the
  // first high pulse (0 = none), `lo1` shortens the first low pulse
  task automatic raw_wave(input int b, input int col, input int off, input int pre, input int post, input int lead, input int hold, input int lastfall, input int hi1, input int lo1);
    int nb = cur_bl, ne = 0;
    longint t_first, tt, cur;
    longint ev_t [0:63];
    int ev_k [0:63];
    int ev_v [0:63];
    put(0, 1, 0, 0, b, ca_of(col, 0));
    n_cs = 0; n_ras = 1; n_cas = 1; n_we = 0 + 1; n_ba = 0; n_a = 0;       // NOP from the next edge on
    t_first = et + TCK + off;
    ev_t[ne] = t_first - pre; ev_k[ne] = 0; ev_v[ne] = 0; ne++;
    for (int k = 0; k < nb; k++) begin
      longint tb = t_first + (k / 2) * TCK + ((k % 2 == 1) ? (TCK / 2) : 0);
      if (k == 1 && hi1 != 0) tb = t_first + hi1;
      if (k == 2 && lo1 != 0) tb = t_first + TCK / 2 + lo1;
      if (k == nb - 1) tb = tb + lastfall;
      ev_t[ne] = tb - lead; ev_k[ne] = 1; ev_v[ne] = k; ne++;
      ev_t[ne] = tb; ev_k[ne] = 0; ev_v[ne] = (k % 2 == 0) ? 1 : 0; ne++;
      if (k == nb - 1) begin
        ev_t[ne] = tb + hold; ev_k[ne] = 2; ev_v[ne] = 0; ne++;
        ev_t[ne] = tb + post; ev_k[ne] = 0; ev_v[ne] = 2; ne++;
      end
    end
    for (int i = 1; i < ne; i++) begin                  // insertion sort by time
      longint kt = ev_t[i]; int kk = ev_k[i]; int kv = ev_v[i]; int j = i - 1;
      while (j >= 0 && ev_t[j] > kt) begin ev_t[j+1] = ev_t[j]; ev_k[j+1] = ev_k[j]; ev_v[j+1] = ev_v[j]; j--; end
      ev_t[j+1] = kt; ev_k[j+1] = kk; ev_v[j+1] = kv;
    end
    cur = $time;
    for (int i = 0; i < ne; i++) begin
      if (ev_t[i] > cur) begin #(ev_t[i] - cur); cur = ev_t[i]; end
      case (ev_k[i])
        0: begin
          if (ev_v[i] == 2) dqs_en = '0;
          else begin dqs_en = LALL; dqs_r = (ev_v[i] == 1) ? LALL : '0; end
        end
        1: begin dq_en = ALL1; dq_r = ws_d[ev_v[i]][W-1:0]; dm = '0; end
        default: begin dq_en = '0; end
      endcase
    end
    @(posedge ck);
    et = $time;
  endtask
  task automatic raw_wave_data(input int bl);
    for (int k = 0; k < bl; k++) begin rng = nxt(rng); ws_d[k] = rng[47:16]; end
  endtask

  task automatic negative(input int n);
    int s;
    longint ts;
    cur_bl = 4; cur_cl = 3; cur_ilv = 0;
    if ((P_CLMASK & 8) == 0) cur_cl = (P_CLMASK & 16) ? 4 : 2;
    emr_pasr = 0; emr_tcsr = 0; emr_ds = (IO_1V2 != 0) ? 4 : 0;
    do_mrs(); do_emrs();
    quiesce();
    case (n)
      1: begin raw_act(0, 1); go_t(et + P_TRCD_PS - TCK); raw_rd(0, 0, 0); end                                      // tRCD
      2: begin raw_act(0, 1); go_t(et + P_TRAS_PS + 4 * TCK); raw_pre(0, 0); ts = et; go_t(ts + P_TRP_PS - TCK); raw_act(0, 2); end      // tRP (and tRC)
      3: begin raw_act(0, 1); go_t(et + P_TRAS_PS - TCK); raw_pre(0, 0); end                                        // tRAS
      4: begin raw_act(0, 1); go_t(et + P_TRRD_PS - TCK); raw_act(1, 1); end                                         // tRRD
      5: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wr(0, 0, 0, 4); ts = et; go_t(ts + ncl(3) + P_TWR_PS - TCK); raw_pre(0, 0); end  // tWR
      6: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wr(0, 0, 0, 4); ts = et; go_t(ts + ncl(3 + P_TWTR) - TCK); raw_rd(0, 0, 0); end  // tWTR
      7: begin raw_pre(0, 1); go_t(et + P_TRP_PS); put(0, 0, 0, 1, 0, 0); ts = et; go_t(ts + P_TRFC_PS - TCK); raw_act(0, 1); end   // tRFC
      8: begin put(0, 0, 0, 0, 0, mr_op(cur_bl, cur_ilv, cur_cl)); ts = et; go_t(ts + ncl(P_TMRD) - TCK); raw_act(0, 1); end   // tMRD
      9: begin                                                                                                        // tXSR
        n_cke = 0; put(0, 0, 0, 1, 0, 0);
        idle(P_TRFC + 8);
        n_cke = 1; @(negedge ck); #1 ts = $time;
        put(0, 1, 1, 1, 0, 0);
        go_t(ts + P_TXSR_PS - TCK); raw_act(0, 1);
      end
      10: begin n_cke = 0; put(0, 1, 1, 1, 0, 0); idle(8); n_cke = 1; put(0, 1, 1, 1, 0, 0); ts = et; go_t(ts + P_TXP_PS - TCK); raw_act(0, 1); end   // tXP
      11: begin n_cke = 0; put(0, 1, 1, 1, 0, 0); n_cke = 1; put(0, 1, 1, 1, 0, 0); end                              // tCKE (one clock low pulse)
      12: begin go_t(et + 8 * P_TREFI_PS + 20 * TCK); raw_act(0, 1); end                                              // tREFI(max)
      13: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_rd(0, 0, 0); ts = et; go_t(ts + ncl(cur_cl + cur_bl / 2) - TCK); raw_wr(0, 0, 0, 4); end   // RD->WR
      14: begin put(0, 1, 1, 0, 0, 0); end                                                                           // BST(use)
      15: begin raw_rd(0, 0, 0); end                                                                                 // STATE
      16: begin put(0, 0, 0, 0, 0, mr_op(cur_bl, cur_ilv, cur_cl) & ~3 & ~4); end                                    // MR(reserved): BL code 000
      17: begin put(0, 0, 0, 0, 1, 0); raw_rd(0, 0, 0); end                                                           // tSRR (one clock early)
      18: begin raw_act(0, 1); go_t(et + P_TRCD_PS); n_cke = 0; put(0, 0, 0, 1, 0, 0); idle(P_TRFC + 8); n_cke = 1; @(negedge ck); put(0, 1, 1, 1, 0, 0); end   // SR(entry) with a bank open
      19: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wr(0, 0, 0, 4); n_cke = 0; put(0, 1, 1, 1, 0, 0); idle(8); n_cke = 1; put(0, 1, 1, 1, 0, 0); end  // PD(entry) with a burst in progress
      20: begin raw_act(0, 1); go_t(et + P_TRCD_PS); n_cke = 0; put(0, 1, 1, 0, 0, 0); idle(8); n_cke = 1; put(0, 1, 1, 1, 0, 0); end     // DPD(entry) with a bank open
      21: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wr(0, 0, 1, 4); ts = et; go_t(ts + ncl(3) + P_TWR_PS + P_TRP_PS - TCK); raw_act(0, 2); end  // tDAL (and, for fast clocks, tRP is met)
      23: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wr(0, 0, 1, 4); ts = et; raw_act(1, 1); go_t(mx(et + P_TRCD_PS, ts + ncl(3 + P_TWTR))); raw_rd(1, 0, 0); end   // AP(access)
      42: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, TCK / 2, TCK / 2, Q, Q, 0, 0, 0); end
      24: begin emr_ds = (IO_1V2 != 0) ? 0 : 5; do_emrs(); end                                                          // MR(reserved): drive strength 000 under 1.2 V I/O, 101 under 1.8 V I/O
      25: begin n_cke = 0; put(0, 0, 0, 1, 0, 0); idle(P_TRFC - 2); n_cke = 1; put(0, 1, 1, 1, 0, 0); go_t(et + P_TXSR_PS + 2 * TCK); idle(2); end      // tSR(min): CKE rises before tRFC
      26: begin put(0, 0, 0, 0, 1, 0); idle(P_TSRR); raw_act(0, 1); end                                                                              // SRR(sequence): a command between the SRR and its READ
      27: begin put(0, 0, 0, 0, 1, 0); idle(P_TSRR); raw_rd(0, 0, 0); ts = et; go_t(ts + ncl(cur_cl)); raw_act(0, 1); end                         // tSRC: the next command one clock early
      28: begin n_cke = 0; put(0, 1, 1, 1, 0, 0); idle(8); n_cke = 1; raw_act(0, 1); end                                                             // CKE(exit command): a power-down exit registered with ACTIVE
      29: begin emr_tcsr = 2; do_emrs(); do_sr(50, 0); end                                                                                          // TCSR(range): maximum 15 degC, the part is at 25 degC
      43: begin n_cke = 0; put(0, 1, 1, 0, 0, 0); idle(8); n_cke = 1; put(0, 1, 1, 1, 0, 0); idle(100); raw_pre(0, 1); end                           // tDPD(exit): a command 100 clocks after the deep power-down exit
      44: begin raw_act(0, 1); go_t(et + P_TRASMAX_PS + TCK); raw_pre(0, 0); end                                                                      // tRAS(max) (with tREFI(max) on a part whose 8 x tREFI is below 70 us)
      45: begin put(0, 0, 0, 1, 0, 0); put(0, 1, 1, 1, 0, 0); clock_stop_for(0); idle(4); end                                                                               // CK(stop): the clock stops while the refresh is pending
      46: begin put(0, 1, 1, 1, 0, 0); clock_stop_act(0); put(0, 1, 1, 1, 0, 0); idle(8); end                                                         // CK(restart): the first edge after the restart carries an ACTIVE
      30: begin put(0, 1, 1, 1, 0, 0); #(TCK - P_TIS_PS + 1); ras_n = 0; n_ras = 0; @(posedge ck); et = $time; n_ras = 1; end    // tIS: RAS# falls tIS - 1 ps before the edge (an ACTIVE)
      31: begin put(0, 0, 1, 1, 0, 0); #(P_TIH_PS - 1); ras_n = 1; n_ras = 1; end                                                              // tIH: RAS# rises tIH - 1 ps after the edge
      32: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, P_TDQSS_MAX_PS - TCK + 1, TCK / 2, TCK / 2, Q, Q, 0, 0, 0); end   // tDQSS (late)
      33: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, P_TDQSS_MIN_PS - TCK - 1, TCK / 2, TCK / 2, Q, Q, 0, 0, 0); end   // tDQSS (early)
      34: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, TCK / 2, TCK / 2, P_TDS_PS - 1, P_TDIPW_PS, 0, 0, 0); end           // tDS
      35: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, TCK / 2, TCK / 2, P_TDIPW_PS, P_TDH_PS - 1, 0, 0, 0); end           // tDH
      36: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, P_TWPRE_PS - 1, TCK / 2, P_TWPRE_PS - 1, Q, 0, 0, 0); end   // tWPRE
      37: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, TCK / 2, P_TWPST_PS - 1, Q, P_TWPST_PS + 1, 0, 0, 0); end   // tWPST
      38: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, TCK / 2, TCK / 2, Q, Q, 0, P_TDQSH_PS - 1, 0); end          // tDQSH
      39: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, TCK / 2, TCK / 2, Q, Q, 0, 0, P_TDQSL_PS - 1); end          // tDQSL
      40: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, 0, TCK / 2, TCK / 2, Q, Q, TCK / 2 - P_TDSS_PS + 1, 0, 0); end   // tDSS
      41: begin raw_act(0, 1); go_t(et + P_TRCD_PS); raw_wave_data(cur_bl); raw_wave(0, 0, -Q, TCK / 2, TCK / 2, Q, Q, 0, Q + P_TDSH_PS - 1, 0); end   // tDSH: the strobe starts tDQSS(min) early and its first falling edge tDSH - 1 ps after the CK edge
      default: begin $display("LPDDR1 NEG-UNKNOWN %0d: no such deliberate violation", n); end
    endcase
    idle(300);
  endtask

  // ------------------------------------------------------------------ main
  initial begin : main
    int kind;
    longint tend;                       // assigned where it is used: a declaration initializer in an initial block runs once, at time 0
    if ($value$plusargs("NEG=%d", neg)) ;
    if ($value$plusargs("NTXN=%d", ntxn)) ;
    if ($test$plusargs("TRACE")) trace = 1;
    begin int sv; if ($value$plusargs("SEED=%d", sv)) rng = 64'h9E3779B97F4A7C15 ^ (64'(sv) * 64'h1234567); end   // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
    et = LO - TCK;
    cur_cl = CL0; cur_bl = BL0;
    if (((P_CLMASK >> cur_cl) & 1) == 0) cur_cl = 3;
    if (cur_bl == 16 && P_BL16 == 0) cur_bl = 8;
    @(posedge ck);
    et = $time;
    init_seq();
    if (neg != 0) begin
      negative(neg);
      done = 1;
    end else begin
      chk(tq === 1'bx || tq === 1'b0, "TQ pin is neither X nor low after the first mode register set");
      for (int i = 0; i < ntxn; i++) begin
        refresh_if_due();
        if (HOT_FROM != 0 && i == HOT_FROM) begin temp_c = 8'd90; hot = 1; end
        if (HOT_FROM != 0 && i == HOT_FROM + HOT_LEN) begin temp_c = 8'd25; hot = 0; end
        if (MRS_EVERY != 0 && i % MRS_EVERY == MRS_EVERY - 1) new_mrs();
        kind = rnd(10);
        if (kind < 4) txn_a();
        else if (kind < 6) txn_b();
        else if (kind < 8) txn_c();
        else txn_d();
        if (PD_EVERY != 0 && i % PD_EVERY == PD_EVERY - 1) do_pd(rnd(2) == 0, P_TCKE + rnd(120));
        if (SR_EVERY != 0 && i % SR_EVERY == SR_EVERY - 1 && hot == 0) begin do_sr(rnd(2000), rnd(3) == 0); probe(24); end
        if (CS_EVERY != 0 && i % CS_EVERY == CS_EVERY - 1) do_cstop(10 + rnd(1500));
        if (SRR_EVERY != 0 && P_OPT_SRR != 0 && i % SRR_EVERY == SRR_EVERY - 1) do_srr();
        if (DPD_EVERY != 0 && i % DPD_EVERY == DPD_EVERY - 1) begin do_dpd(2 + rnd(300)); probe(8); end
        if (i % 17 == 16) probe(2);
      end
      if (LONG != 0) begin
        quiesce();
        tend = et + longint'(P_TTQ_PS) + 100 * TCK;
        while (et < tend) begin refresh_if_due(); idle(100); end    // the 2 ms of tTQ, refreshing at the tREFI cadence
        do_refresh();
        idle(4);
        chk(tq === 1'b0, "TQ pin is not low at 25 degC after tTQ");
        temp_c = 8'd90; hot = 1; idle(10);
        chk(tq === 1'b1, "TQ pin is not high at 90 degC");
        do_refresh();
        temp_c = 8'd25; hot = 0; idle(10);
        chk(tq === 1'b0, "TQ pin is not low again at 25 degC");
        do_refresh();
      end
      quiesce();
      idle(50);
      done = 1;
    end
  end
endmodule
