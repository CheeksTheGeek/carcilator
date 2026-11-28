// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the MIG-shaped shell on the native application interface: user-style random traffic (writes with byte masks,
// reads, write data with the command or before it (PG150 allows up to two clocks after it too)) against a scoreboard, instantiating the shell exactly like the AMD IP
// (module ddr4_0 from tools/mig/gen_shell.py). The DRAM side is eight (nine with -DECC) DDR4 component models (module ddr4_comp,
// tools/ddr4/gen_shell.py) on the shell's c0_ddr4_* pins; with +DDR4_PATH=fast the pins are not used (the devices stay idle).
//
// Prints   MIG: PASS (<reads> reads checked, <writes> writes, <ui cycles> ui cycles)   or   MIG: FAIL ...
// Plusargs: +NTXN=<n>, +SEED=<n>, +MIG_NEG=<1..10> (controller timing bug), +MISUSE=<1..5> (application protocol misuse, PG150 rules
//   of docs/ref/mig_ddr4_ports.md: 1 reserved app_cmd MIG-CMD-2, 2 request withdrawn MIG-CMD-1, 3 write data without app_wdf_end
//   MIG-WR-1, 4 write data 8 clocks after its command MIG-WR-2, 5 unknown app_addr MIG-X-1).
`timescale 1ps/1ps
module tb;
  parameter int NTXN = 2000;
  parameter int SEED = 1;
  parameter int RESET_PS = 2000000;
  parameter int CKE_PS = 2000000;
  parameter int TCK_PS = 750;
  parameter int MAXUI = 2000000;
`ifdef ECC
  localparam int LANES = 9;
`else
  localparam int LANES = 8;
`endif
  localparam int NP = 48;

  // system clock and reset (the shell generates its own memory clock; the system clock is only the board's reference)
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
  logic app_en = 0, app_hi_pri = 0, wdf_wren = 0, wdf_end = 0;
  logic [2:0] app_cmd = 0;
  logic [28:0] app_addr = 0;
  logic [511:0] wdf_data = 0;
  logic [63:0] wdf_mask = 0;
  wire app_rdy, wdf_rdy, rd_valid, rd_end;
  wire [511:0] rd_data;
`ifdef ECC
  wire [51:0] ecc_err_addr; wire [7:0] ecc_single, ecc_multiple;
`endif

  ddr4_0 #(.RESET_PS(RESET_PS), .CKE_PS(CKE_PS), .TCK_PS(TCK_PS)) dut (
    .c0_init_calib_complete(calib), .dbg_clk(), .c0_sys_clk_p(sys_clk_p), .c0_sys_clk_n(sys_clk_n), .dbg_bus(),
    .c0_ddr4_adr(adr), .c0_ddr4_ba(ba), .c0_ddr4_cke(cke), .c0_ddr4_cs_n(cs_n), .c0_ddr4_dm_dbi_n(dm), .c0_ddr4_dq(dq),
    .c0_ddr4_dqs_c(dqs_c), .c0_ddr4_dqs_t(dqs_t), .c0_ddr4_odt(odt), .c0_ddr4_bg(bg), .c0_ddr4_reset_n(reset_n),
    .c0_ddr4_act_n(act_n), .c0_ddr4_ck_c(ck_c), .c0_ddr4_ck_t(ck_t), .c0_ddr4_ui_clk(ui), .c0_ddr4_ui_clk_sync_rst(ui_rst),
    .c0_ddr4_app_en(app_en), .c0_ddr4_app_hi_pri(app_hi_pri), .c0_ddr4_app_wdf_end(wdf_end), .c0_ddr4_app_wdf_wren(wdf_wren),
    .c0_ddr4_app_rd_data_end(rd_end), .c0_ddr4_app_rd_data_valid(rd_valid), .c0_ddr4_app_rdy(app_rdy),
    .c0_ddr4_app_wdf_rdy(wdf_rdy), .c0_ddr4_app_addr(app_addr), .c0_ddr4_app_cmd(app_cmd), .c0_ddr4_app_wdf_data(wdf_data),
`ifdef ECC
    .c0_ddr4_app_wdf_mask(wdf_mask), .c0_ddr4_app_rd_data(rd_data), .sys_rst(sys_rst),
    .c0_ddr4_ecc_err_addr(ecc_err_addr), .c0_ddr4_ecc_single(ecc_single), .c0_ddr4_ecc_multiple(ecc_multiple),
    .c0_ddr4_app_correct_en_i(1'b1));
`else
    .c0_ddr4_app_wdf_mask(wdf_mask), .c0_ddr4_app_rd_data(rd_data), .sys_rst(sys_rst));
`endif

  // the DRAM components: one x8 per byte lane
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

  // ---------------------------------------------------------------- user logic
  logic [31:0] xs = 32'h2545f491 ^ SEED;
  function automatic logic [31:0] rnd();
    xs ^= xs << 13; xs ^= xs >> 17; xs ^= xs << 5;
    return xs;
  endfunction

  int ntxn = NTXN;
  int misuse = 0, neg_dummy;
  logic [28:0] pool [0:NP-1];
  logic pool_valid [0:NP-1];
  logic [511:0] model [0:NP-1];
  logic [511:0] wq_d [0:63];
  logic [63:0] wq_m [0:63];
  int wq_h = 0, wq_t = 0;
  logic [511:0] eq [0:127];
  int eq_h = 0, eq_t = 0;
  logic cur_v = 0, cur_wr = 0;
  int cur_p = 0;
  logic [511:0] cur_d;
  logic [63:0] cur_m;
  logic wd_v = 0, wd_pend = 0;
  int wd_hold = 0;
  int issued = 0, n_reads = 0, n_writes = 0, errs = 0, ui_cycles = 0;
  int misused = 0;
  logic done = 0;

  initial begin
    int v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    if ($value$plusargs("SEED=%d", v)) xs = 32'h2545f491 ^ v;
    if ($value$plusargs("MISUSE=%d", v)) misuse = v;
    for (int i = 0; i < NP; i++) pool_valid[i] = 0;
    for (int i = 0; i < NP; i++) begin
      logic [31:0] r1, r2;
      r1 = rnd(); r2 = rnd();
      // row (low 2 bits of 15) | column block | bank | bank group: addr = {row[14:0], col[9:3], ba[1:0], bg[1:0], col[2:0]}
      pool[i] = {13'b0, r2[1:0], r1[6:0], r1[8:7], r1[10:9], 3'b000};
    end
  end

  always @(posedge ui) if (!ui_rst) begin
    ui_cycles <= ui_cycles + 1;
    if (ui_cycles > MAXUI) begin
      $display("MIG: FAIL (timeout after %0d ui cycles: %0d of %0d transactions issued, %0d reads outstanding)", ui_cycles, issued, ntxn, eq_t - eq_h);
      $finish;
    end
    // acceptance of what was driven in the previous cycle
    if (app_en && app_rdy) begin
      if (cur_wr) begin
        for (int b = 0; b < 64; b++) if (!cur_m[b]) model[cur_p][8*b +: 8] = cur_d[8*b +: 8];
        pool_valid[cur_p] = 1;
        n_writes++;
      end else begin
        eq[eq_t % 128] = model[cur_p];
        eq_t++;
      end
      cur_v = 0;
    end
    if (wdf_wren && wdf_rdy) wd_v = 0;
    // read data
    if (rd_valid && misused == 0) begin
      if (eq_h == eq_t) begin
        errs++;
        $display("MIG: FAIL read data without an outstanding read at %0t", $time);
      end else begin
        if (rd_data !== eq[eq_h % 128]) begin
          errs++;
          if (errs < 5) $display("MIG: FAIL read mismatch at %0t: got %h want %h", $time, rd_data, eq[eq_h % 128]);
        end
        eq_h++;
        n_reads++;
      end
    end
    // next command: a write presents its data with the command (or, once, late for the MISUSE=4 run)
    if (!cur_v && !wd_v && !wd_pend && issued < ntxn && calib && (rnd() % 100) < 70) begin
      int p;
      p = rnd() % NP;
      cur_p = p;
      cur_wr = !pool_valid[p] || (rnd() % 100) < 50;
      cur_v = 1;
      issued++;
      cur_d = {rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd()};
      cur_m = 64'h0;
      if (cur_wr && pool_valid[p] && (rnd() % 4) == 0) cur_m = {rnd(), rnd()} & {rnd(), rnd()};
      if (cur_wr) begin
        wd_pend = 1;
        wd_hold = (misuse == 4 && misused == 0 && issued > 20) ? 8 : 0;
        if (wd_hold != 0) misused = ui_cycles;
      end
    end
    if (wd_pend && !wd_v) begin
      if (wd_hold > 0) wd_hold--;
      else begin
        wdf_data <= cur_d;
        wdf_mask <= cur_m;
        wd_v = 1;
        wd_pend = 0;
      end
    end
    app_en <= cur_v;
`ifdef ECC
    app_cmd <= !cur_wr ? 3'd1 : (cur_m != 64'h0) ? 3'd3 : 3'd0;   // wr_bytes: read-modify-write of the masked bytes
`else
    app_cmd <= cur_wr ? 3'd0 : 3'd1;
`endif
    app_addr <= pool[cur_p];
    wdf_wren <= wd_v && !wd_pend;
    wdf_end <= wd_v && !wd_pend;
    // application protocol misuse (fault runs): once, after the traffic has started; the run then goes on for 300 cycles
    if (misuse != 0 && misused == 0) begin
      case (misuse)
        1: if (issued > 20) begin misused = ui_cycles; app_en <= 1; app_cmd <= 3'd5; app_addr <= pool[2]; end
        2: if (issued > 20 && app_en && !app_rdy) begin misused = ui_cycles; app_en <= 0; end
        3: if (issued > 20) begin misused = ui_cycles; wdf_wren <= 1; wdf_end <= 0; wdf_data <= 0; end
        5: if (issued > 20) begin misused = ui_cycles; app_en <= 1; app_cmd <= 3'd1; app_addr <= 29'bx; end
        default: ;
      endcase
    end
    // finish
    if (issued == ntxn && !cur_v && !wd_v && !wd_pend && eq_h == eq_t && !done && misuse == 0) begin
      done = 1;
      if (errs == 0 && n_reads > 0 && n_writes > 0)
        $display("MIG: PASS (%0d reads checked, %0d writes, %0d ui cycles)", n_reads, n_writes, ui_cycles);
      else
        $display("MIG: FAIL (%0d errors, %0d reads, %0d writes)", errs, n_reads, n_writes);
      $finish;
    end
    if (misuse != 0 && misused != 0 && ui_cycles > misused + 300 && !done) begin
      done = 1;
      $display("MIG: MISUSE run %0d finished (%0d ui cycles)", misuse, ui_cycles);
      $finish;
    end
  end
endmodule
