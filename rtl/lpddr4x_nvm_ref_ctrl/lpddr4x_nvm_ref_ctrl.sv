// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference LPDDR4X-NVM controller + SPI master + test sequencer for the E2E-LP4NVM gate (docs/design/lpddr4x-nvm.md), written from JESD326-4A.
// It drives the die `lpddr4x_nvm_die` (tools/lpddr4x-nvm/gen_shell.py): power-up (DEVRST_n, LP4RST_n, CKE), SPI erase / program / BAR over the QSPI
// port, mode registers, command bus training, ZQ calibration, RD DQ calibration, array reads of the configured read protocol (a scoreboard checks
// every beat), temperature sensing, the BAR-violation interrupt, power-down. +NEG=<n> instead runs one deliberate one-step violation of one
// rule after the bring-up (the gate expects the device to report exactly that rule).
//
// Timing: one "slot" is one CK rising edge. A command is set up in slot k, launched on the following CK falling edge and sampled by the device at
// the rising edge k+1. `cyc()` is the edge number; a command's `fe` is the edge of its first cycle. The command encodings come from
// lpddr4x_nvm_params.svh (generated from the model's truth table) and are cross-checked against a hand-typed header in `selfcheck`.
`timescale 1ps/1ps
module lpddr4x_nvm_ref_ctrl #(
  parameter int SEED = 1
) (
  input  logic        ck,
  output logic        devrst_n,
  output logic        lp4rst_n,
  output logic        cke,
  output logic        cs,
  output logic [5:0]  ca,
  inout  wire  [15:0] dq,
  inout  wire  [1:0]  dqs_t,
  inout  wire  [1:0]  dqs_c,
  inout  wire  [1:0]  ecco,
  output logic        spi_cs_n,
  output logic        spi_ck,
  inout  wire  [3:0]  spi_dq,
  input  wire         int_n,
  output logic [7:0]  temp_c,
  output logic        done,
  output int          n_fail,
  output int          n_checks,
  output int          n_reads,
  output int          n_spi
);
`include "lpddr4x_nvm_params.svh"
  localparam int TCK = P_TCK_PS;
  localparam int Q = TCK / 4;
  localparam int LO = TCK / 2;
  localparam int BANK_SHIFT = P_ABITS - 3;
  localparam int ROW_SHIFT = $clog2(P_ROWB);
  localparam int IS_NVR = (P_PROTO == 3);
  localparam int IS_MOD = (P_PROTO == 1) || (P_PROTO == 2);
  localparam int IS_PRE = (P_PROTO == 2);
  localparam longint SPI_HALF = 10000;

  // ------------------------------------------------------------------ pins
  logic        n_cs = 0, n_cke = 0;
  logic [5:0]  n_ca = 0;
  logic [15:0] dq_r = 0;
  logic [1:0]  dqs_t_r = 0, dqs_c_r = 2'b11;
  logic [15:0] dq_en = 0;
  logic [1:0]  dqs_en = 0;
  logic [3:0]  sdq_r = 0, sdq_en = 0;
  genvar gi;
  generate for (gi = 0; gi < 16; gi++) begin : g_dq
    assign dq[gi] = dq_en[gi] ? dq_r[gi] : 1'bz;
  end endgenerate
  generate for (gi = 0; gi < 2; gi++) begin : g_dqs
    assign dqs_t[gi] = dqs_en[gi] ? dqs_t_r[gi] : 1'bz;
    assign dqs_c[gi] = dqs_en[gi] ? dqs_c_r[gi] : 1'bz;
  end endgenerate
  generate for (gi = 0; gi < 4; gi++) begin : g_sdq
    assign spi_dq[gi] = sdq_en[gi] ? sdq_r[gi] : 1'bz;
  end endgenerate
  assign ecco = 2'bzz;
  initial begin
    devrst_n = 0; lp4rst_n = 0; cke = 0; cs = 0; ca = 0; temp_c = 8'd255; done = 0;
    spi_cs_n = 1; spi_ck = 0;
    n_fail = 0; n_checks = 0; n_reads = 0; n_spi = 0;
  end
  always @(negedge ck) begin
    cs <= n_cs; ca <= n_ca; cke <= n_cke;
  end

  // ------------------------------------------------------------------ bookkeeping
  int  neg = 0;
  int  trace = 0;
  int  fe = 0;                        // first edge of the last command
  logic [63:0] rng = 64'h9E3779B97F4A7C15 ^ (SEED * 64'h1234567);
  int  rl = P_RL;
  int  mrr_fe = -1000, rd_fe = -1000, mrw_fe = -1000, act_fe = -1000, nvr_fe = -1000, mpc_fe = -1000;
  int  act_b_fe [0:7];
  initial for (int b = 0; b < 8; b++) act_b_fe[b] = -1000;
  function automatic int cyc();
    return (int'($time) - LO) / TCK;
  endfunction
  function automatic logic [63:0] nxt(input logic [63:0] s);
    logic [63:0] x = s;
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    return x;
  endfunction
  function automatic int mx(input int a, input int b);
    return a > b ? a : b;
  endfunction
  function automatic int nck(input longint ps);
    return int'((ps + TCK - 1) / TCK);
  endfunction
  task automatic say(input string s);
    if (trace != 0) $display("%0t cyc %0d: %s", $time, cyc(), s);
  endtask
  task automatic chk(input bit ok, input string what);
    n_checks++;
    if (!ok) begin
      n_fail++;
      if (n_fail <= 20) $display("LPDDR4X-NVM: CHECK FAILED at %0t: %s", $time, what);
    end
  endtask

  task automatic put(input logic c, input logic [5:0] a);
    n_cs = c; n_ca = a;
    @(posedge ck);
  endtask
  task automatic idle(input int n);
    for (int i = 0; i < n; i++) put(0, 0);
  endtask
  task automatic wait_ps(input longint ps);
    idle(nck(ps));
  endtask
  // DES until the next command's first cycle is sampled at edge `f` (the next edge is cyc() + 1)
  task automatic wait_fe(input int f);
    while (cyc() + 1 < f) put(0, 0);
  endtask

  // ------------------------------------------------------------------ commands (generated encoder)
  // two cycles of command `id`; `fe` is the edge of the first
  task automatic cmd2(input int id, input int row, input int bank, input int col, input int op, input int ma);
    logic [6:0] c0, c1;
    c0 = enc(id, 0, row, bank, col, op, ma);
    c1 = enc(id, 1, row, bank, col, op, ma);
    fe = cyc() + 1;
    put(c0[6], c0[5:0]);
    put(c1[6], c1[5:0]);
  endtask

  task automatic c_mrw(input int ma, input int op);
    cmd2(C_MRW1, 0, 0, 0, op, ma);
    mrw_fe = fe;
    cmd2(C_MRW2, 0, 0, 0, op, ma);
  endtask
  task automatic c_mrr(input int ma);
    cmd2(C_MRR1, 0, 0, 0, 0, ma);
    mrr_fe = fe;
    cmd2(C_CAS2, 0, 0, 0, 0, 0);
  endtask
  task automatic c_mpc(input int op);
    cmd2(C_MPC, 0, 0, 0, op, 0);
    mpc_fe = fe;
  endtask
  task automatic c_dqcal();
    cmd2(C_MPC, 0, 0, 0, 7'b1000011, 0);
    mpc_fe = fe;
    cmd2(C_CAS2, 0, 0, 0, 0, 0);
  endtask

  task automatic c_act(input int b, input int row);
    if (IS_PRE) cmd2(C_PRE, row, b, 0, 0, 0);
    cmd2(C_ACT1, row, b, 0, 0, 0);
    act_fe = fe; act_b_fe[b] = fe;
    cmd2(C_ACT2, row, b, 0, 0, 0);
  endtask
  task automatic c_rd(input int b, input int row, input int col);
    cmd2(C_RD1, row, b, col, 0, 0);
    rd_fe = fe;
    cmd2(C_RD2, row, b, col, 0, 0);
  endtask
  task automatic c_nvr(input int rbits);
    cmd2(C_NVR1, rbits, 0, 0, 0, 0);
    nvr_fe = fe;
    cmd2(C_NVR2, rbits, 0, 0, 0, 0);
  endtask

  // ------------------------------------------------------------------ read data
  logic [15:0] rdb [0:31];
  task automatic rd_data(input int n);
    #(rl * TCK + Q);
    for (int i = 0; i < n; i++) begin
      rdb[i] = dq;
      #(TCK / 2);
    end
    @(posedge ck);
  endtask

  // ------------------------------------------------------------------ SPI master (mode 0, 1S-1S-1S and 1S-1S-4S)
  task automatic spi_begin();
    #(130_000);
    spi_cs_n = 0;
    #(20_000);
  endtask
  task automatic spi_end();
    #(20_000);
    spi_cs_n = 1;
    sdq_en = 4'b0000;
  endtask
  task automatic spi_out_bit(input logic b);
    sdq_en = 4'b0001; sdq_r = {3'b000, b};
    #(5_000); spi_ck = 1; #(SPI_HALF); spi_ck = 0; #(5_000);
  endtask
  task automatic spi_out_nib(input logic [3:0] v);
    sdq_en = 4'b1111; sdq_r = v;
    #(5_000); spi_ck = 1; #(SPI_HALF); spi_ck = 0; #(5_000);
  endtask
  task automatic spi_out_byte(input logic [7:0] v);
    for (int i = 7; i >= 0; i--) spi_out_bit(v[i]);
  endtask
  task automatic spi_in_byte(output logic [7:0] v);
    logic [7:0] r;
    sdq_en = 4'b0000;
    for (int i = 7; i >= 0; i--) begin
      #(5_000); spi_ck = 1; #(1); r[i] = spi_dq[1]; #(SPI_HALF - 1); spi_ck = 0; #(5_000);
    end
    v = r;
  endtask
  task automatic spi_addr(input longint a, input int nbytes);
    for (int i = nbytes - 1; i >= 0; i--) spi_out_byte(a[8 * i +: 8]);
  endtask
  task automatic spi_wren();
    spi_begin(); spi_out_byte(8'h06); spi_end(); n_spi++;
  endtask
  task automatic spi_rdsr(output logic [7:0] v);
    spi_begin(); spi_out_byte(8'h05); spi_in_byte(v); spi_end(); n_spi++;
  endtask
  task automatic spi_wait_idle();
    logic [7:0] s;
    s = 8'h01;
    for (int i = 0; i < 100000 && s[0]; i++) spi_rdsr(s);
    chk(!s[0], "device stays BUSY");
  endtask
  task automatic spi_wrreg(input longint reg_a, input logic [7:0] v);
    spi_wren();
    spi_begin(); spi_out_byte(8'h71); spi_addr(reg_a, 4); spi_out_byte(v); spi_end(); n_spi++;
  endtask
  task automatic spi_rdreg(input longint reg_a, output logic [7:0] v);
    spi_begin(); spi_out_byte(8'h65); spi_addr(reg_a, 4); spi_in_byte(v); spi_end(); n_spi++;
  endtask
  logic [7:0] pbuf [0:255];
  task automatic spi_program(input longint a, input int n, input bit quad);
    spi_wren();
    spi_begin();
    spi_out_byte(quad ? 8'h34 : 8'h12);
    spi_addr(a, 4);
    for (int i = 0; i < n; i++) begin
      if (quad) begin spi_out_nib(pbuf[i][7:4]); spi_out_nib(pbuf[i][3:0]); end
      else spi_out_byte(pbuf[i]);
    end
    spi_end(); n_spi++;
    spi_wait_idle();
  endtask
  task automatic spi_erase(input longint a);
    spi_wren();
    spi_begin(); spi_out_byte(8'hDC); spi_addr(a, 4); spi_end(); n_spi++;
    spi_wait_idle();
  endtask
  task automatic spi_read(input longint a, input int n, output logic [7:0] first);
    logic [7:0] v;
    spi_begin(); spi_out_byte(8'h03); spi_addr(a, 3);
    for (int i = 0; i < n; i++) begin spi_in_byte(v); pbuf[i] = v; end
    spi_end(); n_spi++;
    first = pbuf[0];
  endtask

  // ------------------------------------------------------------------ the scoreboard of the array
  logic [7:0] sb [longint];
  function automatic longint row_addr(input int b, input int row);
    return (longint'(b) << BANK_SHIFT) | (longint'(row) << ROW_SHIFT);
  endfunction

  // ------------------------------------------------------------------ bring-up
  task automatic power_up(input int variant);
    // variant 1: DEVRST_n low only 999 ns (tINIT1 violated)
    devrst_n = 0; lp4rst_n = 0; n_cke = 0;
    #(variant == 1 ? P_TINIT1_PS - 1 - LO : P_TINIT1_PS + 100_000);
    devrst_n = 1;
    if (variant == 2) begin
      // SPI used 1 ns before it is available (tINIT3)
      #(P_TINIT3_PS - 130_000 - 1);
      spi_wren();
    end
    #(variant == 2 ? 150_000 : P_TINIT3_PS + P_TLP4RP_PS + 10_000);
    lp4rst_n = 1;
    #(P_TLP4RH_PS + 10_000);
    @(posedge ck);
    idle(10);
    n_cke = 1;
    idle(2);
    if (variant == 3) begin
      // the first MRW 1 clock before tINIT5
      wait_ps(P_TINIT5_PS - 5 * TCK);
      c_mrw(2, P_RLCODE);
    end else begin
      wait_ps(P_TINIT5_PS + 2 * TCK);
    end
  endtask

  task automatic mr_setup();
    c_mrw(2, P_RLCODE);
    wait_fe(mrw_fe + mx(P_TMRD, P_TMRW) + 1);
    if (P_BL == 32) begin
      c_mrw(1, 8'h01);
      wait_fe(mrw_fe + mx(P_TMRD, P_TMRW) + 1);
    end
  endtask

  // expected MR8: the model's value, echoed from the generated parameters
  task automatic mrr_check(input int ma, input int exp_v, input string what);
    wait_fe(mx(mrr_fe + P_TMRR, mrw_fe + P_TMRD));
    wait_fe(mx(rd_fe + P_TCCD, mpc_fe + P_TRTRRD));
    c_mrr(ma);
    rd_data(16);
    chk(rdb[0][7:0] === exp_v[7:0] && rdb[3][7:0] === exp_v[7:0], $sformatf("MRR %s (MR%0d): read %h expected %h", what, ma, rdb[0][7:0], exp_v[7:0]));
  endtask

  task automatic zq_cal();
    c_mpc(7'b1001111);
    idle(3);
    wait_ps(P_TZQCAL_PS);
    c_mpc(7'b1010001);
    wait_fe(mpc_fe + P_TZQLAT + 1);
  endtask

  // RD DQ calibration: the pattern of MR32 / MR40 (LSB first) inverted per DQ by MR15 / MR20 (Table 79)
  task automatic rd_cal_check(input logic [7:0] pa, input logic [7:0] pb, input logic [7:0] il, input logic [7:0] ih);
    logic [15:0] want;
    logic bit_k;
    wait_fe(mx(mx(mrr_fe + P_TRTRRD, mrw_fe + P_TMRD), mx(rd_fe + P_TRTRRD, mpc_fe + P_TCCD)));
    c_dqcal();
    rd_data(16);
    for (int k = 0; k < 16; k++) begin
      bit_k = (k < 8) ? pa[k] : pb[k - 8];
      want = {{8{bit_k}} ^ ih, {8{bit_k}} ^ il};
      chk(rdb[k] === want, $sformatf("RD DQ CAL beat %0d: read %h expected %h", k, rdb[k], want));
    end
    wait_fe(mpc_fe + P_TRTRRD);
  endtask

  // CS high at a rising edge sampled `ps` after `t_e` (`ok`) or less than `ps` but by at most one clock (not ok)
  task automatic capture_at(input longint t_e, input longint ps, input bit ok, input logic [5:0] pat);
    @(posedge ck);
    while (int'($time) + (ok ? 1 : 2) * TCK - t_e < ps) put(0, 0);
    put(1, pat);
  endtask

  // command bus training (§4.14): one VREFCA setting at the first DQS crossing, one CA capture reflected on DQ[13:8], CKE high, MRW that clears OP0.
  // variant 1: first DQS edge before tCAENT, 2: DQ set up 1 ps short, 3: DQ hold 1 ps short, 4: capture before tVREFCA_LONG, 5: MRW before tXCBT,
  // 7: second capture one clock before tCACD
  task automatic cbt(input int variant);
    logic [5:0] pat;
    longint t_e;
    pat = 6'b10_1010;
    // DQS_t[0] low / DQS_c[0] high >= tDQSCKE before CKE low
    dqs_t_r[0] = 0; dqs_c_r[0] = 1; dqs_en = 2'b01;
    wait_ps(P_TDQSCKE_PS + 20_000);
    c_mrw(13, 8'h01);
    wait_fe(mrw_fe + mx(P_TMRD, P_TMRWCKEL) + 2);
    idle(4);
    n_cke = 0;
    @(negedge ck);
    @(posedge ck);
    // tCAENT, then the VREFCA setting: DQ[6:0] = range 0, code 29 (MR12 reset value is range 1 code 29: a range change)
    #(variant == 1 ? P_TCAENT_PS - 6_000 : P_TCAENT_PS + 20_000);
    dq_en = 16'h007F; dq_r = 16'h001D;
    #(variant == 2 ? P_TDSTRAIN_PS - 1 : P_TDSTRAIN_PS + 1_000);
    dqs_t_r[0] = 1; dqs_c_r[0] = 0;
    t_e = $time;
    #(variant == 3 ? P_TDHTRAIN_PS - 1 : P_TDHTRAIN_PS + 1_000);
    if (variant == 3) dq_r = 16'h0000;
    // the new VREFCA must settle before a CA capture (tVREFCA_LONG)
    capture_at(t_e, P_TVREFCA_LONG_PS, variant != 4, pat);
    #(Q);
    chk(dq[13:8] === pat || variant == 4, $sformatf("CBT: DQ[13:8] = %b, CA = %b", dq[13:8], pat));
    if (variant == 7) begin
      idle(P_TCACD - 2);
      put(1, pat);
    end
    put(0, 0);
    idle(4);
    // exit
    dq_en = 0; dqs_en = 0;
    n_cke = 1;
    idle(2);
    wait_ps(variant == 5 ? P_TXCBT_SHORT_PS - 8 * TCK : P_TXCBT_SHORT_PS + 2 * TCK);
    c_mrw(13, 8'h00);
    wait_fe(mrw_fe + mx(P_TMRD, P_TMRW) + 1);
  endtask

  task automatic power_down(input int low_clocks);
    // read to CKE low: RL x tCK + tDQSCK(max) + BL/2 x tCK + 1 tCK after the read command (the data capture already waited RL + BL/2)
    idle(6 + nck(3500));
    n_cke = 0;
    idle(low_clocks);
    n_cke = 1;
    idle(P_TXP + 2);
  endtask

  // ------------------------------------------------------------------ reads
  int bank_list [0:3] = '{1, 3, 5, 2};
  int row_list  [0:3] = '{3, 17, 40, 9};

  task automatic fill_row(input int b, input int row);
    longint a = row_addr(b, row);
    for (int i = 0; i < P_ROWB; i++) begin
      rng = nxt(rng);
      pbuf[i] = rng[31:24];
      sb[a + i] = pbuf[i];
    end
  endtask

  // read one row through the LPDDR4X port and compare it with the scoreboard
  task automatic read_row(input int b, input int row, input string what);
    longint a = row_addr(b, row);
    int nb = P_BL;
    int rbits;
    if (IS_NVR) begin
      rbits = int'(a >> ROW_SHIFT);
      wait_fe(mx(nvr_fe + P_TRCN, mrw_fe + P_TMRD));
      c_nvr(rbits);
    end else begin
      wait_fe(mx(act_b_fe[b] + P_TRC, act_fe + (IS_PRE ? 6 : 4)));
      wait_fe(mx(rd_fe + P_TCCD, mrw_fe + P_TMRD));
      c_act(b, row);
      wait_fe(act_fe + P_TRCD);
      c_rd(b, row, 0);
    end
    rd_data(nb);
    for (int i = 0; i < nb; i++) begin
      chk(rdb[i] === {sb[a + 2 * i + 1], sb[a + 2 * i]}, $sformatf("%s b%0d row %0d beat %0d: read %h expected %h%h", what, b, row, i, rdb[i], sb[a + 2 * i + 1], sb[a + 2 * i]));
    end
    n_reads++;
  endtask

  // ------------------------------------------------------------------ the positive test
  task automatic spi_phase();
    logic [7:0] v;
    // erase the sector of every row, program the rows (1S program, one of them 4S), verify the low banks over SPI
    for (int k = 0; k < 4; k++) begin
      spi_erase(row_addr(bank_list[k], row_list[k]));
      spi_read(row_addr(bank_list[k], row_list[k]), 4, v);
      chk(pbuf[0] === 8'hFF && pbuf[3] === 8'hFF, "erased sector reads back all ones");
    end
    for (int k = 0; k < 4; k++) begin
      fill_row(bank_list[k], row_list[k]);
      spi_program(row_addr(bank_list[k], row_list[k]), P_ROWB, k == 1);
      if (bank_list[k] < 4) begin
        spi_read(row_addr(bank_list[k], row_list[k]), P_ROWB, v);
        for (int i = 0; i < P_ROWB; i++) chk(pbuf[i] === sb[row_addr(bank_list[k], row_list[k]) + i], $sformatf("SPI read-back b%0d byte %0d", bank_list[k], i));
      end
    end
    // the interrupt of the BAR violation is enabled; banks 1, 2, 3 and 5 go to the LPDDR4X port
    spi_wrreg(32'hFFFF_0010, 8'h01);
    spi_wrreg(32'hFFFF_0004, 8'b0010_1110);
    spi_rdreg(32'hFFFF_0004, v);
    chk(v === 8'b0010_1110, "BAR read-back");
  endtask

  task automatic positive();
    logic [7:0] v;
    spi_phase();
    @(posedge ck);
    mr_setup();
    mrr_check(8, int'(P_MR8), "MR8");
    zq_cal();
    cbt(0);
    rd_cal_check(8'h5A, 8'h3C, 8'h55, 8'h55);
    for (int k = 0; k < 4; k++) read_row(bank_list[k], row_list[k], "read");
    power_down(40);
    for (int k = 3; k >= 0; k--) read_row(bank_list[k], row_list[k], "read after power-down");
    // temperature sensing: BUSY for up to 100 us, then MR4 holds the code of 25 C
    spi_wrreg(32'hFFFF_0008, 8'h00);
    @(posedge ck);
    wait_ps(110_000_000);
    mrr_check(4, 25 + 41, "MR4");
    // a read of a bank that belongs to the SPI port: INT_n goes low, ISR[0] is set, the data are unknown
    if (!IS_NVR) begin
      wait_fe(mx(act_b_fe[4] + P_TRC, act_fe + 6));
      wait_fe(rd_fe + P_TCCD);
      c_act(4, 0);
      wait_fe(act_fe + P_TRCD);
      c_rd(4, 0, 0);
      rd_data(P_BL);
    end else begin
      wait_fe(nvr_fe + P_TRCN);
      c_nvr(int'(row_addr(4, 0) >> ROW_SHIFT));
      rd_data(P_BL);
    end
    chk(rdb[0] === 16'hxxxx, "a read of an SPI-owned bank returns unknown data");
    #(200_000);
    chk(int_n === 1'b0, "INT_n low after the BAR violation");
    spi_rdreg(32'hFFFF_0014, v);
    chk(v[0] === 1'b1, "ISR[0] set");
    spi_wrreg(32'hFFFF_0014, 8'h01);
    #(200_000);
    chk(int_n === 1'b1, "INT_n released after ISR[0] is cleared");
    idle(50);
  endtask

  // the encoder against a hand-typed header of three commands (Table 96)
  task automatic selfcheck();
    // MRW-1: CS H, CA = {OP7, L, L, H, H, L} (CA5..CA0); MRW-2 first cycle {OP6, L, L, H, H, L}... typed from Table 96
    chk(enc(C_MRW1, 0, 0, 0, 0, 8'h80, 0) === 7'b1_1_00110, "hand-typed MRW-1 cycle 1 (op7)");
    chk(enc(C_MRW1, 1, 0, 0, 0, 8'h80, 8'h2A) === 7'b0_101010, "hand-typed MRW-1 cycle 2 (MA)");
    chk(enc(C_MRW2, 0, 0, 0, 0, 8'h40, 0) === 7'b1_1_10110, "hand-typed MRW-2 cycle 1 (op6)");
    chk(enc(C_MRR1, 0, 0, 0, 0, 0, 0) === 7'b1_0_01110, "hand-typed MRR-1 cycle 1");
    chk(enc(C_DES, 0, 0, 0, 0, 0, 0) === 7'b0_000000, "hand-typed DES");
  endtask

  // ------------------------------------------------------------------ deliberate one-step violations
  task automatic row_ready(input int b, input int row);
    // an open row for the tests that need one
    c_act(b, row);
    wait_fe(act_fe + P_TRCD + 2);
  endtask

  // one SPI command byte WREN with the data of bit `late_bit` changing `before` ps before its rising edge (tISU)
  task automatic spi_wren_late(input int late_bit, input longint lead);
    logic [7:0] op;
    op = 8'h06;
    spi_begin();
    for (int i = 7; i >= 0; i--) begin
      sdq_en = 4'b0001;
      if (i == late_bit) begin #(5_000 - lead); sdq_r = {3'b000, op[i]}; #(lead); end
      else begin sdq_r = {3'b000, op[i]}; #(5_000); end
      spi_ck = 1; #(SPI_HALF); spi_ck = 0; #(5_000);
    end
    spi_end();
  endtask

  task automatic negative(input int n);
    logic [7:0] v;
    case (n)
      1: begin c_act(1, 3); wait_fe(act_fe + P_TRCD - 1); c_rd(1, 3, 0); end
      2: begin c_act(1, 3); wait_fe(act_fe + P_TRC - 1); c_act(1, 4); end
      3: begin row_ready(1, 3); c_rd(1, 3, 0); wait_fe(rd_fe + P_TCCD - 1); c_rd(1, 3, 0); end
      4: begin c_mrw(32, 8'h5A); wait_fe(mrw_fe + P_TMRW - 1); c_mrw(32, 8'h5A); end
      5: begin c_mrw(32, 8'h5A); wait_fe(mrw_fe + P_TMRD - 1); c_mrr(8); end
      6: begin c_mrr(8); wait_fe(mrr_fe + P_TMRR - 1); c_mrr(8); end
      7: begin c_mpc(7'b1001111); idle(3); wait_fe(mpc_fe + nck(P_TZQCAL_PS) - 1); c_mpc(7'b1010001); end
      8: begin c_mpc(7'b1001111); idle(3); wait_ps(P_TZQCAL_PS); c_mpc(7'b1010001); wait_fe(mpc_fe + P_TZQLAT - 1); c_mpc(0); end
      9: begin c_mrw(10, 8'h01); wait_fe(mrw_fe + P_TZQRESET - 1); c_mpc(0); end
      10: begin c_rd(1, 3, 0); end
      11: begin cmd2(C_ACT1, 3, 1, 0, 0, 0); idle(2); end
      12: begin c_mrw(3, 8'h01); end
      13: begin idle(6); n_cke = 0; idle(P_TCKE + 2); n_cke = 1; idle(P_TXP - 2); c_mpc(0); end
      14: begin idle(6); n_cke = 0; idle(P_TCKE - 1); n_cke = 1; idle(P_TXP + 4); end
      15: begin c_mrw(13, 8'h08); wait_fe(mrw_fe + nck(P_TVRCG_EN_PS) - 1); c_mpc(0); end
      16: cbt(1);
      17: cbt(2);
      18: cbt(3);
      19: cbt(4);
      20: cbt(7);
      21: cbt(5);
      22: begin c_mrw(13, 8'h02); wait_fe(mrw_fe + 3 + P_TSDO - 1); c_dqcal(); end
      23: begin c_mpc(0); idle(1); n_cke = 0; idle(10); end
      25: begin spi_wren(); #(95_000); spi_cs_n = 0; #(20_000); spi_out_byte(8'h06); spi_end(); end
      26: spi_wren_late(2, 1_999);
      27: begin
        #(200_000); spi_cs_n = 0; sdq_en = 4'b0001; sdq_r = 4'b0000; #(7_999);
        spi_ck = 1; #(SPI_HALF); spi_ck = 0; #(5_000);
        begin logic [7:0] w; w = 8'h06; for (int i = 6; i >= 0; i--) spi_out_bit(w[i]); end
        spi_end();
      end
      28: begin
        for (int i = 0; i < 4; i++) pbuf[i] = 8'(i * 17);
        spi_begin(); spi_out_byte(8'h12); spi_addr(row_addr(1, 20), 4); for (int i = 0; i < 4; i++) spi_out_byte(pbuf[i]); spi_end();
        spi_wait_idle();
      end
      29: begin
        for (int i = 0; i < 4; i++) pbuf[i] = 8'(i * 17);
        spi_wren();
        spi_begin(); spi_out_byte(8'h12); spi_addr(row_addr(1, 20), 4); for (int i = 0; i < 4; i++) spi_out_byte(pbuf[i]); spi_end();
        spi_wren();
        spi_wait_idle();
      end
      30: begin spi_begin(); spi_out_byte(8'hFF); spi_end(); end
      31: begin row_ready(1, 3); c_rd(1, 3, 0); wait_fe(rd_fe + P_TRTRRD - 1); c_dqcal(); end
      32: begin row_ready(1, 3); c_rd(1, 3, 0); wait_fe(rd_fe + P_TRTRRD - 1); c_mrw(32, 8'h5A); end
      33: begin
        dqs_t_r[0] = 0; dqs_c_r[0] = 1; dqs_en = 2'b01;
        wait_ps(P_TDQSCKE_PS + 20_000);
        c_mrw(13, 8'h01);
        wait_fe(mrw_fe + mx(P_TMRD, P_TMRWCKEL) + 6);
        n_cke = 0;
        wait_ps(P_TCAENT_PS + 400_000);
        put(1, 6'b10_1010);
        put(0, 0);
        idle(8);
      end
      34: begin c_mrw(2, 8'h01); wait_fe(mrw_fe + P_TMRD + 4); c_mrr(8); end
      35: begin c_mrw(1, 8'h01); idle(P_TMRD + 4); end
      36: begin c_mpc(7'b1010001); idle(8); end
      37: begin c_mrw(32, 8'h5A); idle(4); n_cke = 0; idle(20); end
      38: begin
        c_mrw(13, 8'h01);
        idle(mx(P_TMRD, P_TMRWCKEL) + 4);
        dqs_t_r[0] = 0; dqs_c_r[0] = 1; dqs_en = 2'b01;
        n_cke = 0;
        idle(30);
      end
      default: $display("LPDDR4X-NVM NEG-UNKNOWN %0d: no such deliberate violation", n);
    endcase
    idle(300);
  endtask

  // ------------------------------------------------------------------ main
  initial begin : main
    int pv = 0;
    if ($value$plusargs("NEG=%d", neg)) ;
    if ($test$plusargs("TRACE")) trace = 1;
    begin int sv; if ($value$plusargs("SEED=%d", sv)) rng = 64'h9E3779B97F4A7C15 ^ (64'(sv) * 64'h1234567); end   // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
    // power-up negatives: 40 tINIT1, 41 tINIT3 (SPI port used 1 ps early), 42 tINIT5
    if (neg == 40) pv = 1;
    if (neg == 41) pv = 2;
    if (neg == 42) pv = 3;
    @(posedge ck);
    selfcheck();
    power_up(pv);
    if (pv != 0) begin
      idle(300);
      done = 1;
    end else if (neg != 0) begin
      mr_setup();
      negative(neg);
      done = 1;
    end else begin
      positive();
      done = 1;
    end
  end
endmodule
