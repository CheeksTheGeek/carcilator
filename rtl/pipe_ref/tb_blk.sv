// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// End-to-end test of the block-mode PIPE MAC: pipe_blkmac (SystemVerilog) <-> pipe_phy (the foreign module: PHY model + a spec-mode training
// node as the Upstream Port + the lane checkers and the PIPE checker, +PIPE_SPEC=1). The MAC trains the link to L0 at 2.5 GT/s, speed-changes to
// 8.0 GT/s through Recovery with equalization phases 1..3 and reaches L0 in 128b/130b blocks, then (MAXR 3 / 4) on to 16.0 / 32.0 GT/s with
// an equalization at each rate; every PCLK of every signal is checked. MAXR and PCLKM are the defaults of the lines below: tools/pipe/build_blk.sh
// copies this file with them replaced (BLK_MAXR, 500 MHz PCLK up to 16.0 GT/s, 1000 MHz for 32.0 GT/s).
// Plusargs: +BLK_FAULT=<n> (a MAC-side violation of a new rule, see pipe_blkmac.sv), +HOLD=<n> (stay in L0 n PCLK).
`timescale 1ps/1ps
module tb;
  parameter MAXR = 2;
  parameter PCLKM = 500;
  wire        pclk;
  wire        reset_n;
  wire [31:0] tx_data, rx_data;
  wire [3:0]  tx_data_k, rx_data_k, power_down, rate, tx_sync_header, rx_sync_header;
  wire        tx_data_valid, tx_elec_idle, tx_detect_rx, tx_compliance, rx_standby, rx_termination, pclk_change_ack, tx_start_block, rx_start_block;
  wire [2:0]  width, rx_status;
  wire [4:0]  pclk_rate;
  wire [7:0]  m2p, p2m;
  wire        rx_valid, rx_data_valid, rx_elec_idle, phy_status, rx_standby_status, pclk_change_ok;
  wire [31:0] viol, edges;
  wire        done, l0_seen;
  wire [7:0]  final_rate;
  reg  [7:0]  fault;
  integer     f, n_done, finished, hold, expect_fs;
  reg  [15:0] l0u;

  pipe_phy phy (
    .pclk(pclk), .reset_n(reset_n),
    .tx_data_0(tx_data), .tx_data_k_0(tx_data_k), .tx_data_valid_0(tx_data_valid), .tx_elec_idle_0(tx_elec_idle),
    .tx_detect_rx_0(tx_detect_rx), .tx_compliance_0(tx_compliance), .power_down_0(power_down), .rate_0(rate), .width_0(width),
    .pclk_rate_0(pclk_rate), .rx_standby_0(rx_standby), .rx_termination_0(rx_termination), .m2p_message_bus_0(m2p),
    .pclk_change_ack_0(pclk_change_ack), .async_power_change_ack_0(1'b0), .tx_start_block_0(tx_start_block), .tx_sync_header_0(tx_sync_header),
    .rx_data_0(rx_data), .rx_data_k_0(rx_data_k), .rx_valid_0(rx_valid), .rx_data_valid_0(rx_data_valid), .rx_status_0(rx_status),
    .rx_elec_idle_0(rx_elec_idle), .phy_status_0(phy_status), .rx_standby_status_0(rx_standby_status), .p2m_message_bus_0(p2m),
    .pclk_change_ok_0(pclk_change_ok), .rx_start_block_0(rx_start_block), .rx_sync_header_0(rx_sync_header),
    .chk_violations(viol), .chk_edges(edges));

  pipe_blkmac #(.MAX_RATE(MAXR), .PCLK_MHZ(PCLKM)) mac (
    .pclk(pclk), .reset_n(reset_n), .tx_data(tx_data), .tx_data_k(tx_data_k), .tx_data_valid(tx_data_valid), .tx_elec_idle(tx_elec_idle),
    .tx_detect_rx(tx_detect_rx), .tx_compliance(tx_compliance), .power_down(power_down), .rate(rate), .width(width), .pclk_rate(pclk_rate),
    .rx_standby(rx_standby), .rx_termination(rx_termination), .m2p_message_bus(m2p), .pclk_change_ack(pclk_change_ack),
    .tx_start_block(tx_start_block), .tx_sync_header(tx_sync_header),
    .rx_data(rx_data), .rx_data_k(rx_data_k), .rx_valid(rx_valid), .rx_data_valid(rx_data_valid), .rx_status(rx_status),
    .rx_elec_idle(rx_elec_idle), .phy_status(phy_status), .rx_start_block(rx_start_block), .rx_sync_header(rx_sync_header), .p2m_message_bus(p2m),
    .fault(fault), .l0_units(l0u), .done(done), .l0_seen(l0_seen), .final_rate(final_rate));

  initial begin
    fault = 8'd0; n_done = 0; finished = 0; hold = 0;
    if ($value$plusargs("BLK_FAULT=%d", f)) fault = f[7:0];
    if ($value$plusargs("HOLD=%d", f)) hold = f;
    l0u = 16'd40;
    if ($value$plusargs("L0UNITS=%d", f)) l0u = f[15:0];
    expect_fs = 0;
    if ($value$plusargs("EXPECT_FS=%d", f)) expect_fs = f;
  end

  always @(posedge pclk) begin
    if (done) n_done = n_done + 1;
    if (!finished && n_done > 200 + hold) begin
      finished = 1;
      if (viol == 0 && final_rate == MAXR && mac.n_get == (MAXR - 1) * 11 && (MAXR == 1 || (mac.n_eval >= 3 && mac.n_dm >= 2 && mac.n_inv >= 1)) && (hold < 9000 || mac.n_skp >= 2) && (MAXR != 1 || hold < 9000 || mac.n_skp50 >= 4) && (l0u < 400 || mac.n_skp25 >= 8) && (expect_fs == 0 || (mac.tx_pre + mac.tx_cur + mac.tx_post == expect_fs)))
        $display("BLK E2E PASS: L0 at rate %0d (%s) after equalization over the message bus (GetLocalPresetCoefficients %0d, RxEqEval %0d, TxDeemph %0d, final C-1/C0/C+1 %0d/%0d/%0d, SKP OS in L0 %0d (8b/10b: %0d at 2.5, %0d at 5.0 GT/s), InvalidRequest %0d), %0d PCLK, checkers clean", final_rate, (MAXR == 1) ? "5.0 GT/s, 8b/10b, no equalization" : (MAXR == 2) ? "8.0 GT/s, 128b/130b" : (MAXR == 3) ? "16.0 GT/s, 128b/130b" : "32.0 GT/s, 128b/130b", mac.n_get, mac.n_eval, mac.n_dm, mac.tx_pre, mac.tx_cur, mac.tx_post, mac.n_skp, mac.n_skp25, mac.n_skp50, mac.n_inv, edges);
      else
        $display("BLK E2E FAIL: viol=%0d final_rate=%0d l0_seen=%0d get=%0d eval=%0d dm=%0d skp=%0d coef=%0d/%0d/%0d", viol, final_rate, l0_seen, mac.n_get, mac.n_eval, mac.n_dm, mac.n_skp, mac.tx_pre, mac.tx_cur, mac.tx_post);
      $finish;
    end
  end

  // +BLK_MB: the message bus of the MAC, every 500 PCLK while it is busy (debug)
  integer dbg_m;
  initial dbg_m = 0;
  always @(posedge pclk) begin
    dbg_m = dbg_m + 1;
    if ($test$plusargs("BLK_MB") && (dbg_m % 500 == 0) && dbg_m < 20000)
      $display("mb %0d: ps=%0d mjs=%0d wr_out=%0d req=%0d resp=%0d rb_need=%0d tx_busy=%0d ack_pend=%0d n_get=%0d m2p=%h p2m=%h ready=%0d", dbg_m, mac.ps, mac.mjs, mac.wr_out, mac.req_cnt, mac.resp_idx, mac.rb_need, mac.tx_busy, mac.ack_pend, mac.n_get, m2p, p2m, mac.mb_ready);
  end

  // +BLK_SKP: the Data Parity the MAC carries in each Standard SKP OS against the one the testbench computes from the words on the PIPE (debug)
  reg dbg_par;
  reg [1:0] dbg_sync;
  integer dbg_sk;
  initial begin dbg_par = 1'b0; dbg_sync = 2'd0; dbg_sk = 0; end
  always @(posedge pclk) begin
    if (tx_data_valid && !tx_elec_idle && MAXR >= 2 && mac.cur_rate >= 2) begin
      if (tx_start_block) dbg_sync = tx_sync_header[1:0];
      if (dbg_sync == 2'd2) dbg_par = dbg_par ^ (^tx_data);
      if (tx_start_block && tx_sync_header[1:0] == 2'd1 && tx_data[7:0] == 8'haa && $test$plusargs("BLK_SKP") && dbg_sk < 12) begin
        dbg_sk = dbg_sk + 1;
        $display("skp %0d: tb parity %0d, mac tx_par %0d, sk_cnt %0d", dbg_sk, dbg_par, mac.tx_par, mac.sk_cnt);
      end
      if (tx_start_block && tx_sync_header[1:0] == 2'd1 && tx_data[7:0] == 8'haa) dbg_par = 1'b0;
      if (tx_start_block && tx_sync_header[1:0] == 2'd1 && tx_data[7:0] == 8'he1) dbg_par = 1'b0;
    end
  end

  integer dbg_n;
  initial dbg_n = 0;
  always @(posedge pclk) begin
    dbg_n = dbg_n + 1;
    if ($test$plusargs("BLK_DEBUG") && (dbg_n % 4000 == 0) && dbg_n < 120000)
      $display("dbg %0d: ps=%0d ls=%0d rate=%0d run=%0d run2=%0d first_rx=%0d sent_after=%0d e_link=%h e_lane=%h e_ts2=%0d s_ts=%0d units=%0d", dbg_n, mac.ps, mac.ls, mac.cur_rate, mac.run, mac.run2, mac.first_rx, mac.sent_after, mac.e_link, mac.e_lane, mac.e_ts2, mac.s_ts, mac.units);
  end

  // +BLK_DV=<from>: PCLK-level view of the data valid cadence and the rate change, 120 PCLK from <from> (debug)
  integer dbg_dv, dbg_dvc;
  initial begin dbg_dv = -1; dbg_dvc = 0; if ($value$plusargs("BLK_DV=%d", f)) dbg_dv = f; end
  always @(posedge pclk) begin
    dbg_dvc = dbg_dvc + 1;
    if (dbg_dv >= 0 && dbg_dvc >= dbg_dv && dbg_dvc < dbg_dv + 120)
      $display("dv %0d: ps=%0d ls=%0d rate=%0d cur=%0d new=%0d tdv=%0d cad=%0d sn=%0d phy_status=%0d standby=%0d idle=%0d", dbg_dvc, mac.ps, mac.ls, rate, mac.cur_rate, mac.new_rate, tx_data_valid, mac.cad, mac.strobe_n, phy_status, rx_standby, tx_elec_idle);
  end

  integer dbg_p;
  initial dbg_p = 0;
  always @(negedge pclk) begin
    if ($test$plusargs("BLK_DEBUG2") && mac.ps == 5 && mac.ls == 1 && mac.strobe && mac.u_w == 3 && dbg_p < 60) begin
      dbg_p = dbg_p + 1;
      $display("unit %0d: ev_ts=%0d ev_ts2=%0d link=%h lane=%h run=%0d first_rx=%0d sent_after=%0d s_ts=%0d c_ts=%0d rx_valid=%0d rxk=%h rxd=%h", mac.units, mac.ev_ts, mac.ev_ts2, mac.e_link, mac.e_lane, mac.run, mac.first_rx, mac.sent_after, mac.s_ts, mac.c_ts, rx_valid, rx_data_k, rx_data);
    end
  end

  integer dbg_q;
  initial dbg_q = 0;
  always @(negedge pclk) begin
    if ($test$plusargs("BLK_DEBUG3") && mac.ps == 5 && mac.cur_rate == 2 && mac.strobe && mac.u_w == 3 && (mac.units < 45) && dbg_q < 80) begin
      dbg_q = dbg_q + 1;
      $display("eq units=%0d ls=%0d ev_ts=%0d ec_rx=%0d b6=%h b7=%h b8=%h b9=%h key_run=%0d refl_valid=%0d refl_use=%0d refl_preset=%0d refl_rej=%0d tx_preset=%0d req_since=%0d req_preset=%0d run=%0d run2=%0d", mac.units, mac.ls, mac.ev_ts, mac.ec_rx, mac.e_b6, mac.e_b7, mac.e_b8, mac.e_b9, mac.key_run, mac.refl_valid, mac.refl_use, mac.refl_preset, mac.refl_rej, mac.tx_preset, mac.req_since, mac.req_preset, mac.run, mac.run2);
    end
  end

  // +BLK_RX: the first words received at the first 128b/130b rate (debug)
  integer dbg_r;
  initial dbg_r = 0;
  always @(posedge pclk) begin
    if ($test$plusargs("BLK_RX") && mac.ps == 5 && mac.cur_rate != 0 && rx_valid && rx_data_valid && dbg_r < 120) begin
      dbg_r = dbg_r + 1;
      $display("rx %0d: sb=%0d sh=%b data=%h ls=%0d r_kind=%0d r_w=%0d lfsr=%h", dbg_r, rx_start_block, rx_sync_header[1:0], rx_data, mac.ls, mac.r_kind, mac.r_w, mac.rx_lfsr);
    end
  end

  initial begin
    #(400000000 * ((MAXR > 1) ? (MAXR - 1) : 1));
    $display("BLK E2E TIMEOUT: l0_seen=%0d done=%0d viol=%0d edges=%0d ps=%0d ls=%0d cur_rate=%0d units=%0d", l0_seen, done, viol, edges, mac.ps, mac.ls, mac.cur_rate, mac.units);
    $finish;
  end
endmodule
