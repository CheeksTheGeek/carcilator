// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E-HBM4 loopback testbench (JESD270-4A 6.8, 13.5.7 - 13.5.14): a small controller drives one HBM4 channel (module `hbm4_ch`, crate hbm4-carc) through the
// DWORD loopback modes (MR7: preset, register, MISR, LFSR, LFSR compare, sticky read) inside precharge power-down, and through the AWORD modes
// (AWORD_MISR_CONFIG, CK stopped), and reads every register back through the data pins and through the IEEE 1500 instructions DWORD_MISR, AWORD_MISR and
// READ_LFSR_COMPARE_STICKY. The reference registers are computed here from the stage equations of Figure 68 (not from the model's code). Prints
//   HBM4: PASS (...)   or   HBM4: FAIL ...
// and the device prints `HBM4 VIOLATIONS: <n>` at the end. +NEG=<n> (301 - 307, tools/hbm4/run_all.sh) performs one deliberate one-step violation instead.
`timescale 1fs/1fs
module tb;
`include "hbm4_params.svh"
  parameter int NEG = 0;
  parameter int RESET_FS = 210000000;
  parameter longint INIT3_FS = 2000000;
  parameter longint MAXFS = 400000000000;
  parameter int HP = 12000000;            // WRCK half period (fs)
  parameter int WDBI = 1;
  parameter int RDBI = 1;
  parameter int WPAR = 0;
  parameter int MD = 0;
  parameter int PL = 0;
  localparam int TCK = P_TCK_FS;
  localparam int UI = P_UI_FS;
  localparam int GAPH = 128;              // half cycles between loopback commands
  localparam longint T_SMISR_FS = 100000000;   // blank in Table 146 (note 11): defined here
  localparam longint T_CMISR_FS = 100000000;   // blank in Table 146 (note 16): defined here
  localparam int PSH = (WPAR != 0) ? 4 * PL : 0;    // the write parity copy follows PL clocks after the data
  localparam logic [7:0] MR0V = 8'h04 | RDBI | (WDBI << 1) | (WPAR << 5);
  localparam int WSLOTS = 16 + PSH;
  int neg = NEG;
  bit neg_bad = 0;                       // an unknown +NEG id must fail, never pass silently
  initial begin int v; if ($value$plusargs("NEG=%d", v)) neg = v; end

  // ---- pins
  logic ck_t = 0, ck_c = 1, reset_n = 0, arfu = 0, apar = 1;
  logic [9:0] r = 10'b0000001010;
  logic [7:0] c = 8'b00000111;
  wire aerr;
  wire [63:0] dq;
  wire [7:0] dbi;
  wire [3:0] ecc, sev;
  wire [1:0] dpar, derr, rdqs_t, rdqs_c;
  logic [1:0] wdqs_t = 2'b00, wdqs_c = 2'b11;
  logic [63:0] dq_v = '0;
  logic [7:0] dbi_v = '0;
  logic [3:0] ecc_v = '0, sev_v = '0;
  logic [1:0] dpar_v = '0;
  logic [1:0] oe = 2'b00;                  // data pins driven by the controller, per DWORD
  logic [1:0] oep = 2'b00;                 // DPAR driven by the controller, per DWORD
  assign dq = {oe[1] ? dq_v[63:32] : 32'bz, oe[0] ? dq_v[31:0] : 32'bz};
  assign dbi = {oe[1] ? dbi_v[7:4] : 4'bz, oe[0] ? dbi_v[3:0] : 4'bz};
  assign ecc = {oe[1] ? ecc_v[3:2] : 2'bz, oe[0] ? ecc_v[1:0] : 2'bz};
  assign sev = {oe[1] ? sev_v[3:2] : 2'bz, oe[0] ? sev_v[1:0] : 2'bz};
  assign dpar = {oep[1] ? dpar_v[1] : 1'bz, oep[0] ? dpar_v[0] : 1'bz};
  wire cattrip;
  logic ra_w = 1'b0;
  wire [3:0] rd;
  logic wrck = 0, wrst_n = 0, wsi = 0, sel_wir = 0, cap_wr = 0, shf_wr = 0, upd_wr = 0;
  wire wso;

  hbm4_ch #(.FAST_RESET_FS(RESET_FS), .FAST_INIT3_FS(INIT3_FS)) dut (
    .CK_t(ck_t), .CK_c(ck_c), .RESET_n(reset_n), .R(r), .C(c), .APAR(apar), .ARFU(arfu),
    .DQ(dq), .DBI(dbi), .ECC(ecc), .DPAR(dpar), .WDQS_t(wdqs_t), .WDQS_c(wdqs_c), .RDQS_t(rdqs_t), .RDQS_c(rdqs_c),
    .SEV(sev), .AERR(aerr), .DERR(derr), .CATTRIP(cattrip), .TEMP_C(8'd255),
    .RA(ra_w), .RD(rd), .WRCK(wrck), .WRST_n(wrst_n), .WSI(wsi), .SelectWIR(sel_wir), .CaptureWR(cap_wr), .ShiftWR(shf_wr), .UpdateWR(upd_wr), .WSO(wso));

  // ---- bookkeeping
  int n_chk = 0, n_err = 0, n_rd = 0, n_wr = 0, n_port = 0, n_par = 0;
  task automatic check(input bit ok, input string what);
    n_chk = n_chk + 1;
    if (!ok) begin n_err = n_err + 1; $display("HBM4 LB CHECK FAILED: %s at %0t", what, $time); end
  endtask
  int n_derr = 0;
  int n_derr_par = 0;                     // DERR pulses before the duty cycle monitor scenario (parity errors only)
  always @(posedge derr[0] or posedge derr[1]) n_derr = n_derr + 1;

  // ---------------------------------------------------------------------------------------------------- reference engine (Figure 68, stage equations)
  // f(x) = X40 + X38 + X21 + X19 + 1: stage i takes stage i-1 (stage 0 takes the MSB), the stages of the terms X38, X21, X19 also XOR the MSB;
  // fn: 0 LFSR, 1 Register (the inputs), 2 MISR (both)
  function automatic logic [39:0] gstep40(input logic [39:0] s, input int fn, input logic [39:0] din);
    logic [39:0] n;
    logic msb, sh;
    msb = s[39];
    for (int i = 0; i < 40; i++) begin
      sh = (i == 0) ? msb : (s[i - 1] ^ ((i == 38 || i == 21 || i == 19) ? msb : 1'b0));
      n[i] = (fn == 0) ? sh : (fn == 1) ? din[i] : (sh ^ din[i]);
    end
    return n;
  endfunction
  // f(x) = X38 + X6 + X5 + X + 1
  function automatic logic [37:0] gstep38(input logic [37:0] s, input int fn, input logic [37:0] din);
    logic [37:0] n;
    logic msb, sh;
    msb = s[37];
    for (int i = 0; i < 38; i++) begin
      sh = (i == 0) ? msb : (s[i - 1] ^ ((i == 6 || i == 5 || i == 1) ? msb : 1'b0));
      n[i] = (fn == 0) ? sh : (fn == 1) ? din[i] : (sh ^ din[i]);
    end
    return n;
  endfunction

  // burst data of one DWORD: UI k
  typedef struct { logic [31:0] q [0:7]; logic [3:0] b [0:7]; logic [1:0] e [0:7]; logic [1:0] s [0:7]; logic [7:0] p; } burst_t;
  burst_t wb;                              // the burst the controller writes
  burst_t rb [0:1];                        // the bursts read back per DWORD (the last read of each)

  // the 40-bit input of byte `byt` for the UIs of group g (Table 116 order: signal j = DBI, DQ7 .. DQ0, ECC / SEV; bit 39 - 4 j - q)
  function automatic logic [39:0] byte_in(input burst_t x, input int g, input int byt);
    logic [39:0] v;
    int k;
    v = '0;
    for (int q = 0; q < 4; q++) begin
      k = 4 * g + q;
      v[39 - q] = x.b[k][byt];
      for (int j = 1; j <= 8; j++) v[39 - 4 * j - q] = x.q[k][8 * byt + (8 - j)];
      v[3 - q] = (byt < 2) ? x.e[k][byt] : x.s[k][byt - 2];
    end
    return v;
  endfunction
  // compare a read burst with the two expected registers of a byte (UI 0-3 from e0, UI 4-7 from e1)
  function automatic bit byte_match(input burst_t x, input int byt, input logic [39:0] e0, input logic [39:0] e1);
    return byte_in(x, 0, byt) === e0 && byte_in(x, 1, byt) === e1;
  endfunction
  // a sticky read: every UI of the burst carries the sticky bit of each signal; sticky layout of Table 123 (bit 9 DBI, 8 .. 1 DQ7 .. DQ0, 0 ECC / SEV)
  function automatic bit sticky_match(input burst_t x, input int byt, input logic [9:0] st);
    bit ok;
    ok = 1;
    for (int k = 0; k < 8; k++) begin
      ok = ok && (x.b[k][byt] === st[9]);
      for (int d = 0; d < 8; d++) ok = ok && (x.q[k][8 * byt + d] === st[1 + d]);
      ok = ok && (((byt < 2) ? x.e[k][byt] : x.s[k][byt - 2]) === st[0]);
    end
    return ok;
  endfunction

  // ---------------------------------------------------------------------------------------------------- pin level driver
  longint t_edge = 0, t_wfall = 0, t_last_sample = 0;
  int hcn = 0;                              // half cycles generated
  logic [9:0] rnop = 10'b0000001111;
  task automatic half(input logic [9:0] rv, input logic [7:0] cv, input logic av);
    r = rv; c = cv; arfu = av; apar = ^{rv, cv, av};
    #(TCK / 4);
    ck_t = ~ck_t; ck_c = ~ck_c;
    t_edge = $time;
    hcn = hcn + 1;
    #(TCK / 2 - TCK / 4);
  endtask
  task automatic idle(input int n);
    for (int i = 0; i < n; i++) half(rnop, 8'b00000111, 1'b0);
  endtask
  task automatic rise_align();
    if (hcn % 2 == 1) half(rnop, 8'b00000111, 1'b0);    // the next edge must be a rising one
  endtask
  function automatic logic [7:0] cc1(input logic wr, input logic ap, input int pc, input int sid, input int ba);
    logic [1:0] s;
    logic [3:0] b;
    s = sid[1:0];
    b = ba[3:0];
    return {b[0], s[1], s[0], pc[0], ap, ~wr, 1'b0, 1'b1};
  endfunction
  function automatic logic [7:0] cc2(input int ba, input int col);
    logic [3:0] b;
    logic [4:0] cl;
    b = ba[3:0];
    cl = col[4:0];
    return {cl, b[3:1]};
  endfunction
  function automatic logic [7:0] mrs1(input int ma, input logic [7:0] op);
    logic [4:0] m;
    m = ma[4:0];
    return {m[0], op[7], op[6], op[5], m[4], 3'b000};
  endfunction
  function automatic logic [7:0] mrs2(input int ma, input logic [7:0] op);
    logic [4:0] m;
    m = ma[4:0];
    return {op[4:0], m[3:1]};
  endfunction
  task automatic do_mrs(input int ma, input logic [7:0] op);
    rise_align();
    half(rnop, mrs1(ma, op), 1'b0);
    half(rnop, mrs2(ma, op), 1'b0);
  endtask
  task automatic pd_enter();
    rise_align();
    for (int h = 0; h < 2 * ((T_TCPDED + 1) / 2); h++) half(10'b0000001010, 8'b00000111, 1'b0);
    rnop = 10'b0000001010;
  endtask
  task automatic pd_exit();
    rise_align();
    half(10'b0000001111, 8'b00000111, 1'b0);
    rnop = 10'b0000001111;
    half(rnop, 8'b00000111, 1'b0);
  endtask
  task automatic refab_both();
    for (int pc = 0; pc < 2; pc++) begin
      rise_align();
      half({5'b0, 1'b1, pc[0], 1'b0, 2'b11}, 8'b00000111, 1'b0);
      half(rnop, 8'b00000111, 1'b0);
      idle(T_TRFCAB + 4);
    end
  endtask

  // a write burst of `wb` to DWORD pc: the WR column command, WDQS and the data after WL; `badpar` flips the parity of UI 3
  task automatic wr_burst(input int pc, input bit badpar);
    rise_align();
    fork
      begin
        half(rnop, cc1(1'b1, 1'b0, pc, 0, 0), 1'b0);
        half(rnop, cc2(0, 0), 1'b0);
        idle(GAPH);
      end
      begin
        longint n0;
        n0 = $time + TCK / 4 + P_WL * TCK;                 // the first data beat is sampled at the WDQS edge of n0 (+ tWDQS2DQ_I)
        t_last_sample = n0 + 7 * UI + P_WDQS2DQ_I_FS;
        #(n0 - 8 * UI - $time);
        for (int s = 0; s < 20 + PSH; s++) begin           // 8 preamble edges, 8 data edges, 4 postamble edges (+ the parity copy)
          if (s > 0) #(UI);
          wdqs_t[pc] = (s % 2 == 0); wdqs_c[pc] = (s % 2 != 0);
        end
      end
      begin
        longint n0;
        n0 = $time + TCK / 4 + P_WL * TCK;
        #(n0 + P_WDQS2DQ_I_FS - UI / 2 - $time);
        oe[pc] = 1;
        for (int k = 0; k < 8; k++) begin
          dq_v[32 * pc +: 32] = wb.q[k]; dbi_v[4 * pc +: 4] = wb.b[k]; ecc_v[2 * pc +: 2] = wb.e[k]; sev_v[2 * pc +: 2] = wb.s[k];
          #(UI);
        end
        oe[pc] = 0;
      end
      begin
        longint a3;
        // DPAR: PL clocks after the data (only with write parity enabled)
        if (WPAR != 0) begin
          a3 = $time + TCK / 4 + P_WL * TCK;
          #(a3 + P_WDQS2DQ_I_FS + PSH * UI - UI / 2 - $time);
          oep[pc] = 1;
          for (int k = 0; k < 8; k++) begin
            dpar_v[pc] = wb.p[k] ^ ((badpar && k == 3) ? 1'b1 : 1'b0);
            #(UI);
          end
          oep[pc] = 0;
        end
      end
    join
    n_wr = n_wr + 1;
    if (badpar && WPAR != 0) n_par = n_par + 1;
  endtask
  // a read burst from DWORD pc into rb[pc]: the controller drives WDQS, the data come RL after the command
  task automatic rd_burst(input int pc, input bit ap);
    rise_align();
    fork
      begin
        half(rnop, cc1(1'b0, ap, pc, 0, 0), 1'b0);
        half(rnop, cc2(0, 0), 1'b0);
        idle(GAPH);
      end
      begin
        longint t0;
        t0 = $time + TCK / 4 + P_RL * TCK;                  // the first read beat
        #(t0 - 32 * UI - $time);
        for (int s = 0; s < 48; s++) begin                  // 16 preamble pulses before, 4 after (the controller supplies WDQS)
          if (s > 0) #(UI);
          wdqs_t[pc] = (s % 2 == 0); wdqs_c[pc] = (s % 2 != 0);
        end
      end
      begin
        longint t0;
        t0 = $time + TCK / 4 + P_RL * TCK;
        #(t0 + UI / 2 - $time);
        for (int k = 0; k < 8; k++) begin
          rb[pc].q[k] = dq[32 * pc +: 32]; rb[pc].b[k] = dbi[4 * pc +: 4]; rb[pc].e[k] = ecc[2 * pc +: 2]; rb[pc].s[k] = sev[2 * pc +: 2];
          rb[pc].p[k] = dpar[pc];
          #(UI);
        end
      end
    join
    n_rd = n_rd + 1;
  endtask

  // ---------------------------------------------------------------------------------------------------- IEEE 1500 port (WIR = {channel select [12:8], instruction [7:0]})
  task automatic wcycle(input bit sel, input bit cap, input bit sh, input bit upd, input bit wsiv, output logic wsov);
    sel_wir = sel; cap_wr = cap; shf_wr = sh; wsi = wsiv;
    #(HP - 1000000);
    wrck = 1;
    #(HP / 2); upd_wr = upd; #(HP - HP / 2);
    wrck = 0;
    t_wfall = $time;
    #1000000; wsov = wso; upd_wr = 0; cap_wr = 0; shf_wr = 0;
  endtask
  task automatic wir_load(input logic [13:0] v);
    logic d;
    for (int i = 0; i < 14; i++) wcycle(1, 0, 1, 0, v[i], d);
    wcycle(1, 0, 0, 1, 0, d);
  endtask
  task automatic wdr_x(input int len, input logic [319:0] wv, input bit cap, input bit upd, output logic [319:0] rv);
    logic d, o;
    rv = '0;
    if (cap) begin wcycle(0, 1, 0, 0, 0, o); rv[0] = o; end
    for (int k = 1; k <= len; k++) begin wcycle(0, 0, 1, 0, wv[k - 1], o); if (cap && k < len) rv[k] = o; end
    if (upd) wcycle(0, 0, 0, 1, 0, d);
    n_port = n_port + 1;
  endtask
  task automatic port_reset();
    wrst_n = 0;
    #(150000000);
    wrst_n = 1;
    #(3 * 2 * HP + 100000000);
  endtask

  // ---------------------------------------------------------------------------------------------------- scenario helpers
  logic [39:0] mreg [0:1][0:3];             // the reference DWORD registers
  logic [37:0] areg;                        // the reference AWORD register
  logic [18:0] asticky;                     // bit 18 = R1 ... bit 0 = C0
  logic [9:0] sticky [0:1][0:3];
  localparam logic [39:0] DW_PRESET = 40'hAAAAAAAAAA;
  localparam logic [37:0] AW_PRESET = 38'h2AAAAAAAAA;
  function automatic logic [7:0] mr7(input int ctl, input bit mux);
    logic [7:0] v;
    v = 8'h01;
    v[5:3] = ctl[2:0];
    v[1] = mux;
    return v;
  endfunction
  task automatic preset_ref();
    for (int d = 0; d < 2; d++) for (int b = 0; b < 4; b++) begin mreg[d][b] = DW_PRESET; sticky[d][b] = '0; end
  endtask
  // a loopback session: MR7 (loopback enable, control code), PDE
  task automatic lb_enter(input logic [7:0] m7);
    refab_both();
    do_mrs(7, mr7(0, 0));                 // enable with the Preset code (registers preset, sticky bits cleared)
    idle(2 * ((T_TMOD > T_TMOD ? T_TMOD : T_TMOD) + 4) / 2);
    pd_enter();
    idle(8);
    if (m7 != mr7(0, 0)) begin
      do_mrs(7, m7);                      // the mode, in power-down (MR7 and MR15 MRS are allowed there)
      idle(T_TMOD + 8);
    end
  endtask
  task automatic lb_leave();
    idle(2 * T_TCKPDX + 8);              // the port may have stopped CK: tCKPDX valid clocks before the exit
    pd_exit();
    idle(T_TXP + 4);
    do_mrs(7, 8'h00);
    idle(T_TMOD + 4);
  endtask
  task automatic rand_burst(input int seed);
    logic [31:0] x;
    x = seed * 32'h9e3779b9 + 1;
    for (int k = 0; k < 8; k++) begin
      x = x * 32'h41c64e6d + 32'h3039;
      wb.q[k] = x ^ (x << 7);
      x = x * 32'h41c64e6d + 32'h3039;
      wb.b[k] = x[11:8]; wb.e[k] = x[13:12]; wb.s[k] = x[15:14];
      wb.p[k] = (^{wb.q[k], (WDBI != 0) ? wb.b[k] : 4'b0, (MD != 0) ? wb.e[k] : 2'b0});   // even parity over DQ, DBI and ECC (when enabled) and DPAR
    end
  endtask
  task automatic expect_read(input int pc, input logic [39:0] e0 [0:3], input logic [39:0] e1 [0:3], input string what);
    for (int b = 0; b < 4; b++) check(byte_match(rb[pc], b, e0[b], e1[b]), {what, ": byte data"});
    for (int k = 0; k < 8; k++) check(rb[pc].p[k] === rb[pc].q[k][2], {what, ": DPAR = DQ2"});
  endtask

  // ---------------------------------------------------------------------------------------------------- DWORD scenarios
  logic [39:0] e0 [0:3], e1 [0:3];
  logic [319:0] pr, pw;
  task automatic dword_port_check(input string what);
    // DWORD_MISR: the registers of both DWORDs (Table 116) against the reference
    wir_load({6'h3f, 8'h09});
    wdr_x(320, 320'h0, 1, 0, pr);
    for (int d = 0; d < 2; d++) for (int b = 0; b < 4; b++) check(pr[160 * d + 40 * b +: 40] === mreg[d][b], {what, ": DWORD_MISR register"});
  endtask
  task automatic sticky_port_check(input string what);
    wir_load({6'h3f, 8'h11});
    wdr_x(99, 99'h0, 1, 0, pr);
    for (int b = 0; b < 4; b++) begin
      check(pr[10 * b +: 10] === sticky[0][b], {what, ": READ_LFSR_COMPARE_STICKY DWORD0"});
      check(pr[59 + 10 * b +: 10] === sticky[1][b], {what, ": READ_LFSR_COMPARE_STICKY DWORD1"});
    end
  endtask

  task automatic sc_preset();
    preset_ref();
    lb_enter(mr7(0, 0));
    for (int pc = 0; pc < 2; pc++) begin
      rd_burst(pc, 0);
      for (int b = 0; b < 4; b++) begin e0[b] = DW_PRESET; e1[b] = DW_PRESET; end
      expect_read(pc, e0, e1, "preset read");
    end
    lb_leave();
  endtask

  task automatic sc_register();
    preset_ref();
    lb_enter(mr7(2, 0));
    rand_burst(3);
    wr_burst(1, 0);
    for (int b = 0; b < 4; b++) mreg[1][b] = byte_in(wb, 1, b);       // the second half (UI 4-7) of the last write
    rd_burst(1, 0);
    for (int b = 0; b < 4; b++) begin e0[b] = mreg[1][b]; e1[b] = mreg[1][b]; end
    expect_read(1, e0, e1, "register read");
    rd_burst(0, 0);
    for (int b = 0; b < 4; b++) begin e0[b] = DW_PRESET; e1[b] = DW_PRESET; end
    expect_read(0, e0, e1, "untouched register read");
    lb_leave();
  endtask

  task automatic sc_misr();
    preset_ref();
    lb_enter(mr7(3, 0));
    for (int n = 0; n < 6; n++) begin
      rand_burst(40 + n);
      wr_burst(0, (WPAR != 0) && n == 4);        // one burst with a parity error: the device reports it on DERR and still captures the data
      for (int g = 0; g < 2; g++) for (int b = 0; b < 4; b++) mreg[0][b] = gstep40(mreg[0][b], 2, byte_in(wb, g, b));
    end
    rd_burst(0, 0);
    for (int b = 0; b < 4; b++) begin e0[b] = mreg[0][b]; e1[b] = mreg[0][b]; end
    expect_read(0, e0, e1, "MISR read");
    idle(400);
    dword_port_check("MISR");
    lb_leave();
  endtask

  task automatic sc_lfsr();
    logic [39:0] seed [0:1][0:3];
    preset_ref();
    lb_enter(mr7(1, 0));
    for (int n = 0; n < 4; n++) begin
      rd_burst(n % 2, 0);
      for (int b = 0; b < 4; b++) begin
        e0[b] = mreg[n % 2][b];
        e1[b] = gstep40(e0[b], 0, 40'b0);
        mreg[n % 2][b] = gstep40(e1[b], 0, 40'b0);
      end
      expect_read(n % 2, e0, e1, "LFSR read");
    end
    // an alternate seed through DWORD_MISR (UpdateWR loads the shift stage): the LFSR continues from it
    for (int d = 0; d < 2; d++) for (int b = 0; b < 4; b++) begin
      seed[d][b] = 40'h1234567890 + 40'h1111 * (4 * d + b);
      pw[160 * d + 40 * b +: 40] = seed[d][b];
      mreg[d][b] = seed[d][b];
    end
    wir_load({6'h3f, 8'h09});
    wdr_x(320, pw, 0, 1, pr);
    dword_port_check("seeded");
    rd_burst(1, 0);
    for (int b = 0; b < 4; b++) begin
      e0[b] = mreg[1][b];
      e1[b] = gstep40(e0[b], 0, 40'b0);
      mreg[1][b] = gstep40(e1[b], 0, 40'b0);
    end
    expect_read(1, e0, e1, "LFSR read from the seed");
    lb_leave();
  endtask

  // the controller side LFSR generator fills `wb` from mreg[pc] (UI 0-3 = the state, UI 4-7 = the next state); `flip_ui` >= 0 inverts DQ `flip_bit` of that UI
  task automatic lfsr_burst(input int pc, input int flip_ui, input int flip_bit);
    for (int g = 0; g < 2; g++) begin
      for (int b = 0; b < 4; b++) begin
        for (int q = 0; q < 4; q++) begin
          int k;
          k = 4 * g + q;
          wb.b[k][b] = mreg[pc][b][39 - q];
          for (int j = 1; j <= 8; j++) wb.q[k][8 * b + (8 - j)] = mreg[pc][b][39 - 4 * j - q];
          if (b < 2) wb.e[k][b] = mreg[pc][b][3 - q]; else wb.s[k][b - 2] = mreg[pc][b][3 - q];
        end
        mreg[pc][b] = gstep40(mreg[pc][b], 0, 40'b0);
      end
    end
    for (int k = 0; k < 8; k++) wb.p[k] = (^{wb.q[k], (WDBI != 0) ? wb.b[k] : 4'b0, (MD != 0) ? wb.e[k] : 2'b0});
    if (flip_ui >= 0) begin
      wb.q[flip_ui][flip_bit] = ~wb.q[flip_ui][flip_bit];
      wb.p[flip_ui] = ~wb.p[flip_ui];
      sticky[pc][flip_bit / 8][1 + flip_bit % 8] = 1'b1;
    end
  endtask
  task automatic sc_compare();
    preset_ref();
    lb_enter(mr7(4, 0));
    lfsr_burst(0, -1, 0);
    wr_burst(0, 0);
    lfsr_burst(0, 2, 13);          // DQ13 (byte 1, DQ5) fails in UI 2
    wr_burst(0, 0);
    lfsr_burst(0, -1, 0);
    wr_burst(0, 0);
    lfsr_burst(1, 5, 30);          // DWORD1 (PC1): DQ30 (byte 3, DQ6) fails in UI 5
    wr_burst(1, 0);
    idle(400);
    sticky_port_check("compare");
    do_mrs(7, mr7(4, 1));          // read the sticky bits through the data pins (OP1)
    idle(T_TMOD + 4);
    for (int pc = 0; pc < 2; pc++) begin
      rd_burst(pc, 0);
      for (int b = 0; b < 4; b++) check(sticky_match(rb[pc], b, sticky[pc][b]), "sticky read through the data pins");
    end
    // MR7 Preset clears the sticky bits
    do_mrs(7, mr7(0, 0));
    idle(T_TMOD + 4);
    for (int d = 0; d < 2; d++) for (int b = 0; b < 4; b++) sticky[d][b] = '0;
    idle(400);
    sticky_port_check("preset clears the sticky bits");
    lb_leave();
  endtask

  // ---------------------------------------------------------------------------------------------------- AWORD scenarios
  // signal j of the AWORD register order (R1 R2 R3 R0 R4 .. R9 ARFU C7 .. C0) <- the beat pins
  function automatic logic abit(input logic [9:0] rv, input logic [7:0] cv, input logic av, input int j);
    int ri [0:9];
    ri = '{1, 2, 3, 0, 4, 5, 6, 7, 8, 9};
    if (j < 10) return rv[ri[j]];
    if (j == 10) return av;
    return cv[7 - (j - 11)];
  endfunction
  logic [9:0] bt_r [0:63];
  logic [7:0] bt_c [0:63];
  logic bt_a [0:63];
  int n_beats;
  task automatic aword_cfg(input logic [7:0] v);
    logic [319:0] d;
    wir_load({6'h3f, 8'h0d});
    pw = '0; pw[7:0] = v;
    wdr_x(8, pw, 0, 1, d);
  endtask
  task automatic aword_enter();
    refab_both();
    pd_enter();
    idle(2 * T_TCKPDE + 8);
    if (hcn % 2 == 1) half(10'b0000001010, 8'b00000111, 1'b0);     // CK stops LOW
  endtask
  task automatic aword_leave();
    aword_cfg(8'h00);
    idle(2 * T_TCKPDX + 8);
    pd_exit();
    idle(T_TXP + 4);
  endtask
  // send the beats bt_* (an even number: rising + falling per cycle)
  task automatic aword_send();
    for (int i = 0; i < n_beats; i++) half(bt_r[i], bt_c[i], bt_a[i]);
  endtask
  task automatic aword_ref(input int fn, input bit filter);
    logic [37:0] din;
    for (int i = 0; i < n_beats / 2; i++) begin
      for (int j = 0; j < 19; j++) begin
        din[37 - 2 * j] = abit(bt_r[2 * i], bt_c[2 * i], bt_a[2 * i], j);
        din[36 - 2 * j] = abit(bt_r[2 * i + 1], bt_c[2 * i + 1], bt_a[2 * i + 1], j);
      end
      if (!(i == 0 && filter)) areg = gstep38(areg, fn, din);
    end
  endtask
  task automatic rand_beats(input int n, input int seed);
    logic [31:0] x;
    x = seed * 32'h9e3779b9 + 7;
    n_beats = n;
    for (int i = 0; i < n; i++) begin
      x = x * 32'h41c64e6d + 32'h3039;
      bt_r[i] = x[24:15]; bt_c[i] = x[14:7]; bt_a[i] = x[3];
    end
  endtask
  task automatic aword_read_check(input string what);
    wir_load({6'h3f, 8'h0a});
    wdr_x(38, 320'h0, 1, 0, pr);
    check(pr[37:0] === areg, {what, ": AWORD_MISR"});
  endtask
  task automatic sc_aword_misr();
    aword_enter();
    port_reset();
    aword_cfg(8'b00000100);                 // ENABLE, Preset (arms the first cycle filter)
    areg = AW_PRESET;
    aword_read_check("AWORD preset");       // the register shows the preset
    aword_cfg(8'b00000111);                 // MISR mode
    #(T_CMISR_FS + 50000000);
    rand_beats(12, 5);
    aword_send();
    aword_ref(2, 1);
    #(T_SMISR_FS + 50000000);
    aword_read_check("AWORD MISR");
    aword_cfg(8'b00000100);                 // Preset again, then Register mode: the last cycle stays
    areg = AW_PRESET;
    aword_cfg(8'b00000110);
    #(T_CMISR_FS + 50000000);
    rand_beats(8, 9);
    aword_send();
    aword_ref(1, 1);
    #(T_SMISR_FS + 50000000);
    aword_read_check("AWORD register");
    aword_leave();
  endtask
  task automatic sc_aword_compare();
    logic [37:0] st;
    aword_enter();
    port_reset();
    aword_cfg(8'b00000100);
    aword_cfg(8'b00000101);                 // LFSR compare
    #(T_CMISR_FS + 50000000);
    st = AW_PRESET;
    asticky = '0;
    n_beats = 12;
    bt_r[0] = 10'h155; bt_c[0] = 8'h0f; bt_a[0] = 0; bt_r[1] = 10'h2aa; bt_c[1] = 8'hf0; bt_a[1] = 1;   // the filtered first cycle: anything
    for (int i = 1; i < 6; i++) begin
      for (int h = 0; h < 2; h++) begin
        logic [9:0] rv;
        logic [7:0] cv;
        logic av;
        rv = '0; cv = '0; av = 0;
        for (int j = 0; j < 19; j++) begin
          logic bit_;
          bit_ = st[37 - 2 * j - h];
          if (j < 4) rv[(j == 0) ? 1 : (j == 1) ? 2 : (j == 2) ? 3 : 0] = bit_;
          else if (j < 10) rv[j] = bit_;
          else if (j == 10) av = bit_;
          else cv[7 - (j - 11)] = bit_;
        end
        bt_r[2 * i + h] = rv; bt_c[2 * i + h] = cv; bt_a[2 * i + h] = av;
      end
      st = gstep38(st, 0, 38'b0);
    end
    bt_c[2 * 3 + 1][3] = ~bt_c[2 * 3 + 1][3];      // C3 fails in the fourth cycle
    asticky[18 - 15] = 1'b1;                        // signal 15 = C3 (11 + (7 - 3) = 15)
    aword_send();
    #(T_SMISR_FS + 50000000);
    wir_load({6'h3f, 8'h11});
    wdr_x(99, 99'h0, 1, 0, pr);
    for (int j = 0; j < 19; j++) check(pr[58 - j] === asticky[18 - j], "AWORD sticky bit");
    aword_leave();
  endtask


  // ---------------------------------------------------------------------------------------------------- DCA / DCM (JESD270-4A §6.11)
  localparam longint U = 1000;                              // time unit of this testbench in ps
  localparam longint T_DCMM = 1000000 * U;
  localparam int DCM_HYST = 8;                         // tenths of a percent of early switching of the monitor (HBM4 no flip: Table 76 reproduction)
  localparam int DCM_PER = 1000 * U;                         // WDQS period of the monitor input (HBM4 counts pulses narrower than tCK)
  function automatic int dca_step(input logic [3:0] code);
    if (code == 0) return 0;
    if (code < 8) return -int'(code);
    if (code == 8) return 0;
    return int'(code) - 8;
  endfunction
  task automatic wdqs_train(input int pc, input longint hi, input longint tend);
    while ($time < tend) begin
      wdqs_t[pc] = 1; wdqs_c[pc] = 0;
      #(hi);
      wdqs_t[pc] = 0; wdqs_c[pc] = 1;
      #(DCM_PER - hi);
    end
  endtask
  // one measurement: DCA codes `mr11`, WDQS duty cycles hi0 / hi1 (ps units / 2000 ps period); checks DERR after tDCMM against the duty cycle plus the DCA steps
  task automatic dcm_measure(input logic [7:0] mr11, input int d0, input int d1);   // d0 / d1: WDQS duty cycles in tenths of a percent
    longint t_en;
    logic [1:0] r;
    int e0, e1;
    do_mrs(11, mr11);
    idle(2 * T_TMRD + 8);
    do_mrs(6, 8'h52);
    t_en = t_edge ;
    fork
      wdqs_train(0, d0 * U, t_en + T_DCMM + 150000 * U);
      wdqs_train(1, d1 * U, t_en + T_DCMM + 150000 * U);
      idle(2 * ((T_DCMM + 300000 * U) / TCK));
      begin
        #(t_en + T_DCMM - 100000 * U - $time);
        check(derr === 2'b00, "DERR stays low before tDCMM");
        #(150000 * U);
        r = derr;
      end
    join
    e0 = (d0 + 5 * dca_step(mr11[3:0]) + DCM_HYST >= 500);
    e1 = (d1 + 5 * dca_step(mr11[7:4]) + DCM_HYST >= 500);
    check(r === {e1[0], e0[0]}, "DERR carries the WDQS duty cycle plus the DCA step after tDCMM (Table 65)");
    do_mrs(6, 8'h12);
    idle(T_TMOD + 8);
    check(derr === 2'b00, "DERR returns to its default state after tMOD");
    do_mrs(11, 8'h00);
    idle(2 * T_TMRD + 8);
  endtask
  task automatic sc_dcm();
    refab_both();
    dcm_measure(8'h19, 495, 505);      // PC0 49.5 % + 1 step, PC1 50.5 % - 1 step: both 50.0 %
    dcm_measure(8'h20, 495, 505);      // PC0 49.5 %, PC1 50.5 % - 2 steps
    dcm_measure(8'h00, 500, 500);     // both 50.0 %
    dcm_measure(8'hf7, 500, 500);     // PC0 - 7 steps, PC1 + 7 steps
  endtask

  // ---------------------------------------------------------------------------------------------------- negatives (one deliberate step each)
  task automatic neg_run();
    case (neg)
      301: begin lb_enter(mr7(1, 0)); rise_align(); half(rnop, cc1(1'b0, 1'b1, 0, 0, 0), 1'b0); half(rnop, cc2(0, 0), 1'b0); idle(GAPH); lb_leave(); end   // RDA in a loopback mode
      302: begin lb_enter(mr7(1, 0)); do_mrs(3, MR3); idle(GAPH); lb_leave(); end                                                                   // MRS to MR3 in a loopback mode
      303: begin   // AWORD enabled while MR7 enables the DWORD loopback
        refab_both(); do_mrs(7, mr7(0, 0)); idle(T_TMOD + 8); pd_enter(); idle(2 * T_TCKPDE + 8);
        if (hcn % 2 == 1) half(10'b0000001010, 8'b00000111, 1'b0);
        port_reset(); aword_cfg(8'b00000100); aword_cfg(8'h00);
        idle(2 * T_TCKPDX + 8); pd_exit(); idle(T_TXP + 4); do_mrs(7, 8'h00); idle(T_TMOD + 4);
      end
      304: begin   // AWORD enabled in normal operation (CK keeps running next to the port)
        refab_both();
        fork
          begin aword_cfg(8'b00000100); aword_cfg(8'h00); end
          idle(5000);
        join
      end
      305: begin   // DWORD_MISR captured tSMISR - 1 ps after the last data sample of a write
        longint tgt;
        logic dd;
        lb_enter(mr7(3, 0)); port_reset(); wir_load({6'h3f, 8'h09});
        rand_burst(7); wr_burst(0, 0);
        tgt = t_last_sample + T_SMISR_FS - 1;
        #(tgt - (HP - 1000000) - $time);
        wcycle(0, 1, 0, 0, 0, dd);
        lb_leave();
      end
      306: begin   // the first CK edge tCMISR - 1 ps after the AWORD_MISR_CONFIG update
        longint tgt;
        aword_enter(); port_reset(); wir_load({6'h3f, 8'h0d});
        pw = '0; pw[7:0] = 8'b00000100;
        wdr_x(8, pw, 0, 1, pr);
        tgt = t_wfall + T_CMISR_FS - 1;
        #(tgt - TCK / 4 - $time);
        rand_beats(4, 3);
        aword_send();
        aword_leave();
      end
      308: begin refab_both(); do_mrs(6, 8'h52); idle(2 * T_TMRD + 8); do_mrs(6, 8'h12); idle(T_TMOD + 8); end     // the DCM disabled before tDCMM
      309: begin   // ACT and PRE while the duty cycle monitor is on
        refab_both();
        do_mrs(6, 8'h52); idle(T_TMOD + 8);
        rise_align(); half({4'd0, 2'd0, 1'b0, 3'b110}, 8'b00000111, 1'b0); half(10'b0000000011, 8'b00000111, 1'b0); half(10'b0000000011, 8'b00000111, 1'b0);
        idle(T_TRAS + 8);
        rise_align(); half({4'd0, 2'd0, 1'b0, 3'b001}, 8'b00000111, 1'b0); half(rnop, 8'b00000111, 1'b0);
        idle(2 * ((T_DCMM + 100000 * U) / TCK));
        do_mrs(6, 8'h12); idle(T_TMOD + 8);
      end
      310: begin refab_both(); do_mrs(11, 8'h01); idle(2 * T_TMRD + 8); do_mrs(11, 8'h00); idle(T_TMOD + 8); end   // a DCA code at a clock below fCKDCA (build at the lowest data rate)
      307: begin lb_enter(mr7(3, 0)); rand_burst(2); wr_burst(0, 0); lb_leave(); end      // write parity on without WDBI and ECC in a loopback mode (build with -G WPAR=1 -G WDBI=0 -G MD=0)
      default: neg_bad = 1;
    endcase
  endtask

  // ---------------------------------------------------------------------------------------------------- main
  initial begin : main
    #(RESET_FS);
    reset_n = 1;
    #(2 * TCK);
    for (int i = 0; i < 12; i++) half(10'b0000001010, 8'b00000111, 1'b0);
    port_reset();                       // the port is released while CK is stopped (the instruction register is BYPASS)
    #(INIT3_FS);
    for (int i = 0; i < 24; i++) half(10'b0000001010, 8'b00000111, 1'b0);
    rise_align();
    rnop = 10'b0000001111;
    half(rnop, 8'b00000111, 1'b0);
    idle(2 * ((200000000 + TCK - 1) / TCK + 8));
    begin
      automatic int mr_list [0:6] = '{1, 2, 3, 4, 5, 0, 9};
      automatic logic [7:0] mr_val [0:6] = '{(PL << 5) | MR1, MR2, MR3, MR4, MR5, MR0V, MD};
      for (int i = 0; i < 7; i++) begin do_mrs(mr_list[i], mr_val[i]); idle(2 * T_TMRD + 8); end
      idle(2 * T_TMOD + 40);
    end
    if (neg != 0) begin
      neg_run();
    end else begin
      sc_preset();
      sc_register();
      sc_misr();
      sc_lfsr();
      sc_compare();
      sc_aword_misr();
      sc_aword_compare();
      n_derr_par = n_derr;
      sc_dcm();
    end
    idle(80);
    #1000;
    if (neg != 0) $display("HBM4 neg-applied %0d", neg);
    if (n_err == 0 && n_derr_par == n_par && !neg_bad) $display("HBM4: PASS (%0d checks, %0d reads, %0d writes, %0d port transfers)", n_chk, n_rd, n_wr, n_port);
    else $display("HBM4: FAIL (%0d check errors, %0d DERR pulses for %0d injected parity errors)", n_err, n_derr, n_par);
    if (neg_bad) $display("HBM4: FAIL (unknown NEG id %0d)", neg);
    $display("HBM4 BFM EXPECTED-DETECTIONS: CA_PARITY 0 DATA_PARITY %0d", n_par);
    $finish;
  end
  initial begin
    #(MAXFS);
    $display("HBM4: FAIL (timeout at %0t)", $time);
    $finish;
  end
endmodule
