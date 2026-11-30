// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E-DFI testbench for LPDDR5: an SV DFI 6.0.1 memory controller (this file) drives the LPDDR5 PHY foreign module (dfi_phy.sv, crates/dfi-phy-carc) at the
// frequency ratio the build selects (command / data 1:1 / 1:2, 1:1 / 1:4 or 1:2 / 1:4; P_CMD_PH / P_DATA_PH). The controller:
//   * initialization handshake, a mode register write over the DFI (MRW-1 / MRW-2, MR14), refresh (REFab every fourth transaction),
//   * the write clock: dfi_wck_en with dfi_wck_toggle = FULL_TOGGLE (DFI 6.0.1 encoding 'b11, s3.4, s4.6) free running from before the first command to the end
//     of the traffic, disabled for the low power and update handshakes,
//   * write / read traffic with a scoreboard (CAS(WS_WR) + WR, CAS(WS_RD) + RD; read words are taken in the rolling order of s4.8.4),
//   * low power control and data handshakes, controller update, PHY update.
// The DFI checker and the device checker report at the end (DFI VIOLATIONS, DFI DEVICE VIOLATIONS, DFIPHY STATS, DFIPHY RULE-COUNT).
// +NEG=<n> injects one one-step DFI fault (the table is in tools/dfi/run_all.sh). The time unit of the controller is the CK cycle `k`: command clock k is
// DFI clock k / P_CMD_PH, phase k % P_CMD_PH; data clock e (a WCK cycle) is DFI clock e / P_DATA_PH, phase e % P_DATA_PH.
`timescale 1ps/1ps
module tb;
`include "dfi_params.svh"
  parameter int NTXN = 12;
  parameter int NEG = 0;
  parameter int SEED = 1;
  localparam int N = 2048;
  localparam int MRA = 14;     // the mode register written over the DFI (VREF(DQ)-like, no effect on the timing of the run)
  localparam int RC = P_CMD_PH, RD = P_DATA_PH;

  // the DFI clock is RC CK cycles
  logic clk = 0;
  always #(P_TCK_PS * RC / 2) clk = ~clk;

  logic [7:0] wcktg = 8'hff;   // FULL_TOGGLE ('b11) in every phase; 'b10 is the DFI 5.x TOGGLE of the 2:1 sequence (NEG 21)
  logic init_start = 0, ctrlupd_req = 0, phyupd_ack = 0, lp_ctrl_req = 0, lp_data_req = 0, phyupd_go = 0, wck_free = 0;
  logic [2:0] cmd_ratio = 0, data_ratio = 0;
  logic [4:0] lp_ctrl_wakeup = 0, lp_data_wakeup = 0;
  logic [7:0] cs = 0, wrdata_cs = 0, rddata_cs = 0, wck_cs = 0, wck_toggle = 0;
  logic [55:0] cmdaddr = 0;
  logic [3:0] wrdata_en = 0, rddata_en = 0, wck_en = 0;
  logic [127:0] wrdata = 0;
  wire init_complete, ctrlupd_ack, phyupd_req, lp_ctrl_ack, lp_data_ack;
  wire [3:0] rddata_valid;
  wire [127:0] rddata;

  dfi_phy #(.MEM(1), .RC(RC), .RD(RD), .MRA(MRA), .DW(32)) phy (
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
  logic [3:0] s_wen [N], s_ren [N], s_wckoff [N];
  logic [7:0] s_wcs [N], s_rcs [N];
  logic [127:0] s_wd [N];
  int cyc = 0;
  initial for (int i = 0; i < N; i++) begin s_cs[i] = 0; s_ca[i] = 0; s_wen[i] = 0; s_ren[i] = 0; s_wckoff[i] = 0; s_wcs[i] = 0; s_rcs[i] = 0; s_wd[i] = 0; end
  always @(posedge clk) begin
    int j;
    cyc = cyc + 1;
    j = cyc % N;
    cs <= s_cs[j]; cmdaddr <= s_ca[j]; wrdata_en <= s_wen[j]; rddata_en <= s_ren[j]; wrdata_cs <= s_wcs[j]; rddata_cs <= s_rcs[j]; wrdata <= s_wd[j];
    // the write clock is free running while `wck_free` is set, except where a fault takes it away
    wck_en <= wck_free ? (4'hf & ~s_wckoff[j]) : 4'h0;
    wck_toggle <= wck_free ? wcktg : 8'h0;
    s_cs[j] = 0; s_wen[j] = 0; s_ren[j] = 0; s_wcs[j] = 0; s_rcs[j] = 0; s_wckoff[j] = 0;
  end

  // ---- LPDDR5 command words (JESD209-5C Table 201, as crates/lpddr5 encode.rs): dfi_cmdaddr = {CA at the falling edge, CA at the rising edge}
  function automatic logic [13:0] cw(input logic [6:0] r1, input logic [6:0] f1);
    return {f1, r1};
  endfunction
  function automatic logic [13:0] f_act1(input int bank, input int row_hi);
    return cw(7'b111 | (7'((row_hi >> 3) & 15) << 3), 7'(bank) | (7'(row_hi & 7) << 4));
  endfunction
  function automatic logic [13:0] f_act2(input int row_lo);
    return cw(7'b011 | (7'((row_lo >> 7) & 15) << 3), 7'(row_lo & 127));
  endfunction
  function automatic logic [13:0] f_cas(input bit ws_wr, input bit ws_rd);
    return cw(7'b1100 | (7'(ws_wr) << 4) | (7'(ws_rd) << 5), 7'h0);
  endfunction
  // column commands, BL16, C0..C5 = col: WR low3 = 110, RD low3 = 001
  function automatic logic [13:0] f_col(input bit rd, input int bank, input int col);
    logic [6:0] r1, f1;
    r1 = (rd ? 7'b001 : 7'b110) | (7'((col >> 3) & 7) << 4) | (7'(col & 1) << 3);
    f1 = 7'(bank) | (7'((col >> 1) & 3) << 4);
    return cw(r1, f1);
  endfunction
  function automatic logic [13:0] f_pre(input int bank);
    return cw(7'h78, 7'(bank));
  endfunction
  function automatic logic [13:0] f_refab();
    return cw(7'h38, 7'(1) << 6);
  endfunction

  // command clock k
  task automatic put_cmd(input int k, input logic [13:0] w);
    int c = (k / RC) % N, p = k % RC;
    s_ca[c][p * 14 +: 14] = w;
    s_cs[c][p * 2 +: 2] = 2'b01;
  endtask
  // `n` data clocks from data clock e
  task automatic put_en(input bit write, input int e, input int n, input logic [1:0] csv);
    for (int k = e; k < e + n; k++) begin
      int c = (k / RD) % N, p = k % RD;
      if (write) begin s_wen[c][p] = 1; s_wcs[c][p * 2 +: 2] = csv; end
      else begin s_ren[c][p] = 1; s_rcs[c][p * 2 +: 2] = csv; end
    end
  endtask
  task automatic put_data(input int e, input logic [15:0] b0, input logic [15:0] b1);
    s_wd[(e / RD) % N][(e % RD) * 32 +: 32] = {b1, b0};
  endtask
  task automatic put_wckoff(input int e, input int n);
    for (int k = e; k < e + n; k++) s_wckoff[(k / RD) % N][k % RD] = 1;
  endtask

  // ---- program helpers
  task automatic tick(input int n); repeat (n) @(negedge clk); endtask
  task automatic until_cyc(input int c); while (cyc < c) @(negedge clk); endtask
  int timeouts = 0;
  task automatic wait_hi(ref logic w, input int lim, input string what);
    int k = 0;
    while (w !== 1'b1 && k < lim) begin @(negedge clk); k++; end
    if (w !== 1'b1) begin timeouts++; $display("DFI-LPDDR5: TIMEOUT waiting for %s", what); end
  endtask
  task automatic wait_lo(ref logic w, input int lim, input string what);
    int k = 0;
    while (w !== 1'b0 && k < lim) begin @(negedge clk); k++; end
    if (w !== 1'b0) begin timeouts++; $display("DFI-LPDDR5: TIMEOUT waiting for %s to fall", what); end
  endtask
  logic v_init_complete, v_ctrlupd_ack, v_phyupd_req, v_lp_ctrl_ack, v_lp_data_ack;
  always @(*) begin
    v_init_complete = init_complete; v_ctrlupd_ack = ctrlupd_ack; v_phyupd_req = phyupd_req; v_lp_ctrl_ack = lp_ctrl_ack; v_lp_data_ack = lp_data_ack;
  end

  // ---- scoreboard: the read words arrive in the rolling order of s4.8.4: the valid words of a DFI clock are the cyclic run that starts at the pointer
  logic [15:0] exp_b [$];
  logic [15:0] got_b [$];
  int rptr = 0;
  always @(posedge clk) begin
    int nv, pos;
    nv = 0;
    for (int w = 0; w < RD; w++) if (rddata_valid[w]) nv++;
    for (int i = 0; i < nv; i++) begin
      pos = (rptr + i) % RD;
      got_b.push_back(rddata[pos * 32 +: 16]);
      got_b.push_back(rddata[pos * 32 + 16 +: 16]);
    end
    rptr = (rptr + nv) % RD;
  end

  int rng;
  function automatic int rnd();
    rng = rng * 1664525 + 1013904223;
    return (rng >> 8) & 32'hffffff;
  endfunction

  int neg;
  bit fired = 0;
  function automatic bit hit(input int id, input int i = -1, input int at = -1);
    if (neg == id && i == at) begin fired = 1; return 1; end
    return 0;
  endfunction
  int ntxn;
  int n_reads, n_writes, n_refs, n_lp, n_upd;

  initial begin
    int v, k, wr_k, rd_k, e;
    logic [15:0] data [16];
    int bank, row, col, cslv;
    neg = NEG; ntxn = NTXN; rng = SEED;
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    // ---- initialization (s4.1)
    @(negedge clk);
    tick(2);
    cmd_ratio = hit(13) ? 3'd2 : P_CMD_RATIO[2:0];
    data_ratio = P_DATA_RATIO[2:0];
    init_start = 1;
    if (hit(9)) put_cmd(RC * (cyc + 2), f_pre(0));                        // a command before dfi_init_complete (DFI6-INIT-1)
    wait_hi(v_init_complete, 60, "dfi_init_complete");
    tick(1);
    if (hit(17)) begin
      put_cmd(RC * (cyc + 1), f_pre(0));                                  // a command with dfi_init_start still asserted (DFI6-INIT-8)
      tick(4);
    end
    init_start = 0;
    tick(6);
    // ---- the write clock runs from here (free running, s4.6)
    wcktg = hit(21) ? 8'haa : 8'hff;                                      // the DFI 5.x encoding of the running WCK at 2:1 (not a DFI rule)
    wck_free = 1;
    tick(2);
    // ---- a mode register write over the DFI: MRW-1 (MA), MRW-2 (OP) in consecutive command clocks
    k = RC * (cyc + 4);
    put_cmd(k, cw(7'h58, 7'(MRA)));
    put_cmd(k + 1, cw(7'b0001000 | (7'(0) << 6), 7'h31));
    k += 64;
    // ---- write / read traffic
    for (int i = 0; i < ntxn; i++) begin
      bank = i % 16; row = 'h100 + i; col = i % 4;
      put_cmd(k, f_act1(bank, row >> 11));
      put_cmd(k + 1, f_act2(row & 'h7ff));
      k += T_tRCD + 2;
      // write: CAS(WS_WR) at k, WR at k + 1; the enable starts tphy_wrlat data clocks after the WR clock
      for (int j = 0; j < 16; j++) data[j] = 16'(rnd());
      put_cmd(k, f_cas(1, 0));
      wr_k = k + 1;
      put_cmd(wr_k, f_col(0, bank, col));
      e = wr_k * P_CKR + P_TPHY_WRLAT;
      if (hit(1, i, 3)) e += RD;                                          // the write enable one DFI clock late (DFI6-WR-1)
      cslv = hit(3, i, 4) ? 2 : 1;                                       // another rank selected during the write enable (DFI6-WR-4)
      put_en(1, e, hit(8, i, 4) ? 7 : 8, 2'(cslv));                       // one clock short (DFI6-WR-3)
      if (hit(19, i, 5)) put_wckoff(e + P_WCK_WR_LEAD, 8);                // no dfi_wck_en where a write transfer is at the pins (DFI6-WCK-3)
      for (int j = 0; j < 8; j++) put_data(e + j, data[2 * j], data[2 * j + 1]);
      for (int j = 0; j < 16; j++) exp_b.push_back(data[j]);
      n_writes++;
      k = wr_k + P_WL + 12 + T_tWTR + 4;
      // read back: CAS(WS_RD) at k, RD at k + 1
      put_cmd(k, f_cas(0, 1));
      rd_k = k + 1;
      put_cmd(rd_k, f_col(1, bank, col));
      e = rd_k * P_CKR + P_TRDDATA_EN;
      if (hit(7, i, 6)) e += RD;                                          // the read enable one DFI clock late (DFI6-RD-1)
      put_en(0, e, hit(2, i, 6) ? 7 : 8, hit(10, i, 6) ? 2'd2 : 2'd1);   // 7 clocks: DFI6-RD-3; rank 1: DFI6-RD-6
      n_reads++;
      k = rd_k + P_RL + 12;
      put_cmd(k, f_pre(bank));
      k += T_tRP + 4;
      if (i % 4 == 3) begin put_cmd(k, f_refab()); n_refs++; k += T_tRFC + 8; end
      until_cyc(k / RC - 600);
    end
    until_cyc(k / RC + 4);
    // ---- the write clock is disabled before the DFI changes hands (s4.6)
    wck_free = 0;
    tick(6);
    // ---- low power control request (s4.11)
    lp_ctrl_req = 1; lp_ctrl_wakeup = 1;
    if (hit(6)) put_cmd(RC * (cyc + 4), f_pre(0));                        // a command inside the request (DFI6-LPC-8)
    wait_hi(v_lp_ctrl_ack, P_TLP_RESP + 4, "dfi_lp_ctrl_ack");
    tick(4);
    lp_ctrl_req = 0;
    wait_lo(v_lp_ctrl_ack, P_TLP_WAKEUP1 + 4, "dfi_lp_ctrl_ack");
    tick(4);
    n_lp++;
    // ---- low power data request
    lp_data_req = 1; lp_data_wakeup = 1;
    if (hit(11)) begin                                                    // a write whose data enable falls inside the request (DFI6-LPD-8)
      wck_free = 1;                                                       // (the WCK is on: only the low power data rule is under test)
      k = RC * (cyc + 1);
      put_cmd(k, f_cas(1, 0));
      put_cmd(k + 1, f_col(0, 0, 0));
      put_en(1, (k + 1) * P_CKR + P_TPHY_WRLAT, 8, 2'd1);
    end
    wait_hi(v_lp_data_ack, P_TLP_RESP + 4, "dfi_lp_data_ack");
    tick(4);
    if (neg == 11) tick((P_TPHY_WRLAT + 8) / RD + 6);
    lp_data_req = 0;
    wck_free = 0;
    wait_lo(v_lp_data_ack, P_TLP_WAKEUP1 + 4, "dfi_lp_data_ack");
    tick(4);
    n_lp++;
    // ---- controller update (s4.12)
    ctrlupd_req = 1;
    if (hit(12)) put_cmd(RC * (cyc + 5), f_pre(0));                       // a command while dfi_ctrlupd_ack is asserted (DFI6-UPD-2)
    if (hit(20)) wck_free = 1;                                            // the WCK enabled while the update is acknowledged (DFI6-WCK-2)
    if (neg == 5) begin tick(P_TCTRLUPD_MIN - 1); fired = 1; end         // one clock short (DFI6-UPD-3)
    else if (hit(14)) begin tick(P_TCTRLUPD_MAX + 3); end                 // one clock too long (DFI6-UPD-4)
    else tick(8);
    ctrlupd_req = 0;
    wait_lo(v_ctrlupd_ack, 8, "dfi_ctrlupd_ack");
    wck_free = 0;
    tick(4);
    n_upd++;
    // ---- PHY initiated update
    phyupd_go = 1; tick(1); phyupd_go = 0;
    wait_hi(v_phyupd_req, 12, "dfi_phyupd_req");
    tick(2);
    phyupd_ack = 1;
    if (hit(15)) put_cmd(RC * (cyc + 2), f_pre(0));                       // a command while dfi_phyupd_ack is asserted (DFI6-UPD-6)
    tick(3);
    phyupd_ack = 0;
    wait_lo(v_phyupd_req, 12, "dfi_phyupd_req");
    tick(4);
    n_upd++;
    tick(40);
    begin
      int rd, mism, nb;
      mism = 0; nb = got_b.size();
      rd = nb / 16;
      $display("DFI-LPDDR5: %0d beats captured, %0d expected", nb, exp_b.size());
      for (int r = 0; r < n_reads; r++) begin
        if (r >= rd) begin mism++; continue; end
        for (int j = 0; j < 16; j++) if (got_b[r * 16 + j] !== exp_b[r * 16 + j]) begin mism++; break; end
      end
      if (neg == 0 && mism == 0 && rd == n_reads && timeouts == 0)
        $display("DFI-LPDDR5: PASS (%0d:%0d ratio, %0d reads checked, %0d writes, %0d refreshes, %0d low power handshakes, %0d updates, %0d DFI clocks)", RC, RD, n_reads, n_writes, n_refs, n_lp, n_upd, cyc);
      else if (neg == 0)
        $display("DFI-LPDDR5: FAIL (%0d reads expected, %0d returned, %0d mismatches, %0d timeouts)", n_reads, rd, mism, timeouts);
      else
        $display("DFI-LPDDR5: NEG %0d done (%0d reads expected, %0d returned, %0d mismatches, %0d timeouts)", neg, n_reads, rd, mism, timeouts);
      if (fired) $display("DFI NEG-FIRED %0d", neg);
      if (neg != 0 && !fired) $display("DFI-LPDDR5: NEG %0d is not a fault of this testbench", neg);
    end
    tick(2);
    $finish;
  end

  initial begin
    #(P_TCK_PS * 400000);
    $display("DFI-LPDDR5: TIMEOUT (watchdog)");
    $finish;
  end
endmodule
