// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E-DFI testbench for LPDDR6: an SV DFI 6.0.1 memory controller (this file) drives the LPDDR6 PHY foreign module (dfi_phy.sv, crates/dfi-phy-carc) at the
// frequency ratio the build selects (command / data 1:1 / 1:2 or 1:2 / 1:4, DFI 6.0.1 s2.1, F31 to F34). One sub-channel of a 12-DQ x 24-beat device.
//   * CA mapping (s3.1.2.2, T16): dfi_cmdaddr[3:0] rising edge CA, [7:4] falling edge CA; a command is two command clocks with dfi_cs high in both (s4.3.5.2);
//     it starts on an even CK cycle (the CK synchronization of the DFI clock),
//   * the packet: DFI 6.0.1 defines no LPDDR6 packet mapping; here the controller forms the 12 x 24 packet of JESD209-6 s2.4.2 (payload bit n at the (DQ, beat) of
//     lpddr6::packet::payload_index) and DFI carries pin-order beats, two beats per data phase (docs/design/dfi.md),
//   * the write clock: dfi_wck_en with FULL_TOGGLE in a window around each transfer (s4.6, F88 / F89),
//   * initialization, a mode register write over the DFI (MRW-1 / MRW-2), refresh, scoreboard (read words in the rolling order of s4.8.4), low power control and
//     data, controller update, PHY update.
// +NEG=<n> injects one one-step DFI fault (the table is in tools/dfi/run_all.sh). Time unit of the program: the CK cycle k (even for a command); command clock k is
// DFI clock k / P_CMD_PH, phase k % P_CMD_PH; data clock e (a WCK cycle) is DFI clock e / P_DATA_PH, phase e % P_DATA_PH.
`timescale 1ps/1ps
module tb;
`include "dfi_params.svh"
  parameter int NTXN = 12;
  parameter int NEG = 0;
  parameter int SEED = 1;
  localparam int N = 2048;
  localparam int MRA = 13;     // the mode register written over the DFI
  localparam int RC = P_CMD_PH, RD = P_DATA_PH;

  logic clk = 0;
  always #(P_TCK_PS * RC / 2) clk = ~clk;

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

  dfi_phy #(.MEM(2), .RC(RC), .RD(RD), .MRA(MRA), .DW(32)) phy (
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
  logic [3:0] s_wen [N], s_ren [N], s_wck [N];
  logic [7:0] s_wcs [N], s_rcs [N];
  logic [127:0] s_wd [N];
  int cyc = 0;
  initial for (int i = 0; i < N; i++) begin s_cs[i] = 0; s_ca[i] = 0; s_wen[i] = 0; s_ren[i] = 0; s_wck[i] = 0; s_wcs[i] = 0; s_rcs[i] = 0; s_wd[i] = 0; end
  always @(posedge clk) begin
    int j;
    cyc = cyc + 1;
    j = cyc % N;
    cs <= s_cs[j]; cmdaddr <= s_ca[j]; wrdata_en <= s_wen[j]; rddata_en <= s_ren[j]; wrdata_cs <= s_wcs[j]; rddata_cs <= s_rcs[j]; wrdata <= s_wd[j];
    wck_en <= s_wck[j];
    wck_toggle <= (s_wck[j] != 0) ? 8'hff : 8'h00;      // FULL_TOGGLE ('b11) in the enabled phases
    s_cs[j] = 0; s_wen[j] = 0; s_ren[j] = 0; s_wcs[j] = 0; s_rcs[j] = 0; s_wck[j] = 0;
  end

  // ---- LPDDR6 command words (JESD209-6 Table 254, as crates/lpddr6 command.rs encode): word = {CA at the falling edge, CA at the rising edge}
  function automatic logic [3:0] bank_f2(input int b);
    int ba = b & 3, bg = (b >> 2) & 3;
    return 4'((ba & 1) | (((ba >> 1) & 1) << 1) | ((bg & 1) << 2) | (((bg >> 1) & 1) << 3));
  endfunction
  function automatic logic [7:0] cw(input logic [3:0] r, input logic [3:0] f);
    return {f, r};
  endfunction
  // the two words of a command (w1, w2)
  task automatic w_act1(input int bank, input int row_hi, output logic [7:0] w1, output logic [7:0] w2);
    w1 = cw(4'b0111, 4'(1 | (((row_hi >> 4) & 1) << 1) | (((row_hi >> 5) & 1) << 2)));
    w2 = cw(4'(row_hi & 15), bank_f2(bank));
  endtask
  task automatic w_act2(input int row_lo, output logic [7:0] w1, output logic [7:0] w2);
    w1 = cw(4'b0111, 4'(((row_lo >> 8) & 7) << 1));
    w2 = cw(4'((row_lo >> 4) & 15), 4'(row_lo & 15));
  endtask
  task automatic w_col(input bit rd, input int bank, input int col, output logic [7:0] w1, output logic [7:0] w2);
    w1 = cw((rd ? 4'b0011 : 4'b0101) | 4'b1000, 4'((col & 1) | (((col >> 1) & 1) << 1)));       // WS = 1, AP = 0
    w2 = cw(4'((col >> 2) & 15), bank_f2(bank));
  endtask
  task automatic w_pre(input int bank, output logic [7:0] w1, output logic [7:0] w2);
    w1 = cw(4'b0000, 4'b0011);
    w2 = cw(4'b0000, bank_f2(bank));
  endtask
  task automatic w_refab(output logic [7:0] w1, output logic [7:0] w2);
    w1 = cw(4'b0000, 4'b0001);
    w2 = cw(4'b1000, 4'b0000);
  endtask
  task automatic w_mrw(input int ma, input int op, output logic [7:0] w1, output logic [7:0] w2, output logic [7:0] w3, output logic [7:0] w4);
    w1 = cw(4'b0001, 4'b0100);
    w2 = cw(4'(ma >> 4), 4'(ma & 15));
    w3 = cw(4'b0001, 4'b0011);
    w4 = cw(4'(op >> 4), 4'(op & 15));
  endtask

  // a command: the two words at command clocks k and k + 1, dfi_cs in both (s4.3.5.2); `drop2`: a fault, dfi_cs low in the second clock
  task automatic put_word(input int k, input logic [7:0] w, input bit csv);
    int c = (k / RC) % N, p = k % RC;
    s_ca[c][p * 14 +: 14] = {6'b0, w};
    if (csv) s_cs[c][p * 2 +: 2] = 2'b01;
  endtask
  task automatic put_cmd(input int k, input logic [7:0] w1, input logic [7:0] w2, input bit drop2);
    put_word(k, w1, 1);
    put_word(k + 1, w2, !drop2);
  endtask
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
  task automatic put_wck(input int a, input int b, input bit on);
    for (int k = a; k < b; k++) s_wck[(k / RD) % N][k % RD] = on;
  endtask

  // ---- the packet (lpddr6::packet::payload_index): payload bit index at (dq, beat), -1 for the 32 non-payload slots
  function automatic int pidx(input int dq, input int beat);
    int g = beat / 4, s = beat % 4, base;
    case (g)
      0: base = 4 * dq;
      1: base = 48 + 4 * dq;
      2: begin if (dq <= 3) base = 96 + 4 * dq; else if (dq >= 6 && dq <= 9) base = 112 + 4 * (dq - 6); else return -1; end
      3: base = 128 + 4 * dq;
      4: base = 176 + 4 * dq;
      default: begin if (dq <= 3) base = 224 + 4 * dq; else if (dq >= 6 && dq <= 9) base = 240 + 4 * (dq - 6); else return -1; end
    endcase
    return base + s;
  endfunction

  // ---- program helpers
  task automatic tick(input int n); repeat (n) @(negedge clk); endtask
  task automatic until_cyc(input int c); while (cyc < c) @(negedge clk); endtask
  int timeouts = 0;
  task automatic wait_hi(ref logic w, input int lim, input string what);
    int k = 0;
    while (w !== 1'b1 && k < lim) begin @(negedge clk); k++; end
    if (w !== 1'b1) begin timeouts++; $display("DFI-LPDDR6: TIMEOUT waiting for %s", what); end
  endtask
  task automatic wait_lo(ref logic w, input int lim, input string what);
    int k = 0;
    while (w !== 1'b0 && k < lim) begin @(negedge clk); k++; end
    if (w !== 1'b0) begin timeouts++; $display("DFI-LPDDR6: TIMEOUT waiting for %s to fall", what); end
  endtask
  logic v_init_complete, v_ctrlupd_ack, v_phyupd_req, v_lp_ctrl_ack, v_lp_data_ack;
  always @(*) begin
    v_init_complete = init_complete; v_ctrlupd_ack = ctrlupd_ack; v_phyupd_req = phyupd_req; v_lp_ctrl_ack = lp_ctrl_ack; v_lp_data_ack = lp_data_ack;
  end

  // ---- scoreboard: read words in the rolling order (s4.8.4)
  logic [255:0] exp_p [$];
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
    int v, k, a, w, r, pre, e, d, bank, row, col, cslv;
    logic [7:0] w1, w2, w3, w4;
    logic [255:0] pl;
    logic [15:0] beat [24];
    neg = NEG; ntxn = NTXN; rng = SEED;
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    // ---- initialization (s4.1)
    @(negedge clk);
    tick(2);
    cmd_ratio = hit(13) ? 3'd2 : P_CMD_RATIO[2:0];
    data_ratio = P_DATA_RATIO[2:0];
    init_start = 1;
    if (hit(9)) begin w_pre(0, w1, w2); put_cmd(2 * ((RC * (cyc + 3) + 1) / 2), w1, w2, 0); end   // a command before dfi_init_complete (DFI6-INIT-1)
    wait_hi(v_init_complete, 60, "dfi_init_complete");
    tick(1);
    if (hit(17)) begin                                                    // a command with dfi_init_start still asserted (DFI6-INIT-8)
      w_pre(0, w1, w2);
      put_cmd(2 * ((RC * (cyc + 2) + 1) / 2), w1, w2, 0);
      tick(5);
    end
    init_start = 0;
    tick(6);
    // ---- a mode register write over the DFI: MRW-1, MRW-2 two clocks apart
    k = (RC * (cyc + 4) + 1) & ~1;
    w_mrw(MRA, 8'h31, w1, w2, w3, w4);
    put_cmd(k, w1, w2, 0);
    put_cmd(k + 2, w3, w4, 0);
    k += 64;
    // ---- write / read traffic
    for (int i = 0; i < ntxn; i++) begin
      bank = i % 16; row = 'h100 + i; col = i % 4;
      a = k;
      w_act1(bank, row >> 11, w1, w2);
      put_cmd(a, w1, w2, 0);
      w_act2(row & 'h7ff, w1, w2);
      put_cmd(a + 2, w1, w2, 0);
      // write at an even cycle after tRCD
      w = (a + 2 + T_tRCD + 4 + 1) & ~1;
      for (int j = 0; j < 8; j++) pl[32 * j +: 32] = rnd() ^ (rnd() << 12);
      w_col(0, bank, col, w1, w2);
      put_cmd(w, w1, w2, hit(4, i, 2));                                   // dfi_cs low in the second clock of the command (DFI6-CA-1)
      e = (w + 1) * 2 + P_TPHY_WRLAT;
      if (hit(1, i, 3)) e += RD;                                          // the write enable one DFI clock late (DFI6-WR-1)
      cslv = hit(3, i, 4) ? 2 : 1;                                       // another rank selected during the write enable (DFI6-WR-4)
      put_en(1, e, hit(8, i, 4) ? 11 : 12, 2'(cslv));                     // one clock short (DFI6-WR-3)
      for (int b = 0; b < 24; b++) begin
        beat[b] = 0;
        for (int dq = 0; dq < 12; dq++) if (pidx(dq, b) >= 0) beat[b][dq] = pl[pidx(dq, b)];
      end
      for (int j = 0; j < 12; j++) put_data(e + j, beat[2 * j], beat[2 * j + 1]);
      exp_p.push_back(pl);
      n_writes++;
      d = w + 1 + P_WL;
      put_wck(2 * (d - 2), 2 * (d + 8), 1);
      if (hit(19, i, 5)) put_wck(e + P_WCK_WR_LEAD, e + P_WCK_WR_LEAD + 12, 0);   // no dfi_wck_en where the write is at the pins (DFI6-WCK-3)
      // read back
      r = (w + 1 + (P_WL + 6 + T_tWTR) + 4 + 1) & ~1;
      w_col(1, bank, col, w1, w2);
      put_cmd(r, w1, w2, 0);
      e = (r + 1) * 2 + P_TRDDATA_EN;
      if (hit(7, i, 6)) e += RD;                                          // the read enable one DFI clock late (DFI6-RD-1)
      put_en(0, e, hit(2, i, 6) ? 11 : 12, hit(10, i, 6) ? 2'd2 : 2'd1);  // 11 clocks: DFI6-RD-3; rank 1: DFI6-RD-6
      n_reads++;
      d = r + 1 + P_RL;
      put_wck(2 * (d - 2), 2 * (d + 8), 1);
      pre = (r + 1 + P_RL + 14 + 1) & ~1;
      if (pre < a + T_tRAS + 2) pre = (a + T_tRAS + 2 + 1) & ~1;
      w_pre(bank, w1, w2);
      put_cmd(pre, w1, w2, 0);
      k = (pre + T_tRP + 6 + 1) & ~1;
      if (i % 4 == 3) begin w_refab(w1, w2); put_cmd(k, w1, w2, 0); n_refs++; k = (k + T_tRFC + 12 + 1) & ~1; end
      until_cyc(k / RC - 600);
    end
    until_cyc(k / RC + 4);
    tick(6);
    // ---- low power control request (s4.11)
    lp_ctrl_req = 1; lp_ctrl_wakeup = 1;
    if (hit(6)) begin w_pre(0, w1, w2); put_cmd(2 * ((RC * (cyc + 4) + 1) / 2), w1, w2, 0); end   // a command inside the request (DFI6-LPC-8)
    wait_hi(v_lp_ctrl_ack, P_TLP_RESP + 4, "dfi_lp_ctrl_ack");
    tick(4);
    lp_ctrl_req = 0;
    wait_lo(v_lp_ctrl_ack, P_TLP_WAKEUP1 + 4, "dfi_lp_ctrl_ack");
    tick(4);
    n_lp++;
    // ---- low power data request
    lp_data_req = 1; lp_data_wakeup = 1;
    if (hit(11)) begin                                                    // a write whose data enable falls inside the request (DFI6-LPD-8)
      k = (RC * (cyc + 1) + 1) & ~1;
      w_col(0, 0, 0, w1, w2);
      put_cmd(k, w1, w2, 0);
      put_en(1, (k + 1) * 2 + P_TPHY_WRLAT, 12, 2'd1);
      put_wck(2 * (k + 1 + P_WL - 2), 2 * (k + 1 + P_WL + 8), 1);
    end
    wait_hi(v_lp_data_ack, P_TLP_RESP + 4, "dfi_lp_data_ack");
    tick(4);
    if (neg == 11) tick((P_TPHY_WRLAT + 12) / RD + 6);
    lp_data_req = 0;
    wait_lo(v_lp_data_ack, P_TLP_WAKEUP1 + 4, "dfi_lp_data_ack");
    tick(4);
    n_lp++;
    // ---- controller update (s4.12)
    ctrlupd_req = 1;
    if (hit(12)) begin w_pre(0, w1, w2); put_cmd(2 * ((RC * (cyc + 5) + 1) / 2), w1, w2, 0); end   // a command while dfi_ctrlupd_ack is asserted (DFI6-UPD-2)
    if (hit(20)) put_wck(RD * (cyc + 3), RD * (cyc + 6), 1);              // the WCK enabled while the update is acknowledged (DFI6-WCK-2)
    if (neg == 5) begin tick(P_TCTRLUPD_MIN - 1); fired = 1; end         // one clock short (DFI6-UPD-3)
    else if (hit(14)) begin tick(P_TCTRLUPD_MAX + 3); end                 // one clock too long (DFI6-UPD-4)
    else tick(8);
    ctrlupd_req = 0;
    wait_lo(v_ctrlupd_ack, 8, "dfi_ctrlupd_ack");
    tick(4);
    n_upd++;
    // ---- PHY initiated update
    phyupd_go = 1; tick(1); phyupd_go = 0;
    wait_hi(v_phyupd_req, 12, "dfi_phyupd_req");
    tick(2);
    phyupd_ack = 1;
    if (hit(15)) begin w_pre(0, w1, w2); put_cmd(2 * ((RC * (cyc + 2) + 1) / 2), w1, w2, 0); end   // a command while dfi_phyupd_ack is asserted (DFI6-UPD-6)
    tick(3);
    phyupd_ack = 0;
    wait_lo(v_phyupd_req, 12, "dfi_phyupd_req");
    tick(4);
    n_upd++;
    tick(40);
    begin
      int rd, mism, nb;
      logic [255:0] g;
      mism = 0; nb = got_b.size();
      rd = nb / 24;
      $display("DFI-LPDDR6: %0d beats captured, %0d expected", nb, 24 * n_reads);
      for (int q = 0; q < n_reads; q++) begin
        if (q >= rd) begin mism++; continue; end
        g = 0;
        for (int b = 0; b < 24; b++) for (int dq = 0; dq < 12; dq++) if (pidx(dq, b) >= 0) g[pidx(dq, b)] = got_b[q * 24 + b][dq];
        if (g !== exp_p[q]) mism++;
      end
      if (neg == 0 && mism == 0 && rd == n_reads && timeouts == 0)
        $display("DFI-LPDDR6: PASS (%0d:%0d ratio, %0d reads checked, %0d writes, %0d refreshes, %0d low power handshakes, %0d updates, %0d DFI clocks)", RC, RD, n_reads, n_writes, n_refs, n_lp, n_upd, cyc);
      else if (neg == 0)
        $display("DFI-LPDDR6: FAIL (%0d reads expected, %0d returned, %0d mismatches, %0d timeouts)", n_reads, rd, mism, timeouts);
      else
        $display("DFI-LPDDR6: NEG %0d done (%0d reads expected, %0d returned, %0d mismatches, %0d timeouts)", neg, n_reads, rd, mism, timeouts);
      if (fired) $display("DFI NEG-FIRED %0d", neg);
      if (neg != 0 && !fired) $display("DFI-LPDDR6: NEG %0d is not a fault of this testbench", neg);
    end
    tick(2);
    $finish;
  end

  initial begin
    #(P_TCK_PS * 400000);
    $display("DFI-LPDDR6: TIMEOUT (watchdog)");
    $finish;
  end
endmodule
