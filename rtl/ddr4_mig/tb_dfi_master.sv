// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// An independent DFI master for the attach-at-DFI shell `ddr4_dfi_phy` (rtl/ddr4_mig/ddr4_mig_cores.sv): a controller written in SystemVerilog
// that is NOT the Rust controller of crates/ddr4-mig. It is the reference controller of the E2E-DDR4 gate (rtl/ddr4_ref_ctrl/ddr4_ref_ctrl.sv:
// power-up and mode registers, random BL8 / BC4 traffic with page hits and misses, auto precharge, refresh, power-down, self refresh and a
// scoreboard of every read) behind a small DFI adapter written here from docs/ref/dfi:
//
//   * the controller issues one command per memory clock; the adapter groups the commands of four consecutive memory clocks into one DFI
//     cycle (phase p = the clock's position), driving them one DFI cycle later (a uniform 4 memory clocks of extra command latency);
//   * a WRITE at DFI slot g gets `dfi_wrdata_en` for BL/2 memory clocks from slot g + tphy_wrlat (= WL - 1), two beats per clock, byte index
//     beat * 9 + lane; a READ gets `dfi_rddata_en` from slot g + trddata_en (= RL); read data returns with `dfi_rddata_valid`, tphy_rdlat (8)
//     after the enable, and is handed back to the controller as one burst;
//   * `dfi_init_start` is held from time 0, the controller waits (200 us reset) far longer than `dfi_init_complete` takes.
//
// The DRAM side is eight x8 components (module ddr4_comp, tools/ddr4/gen_shell.py) on the shell's pins, or with +DDR4_PATH=fast nothing.
// Prints  DFIM: PASS (<reads> reads checked, <writes> writes, <refreshes> refreshes, <n> DFI cycles)  or  DFIM: FAIL ...; the shell's monitor
// prints `DFI VIOLATIONS: <n>` and the devices `DDR4 VIOLATIONS: <n>`.
// Fault runs (+FAULT=<n>), each of which the DFI monitor must name: 1 write data enable one memory clock late (DFI-WR-1), 2 the last clock of
// every read data enable dropped (DFI-RD-3), 3 dfi_wrdata_cs_n high during a write data enable (DFI-WR-4), 4 an unknown bit on dfi_cs_n (DFI-X-1).
`timescale 1ps/1ps
`include "ddr4_dfi.svh"
module tb;
`include "ddr4_params.svh"
  parameter int RESET_PS = 2000000;
  parameter int CKE_PS = 2000000;
  localparam int LANES = 8;
  localparam int WLAT = P_CWL + P_AL - 1;      // tphy_wrlat of the model: the PHY delays the write waveform by one clock
  localparam int RLAT = P_CL + P_AL;
  localparam int HI = P_TCK_PS - P_TCK_PS / 2;
  localparam int LO = P_TCK_PS / 2;

  // ---------------------------------------------------------------- the shell and the devices
  // the DFI bundle (rtl/ddr4_mig/ddr4_dfi.svh): controller to PHY driven here, PHY to controller observed
  logic [71:0] dfi_address, dfi_wrdata_mask;
  logic [7:0] dfi_bank, dfi_bg;
  logic [3:0] dfi_act_n, dfi_cs_n, dfi_cke, dfi_odt, dfi_reset_n, dfi_parity_in, dfi_dram_clk_disable, dfi_wrdata_en, dfi_wrdata_cs_n, dfi_rddata_en, dfi_rddata_cs_n, dfi_lp_wakeup;
  logic [11:0] dfi_cid;
  logic [575:0] dfi_wrdata;
  logic dfi_init_start, dfi_ctrlupd_req, dfi_phyupd_ack, dfi_lp_ctrl_req, dfi_lp_data_req, dfi_wrlvl_en, dfi_wrlvl_strobe, dfi_rdlvl_en, dfi_rdlvl_gate_en;
  wire [575:0] dfi_rddata;
  wire [3:0] dfi_rddata_valid, dfi_alert_n;
  wire dfi_init_complete, dfi_ctrlupd_ack, dfi_phyupd_req, dfi_lp_ack, dfi_err;
  wire [1:0] dfi_phyupd_type;
  wire [8:0] dfi_wrlvl_resp, dfi_rdlvl_resp;
  wire dfi_clk;
  wire ck_t, ck_c, reset_n, act_n, odt;
  wire [0:0] cke, cs_n;
  wire [16:0] adr;
  wire [1:0] bg, ba;
  wire [LANES-1:0] dqs_t, dqs_c, dm;
  wire [8*LANES-1:0] dq;
  wire alert_bus;

  ddr4_dfi_phy #(.GRADE(P_GRADE), .TCK_PS(P_TCK_PS), .WIDTH(8), .DENSITY_GB(4), .LANES(LANES), .ECC(0), .DM(0), .MONITOR(1), .RANKS(1)) phy (
    .dfi_clk(dfi_clk),
    .dfi_address, .dfi_bank, .dfi_bg, .dfi_act_n, .dfi_cs_n, .dfi_cke, .dfi_odt, .dfi_reset_n, .dfi_cid, .dfi_parity_in,
    .dfi_dram_clk_disable, .dfi_wrdata_en, .dfi_wrdata_cs_n, .dfi_wrdata, .dfi_wrdata_mask, .dfi_rddata_en, .dfi_rddata_cs_n,
    .dfi_init_start, .dfi_ctrlupd_req, .dfi_phyupd_ack, .dfi_lp_ctrl_req, .dfi_lp_data_req, .dfi_lp_wakeup, .dfi_wrlvl_en,
    .dfi_wrlvl_strobe, .dfi_rdlvl_en, .dfi_rdlvl_gate_en,
    .dfi_rddata, .dfi_rddata_valid, .dfi_alert_n, .dfi_init_complete, .dfi_ctrlupd_ack, .dfi_phyupd_req, .dfi_phyupd_type,
    .dfi_lp_ack, .dfi_wrlvl_resp, .dfi_rdlvl_resp, .dfi_err,
    .ddr4_ck_t(ck_t), .ddr4_ck_c(ck_c), .ddr4_reset_n(reset_n), .ddr4_cke(cke), .ddr4_cs_n(cs_n), .ddr4_act_n(act_n), .ddr4_adr(adr),
    .ddr4_bg(bg), .ddr4_ba(ba), .ddr4_odt(odt), .ddr4_dq(dq), .ddr4_dqs_t(dqs_t), .ddr4_dqs_c(dqs_c), .ddr4_dm_dbi_n(dm));

  genvar c;
  generate
    for (c = 0; c < LANES; c++) begin : g_dev
      wire tdqs_c_nc;
      ddr4_comp #(.GRADE(P_GRADE), .TCK_PS(P_TCK_PS), .FAST_RESET_PS(RESET_PS), .FAST_CKE_PS(CKE_PS)) dev (
        .CK_t(ck_t), .CK_c(ck_c), .CKE(cke[0]), .CS_n(cs_n[0]), .ODT(odt), .ACT_n(act_n),
        .RAS_n_A16(adr[16]), .CAS_n_A15(adr[15]), .WE_n_A14(adr[14]), .BG(bg), .BA(ba),
        .A({adr[13], adr[11], adr[9:0]}), .A10_AP(adr[10]), .A12_BC_n(adr[12]), .RESET_n(reset_n),
        .DQ(dq[8*c+7:8*c]), .DQS_t(dqs_t[c]), .DQS_c(dqs_c[c]), .DM_n_DBI_n_TDQS_t(dm[c]), .TDQS_c(tdqs_c_nc),
        .PAR(1'b0), .ALERT_n(alert_bus), .TEN(1'b0), .TEMP_C(8'd255), .ODT_STATE(), .DRV_STATE());
    end
  endgenerate

  // ---------------------------------------------------------------- the memory clock of the controller, phase-aligned with dfi_clk
  logic mck = 0;
  logic started = 0;
  initial begin
    @(posedge dfi_clk);
    started = 1;
    forever begin mck = 1; #(HI); mck = 0; #(LO); end
  end

  // ---------------------------------------------------------------- the controller
  logic c_reset_n, c_cke, c_act_n, c_wr, c_wr_n4, c_rd, c_rd_n4, c_rd_valid, c_rd_n4_i, c_done;
  logic [0:0] c_cs_n, c_odt;
  logic [17:0] c_a;
  logic [1:0] c_bg, c_ba;
  logic [511:0] c_wr_data, c_rd_data;
  int n_reads, n_beats, n_writes, n_refs, n_pd, n_sr, n_mism, n_ap, n_hit, n_miss, n_bc4, n_rank_sw;
  ddr4_ref_ctrl #(.NTXN(2000), .SEED(1), .PD_EVERY(700), .SR_EVERY(1100), .NEG(0), .RESET_PS(RESET_PS), .CKE_PS(CKE_PS), .TRACE(0), .MAXCYC(60000000), .NRANK(1)) ctrl (
    .ck(mck), .reset_n(c_reset_n), .cke(c_cke), .cs_n(c_cs_n), .act_n(c_act_n), .a(c_a), .bg(c_bg), .ba(c_ba),
    .wr(c_wr), .wr_n4(c_wr_n4), .wr_data(c_wr_data), .rd(c_rd), .rd_n4(c_rd_n4), .odt(c_odt),
    .rd_valid(c_rd_valid), .rd_n4_i(c_rd_n4_i), .rd_data(c_rd_data), .done(c_done),
    .n_reads(n_reads), .n_beats(n_beats), .n_writes(n_writes), .n_refs(n_refs), .n_pd(n_pd), .n_sr(n_sr), .n_mism(n_mism),
    .n_ap(n_ap), .n_hit(n_hit), .n_miss(n_miss), .n_bc4(n_bc4), .n_rank_sw(n_rank_sw));

  // ---------------------------------------------------------------- the DFI adapter
  int fault = 0;
  initial begin
    int v;
    if ($value$plusargs("FAULT=%d", v)) fault = v;
  end
  typedef struct packed {
    logic reset_n, cke, cs_n, act_n;
    logic [17:0] a;
    logic [1:0] bg, ba;
  } cmd_t;
  cmd_t cmdq [longint];                    // by DFI slot (memory clock index of the DFI bus)
  logic [143:0] wdq [longint];             // write data of a slot: byte beat * 9 + lane, two beats
  logic wen [longint];
  logic ren [longint];
  logic rn4q [longint];                    // per read enable slot: the burst is BC4
  longint edge_n = 0;                      // memory clock edges since the start
  logic n4_fifo [$];                       // BC4 flag of every read in flight, in order
  logic [143:0] rd_acc [0:3];
  int rd_cnt = 0;
  logic [511:0] rd_burst;
  logic rd_out_valid = 0, rd_out_n4 = 0;
  longint ndfi = 0;

  // capture the controller's outputs once per memory clock (they were registered at the previous edge)
  always @(posedge mck) begin : capture
    cmd_t k;
    longint slot;
    logic [143:0] d;
    int en_clocks;
    slot = edge_n + 4;                     // one DFI cycle of grouping
    k.reset_n = c_reset_n; k.cke = c_cke; k.cs_n = c_cs_n[0]; k.act_n = c_act_n; k.a = c_a; k.bg = c_bg; k.ba = c_ba;
    cmdq[slot] = k;
    if (c_wr) begin
      en_clocks = c_wr_n4 ? 2 : 4;
      for (int i = 0; i < en_clocks; i++) begin
        d = '0;
        for (int b = 0; b < 2; b++)
          for (int l = 0; l < LANES; l++) d[8 * (b * 9 + l) +: 8] = c_wr_data[64 * (2 * i + b) + 8 * l +: 8];
        wdq[slot + WLAT + i] = d;
        wen[slot + WLAT + i] = 1;
      end
      if (fault == 1) begin           // the enable one memory clock late
        for (int i = en_clocks - 1; i >= 0; i--) begin wdq[slot + WLAT + i + 1] = wdq[slot + WLAT + i]; wen[slot + WLAT + i + 1] = 1; end
        wen.delete(slot + WLAT);
      end
    end
    if (c_rd) begin
      en_clocks = c_rd_n4 ? 2 : 4;
      for (int i = 0; i < en_clocks; i++) begin
        // fault 2: the last clock of the enable is dropped
        if (!(fault == 2 && i == en_clocks - 1)) ren[slot + RLAT + i] = 1;
      end
      n4_fifo.push_back(c_rd_n4);
    end
    edge_n = edge_n + 1;
    // read data back to the controller (one burst at a time)
    c_rd_valid <= rd_out_valid;
    c_rd_n4_i <= rd_out_n4;
    c_rd_data <= rd_burst;
    rd_out_valid <= 0;
  end

  // drive one DFI cycle: slots 4n .. 4n+3
  always @(posedge dfi_clk) begin : drive
    cmd_t k;
    longint slot;
    logic [71:0] adr_v, mask_v;
    logic [7:0] ba_v, bg_v;
    logic [3:0] act_v, cs_v, cke_v, rst_v, wen_v, ren_v, wcs_v, rcs_v;
    logic [575:0] wd_v;
    // (variables declared in a procedural block are static: every cycle starts from the idle values)
    adr_v = '0; mask_v = '0; ba_v = '0; bg_v = '0; act_v = '1; cs_v = '1; cke_v = '0; rst_v = '0; wen_v = '0; ren_v = '0; wcs_v = '1; rcs_v = '1; wd_v = '0;
    ndfi = ndfi + 1;
    for (int p = 0; p < 4; p++) begin
      slot = (ndfi - 1) * 4 + p;
      if (cmdq.exists(slot)) begin
        k = cmdq[slot];
        cmdq.delete(slot);
        rst_v[p] = k.reset_n; cke_v[p] = k.cke; cs_v[p] = k.cs_n; act_v[p] = k.act_n;
        adr_v[18 * p +: 18] = k.a; ba_v[2 * p +: 2] = k.ba; bg_v[2 * p +: 2] = k.bg;
      end else begin
        rst_v[p] = (ndfi > 2) ? c_reset_n : 1'b0; cke_v[p] = 0; cs_v[p] = 1; act_v[p] = 1; adr_v[18 * p +: 18] = 18'h1c000;
      end
      if (wen.exists(slot)) begin
        wen_v[p] = 1; wcs_v[p] = (fault == 3 && n_writes > 20) ? 1'b1 : 1'b0;
        wd_v[144 * p +: 144] = wdq[slot];
        wen.delete(slot); wdq.delete(slot);
      end
      if (ren.exists(slot)) begin
        ren_v[p] = 1; rcs_v[p] = 0;
        ren.delete(slot);
      end
    end
    dfi_address <= adr_v; dfi_bank <= ba_v; dfi_bg <= bg_v; dfi_act_n <= act_v; dfi_cs_n <= (fault == 4 && n_writes == 25 && ndfi % 7 == 0) ? 4'bx110 : cs_v;
    dfi_cke <= cke_v; dfi_odt <= '0; dfi_reset_n <= rst_v; dfi_cid <= '0; dfi_parity_in <= '0; dfi_dram_clk_disable <= '0;
    dfi_wrdata_en <= wen_v; dfi_wrdata_cs_n <= wcs_v; dfi_wrdata <= wd_v; dfi_wrdata_mask <= mask_v;
    dfi_rddata_en <= ren_v; dfi_rddata_cs_n <= rcs_v;
  end

  initial begin
    dfi_init_start = 1; dfi_ctrlupd_req = 0; dfi_phyupd_ack = 0; dfi_lp_ctrl_req = 0; dfi_lp_data_req = 0; dfi_lp_wakeup = 0;
    dfi_wrlvl_en = 0; dfi_wrlvl_strobe = 0; dfi_rdlvl_en = 0; dfi_rdlvl_gate_en = 0;
    dfi_address = '0; dfi_bank = '0; dfi_bg = '0; dfi_act_n = '1; dfi_cs_n = '1; dfi_cke = '0; dfi_odt = '0; dfi_reset_n = '0; dfi_cid = '0;
    dfi_parity_in = '0; dfi_dram_clk_disable = '0; dfi_wrdata_en = '0; dfi_wrdata_cs_n = '1; dfi_wrdata = '0; dfi_wrdata_mask = '0;
    dfi_rddata_en = '0; dfi_rddata_cs_n = '1;
  end

  // read data: PHY phases with dfi_rddata_valid, accumulated per burst (the burst length follows the oldest read in flight)
  always @(posedge dfi_clk) begin : collect
    for (int p = 0; p < 4; p++) begin
      if (dfi_rddata_valid[p]) begin
        rd_acc[rd_cnt] = dfi_rddata[144 * p +: 144];
        rd_cnt = rd_cnt + 1;
        if (n4_fifo.size() > 0 && rd_cnt == (n4_fifo[0] ? 2 : 4)) begin
          rd_burst = '0;
          for (int i = 0; i < rd_cnt; i++)
            for (int b = 0; b < 2; b++)
              for (int l = 0; l < LANES; l++) rd_burst[64 * (2 * i + b) + 8 * l +: 8] = rd_acc[i][8 * (b * 9 + l) +: 8];
          rd_out_n4 = n4_fifo.pop_front();
          rd_out_valid = 1;
          rd_cnt = 0;
        end
      end
    end
  end

  // ---------------------------------------------------------------- end of run
  logic finished = 0;
  always @(posedge mck) begin
    if (c_done && !finished) begin
      finished = 1;
      if (n_mism == 0 && n_reads > 100 && n_writes > 100 && fault == 0)
        $display("DFIM: PASS (%0d reads checked, %0d writes, %0d refreshes, %0d power-downs, %0d self-refreshes, %0d DFI cycles)", n_reads, n_writes, n_refs, n_pd, n_sr, ndfi);
      else
        $display("DFIM: %s (%0d reads checked, %0d mismatching bursts, %0d writes, %0d refreshes, fault run %0d)", fault == 0 ? "FAIL" : "FAULT RUN finished", n_reads, n_mism, n_writes, n_refs, fault);
      $finish;
    end
  end
endmodule
