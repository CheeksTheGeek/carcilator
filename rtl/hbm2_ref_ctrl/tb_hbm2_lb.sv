// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E-HBM2 loopback testbench (JESD235D 6.9, 13.2.3.10 - 13.2.3.18): a small controller drives one HBM2 channel (module `hbm2_ch`, crate hbm2-carc, pseudo channel mode) through the
// DWORD loopback modes (MR7: preset, register, MISR, LFSR, LFSR compare, the read mux sources MISR registers / Rx path sampler / sticky bits) inside precharge power-down, MISR_MASK, and the AWORD
// modes (AWORD_MISR_CONFIG, CK stopped, CKE as an SDR data signal), and reads every register back through the data pins and through the IEEE 1500 instructions DWORD_MISR, AWORD_MISR and
// READ_LFSR_COMPARE_STICKY. The reference registers are computed here from the stage equations of Figure 84 (not from the model's code). Prints
//   HBM2: PASS (...)   or   HBM2: FAIL ...
// and the device prints `HBM2 VIOLATIONS: <n>` at the end. +NEG=<n> (301 - 306, tools/hbm2/run_all.sh) performs one deliberate one-step violation instead.
`timescale 1ps/1ps
module tb;
`include "hbm2_params.svh"
  parameter int NEG = 0;
  parameter int RESET_PS = 2000000;
  parameter int INIT3_PS = 2000000;
  parameter longint MAXPS = 2000000000;
  parameter int HP = 12000;               // WRCK half period (ps)
  localparam int TCK = P_TCK_PS;
  localparam int GAPC = 40;               // clocks between loopback commands
  localparam longint T_SMISR_PS = 100000; // blank in Table 105 note 11: defined here
  localparam longint T_CMISR_PS = 100000; // Table 105 note 16 (defined here in the timing table)
  int neg = NEG;
  initial begin int v; if ($value$plusargs("NEG=%d", v)) neg = v; end
  bit neg_bad = 0;

  // ---- pins
  logic ck_t = 0, ck_c = 1, cke = 0, reset_n = 0;
  logic [6:0] r = 7'b0000111;
  logic [8:0] c = 9'b000000111;
  logic [3:0] wdqs_t = 4'b0000, wdqs_c = 4'b1111;
  logic [127:0] dq_v = '0;
  logic [15:0] dm_v = '0, dbi_v = '0;
  logic [3:0] par_v = '0;
  logic [1:0] oe = 2'b00;                  // data pins driven by the controller, per pseudo channel
  wire [127:0] dq;
  wire [15:0] dm, dbi;
  wire [3:0] par, rdqs_t, rdqs_c, derr;
  wire [7:0] rd;
  wire [2:0] temp;
  wire aerr, cattrip, wso;
  assign dq = {oe[1] ? dq_v[127:64] : 64'bz, oe[0] ? dq_v[63:0] : 64'bz};
  assign dm = {oe[1] ? dm_v[15:8] : 8'bz, oe[0] ? dm_v[7:0] : 8'bz};
  assign dbi = {oe[1] ? dbi_v[15:8] : 8'bz, oe[0] ? dbi_v[7:0] : 8'bz};
  assign par = {oe[1] ? par_v[3:2] : 2'bz, oe[0] ? par_v[1:0] : 2'bz};
  logic wrck = 0, wrst_n = 0, wsi = 0, sel_wir = 0, cap_wr = 0, shf_wr = 0, upd_wr = 0;

  hbm2_ch #(.FAST_RESET_PS(RESET_PS), .FAST_TINIT3_PS(INIT3_PS)) dut (
    .CK_t(ck_t), .CK_c(ck_c), .CKE(cke), .RESET_n(reset_n), .R(r), .C(c), .RR(1'b0), .RC(1'b0),
    .DQ(dq), .DM(dm), .DBI(dbi), .PAR(par), .RD(rd), .WDQS_t(wdqs_t), .WDQS_c(wdqs_c), .RDQS_t(rdqs_t), .RDQS_c(rdqs_c),
    .AERR(aerr), .DERR(derr), .TEMP(temp), .CATTRIP(cattrip),
    .WRCK(wrck), .WRST_n(wrst_n), .WSI(wsi), .SelectWIR(sel_wir), .ShiftWR(shf_wr), .CaptureWR(cap_wr), .UpdateWR(upd_wr), .WSO(wso), .TEMP_C(8'd255));

  // ---- bookkeeping
  int n_chk = 0, n_err = 0, n_rd = 0, n_wr = 0, n_port = 0;
  task automatic check(input bit ok, input string what);
    n_chk = n_chk + 1;
    if (!ok) begin n_err = n_err + 1; $display("HBM2 LB CHECK FAILED: %s at %0t", what, $time); end
  endtask

  // ---------------------------------------------------------------------------------------------------- reference engine (Figure 84, stage equations)
  // fn: 0 LFSR, 1 Register (the inputs), 2 MISR (both). f(x) = X20 + X17 + 1: stage i takes stage i-1 (stage 0 takes the MSB), the stage of the term X17 also XORs the MSB
  function automatic logic [19:0] gstep20(input logic [19:0] s, input int fn, input logic [19:0] din);
    logic [19:0] n;
    logic msb, sh;
    msb = s[19];
    for (int i = 0; i < 20; i++) begin
      sh = (i == 0) ? msb : (s[i - 1] ^ ((i == 17) ? msb : 1'b0));
      n[i] = (fn == 0) ? sh : (fn == 1) ? din[i] : (sh ^ din[i]);
    end
    return n;
  endfunction
  // f(x) = X30 + X6 + X4 + X + 1
  function automatic logic [29:0] gstep30(input logic [29:0] s, input int fn, input logic [29:0] din);
    logic [29:0] n;
    logic msb, sh;
    msb = s[29];
    for (int i = 0; i < 30; i++) begin
      sh = (i == 0) ? msb : (s[i - 1] ^ ((i == 6 || i == 4 || i == 1) ? msb : 1'b0));
      n[i] = (fn == 0) ? sh : (fn == 1) ? din[i] : (sh ^ din[i]);
    end
    return n;
  endfunction

  // one write burst of PC0: four beats, per beat per lane a data byte, a DM and a DBI level
  typedef struct { logic [7:0] q [0:3][0:7]; logic [7:0] m [0:3]; logic [7:0] b [0:3]; } burst_t;
  burst_t wb;                              // the burst the controller writes
  burst_t rb [0:1];                        // the bursts read back per pseudo channel

  // the 20-bit input of lane l for DDR cycle cy (Table 94: signal j = DBI, DQ7 .. DQ0, DM; bit 18 - 2 j + u, u = 0 Rise / 1 Fall)
  function automatic logic [19:0] lane_in(input burst_t x, input int cy, input int l);
    logic [19:0] v;
    v = '0;
    for (int u = 0; u < 2; u++) begin
      v[18 + u] = x.b[2 * cy + u][l];
      for (int j = 1; j <= 8; j++) v[18 - 2 * j + u] = x.q[2 * cy + u][l][8 - j];
      v[0 + u] = x.m[2 * cy + u][l];
    end
    return v;
  endfunction

  // ---------------------------------------------------------------------------------------------------- pin level driver
  longint t_rise = 0, t_wfall = 0, t_last_edge = 0;
  int ncyc = 0;
  // one clock cycle: the rising sample (rr / rc, CKE) a quarter clock before the rising edge, the falling sample a quarter clock before the falling edge
  task automatic cyc(input logic [6:0] rr, input logic [8:0] rc, input logic [6:0] fr, input logic [8:0] fc, input logic ck);
    r = rr; c = rc; cke = ck;
    #(TCK / 4);
    ck_t = 1; ck_c = 0;
    t_rise = $time;
    #(TCK / 4);
    r = fr; c = fc;
    #(TCK / 4);
    ck_t = 0; ck_c = 1;
    #(TCK / 4);
    ncyc = ncyc + 1;
  endtask
  logic ck_lvl = 0;                        // CKE level of the idle cycles (0 in power-down)
  task automatic idle(input int n);
    for (int i = 0; i < n; i++) cyc(7'b0000111, 9'b000000111, 7'b0, 9'b0, ck_lvl);
  endtask
  function automatic logic [8:0] c_rd(input int pc, input bit ap);
    return 9'b000000101 | (ap ? 9'b000001000 : 9'b0);
  endfunction
  task automatic cmd_col(input logic [8:0] rc, input logic [8:0] fc);
    cyc(7'b0000111, rc, 7'b0, fc, ck_lvl);
  endtask
  task automatic do_mrs(input int ma, input logic [7:0] op);
    logic [8:0] rc, fc;
    rc = 9'b0;
    rc[3] = op[7]; rc[7:4] = ma[3:0];
    fc = 9'b0;
    fc[0] = op[0]; fc[1] = op[1]; fc[3] = op[2]; fc[4] = op[3]; fc[5] = op[4]; fc[6] = op[5]; fc[7] = op[6];
    cmd_col(rc, fc);
  endtask
  // a loopback write / read of pseudo channel pc (bank 0, column 0): WL clocks after the command the WDQS preamble, then four data beats centred on the strobe edges
  task automatic wr_burst(input int pc);
    logic [8:0] fc;
    longint t0;
    fc = 9'b0; fc[7] = pc[0];
    fork
      begin cmd_col(9'b000000001, fc); idle(GAPC); end
      begin
        longint tr;
        tr = $time + TCK / 4;                          // the rising edge of the command cycle
        t0 = tr + P_WL * TCK;                          // the first data edge (WL clocks after the command)
        t_last_edge = t0 + 3 * TCK / 2;
        #(t0 - TCK - $time);
        for (int k = -2; k < 4; k++) begin
          // WDQS edge k: rising at even k, falling at odd k (preamble k = -2, -1)
          if (k > -2) #(TCK / 2);
          wdqs_t[2 * pc +: 2] = (k % 2 == 0) ? 2'b11 : 2'b00;
          wdqs_c[2 * pc +: 2] = (k % 2 == 0) ? 2'b00 : 2'b11;
        end
        #(TCK / 2);
        wdqs_t[2 * pc +: 2] = 2'b00; wdqs_c[2 * pc +: 2] = 2'b11;
      end
      begin
        longint tr;
        tr = $time + TCK / 4;
        #(tr + P_WL * TCK - TCK / 4 - $time);
        oe[pc] = 1;
        for (int i = 0; i < 4; i++) begin
          for (int l = 0; l < 8; l++) begin
            dq_v[64 * pc + 8 * l +: 8] = wb.q[i][l];
            dm_v[8 * pc + l] = wb.m[i][l];
            dbi_v[8 * pc + l] = wb.b[i][l];
          end
          #(TCK / 2);
        end
        oe[pc] = 0;
      end
    join
    n_wr = n_wr + 1;
  endtask
  task automatic rd_burst(input int pc, input bit ap);
    logic [8:0] fc;
    fc = 9'b0; fc[7] = pc[0];
    fork
      begin cmd_col(c_rd(pc, ap), fc); idle(GAPC); end
      begin
        longint tr;
        // data beat i is driven edge-aligned to the clock edge P_RL clocks + i half clocks after the command rising edge: sample just after it
        tr = $time + TCK / 4;
        #(tr + P_RL * TCK + TCK / 8 - $time);
        for (int i = 0; i < 4; i++) begin
          for (int l = 0; l < 8; l++) begin
            rb[pc].q[i][l] = dq[64 * pc + 8 * l +: 8];
            rb[pc].m[i][l] = dm[8 * pc + l];
            rb[pc].b[i][l] = dbi[8 * pc + l];
          end
          rb[pc].m[i][7:0] = dm[8 * pc +: 8];
          #(TCK / 2);
        end
      end
    join
    n_rd = n_rd + 1;
  endtask

  // ---------------------------------------------------------------------------------------------------- IEEE 1500 port (WIR = {channel select [11:8], instruction [7:0]})
  task automatic wcycle(input bit sel, input bit cap, input bit sh, input bit upd, input bit wsiv, output logic wsov);
    sel_wir = sel; cap_wr = cap; shf_wr = sh; wsi = wsiv;
    #(HP - 1000);
    wrck = 1;
    #(HP / 2); upd_wr = upd; #(HP - HP / 2);
    wrck = 0;
    t_wfall = $time;
    #1000; wsov = wso; upd_wr = 0; cap_wr = 0; shf_wr = 0;
  endtask
  task automatic wir_load(input logic [11:0] v);
    logic d;
    for (int i = 0; i < 12; i++) wcycle(1, 0, 1, 0, v[i], d);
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
    #(150000);
    wrst_n = 1;
    #(3 * 2 * HP + 100000);
  endtask

  // ---------------------------------------------------------------------------------------------------- scenario helpers
  logic [19:0] mreg [0:3][0:3];             // the reference DWORD registers [DWORD][byte]
  logic [9:0] sticky [0:3][0:3];
  logic [29:0] areg;
  logic [14:0] asticky;                     // bit 14 = R5 ... bit 0 = C0
  localparam logic [19:0] DW_PRESET = 20'hAAAAA;
  localparam logic [29:0] AW_PRESET = 30'h2AAAAAAA;
  function automatic logic [7:0] mr7(input int ctl, input int mux);
    logic [7:0] v;
    v = 8'h01;
    v[5:3] = ctl[2:0];
    v[2:1] = mux[1:0];
    return v;
  endfunction
  task automatic preset_ref();
    for (int d = 0; d < 4; d++) for (int b = 0; b < 4; b++) begin mreg[d][b] = DW_PRESET; sticky[d][b] = '0; end
  endtask
  // the lanes of pseudo channel pc: lane l = byte 8 pc + l = DWORD (2 pc + l / 4) byte l % 4
  task automatic rand_burst(input int seed);
    logic [31:0] x;
    x = seed * 32'h9e3779b9 + 1;
    for (int i = 0; i < 4; i++) begin
      for (int l = 0; l < 8; l++) begin
        x = x * 32'h41c64e6d + 32'h3039;
        wb.q[i][l] = x[23:16];
      end
      x = x * 32'h41c64e6d + 32'h3039;
      wb.m[i] = x[23:16]; wb.b[i] = x[15:8];
    end
  endtask
  // a loopback session: MR7 (enable + preset code) in normal operation, PDE, tCPDED
  task automatic lb_enter(input logic [7:0] m7);
    idle(8);
    do_mrs(7, mr7(0, 1));
    idle(C_tMOD + 4);
    ck_lvl = 0;
    idle(C_tCPDED + 4);
    if (m7 != mr7(0, 1)) begin do_mrs(7, m7); idle(GAPC); end
  endtask
  task automatic lb_leave();
    idle(C_tCKSRX + 8);                   // the port may have stopped CK: tCKSRX valid clocks before the exit
    ck_lvl = 1;
    idle(C_tXP + 8);
    do_mrs(7, 8'h00);
    idle(C_tMOD + 8);
  endtask
  // expected read of pseudo channel pc: the register of every lane as 2 DDR cycles of the signals it shows
  task automatic expect_reg(input int pc, input string what, input bit unused);
    for (int l = 0; l < 8; l++) for (int cy = 0; cy < 2; cy++) check(lane_in(rb[pc], cy, l) === mreg[2 * pc + l / 4][l % 4], {what, ": lane register"});
  endtask

  // ---------------------------------------------------------------------------------------------------- DWORD scenarios
  task automatic sc_preset();
    preset_ref();
    lb_enter(mr7(0, 1));
    rd_burst(0, 0); expect_reg(0, "preset read", 0);
    rd_burst(1, 0); expect_reg(1, "preset read", 0);
    lb_leave();
  endtask
  task automatic sc_register();
    preset_ref();
    lb_enter(mr7(2, 1));
    rand_burst(3);
    wr_burst(0);
    for (int l = 0; l < 8; l++) mreg[l / 4][l % 4] = lane_in(wb, 1, l);          // the last DDR cycle of the write
    rd_burst(0, 0); expect_reg(0, "register read", 0);
    do_mrs(7, mr7(2, 2)); idle(C_tMOD + 4);                                      // read mux: Rx path sampler (holds the last DDR cycle of the write too)
    rd_burst(0, 0); expect_reg(0, "Rx path sampler read", 0);
    do_mrs(7, mr7(2, 1)); idle(C_tMOD + 4);
    rd_burst(1, 0);
    for (int l = 0; l < 8; l++) mreg[2 + l / 4][l % 4] = DW_PRESET;
    expect_reg(1, "untouched register read", 0);
    lb_leave();
  endtask
  task automatic sc_misr();
    preset_ref();
    lb_enter(mr7(3, 1));
    for (int n = 0; n < 5; n++) begin
      rand_burst(40 + n);
      wr_burst(0);
      for (int cy = 0; cy < 2; cy++) for (int l = 0; l < 8; l++) mreg[l / 4][l % 4] = gstep20(mreg[l / 4][l % 4], 2, lane_in(wb, cy, l));
    end
    rd_burst(0, 0); expect_reg(0, "MISR read", 0);
    idle(300);
    dword_port_check("MISR");
    lb_leave();
  endtask
  task automatic sc_lfsr();
    preset_ref();
    lb_enter(mr7(1, 1));
    for (int n = 0; n < 3; n++) begin
      rd_burst(0, 0);
      for (int cy = 0; cy < 2; cy++) begin
        for (int l = 0; l < 8; l++) begin
          check(lane_in(rb[0], cy, l) === mreg[l / 4][l % 4], "LFSR read: one step per DDR cycle");
          mreg[l / 4][l % 4] = gstep20(mreg[l / 4][l % 4], 0, 20'b0);
        end
      end
    end
    lb_leave();
  endtask
  logic [319:0] pr, pw;
  task automatic dword_port_check(input string what);
    wir_load({4'hf, 8'h09});
    wdr_x(320, 320'h0, 1, 0, pr);
    for (int d = 0; d < 4; d++) for (int b = 0; b < 4; b++) check(pr[80 * d + 20 * b +: 20] === mreg[d][b], {what, ": DWORD_MISR register"});
  endtask
  // the controller side LFSR generator fills `wb` from the registers of PC0 (cycle 0 = the state, cycle 1 = the next state)
  task automatic lfsr_burst(input int flip_beat, input int flip_lane, input int flip_bit);
    for (int cy = 0; cy < 2; cy++) begin
      for (int l = 0; l < 8; l++) begin
        for (int u = 0; u < 2; u++) begin
          wb.b[2 * cy + u][l] = mreg[l / 4][l % 4][18 + u];
          for (int j = 1; j <= 8; j++) wb.q[2 * cy + u][l][8 - j] = mreg[l / 4][l % 4][18 - 2 * j + u];
          wb.m[2 * cy + u][l] = mreg[l / 4][l % 4][u];
        end
        mreg[l / 4][l % 4] = gstep20(mreg[l / 4][l % 4], 0, 20'b0);
      end
    end
    if (flip_beat >= 0) begin
      wb.q[flip_beat][flip_lane][flip_bit] = ~wb.q[flip_beat][flip_lane][flip_bit];
      sticky[flip_lane / 4][flip_lane % 4][1 + flip_bit] = 1'b1;
    end
  endtask
  task automatic sc_compare();
    preset_ref();
    lb_enter(mr7(4, 1));
    lfsr_burst(-1, 0, 0); wr_burst(0);
    lfsr_burst(2, 3, 5); wr_burst(0);        // DQ5 of lane 3 fails in beat 2
    lfsr_burst(-1, 0, 0); wr_burst(0);
    idle(300);
    sticky_port_check("compare");
    do_mrs(7, mr7(4, 3)); idle(C_tMOD + 4);  // read mux: LFSR_COMPARE_STICKY through the data pins
    rd_burst(0, 0);
    for (int l = 0; l < 8; l++) begin
      logic [9:0] st;
      st = sticky[l / 4][l % 4];
      for (int i = 0; i < 4; i++) begin
        check(rb[0].b[i][l] === st[9], "sticky read: DBI");
        for (int j = 1; j <= 8; j++) check(rb[0].q[i][l][8 - j] === st[9 - j], "sticky read: DQ");
        check(rb[0].m[i][l] === st[0], "sticky read: DM");
      end
    end
    do_mrs(7, mr7(0, 1)); idle(C_tMOD + 4);  // Preset clears the sticky bits
    for (int d = 0; d < 4; d++) for (int b = 0; b < 4; b++) sticky[d][b] = '0;
    idle(300);
    sticky_port_check("preset clears the sticky bits");
    lb_leave();
  endtask
  task automatic sticky_port_check(input string what);
    wir_load({4'hf, 8'h11});
    wdr_x(175, 320'h0, 1, 0, pr);
    for (int d = 0; d < 4; d++) for (int b = 0; b < 4; b++) begin
      int base;
      base = (d == 0) ? 0 : (d == 1) ? 40 : (d == 2) ? 95 : 135;     // Table 102 (175-bit variant): DWORD0 [39:0], DWORD1 [79:40], AWORD [94:80], DWORD2 [134:95], DWORD3 [174:135]
      check(pr[base + 10 * b +: 10] === sticky[d][b], {what, ": READ_LFSR_COMPARE_STICKY"});
    end
  endtask
  // MISR_MASK (Table 97): DQ3 (code 4) of DWORD1 byte 1 (lane 5) masked; the MISR input of that signal is forced to 0
  task automatic sc_mask();
    logic [19:0] x;
    preset_ref();
    lb_enter(mr7(3, 1));
    pw = '1;
    pw[16 + 4 +: 4] = 4'd4;
    wir_load({4'hf, 8'h0c});
    wdr_x(72, pw, 0, 1, pr);
    idle(C_tCKSRX + 8);                     // CK was stopped for the port: valid clocks before the next command
    rand_burst(21);
    wr_burst(0);
    for (int cy = 0; cy < 2; cy++) for (int l = 0; l < 8; l++) begin
      x = lane_in(wb, cy, l);
      if (l == 5) begin x[2 * (9 - 5) + 0] = 1'b0; x[2 * (9 - 5) + 1] = 1'b0; end
      mreg[l / 4][l % 4] = gstep20(mreg[l / 4][l % 4], 2, x);
    end
    rd_burst(0, 0); expect_reg(0, "masked MISR read", 0);
    pw = '1;
    wir_load({4'hf, 8'h0c});
    wdr_x(72, pw, 0, 1, pr);
    lb_leave();
  endtask

  // ---------------------------------------------------------------------------------------------------- AWORD scenarios
  // a beat: R[5:0] and C[7:0] of the rising and the falling sample, CKE
  logic [5:0] ar_r [0:15], ar_f [0:15];
  logic [7:0] ac_r [0:15], ac_f [0:15];
  logic ack [0:15];
  int n_ac;
  function automatic logic abit(input logic [5:0] rv, input logic [7:0] cv, input logic ckv, input int j);
    // signal order: R5 .. R0, C7 .. C4, CKE, C3 .. C0
    if (j < 6) return rv[5 - j];
    if (j < 10) return cv[7 - (j - 6)];
    if (j == 10) return ckv;
    return cv[3 - (j - 11)];
  endfunction
  task automatic aword_cfg(input logic [7:0] v);
    logic [319:0] d;
    wir_load({4'hf, 8'h0d});
    pw = '0; pw[7:0] = v;
    wdr_x(8, pw, 0, 1, d);
  endtask
  task automatic aword_enter();
    idle(8);
    ck_lvl = 0;
    cyc(7'b0000111, 9'b000000111, 7'b0, 9'b0, 1'b0);               // PDE
    idle(C_tCPDED + C_tCKSRE + 12);
  endtask
  task automatic aword_leave();
    aword_cfg(8'h00);
    idle(C_tCKSRX + 12);
    ck_lvl = 1;
    idle(C_tXP + 8);
  endtask
  task automatic aword_send();
    for (int i = 0; i < n_ac; i++) cyc({1'b0, ar_r[i]}, {1'b0, ac_r[i]}, {1'b0, ar_f[i]}, {1'b0, ac_f[i]}, ack[i]);
  endtask
  task automatic aword_ref(input int fn, input bit filter, input int mra, input int mca);
    logic [29:0] din;
    logic rr_, ff_;
    for (int i = 0; i < n_ac; i++) begin
      for (int j = 0; j < 15; j++) begin
        rr_ = abit(ar_r[i], ac_r[i], ack[i], j);
        ff_ = (j == 10) ? ack[i] : abit(ar_f[i], ac_f[i], ack[i], j);
        // MISR_MASK: AWORD_RA_MASK 0 - 5 = R0 - R5, 6 = CKE; AWORD_CA_MASK 0 - 7 = C0 - C7
        if ((j < 6 && mra == (5 - j)) || (j == 10 && mra == 6) || (j >= 6 && j < 10 && mca == (7 - (j - 6))) || (j > 10 && mca == (3 - (j - 11)))) begin rr_ = 0; ff_ = 0; end
        din[28 - 2 * j] = rr_; din[29 - 2 * j] = ff_;
      end
      if (!(i == 0 && filter)) areg = gstep30(areg, fn, din);
    end
  endtask
  task automatic rand_acyc(input int n, input int seed);
    logic [31:0] x;
    x = seed * 32'h9e3779b9 + 7;
    n_ac = n;
    for (int i = 0; i < n; i++) begin
      x = x * 32'h41c64e6d + 32'h3039; ar_r[i] = x[25:20]; ac_r[i] = x[15:8];
      x = x * 32'h41c64e6d + 32'h3039; ar_f[i] = x[25:20]; ac_f[i] = x[15:8]; ack[i] = x[3];
    end
  endtask
  task automatic aword_read_check(input string what);
    wir_load({4'hf, 8'h0a});
    wdr_x(30, 320'h0, 1, 0, pr);
    check(pr[29:0] === areg, {what, ": AWORD_MISR"});
  endtask
  task automatic sc_aword();
    aword_enter();
    port_reset();
    aword_cfg(8'b00001000);                 // ENABLE, Preset (arms the first cycle filter)
    areg = AW_PRESET;
    aword_read_check("AWORD preset");
    aword_cfg(8'b00001011);                 // MISR mode
    #(T_CMISR_PS + 50000);
    rand_acyc(9, 5);
    aword_send();
    aword_ref(2, 1, 15, 15);
    #(T_SMISR_PS + 50000);
    aword_read_check("AWORD MISR (CKE feeds both of its bits)");
    aword_cfg(8'b00001000);
    areg = AW_PRESET;
    aword_cfg(8'b00001010);                 // Register mode: the last cycle stays
    #(T_CMISR_PS + 50000);
    rand_acyc(6, 9);
    aword_send();
    aword_ref(1, 1, 15, 15);
    #(T_SMISR_PS + 50000);
    aword_read_check("AWORD register");
    // MISR_MASK on the AWORD: R3 (RA code 3) and C5 (CA code 5) forced to 0
    aword_cfg(8'b00001000);
    areg = AW_PRESET;
    pw = '1; pw[39:36] = 4'd3; pw[35:32] = 4'd5;
    wir_load({4'hf, 8'h0c});
    wdr_x(72, pw, 0, 1, pr);
    aword_cfg(8'b00001011);
    #(T_CMISR_PS + 50000);
    rand_acyc(8, 13);
    aword_send();
    aword_ref(2, 1, 3, 5);
    #(T_SMISR_PS + 50000);
    aword_read_check("AWORD MISR with MISR_MASK");
    pw = '1;
    wir_load({4'hf, 8'h0c});
    wdr_x(72, pw, 0, 1, pr);
    aword_leave();
  endtask

  // ---------------------------------------------------------------------------------------------------- negatives (one deliberate step each)
  task automatic neg_run();
    logic dd;
    case (neg)
      301: begin   // DWORD_MISR captured tSMISR - 1 ps after the last data capture of a write
        longint tgt;
        lb_enter(mr7(3, 1)); port_reset(); wir_load({4'hf, 8'h09});
        idle(C_tCKSRX + 8);
        rand_burst(7); wr_burst(0);
        tgt = t_last_edge + T_SMISR_PS - 1;
        #(tgt - (HP - 1000) - $time);
        wcycle(0, 1, 0, 0, 0, dd);
        lb_leave();
      end
      302: begin   // the first CK edge tCMISR - 1 ps after the AWORD_MISR_CONFIG update
        longint tgt;
        aword_enter(); port_reset(); wir_load({4'hf, 8'h0d});
        pw = '0; pw[7:0] = 8'b00001000;
        wdr_x(8, pw, 0, 1, pr);
        tgt = t_wfall + T_CMISR_PS - 1;
        #(tgt - TCK / 4 - $time);
        rand_acyc(4, 3);
        aword_send();
        aword_leave();
      end
      303: begin lb_enter(mr7(1, 1)); cmd_col(c_rd(0, 1), 9'b0); idle(GAPC); lb_leave(); end            // RDA in a loopback mode
      304: begin   // AWORD enabled while MR7 enables the DWORD loopback
        idle(8); do_mrs(7, mr7(0, 1)); idle(C_tMOD + 4);
        ck_lvl = 0; idle(C_tCPDED + C_tCKSRE + 12);
        port_reset(); aword_cfg(8'b00001000); aword_cfg(8'h00);
        idle(C_tCKSRX + 12); ck_lvl = 1; idle(C_tXP + 8); do_mrs(7, 8'h00); idle(C_tMOD + 8);
      end
      305: begin   // AWORD enabled in normal operation (CK keeps running next to the port)
        idle(8);
        fork
          begin aword_cfg(8'b00001000); aword_cfg(8'h00); end
          idle(6000);
        join
      end
      306: begin   // Register mode write with parity latency 2 (build with --dqpar-w --pl 2)
        lb_enter(mr7(2, 1)); rand_burst(2); wr_burst(0); lb_leave();
      end
      default: neg_bad = 1;
    endcase
  endtask

  // ---------------------------------------------------------------------------------------------------- main
  initial begin : main
    // power-up: RESET_n LOW with CKE LOW and a running clock, tINIT3, CKE HIGH with RNOP / CNOP, tINIT5, the mode registers (Table 7)
    ck_lvl = 0;
    repeat (RESET_PS / TCK + 10) idle(1);
    reset_n = 1;
    idle(4);
    port_reset();                       // the port is released while CK is stopped in the initialisation power-down
    repeat (INIT3_PS / TCK + 30) idle(1);
    ck_lvl = 1;
    idle(1 + C_tINIT5 + 4);
    begin
      automatic int mr_list [0:5] = '{3, 6, 2, 1, 4, 0};
      automatic logic [7:0] mr_val [0:5] = '{P_MR3, P_MR6, P_MR2, P_MR1, P_MR4, P_MR0};
      for (int i = 0; i < 6; i++) begin do_mrs(mr_list[i], mr_val[i]); idle(C_tMOD + 2); end
    end
    idle(40);
    if (neg != 0) begin
      neg_run();
    end else begin
      sc_preset();
      sc_register();
      sc_misr();
      sc_lfsr();
      sc_compare();
      sc_mask();
      sc_aword();
    end
    idle(40);
    #1000;
    if (n_err == 0 && !neg_bad) $display("HBM2: PASS (%0d checks, %0d reads, %0d writes, %0d port transfers)", n_chk, n_rd, n_wr, n_port);
    else $display("HBM2: FAIL (%0d check errors)", n_err);
    if (neg_bad) $display("HBM2: FAIL (unknown NEG id %0d)", neg);
    $display("HBM2 BFM EXPECTED-DETECTIONS: CA_PARITY 0 DATA_PARITY 0");
    $finish;
  end
  initial begin
    #(MAXPS);
    $display("HBM2: FAIL (timeout at %0t)", $time);
    $finish;
  end
endmodule
