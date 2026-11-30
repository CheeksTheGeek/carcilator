// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Deliberate one-step violations (+NEG=<n>): on a freshly initialized device one command is issued one clock (or one picosecond-step of the
// controller's own timing) inside the limit of exactly one rule; tools/lpddr2/run_all.sh checks that the device reports exactly that rule
// (plus the shadow rules the specification makes inevitable). Included inside module lpddr2_ref_ctrl; uses its raw x_* commands, which do not wait.
//
//   SDRAM (S4):  1 tRCD  2 tRPpb  3 tRAS  4 tRRD  5 tCCD  6 tWTR  7 tRFCab  8 tFAW  9 tWR  10 tRTP  11 tMRW  12 tMRR  13 tZQCL
//                14 tZQCS  15 tZQRESET  16 tXP  17 tXSR  18 tCKESR  19 tRPab  20 mr_value  21 bank_state  22 tRTW  23 tRFCpb
//                24 burst_interrupt  25 tDPD  26 tDQSS(max)  27 tDQSS(min)  28 pd_entry  29 sr_entry  30 tCKE  31 MRR_seq  32 ap_busy
//   NVM:         101 tRP(NVM)  102 tRCD(NVM)  103 tRRD(NVM)  104 tRC(NVM)  105 tRAS(NVM)  106 tWRA  107 RD_ACT  108 nvm_state
//                109 MRW_seq  110 ow_state  111 ow_command  112 ow_busy

  task automatic neg_done_wait();
    // everything in flight has crossed the bus and every late check has run
    idle(60);
    if (!P_NVM) quiesce();
    idle(100);
  endtask

  task automatic neg_rd(input int b, input int col, input bit ap, input int bl);
    ignore_buf();
    x_rd(b, col, ap, bl, bl);
  endtask
  task automatic neg_wr(input int b, input int col, input bit ap, input int bl);
    gen_wdata(bl, 0);
    x_wr(b, col, ap, bl, bl);
  endtask

  task automatic run_neg(input int n);
    int e;
    if (P_NVM != (n >= 100)) begin
      $display("LPDDR2 NEG-UNKNOWN %0d: no such deliberate violation for this device kind", n);
      return;
    end
    case (n)
      1: begin c_act(0, 1); at(b_col_ok[0] - 1); neg_rd(0, 0, 0, cur_bl); end
      2: begin
        c_act(0, 1); at(b_pre_ok[0] + 4); x_pre(0);
        at(b_pre_done[0] - 1); x_act(0, row_of(0, 2));
      end
      3: begin c_act(0, 1); at(b_pre_ok[0] - 1); x_pre(0); end
      4: begin c_act(0, 1); at(g_act_c + v_trrd - 1); x_act(1, row_of(1, 1)); end
      5: begin
        c_act(0, 1); at(b_col_ok[0]); neg_rd(0, 0, 0, cur_bl);
        neg_rd(0, 8, 0, cur_bl);                    // the next clock: inside tCCD (and a BL4 burst cannot be interrupted)
      end
      6: begin
        c_act(0, 1); at(b_col_ok[0]); neg_wr(0, 0, 0, cur_bl);
        at(e_col(0, 0) - 1); neg_rd(0, 0, 0, cur_bl);
      end
      7: begin quiesce(); at(g_cmd_ok); x_refab(); at(g_cmd_ok - 1); x_act(0, row_of(0, 1)); end
      8: begin
        for (int i = 0; i < 4; i++) c_act(i, 1);
        at(e_act_t(4) - 1); x_act(4, row_of(4, 1));
      end
      9: begin c_act(0, 1); at(b_col_ok[0]); neg_wr(0, 0, 0, cur_bl); at(b_pre_ok[0] - 1); x_pre(0); end
      10: begin
        c_act(0, 1); at(b_act_c[0] + v_tras + 4); neg_rd(0, 0, 0, cur_bl);
        at(b_pre_ok[0] - 1); x_pre(0);
      end
      11: begin c_mrw(3, int'(P_MR3)); at(g_cmd_ok - 1); x_mrw(3, int'(P_MR3)); end
      12: begin
        quiesce(); at(g_cmd_ok); ignore_buf(); x_mrr(0); phy_rd(4, 1);
        at(g_cmd_ok - 1); ignore_buf(); x_mrr(0); phy_rd(4, 1);
      end
      13: begin quiesce(); at(g_cmd_ok); x_mrw(10, 8'hab); at(ic + P_TZQCL - 1); x_act(0, row_of(0, 1)); end
      14: begin quiesce(); at(g_cmd_ok); x_mrw(10, 8'h56); at(ic + P_TZQCS - 1); x_act(0, row_of(0, 1)); end
      15: begin quiesce(); at(g_cmd_ok); x_mrw(10, 8'hc3); at(ic + P_TZQRESET - 1); x_act(0, row_of(0, 1)); end
      16: begin
        quiesce(); at(g_cmd_ok);
        n_cke = 0; slot(); idle(P_TCKE + 2); n_cke = 1; slot();
        at(cyc + P_TXP - 1); x_act(0, row_of(0, 1));
      end
      17: begin
        quiesce(); at(g_cmd_ok);
        n_cke = 0; emit({10'h000, 10'h004}); idle(P_TCKESR + 4); n_cke = 1; slot();
        at(cyc + P_TXSR - 1); x_act(0, row_of(0, 1));
      end
      18: begin
        quiesce(); at(g_cmd_ok);
        n_cke = 0; emit({10'h000, 10'h004}); idle(P_TCKESR - 2); n_cke = 1; slot();
        at(cyc + P_TXSR + 2); x_refab();
      end
      19: begin
        c_act(0, 1); at(b_pre_ok[0] + 4); x_prea();
        at(b_pre_done[0] - 1); x_act(0, row_of(0, 2));
      end
      20: begin quiesce(); at(g_cmd_ok); x_mrw(2, 7); end
      21: begin quiesce(); at(g_cmd_ok); neg_rd(3, 0, 0, cur_bl); end
      22: begin
        c_act(0, 1); at(b_col_ok[0]); neg_rd(0, 0, 0, cur_bl);
        at(e_col(1, 0) - 1); neg_wr(0, 0, 0, cur_bl);
      end
      23: begin
        if (NB != 8) begin $display("LPDDR2 NEG-UNKNOWN %0d: no per bank refresh on a 4 bank device", n); return; end
        quiesce(); at(g_cmd_ok); x_refpb(); at(ic + P_TRFCPB - 1); x_refpb();
      end
      24: begin
        set_bl(8);
        c_act(0, 1); at(b_col_ok[0]); neg_rd(0, 0, 0, 8);
        at(ic + 3); neg_rd(0, 8, 0, 8);                // an odd clock inside a BL8 burst: S4 interrupts only on even clocks
      end
      25: begin
        quiesce(); at(g_cmd_ok);
        n_cke = 0; emit({10'h000, 10'h003}); idle(P_TDPD - 2); n_cke = 1; slot();
      end
      26: begin tdqss_pct = 126; c_act(0, 1); at(b_col_ok[0]); neg_wr(0, 0, 0, cur_bl); end
      27: begin tdqss_pct = 74; c_act(0, 1); at(b_col_ok[0]); neg_wr(0, 0, 0, cur_bl); end
      28: begin
        c_act(0, 1); at(b_col_ok[0]); neg_wr(0, 0, 0, cur_bl);
        e = g_wr_c + cur_wl + 1 + g_wr_bl / 2 + P_TWR + 1 + 1;
        at(e - 3); n_cke = 0; slot(); idle(P_TCKE + 2); n_cke = 1; slot();
      end
      29: begin c_act(0, 1); at(b_col_ok[0]); n_cke = 0; emit({10'h000, 10'h004}); idle(P_TCKESR + 4); n_cke = 1; slot(); end
      30: begin quiesce(); at(g_cmd_ok); n_cke = 0; slot(); n_cke = 1; slot(); end
      31: begin
        set_bl(8);
        c_act(0, 1); at(b_col_ok[0]); neg_rd(0, 0, 0, 8);
        at(ic + 1); ignore_buf(); x_mrr(0); phy_rd(4, 1);
      end
      32: begin
        c_act(0, 1); at(b_col_ok[0]); neg_rd(0, 0, 1, cur_bl);
        at(ic + 2); neg_rd(0, 8, 0, cur_bl);
      end
      // ---------------------------------------------------------------- NVM
      101: begin x_preact(1, 5); at(ic + P_TRP_NVM - 1); x_act_nvm(1, 'h40); end
      102: begin x_preact(2, 9); at(ic + P_TRP_NVM); x_act_nvm(2, 'h41); at(b_col_ok[2] - 1); neg_rd(2, 0, 0, 4); end
      103: begin
        x_preact(0, 1); x_preact(1, 2); at(ic + P_TRP_NVM); x_act_nvm(0, 'h40);
        at(g_act_c + v_trrd_n - 1); x_act_nvm(1, 'h41);
      end
      104: begin x_preact(3, 1); at(ic + P_TRP_NVM); x_act_nvm(3, 'h40); at(b_act_c[3] + v_trc_n - 1); x_act_nvm(3, 'h41); end
      105: begin x_preact(0, 1); at(ic + P_TRP_NVM); x_act_nvm(0, 'h40); at(b_pre_ok[0] - 1); x_preact(0, 2); end
      106: begin
        x_preact(1, 3); at(ic + P_TRP_NVM); x_act_nvm(1, 'h40); at(b_col_ok[1]); neg_wr(1, 0, 0, 4);
        at(b_rdy[1] - 1); x_act_nvm(1, 'h41);
      end
      107: begin
        x_preact(1, 3); at(ic + P_TRP_NVM); x_act_nvm(1, 'h40); at(b_col_ok[1]); neg_rd(1, 0, 0, 4);
        at(b_rdy[1] - 1); x_act_nvm(1, 'h41);
      end
      108: begin x_preact(2, 4); at(ic + P_TRP_NVM + 2); neg_rd(2, 0, 0, 4); end
      109: begin
        x_preact(1, 3); at(ic + P_TRP_NVM); x_act_nvm(1, 'h40); at(b_col_ok[1]); neg_rd(1, 0, 0, 4);
        at(ic + cur_rl + v_ru_dqsck + 2 - 1); x_mrw(2, int'(P_MR2));
      end
      110: begin quiesce(); c_mrw(24, 1); ow_w('he0, 64'h1, 2); end
      111: begin quiesce(); c_mrw(24, 1); ow_cmd('h99, 0, 0, 0); end
      112: begin
        quiesce(); c_mrw(24, 1);
        ow_cmd('h62, 64'h20000, 0, 64'h20000);
        ow_w('h80, 0, 2);
      end
      default: begin
        $display("LPDDR2 NEG-UNKNOWN %0d: no such deliberate violation", n);
        return;
      end
    endcase
    neg_done_wait();
  endtask
