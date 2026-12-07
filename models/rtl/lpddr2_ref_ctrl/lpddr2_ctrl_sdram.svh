// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SDRAM (S2 / S4) part of the E2E-LPDDR2 controller (included inside module lpddr2_ref_ctrl): random traffic with refresh, power-down,
// self refresh, then the directed tests (burst orders, MR4 temperature, ZQ, PASR, deep power-down). Written from JESD209-2F.

  // ------------------------------------------------------------------ refresh (5.10)
  task automatic do_refab();
    int e;
    quiesce();
    e = mx(g_cmd_ok, g_refpb_c + P_TRFCPB);
    at(e);
    x_refab();
  endtask

  // one full round of eight per-bank refreshes (a REFab may be replaced by a full cycle of eight REFpb, 5.10.1)
  task automatic do_refpb_round();
    int e, b;
    for (int k = 0; k < 8; k++) begin
      b = rr_ctr;
      if (b_open[b]) c_pre(b);
      e = mx(g_cmd_ok, b_pre_done[b]);
      e = mx(e, b_rc_ok[b]);
      e = mx(e, g_refpb_c + P_TRFCPB);
      e = mx(e, g_act_c + v_trrd);
      if (act_n >= 4) e = mx(e, act_ring[act_n % 4] + P_TFAW);
      at(e);
      x_refpb();
    end
  endtask

  task automatic do_refresh();
    if (NB == 8 && (rnd() % 3) == 0) do_refpb_round();
    else do_refab();
    next_ref = next_ref + (mr4_der ? P_TREFI / 4 : P_TREFI);
    if (cyc > next_ref + P_TREFI) next_ref = cyc + P_TREFI / 2;
  endtask

  // ------------------------------------------------------------------ power down (5.14) and self refresh (5.11)
  // CKE low after the data of the last read / write / MRR / MRW has crossed (5.14: pd_entry), CS_n high; CKE high again (CS_n high)
  task automatic do_pd(input bit active);
    int e;
    if (!active) quiesce();
    e = g_cmd_ok;
    e = mx(e, g_rd_c + cur_rl + v_ru_dqsck + g_rd_bl / 2 + 3);
    e = mx(e, g_wr_c + cur_wl + 1 + g_wr_bl / 2 + P_TWR + (g_wr_ap ? 2 : 1) + 1);
    e = mx(e, g_mrr_c + cur_rl + v_ru_dqsck + 4);
    e = mx(e, g_mrw_c + P_TMRW + 1);
    e = mx(e, g_zq_end);
    at(e);
    n_cke = 0;
    slot();
    idle(P_TCKE + (rnd() % 12));
    n_cke = 1;
    slot();
    g_cmd_ok = mx(g_cmd_ok, cyc + P_TXP);
    n_pds = n_pds + 1;
    at(g_cmd_ok);
  endtask

  task automatic do_sr();
    int e;
    quiesce();
    if (!ref_since_sr) do_refab();
    quiesce();
    n_cke = 0;
    emit({10'h000, 10'h004});         // CA0..CA2 = L L H with CKE falling: self refresh entry
    idle(P_TCKESR + 2 + (rnd() % 10));
    n_cke = 1;
    slot();
    g_cmd_ok = mx(g_cmd_ok, cyc + P_TXSR);
    ref_since_sr = 0;
    rr_ctr = 0;
    n_srs = n_srs + 1;
    at(g_cmd_ok);
  endtask

  // ------------------------------------------------------------------ transactions
  task automatic one_txn();
    int b, ri, col, k, bst_k;
    bit is_wr, ap, dm_on;
    b = rnd() % NB;
    if (b_open[b] && (rnd() % 2) == 0) ri = b_ri[b];
    else ri = rnd() % NRI;
    is_wr = (rnd() % 100) < 55;
    ap = (rnd() % 100) < 12;
    col = (rnd() % (NCOLS / cur_bl)) * cur_bl;
    dm_on = is_wr && (rnd() % 100) < 30;
    bst_k = 0;
    if (!ap && cur_bl >= 8 && (rnd() % 100) < 10) begin
      // BST on an even clock inside the burst (5.6): 2 .. BL/2 - 2
      k = 2 * (1 + rnd() % (cur_bl / 4 - 1));
      bst_k = k;
    end
    if (b_open[b] && b_ri[b] != ri) c_pre(b);
    if (!b_open[b]) c_act(b, ri);
    xfer(is_wr, b, col, ap, cur_bl, dm_on, bst_k);
    if (bst_k != 0) n_bst = n_bst + 1;
    if (ap) n_ap = n_ap + 1;
  endtask
  int n_bst = 0, n_ap = 0;

  task automatic traffic(input int n);
    for (int i = 0; i < n; i++) begin
      if (cyc + 1 >= next_ref) do_refresh();
      if (PD_EVERY != 0 && (i % PD_EVERY) == PD_EVERY - 1) do_pd((rnd() % 2) == 0);
      if (SR_EVERY != 0 && (i % SR_EVERY) == SR_EVERY - 1) do_sr();
      one_txn();
      if ((rnd() % 5) == 0) idle(rnd() % 7);
    end
  endtask

  // ------------------------------------------------------------------ directed tests
  // burst address order (3.5.1 Table 21): a read burst starting inside the burst boundary, sequential (wrap) and interleaved
  task automatic burst_orders();
    int b, ri, base, s, col;
    logic [31:0] w [0:15];
    b = 1 % NB; ri = 1;
    for (int pass = 0; pass < 3; pass++) begin
      for (int inter = 0; inter < 2; inter++) begin
        int bl;
        logic [7:0] op;
        bl = (pass == 0) ? 4 : (pass == 1) ? 8 : 16;
        if (bl == 16 && inter == 1) continue;
        quiesce();
        // write the burst-sized block in order (aligned start: sequential, any type) with the default order, then change the order
        op = (bl == 4) ? P_MR1_BL4 : (bl == 8) ? P_MR1_BL8 : P_MR1_BL16;
        x_mrw(1, op); at(g_cmd_ok); cur_bl = bl;
        base = 32;
        c_act(b, ri);
        xfer(1, b, base, 0, bl, 0, 0);
        for (int j = 0; j < bl; j++) w[j] = wd_buf[j];
        quiesce();
        x_mrw(1, op | (inter ? 8'h08 : 8'h00)); at(g_cmd_ok);
        for (int sidx = 0; sidx < bl / 2; sidx = sidx + ((bl == 4) ? 1 : (bl == 8) ? 1 : 3)) begin
          s = 2 * sidx;
          c_act(b, ri);
          at(e_col(0, b));
          for (int j = 0; j < bl; j++) begin
            col = (s & ~(bl - 1)) | (inter ? ((s ^ j) & (bl - 1)) : ((s + j) & (bl - 1)));
            exp_buf[j] = w[col & (bl - 1)];
            msk_buf[j] = WMASK;
          end
          for (int j = bl; j < 16; j++) begin exp_buf[j] = 0; msk_buf[j] = 0; end
          x_rd(b, base + s, 0, bl, bl);
          n_orders = n_orders + 1;
          c_pre(b);
        end
        quiesce();
        x_mrw(1, op); at(g_cmd_ok);
      end
    end
  endtask
  int n_orders = 0;

  // MR4 (temperature, tuf) and the de-rated timings of MR4 = 110 (JESD209-2F 3.5.1 MR4 and note 7)
  task automatic temp_test();
    logic [7:0] v;
    bit u;
    int code;
    mrr(4, v, u);
    chk(!u && (v[2:0] == 3'b010 || v[2:0] == 3'b011 || v[2:0] == 3'b001), $sformatf("MR4 = %02h at the start temperature", v));
    quiesce();                      // nothing in flight when the case temperature (and with it the de-rating of the core timings) changes
    temp_c = 8'd100;
    idle(4);
    mrr(4, v, u);
    code = v[2:0];
    chk(!u && v[7] === 1'b1, $sformatf("MR4 = %02h: TUF not set after the temperature change", v));
    chk(!u && (code == 5 || code == 6 || code == 7), $sformatf("MR4 code %0d at 100 C is not a high temperature code", code));
    mrr(4, v, u);
    chk(!u && v[7] === 1'b0, $sformatf("MR4 = %02h: TUF not cleared by the previous read", v));
    if (v[2:0] == 3'b110) begin
      mr4_der = 1;
      v_trcd = P_D_TRCD; v_trppb = P_D_TRPPB; v_trpab = P_D_TRPAB; v_tras = P_D_TRAS; v_trc_pb = P_D_TRC_PB; v_trc_ab = P_D_TRC_AB;
      v_trrd = P_D_TRRD; v_ru_dqsck = P_D_RU_DQSCK;
      v_trcd_n = P_D_TRCD_NVM; v_trrd_n = P_D_TRRD_NVM; v_trc_n = P_D_TRC_NVM; v_tras_n = P_D_TRAS_NVM;
    end else begin
      mr4_der = 1;                    // above 85 C: refresh four times as often anyway
    end
    quiesce();
    traffic(120);
    quiesce();
    temp_c = 8'd25;
    idle(4);
    mr4_der = 0;
    v_trcd = P_TRCD; v_trppb = P_TRPPB; v_trpab = P_TRPAB; v_tras = P_TRAS; v_trc_pb = P_TRC_PB; v_trc_ab = P_TRC_AB; v_trrd = P_TRRD;
    v_ru_dqsck = P_RU_DQSCK;
    mrr(4, v, u);
    chk(!u && v[7] === 1'b1 && (v[2:0] == 3'b010 || v[2:0] == 3'b011), $sformatf("MR4 = %02h after cooling down", v));
    quiesce();
    next_ref = cyc + P_TREFI;
  endtask

  task automatic zq_test();
    if (P_KIND == 2) return;
    quiesce();
    at(g_cmd_ok);
    x_mrw(10, 8'hab); g_zq_end = ic + P_TZQCL; g_cmd_ok = mx(g_cmd_ok, g_zq_end);        // ZQ long (tZQCL)
    traffic(30);
    quiesce();
    at(g_cmd_ok);
    x_mrw(10, 8'h56); g_zq_end = ic + P_TZQCS; g_cmd_ok = mx(g_cmd_ok, g_zq_end);        // ZQ short (tZQCS)
    traffic(30);
    quiesce();
    at(g_cmd_ok);
    x_mrw(10, 8'hc3); g_zq_end = ic + P_TZQRESET; g_cmd_ok = mx(g_cmd_ok, g_zq_end);     // ZQ reset (tZQRESET)
    quiesce();
    at(g_cmd_ok);
    x_mrw(10, 8'hab); g_zq_end = ic + P_TZQCL; g_cmd_ok = mx(g_cmd_ok, g_zq_end);
    traffic(20);
  endtask

  // PASR (3.5.1 MR16 / MR17): a self refresh with refresh masks. The data of the masked banks / segments is not retained (the scoreboard stops
  // comparing it); the unmasked banks and segments must keep theirs: the traffic that follows reads them back.
  task automatic pasr_test();
    int bank_mask, seg_mask;
    if (P_KIND != 4) return;
    traffic(60);
    bank_mask = 8'h0a & ((1 << NB) - 1);
    seg_mask = (P_DENSITY_MB >= 1024) ? 8'h04 : 8'h00;
    quiesce();
    x_mrw(16, bank_mask); at(g_cmd_ok);
    if (P_DENSITY_MB >= 1024) begin x_mrw(17, seg_mask); at(g_cmd_ok); end
    do_sr();
    for (int b = 0; b < NB; b++)
      for (int ri = 0; ri < NRI; ri++)
        for (int c = 0; c < NCOLS; c++)
          if (((bank_mask >> b) & 1) || ((seg_mask >> ri) & 1)) sdc[skey(b, ri, c)] = 1;
    quiesce();
    x_mrw(16, 0); at(g_cmd_ok);
    if (P_DENSITY_MB >= 1024) begin x_mrw(17, 0); at(g_cmd_ok); end
    do_refab();
    traffic(300);
  endtask

  // deep power-down (5.15): the contents are lost, the whole initialization (3.4.1 from step 2) follows. Needs the boot clock again.
  task automatic dpd_test();
    quiesce();
    n_cke = 0;
    emit({10'h000, 10'h003});         // CA0..CA2 = H H L with CKE falling
    idle(P_TDPD + 20);
    set_clock(BOOT_PS);
    idle(10);
    for (int i = 0; i < NB * 8 * NCOLS; i++) begin smem[i] = uninit_word; sdc[i] = 0; end
    for (int b = 0; b < NB; b++) begin
      b_open[b] = 0; b_act_c[b] = -1000000; b_col_ok[b] = 0; b_pre_ok[b] = 0; b_pre_done[b] = 0; b_rc_ok[b] = 0; b_ref_ok[b] = 0;
    end
    g_cmd_ok = 0; g_col_c = -1000000; g_rd_c = -1000000; g_wr_c = -1000000; g_mrr_c = -1000000; g_mrw_c = -1000000; g_refpb_c = -1000000;
    rr_ctr = 0; ref_since_sr = 1;
    cur_rl = 3; cur_wl = 1; cur_bl = 4;
    power_up_from_cke_low();
    mr_checks();
    set_bl(4);
    traffic(100);
  endtask

  task automatic sdram_tests();
    int per;
    per = ntxn / 3;
    if (tmask & 1) begin
      for (int ph = 0; ph < 3; ph++) begin
        set_bl((ph == 0) ? 4 : (ph == 1) ? 8 : 16);
        traffic(per);
      end
    end
    if (tmask & 2) begin set_bl(8); burst_orders(); set_bl(4); end
    if (tmask & 4) begin set_bl(8); temp_test(); end
    if (tmask & 8) zq_test();
    if (tmask & 16) pasr_test();
    if (tmask & 32) begin
      // a final round: every bank refreshed once more, then everything read back (the traffic of the phases above wrote the footprint)
      set_bl(4);
      traffic(per);
    end
    if (tmask & 64) dpd_test();
    quiesce();
    do_refab();
  endtask
