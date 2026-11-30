// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E-DFI testbench for DDR5: an SV DFI 6.0.1 memory controller (this file) drives the DDR5 PHY foreign module (dfi_phy.sv, crates/dfi-phy-carc) with
// command / data frequency ratio 1:2, 1N mode, one rank. The controller:
//   * initialization handshake (dfi_init_start with the ratio codes until dfi_init_complete),
//   * a mode register write over the DFI (MR12) whose arrival the PHY reports at the end,
//   * write / read traffic with a scoreboard (random data written, read back, compared; reads return in order),
//   * refresh (REFab every fourth transaction),
//   * low power control and low power data handshakes, controller update (dfi_ctrlupd_req / ack) and a PHY initiated update (dfi_phyupd_req / ack).
// The DFI checker (inside the PHY module) and the DDR5 device checker (at the pins inside the PHY module) report at the end:
//   DFI VIOLATIONS: <n>, DFI DEVICE VIOLATIONS: <n>, DFIPHY STATS ..., DFIPHY RULE-COUNT ...
// +NEG=<n> injects one one-step DFI fault (the table is in tools/dfi/run_all.sh); the checker must report the rule of the id.
// Time: the DFI clock is 2 memory clocks; the controller places commands and data by memory clock index m (DFI clock m/2, phase m%2).
`timescale 1ps/1ps
module tb;
`include "dfi_params.svh"
  parameter int NTXN = 12;
  parameter int NEG = 0;
  parameter int SEED = 1;
  localparam int N = 2048;
  localparam int MRA = 10;                 // the mode register written over the DFI (writable, no effect on the timing of the run)

  logic clk = 0;
  always #(P_TCK_PS) clk = ~clk;

  // ---- DFI signals of the PHY module
  logic init_start = 0, ctrlupd_req = 0, phyupd_ack = 0, lp_ctrl_req = 0, lp_data_req = 0, phyupd_go = 0;
  logic [2:0] cmd_ratio = 0, data_ratio = 0;
  logic [4:0] lp_ctrl_wakeup = 0, lp_data_wakeup = 0;
  logic [7:0] cs = 0, wrdata_cs = 0, rddata_cs = 0, wck_cs = 0, wck_toggle = 0;
  logic [55:0] cmdaddr = 0;
  logic [3:0] wrdata_en = 0, rddata_en = 0, wck_en = 0;
  logic [127:0] wrdata = 0;
  wire init_complete, ctrlupd_ack, phyupd_req, lp_ctrl_ack, lp_data_ack;
  wire [3:0] rddata_valid;
  wire [127:0] rddata;

  dfi_phy #(.MEM(0), .WIDTH(P_DQ_BITS), .DENSITY_GB(16), .GRADE(P_GRADE), .BIN(P_BIN), .DW(32)) phy (
    .clk(clk), .dfi_init_start(init_start), .dfi_cmd_freq_ratio(cmd_ratio), .dfi_data_freq_ratio(data_ratio),
    .dfi_cs(cs), .dfi_cmdaddr(cmdaddr), .dfi_wrdata_en(wrdata_en), .dfi_wrdata_cs(wrdata_cs), .dfi_rddata_en(rddata_en), .dfi_rddata_cs(rddata_cs),
    .dfi_wck_en(wck_en), .dfi_wck_cs(wck_cs), .dfi_wck_toggle(wck_toggle), .dfi_wrdata(wrdata),
    .dfi_ctrlupd_req(ctrlupd_req), .dfi_phyupd_ack(phyupd_ack), .dfi_lp_ctrl_req(lp_ctrl_req), .dfi_lp_ctrl_wakeup(lp_ctrl_wakeup),
    .dfi_lp_data_req(lp_data_req), .dfi_lp_data_wakeup(lp_data_wakeup), .x_phyupd_go(phyupd_go),
    .dfi_init_complete(init_complete), .dfi_rddata_valid(rddata_valid), .dfi_rddata(rddata), .dfi_ctrlupd_ack(ctrlupd_ack),
    .dfi_phyupd_req(phyupd_req), .dfi_lp_ctrl_ack(lp_ctrl_ack), .dfi_lp_data_ack(lp_data_ack));

  // ---- the schedule: slot j holds what the controller drives in DFI clock j (applied at the j-th rising edge)
  logic [7:0] s_cs [N];
  logic [55:0] s_ca [N];
  logic [3:0] s_wen [N], s_ren [N];
  logic [7:0] s_wcs [N], s_rcs [N];
  logic [127:0] s_wd [N];
  int cyc = 0;
  initial for (int i = 0; i < N; i++) begin s_cs[i] = 0; s_ca[i] = 0; s_wen[i] = 0; s_ren[i] = 0; s_wcs[i] = 0; s_rcs[i] = 0; s_wd[i] = 0; end
  always @(posedge clk) begin
    int j;
    cyc = cyc + 1;
    j = cyc % N;
    cs <= s_cs[j]; cmdaddr <= s_ca[j]; wrdata_en <= s_wen[j]; rddata_en <= s_ren[j]; wrdata_cs <= s_wcs[j]; rddata_cs <= s_rcs[j]; wrdata <= s_wd[j];
    s_cs[j] = 0; s_wen[j] = 0; s_ren[j] = 0; s_wcs[j] = 0; s_rcs[j] = 0;
    // command words and data keep their last value (the bus is not cleared), the enables and chip selects do
  end

  // ---- DDR5 command words (JESD79-5 Table 241, as crates/ddr5 command.rs)
  function automatic logic [13:0] one(input int code);
    return 14'h3 | (14'((code >> 2) & 1) << 2) | (14'((code >> 1) & 1) << 3) | (14'(code & 1) << 4);
  endfunction
  function automatic logic [13:0] pre2(input int code);
    return 14'h1 | (14'((code >> 2) & 1) << 2) | (14'((code >> 1) & 1) << 3) | (14'(code & 1) << 4);
  endfunction

  // one memory clock m: DFI clock m/2, phase m%2
  task automatic put_word(input int m, input logic [13:0] w, input bit cs_on);
    int c = (m / 2) % N, p = m % 2;
    s_ca[c][p * 14 +: 14] = w;
    if (cs_on) s_cs[c][p * 2 +: 2] = 2'b01;
  endtask
  // a two-word command: CMD1 at clock m with chip select, CMD2 at m + 1 (cs2: a fault, chip select on the second clock too)
  task automatic put_cmd(input int m, input logic [13:0] w1, input logic [13:0] w2, input bit cs2);
    put_word(m, w1, 1);
    put_word(m + 1, w2, cs2);
  endtask
  task automatic put_cmd1(input int m, input logic [13:0] w);
    put_cmd(m, w, w, 0);
  endtask
  // data enable on `n` data clocks from data clock e (one data clock = one memory clock = one phase); cs = the chip select value
  task automatic put_en(input bit write, input int e, input int n, input logic [1:0] csv);
    for (int k = e; k < e + n; k++) begin
      int c = (k / 2) % N, p = k % 2;
      if (write) begin s_wen[c][p] = 1; s_wcs[c][p * 2 +: 2] = csv; end
      else begin s_ren[c][p] = 1; s_rcs[c][p * 2 +: 2] = csv; end
    end
  endtask
  task automatic put_data(input int e, input logic [15:0] b0, input logic [15:0] b1);
    s_wd[(e / 2) % N][(e % 2) * 32 +: 32] = {b1, b0};
  endtask

  // ---- program helpers (the program runs at the falling edge: `cyc` is stable, direct signals set here are the values of DFI clock `cyc`)
  task automatic tick(input int n); repeat (n) @(negedge clk); endtask
  task automatic until_cyc(input int c); while (cyc < c) @(negedge clk); endtask
  int timeouts = 0;
  task automatic wait_hi(ref logic w, input int lim, input string what);
    int k = 0;
    while (w !== 1'b1 && k < lim) begin @(negedge clk); k++; end
    if (w !== 1'b1) begin timeouts++; $display("DFI-DDR5: TIMEOUT waiting for %s", what); end
  endtask
  task automatic wait_lo(ref logic w, input int lim, input string what);
    int k = 0;
    while (w !== 1'b0 && k < lim) begin @(negedge clk); k++; end
    if (w !== 1'b0) begin timeouts++; $display("DFI-DDR5: TIMEOUT waiting for %s to fall", what); end
  endtask
  // (nets cannot be passed by ref: mirror the PHY outputs in variables)
  logic v_init_complete, v_ctrlupd_ack, v_phyupd_req, v_lp_ctrl_ack, v_lp_data_ack;
  always @(*) begin
    v_init_complete = init_complete; v_ctrlupd_ack = ctrlupd_ack; v_phyupd_req = phyupd_req; v_lp_ctrl_ack = lp_ctrl_ack; v_lp_data_ack = lp_data_ack;
  end

  // ---- scoreboard: expected read data, captured read beats (two 16-bit beats per valid data clock)
  logic [15:0] exp_b [$];
  logic [15:0] got_b [$];
  always @(posedge clk) begin
    if (|rddata_valid && $test$plusargs("DFI_TRACE")) $display("RDV %0d cyc %0d v=%b d=%h", $time, cyc, rddata_valid, rddata);
    if (rddata_valid[0]) begin got_b.push_back(rddata[15:0]); got_b.push_back(rddata[31:16]); end
    if (rddata_valid[1]) begin got_b.push_back(rddata[47:32]); got_b.push_back(rddata[63:48]); end
  end

  // ---- random numbers
  int rng;
  function automatic int rnd();
    rng = rng * 1664525 + 1013904223;
    return (rng >> 8) & 32'hffffff;
  endfunction

  int neg;
  bit fired = 0;
  // a fault of the run: true (and recorded as injected) when this is run +NEG=<id> and, for the per transaction ones, transaction `at`
  function automatic bit hit(input int id, input int i = -1, input int at = -1);
    if (neg == id && i == at) begin fired = 1; return 1; end
    return 0;
  endfunction
  int ntxn;
  int n_reads, n_writes, n_refs, n_lp, n_upd;
  localparam logic [15:0] DMASK = (P_DQ_BITS == 16) ? 16'hffff : (P_DQ_BITS == 8) ? 16'h00ff : 16'h000f;

  initial begin
    int v, m, cmd_at;
    logic [15:0] data [16];
    int bg, ba, row, col, e, cslv;
    bit cs2;
    neg = NEG; ntxn = NTXN; rng = SEED;
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    // ---- initialization (s4.1): ratio codes valid while dfi_init_start is asserted, command and enable idle until dfi_init_complete
    @(negedge clk);
    tick(2);
    cmd_ratio = hit(13) ? 3'd2 : P_CMD_RATIO[2:0];
    data_ratio = P_DATA_RATIO[2:0];
    init_start = 1;
    if (hit(9)) put_cmd1(2 * (cyc + 2), one(3));                       // a command before dfi_init_complete (DFI6-INIT-1)
    wait_hi(v_init_complete, 60, "dfi_init_complete");
    tick(1);
    if (hit(17)) begin
      put_cmd1(2 * (cyc + 1), one(3));                                    // a command with dfi_init_start still asserted (DFI6-INIT-8)
      tick(4);
    end
    init_start = 0;
    tick(6);
    // ---- a mode register write over the DFI: MR(MRA) = 0x31 (the PHY reports the device register at the end)
    m = 2 * (cyc + 4);
    put_cmd(m, pre2(4) | (14'(MRA) << 5), 14'h31, 0);
    m += 64;
    // ---- write / read traffic
    for (int i = 0; i < ntxn; i++) begin
      bg = i % P_BGS; ba = i % 4; row = 100 + i; col = 16 * (i % 4);
      put_cmd(m, (14'(row & 15) << 2) | (14'(ba) << 6) | (14'(bg) << 8), 14'((row >> 4) & 14'h3fff), 0);
      m += T_tRCD + 3;
      // write: command at m, enable at (m + 1) + tphy_wrlat for 8 data clocks (two beats each)
      for (int k = 0; k < 16; k++) data[k] = 16'(rnd()) & DMASK;
      cs2 = hit(4, i, 5);
      e = m + 1 + P_TPHY_WRLAT;
      put_cmd(m, pre2(6) | (14'(1) << 5) | (14'(ba) << 6) | (14'(bg) << 8), (14'((col >> 3) & 255) << 1) | (14'(1) << 10) | (14'(1) << 11), cs2);
      if (hit(1, i, 3)) e++;                                        // the write enable one data clock late (DFI6-WR-1)
      cslv = hit(3, i, 4) ? 2 : 1;                               // another rank selected during the write enable (DFI6-WR-4)
      put_en(1, e, hit(8, i, 4) ? 7 : 8, 2'(cslv));              // the write enable one clock short (DFI6-WR-3)
      for (int k = 0; k < 8; k++) put_data(e + k, data[2 * k], data[2 * k + 1]);
      for (int k = 0; k < 16; k++) exp_b.push_back(data[k]);
      n_writes++;
      m += P_WL + 8 + T_tWR + 12;
      // read back
      e = m + 1 + P_TRDDATA_EN;
      if (hit(7, i, 6)) e++;                                        // the read enable one data clock late (DFI6-RD-1)
      put_cmd(m, pre2(7) | (14'(1) << 5) | (14'(ba) << 6) | (14'(bg) << 8), 14'((col >> 2) & 511) | (14'(1) << 10), 0);
      put_en(0, e, hit(2, i, 6) ? 7 : 8, hit(10, i, 6) ? 2'd2 : 2'd1);   // 7 clocks: DFI6-RD-3; rank 1: DFI6-RD-6
      n_reads++;
      m += P_RL + 8 + 30;
      put_cmd1(m, one(3) | (14'(ba) << 6) | (14'(bg) << 8));
      m += T_tRP + 6;
      if (i % 4 == 3) begin put_cmd1(m, one(1)); n_refs++; m += T_tRFC1 + 8; end
      // do not run the schedule ring over: keep the program within 600 DFI clocks of the schedule
      until_cyc(m / 2 - 600);
    end
    until_cyc(m / 2 + 4);
    tick(6);
    // ---- low power control request (s4.11): request, wait for the acknowledge, hold, release
    lp_ctrl_req = 1; lp_ctrl_wakeup = 1;
    if (hit(6)) put_cmd1(2 * (cyc + 4), one(3));                        // a command inside the request (DFI6-LPC-8)
    wait_hi(v_lp_ctrl_ack, P_TLP_RESP + 4, "dfi_lp_ctrl_ack");
    tick(4);
    lp_ctrl_req = 0;
    wait_lo(v_lp_ctrl_ack, P_TLP_WAKEUP1 + 4, "dfi_lp_ctrl_ack");
    tick(4);
    n_lp++;
    // ---- low power data request
    lp_data_req = 1; lp_data_wakeup = 1;
    if (hit(11)) begin                                                    // a write command whose data enable falls inside the request (DFI6-LPD-8)
      m = 2 * (cyc + 1);
      put_cmd(m, pre2(6) | (14'(1) << 5), (14'(1) << 10) | (14'(1) << 11), 0);
      put_en(1, m + 1 + P_TPHY_WRLAT, 8, 2'd1);
    end
    wait_hi(v_lp_data_ack, P_TLP_RESP + 4, "dfi_lp_data_ack");
    tick(4);
    if (neg == 11) tick(P_TPHY_WRLAT / 2 + 8);
    lp_data_req = 0;
    wait_lo(v_lp_data_ack, P_TLP_WAKEUP1 + 4, "dfi_lp_data_ack");
    tick(4);
    n_lp++;
    // ---- controller update (s4.12): req for at least tctrlupd_min clocks, no command until the acknowledge is low again
    ctrlupd_req = 1;
    if (hit(12)) put_cmd1(2 * (cyc + 5), one(3));                       // a command while dfi_ctrlupd_ack is asserted (DFI6-UPD-2)
    if (hit(5)) begin tick(P_TCTRLUPD_MIN - 1); end                      // one clock short (DFI6-UPD-3)
    else if (hit(14)) begin tick(P_TCTRLUPD_MAX + 3); end                // one clock too long (DFI6-UPD-4)
    else tick(8);
    ctrlupd_req = 0;
    wait_lo(v_ctrlupd_ack, 8, "dfi_ctrlupd_ack");
    tick(4);
    n_upd++;
    // ---- PHY initiated update: the PHY raises dfi_phyupd_req, the controller acknowledges within tphyupd_resp
    phyupd_go = 1; tick(1); phyupd_go = 0;
    wait_hi(v_phyupd_req, 12, "dfi_phyupd_req");
    tick(2);
    phyupd_ack = 1;
    if (hit(15)) put_cmd1(2 * (cyc + 2), one(3));                       // a command while dfi_phyupd_ack is asserted (DFI6-UPD-6)
    tick(3);
    phyupd_ack = 0;
    wait_lo(v_phyupd_req, 12, "dfi_phyupd_req");
    tick(4);
    n_upd++;
    // ---- drain: the last reads are still in flight
    tick(40);
    begin
      int rd, mism, nb;
      mism = 0; nb = got_b.size();
      rd = nb / 16;
      $display("DFI-DDR5: %0d beats captured, %0d expected", nb, exp_b.size());
      for (int r = 0; r < n_reads; r++) begin
        if (r >= rd) begin mism++; continue; end
        for (int k = 0; k < 16; k++) if (got_b[r * 16 + k] !== exp_b[r * 16 + k]) begin mism++; break; end
      end
      if (neg == 0 && mism == 0 && rd == n_reads && timeouts == 0)
        $display("DFI-DDR5: PASS (%0d reads checked, %0d writes, %0d refreshes, %0d low power handshakes, %0d updates, %0d DFI clocks)", n_reads, n_writes, n_refs, n_lp, n_upd, cyc);
      else if (neg == 0)
        $display("DFI-DDR5: FAIL (%0d reads expected, %0d returned, %0d mismatches, %0d timeouts)", n_reads, rd, mism, timeouts);
      else
        $display("DFI-DDR5: NEG %0d done (%0d reads expected, %0d returned, %0d mismatches, %0d timeouts)", neg, n_reads, rd, mism, timeouts);
      if (fired) $display("DFI NEG-FIRED %0d", neg);
      if (neg != 0 && !fired) $display("DFI-DDR5: NEG %0d is not a fault of this testbench", neg);
    end
    tick(2);
    $finish;
  end

  // a watchdog: the run is bounded
  initial begin
    #(P_TCK_PS * 2 * 400000);
    $display("DFI-DDR5: TIMEOUT (watchdog)");
    $finish;
  end
endmodule
