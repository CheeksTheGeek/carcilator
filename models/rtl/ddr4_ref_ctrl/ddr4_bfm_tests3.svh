// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Directed feature tests, part 3 (included by ddr4_bfm_tests.svh): MPSM, temperature controlled refresh, TDQS, soft PPR,
// gear-down, DLL off, frequency change.

  // ---------------------------------------------------------------- T12: maximum power saving mode
  task automatic t_mpsm();
    int ncap, c0, kx;
    begin_test(12, "mpsm");
    mr_defaults();
    fresh(1);
    open_row(0, 0, 18'h1);
    fill_data(64'hbb, 8);
    do_write(0, 0, 0, 0, 0);
    close_row(0, 0);
    // entry: MR4 A1 = 1 (CA parity, CAL and gear-down are off), DES for tMPED, then CKE low
    c_mrs(4, mrs_cur[4] | 18'h2);
    idle(t_mod + P_TCPDED + 8);
    n_cke = 0;
    idle(40);
    // CKE toggles with CS_n high: the device stays in MPSM (tMPX_S before, tXP after the CKE rising edge)
    n_cke = 1; idle(t_xp + 8);
    n_cke = 0; idle(20);
    // exit: CS_n low (NOP) before the CKE rising edge, held for tMPX_LH (>= 12 ns) after it
    pins_des(); n_cs = 0; slot();
    n_cke = 1; pins_des(); n_cs = 0; slot();
    c0 = cyc;                                          // the CKE rising edge is half a clock before this edge
    repeat (n_ns(14) + 2) begin pins_des(); n_cs = 0; slot(); end
    pins_des();
    // the first command tXMP (= tXS) after the CKE rising edge (+NEG=16: one clock earlier)
    kx = (P_TXMP_PS - tck / 2 + tck - 1) / tck - ((neg == 16) ? 1 : 0);
    idle(c0 + kx - 1 - cyc);
    c_act(2, 3, 18'h5);
    idle(P_TRAS + 4);
    c_pre(2, 3);
    idle(t_xs + t_xsdll + 16);
    mrs_cur[4] = mrs_cur[4] & ~18'h2;
    // the exit cleared MR4 A1 and no data retention is guaranteed (the model returns X)
    open_row(0, 0, 18'h1);
    do_read(0, 0, 0, 0, ncap);
    chk(ncap == 8, "mpsm: read after the exit");
    chk((^rd_l[0]) === 1'bx, "mpsm: the array content is not retained (model: X)");
    close_row(0, 0);
    refresh_now();
    mem_test("after mpsm", 4, 64'hbb2);
    end_test("mpsm");
  endtask

  // ---------------------------------------------------------------- T13: temperature controlled refresh (hot: tREFI / 2)
  task automatic t_temp();
    int thot, x;
    begin_test(13, "temperature");
    mr_defaults();
    fresh(1);
    mem_test("25 C", 2, 64'h7e1);
    // 85..95 C: temperature controlled refresh in the extended range (MR4 A3 = 1, A2 = 1), refresh at tREFI / 2
    if (HOT == 0) begin
      mrs(4, mrs_cur[4] | 18'hc);
      temp_c = 8'd90;
    end                                                  // else the devices are built hot (HOT = 1: 90 C from power-up)
    thot = P_TREFI / 2;
    x = thot - t_rp - t_rfc - 40;
    for (int i = 0; i < 14; i++) begin
      idle(x);
      c_prea(); idle(t_rp + 2);
      c_ref(); idle(t_rfc + 4);
      if (i % 4 == 3) mem_test("90 C", 1, 64'h7e2 + i);
    end
    if (HOT == 0) begin
      temp_c = 8'd25;
      mrs(4, mrs_cur[4] & ~18'hc);
      refresh_now();
      mem_test("back at 25 C", 2, 64'h7e3);
    end
    end_test("temperature");
  endtask

  // ---------------------------------------------------------------- T14: TDQS (x8)
  task automatic t_tdqs();
    int s, e1;
    begin_test(14, "tdqs");
    if (P_DQ_BITS != 8) begin
      $display("DDR4 BFM TEST 14 tdqs: skipped (TDQS exists on x8 components only)");
      return;
    end
    mr_defaults();
    mrv[1] = P_MR1 | (18'd2 << 8);
    fresh(1);
    chk(odt_st[80] === 1'b0, "tdqs: off after reset");
    mrs(1, mrs_cur[1] | (18'h1 << 11));
    n_odt = 1; idle(wl + 6);
    #(tck / 4);
    chk(odt_st[80] === 1'b1, "tdqs: termination function on");
    chk(odt_st[79:64] == 120 && odt_st[47:32] == 120, $sformatf("tdqs: TDQS pair terminated like DQS (tdqs %0d dqs %0d)", odt_st[79:64], odt_st[47:32]));
    n_odt = 0; idle(wl + 6);
    mem_test("tdqs", 3, 64'h7d9);
    mrs(1, mrs_cur[1] & ~(18'h1 << 11));
    #(tck / 4);
    chk(odt_st[80] === 1'b0, "tdqs: off again");
    end_test("tdqs");
  endtask

  // ---------------------------------------------------------------- T15: soft post package repair
  task automatic t_sppr();
    int ncap, tgt;
    logic [63:0] d1 [0:7];
    logic [63:0] d2 [0:7];
    logic [63:0] d3 [0:7];
    logic [15:0] keys [0:3];
    begin_test(15, "sppr");
    mr_defaults();
    fresh(1);
    keys[0] = 16'hcff; keys[1] = 16'h7ff; keys[2] = 16'hbff; keys[3] = 16'h3ff;     // Table 100
    tgt = NCOMP - 1;
    // data in the seed row and in an unrelated row of the same bank
    open_row(1, 2, 18'h123);
    fill_data(64'h5501, 8); do_write(1, 2, 0, 0, 0); for (int i = 0; i < 8; i++) d1[i] = wd_l[i];
    close_row(1, 2);
    open_row(1, 2, 18'h300);
    fill_data(64'h5502, 8); do_write(1, 2, 0, 0, 0); for (int i = 0; i < 8; i++) d2[i] = wd_l[i];
    close_row(1, 2);
    refresh_now();
    // sPPR entry (MR4 A5), the guard key (four MR0 writes), ACT of the failing row, WR selecting the DRAM through the DQs
    c_mrs(4, mrs_cur[4] | (18'h1 << 5)); idle(t_mod + 8);
    pda_mrs_mode = 1;
    for (int k = 0; k < 4; k++) begin c_mrs(0, {2'b0, keys[k]}); idle(t_mod + 8); end
    pda_mrs_mode = 0;
    c_act(1, 2, 18'h123); idle(t_rcd + 2);
    for (int i = 0; i < 10; i++) begin w_dq[i] = {64{1'b1}}; w_dm[i] = 8'hff; end
    for (int i = 0; i < 8; i++) for (int b = 0; b < P_DQ_BITS; b++) w_dq[i][tgt * P_DQ_BITS + b] = 1'b0;   // all low for 4 tCK: this DRAM
    c_col(1, 1, 2, 0, 0, 0);
    drive_write(8, 8'hff, 0);
    idle(wl + 4 + t_wr + 8);
    c_pre(1, 2);
    idle(n_ns(20) - ((neg == 17) ? 1 : 0) - 1);         // tPGM_Exit: 20 ns after the PRECHARGE (+NEG=17: one clock short)
    mrs_cur[4] = mrs_cur[4] & ~(18'h1 << 5);
    mrs(4, mrs_cur[4]);                                // exit: A5 = 0
    mrs(0, P_MR0 & ~18'h100);                          // the guard keys were MR0 writes: re-program MR0 (no DLL reset)
    mrs_cur[0] = P_MR0 & ~18'h100;
    idle(8);
    // verification: the target DRAM reads the new (uninitialised) spare row as X, the other DRAMs keep their cells, the
    // unrelated row is intact everywhere; writing the row again works through the spare
    open_row(1, 2, 18'h123);
    do_read(1, 2, 0, 0, ncap);
    for (int c = 0; c < NCOMP; c++) begin
      for (int i = 0; i < 8; i++) begin
        logic [63:0] m, g, w;
        m = {{64 - P_DQ_BITS{1'b0}}, {P_DQ_BITS{1'b1}}} << (c * P_DQ_BITS);
        g = rd_l[i] & m; w = d1[i] & m;
        if (c == tgt) chk((^g) === 1'bx, $sformatf("sppr: component %0d reads the repaired (spare) row as X, beat %0d got %h", c, i, g));
        else chk(g === w, $sformatf("sppr: component %0d keeps its row, beat %0d got %h want %h", c, i, g, w));
      end
    end
    close_row(1, 2);
    open_row(1, 2, 18'h300);
    do_read(1, 2, 0, 0, ncap);
    for (int i = 0; i < 8; i++) chk(rd_l[i] === d2[i], $sformatf("sppr: unrelated row intact beat %0d got %h want %h", i, rd_l[i], d2[i]));
    close_row(1, 2);
    open_row(1, 2, 18'h123);
    fill_data(64'h5503, 8); do_write(1, 2, 0, 0, 0); for (int i = 0; i < 8; i++) d3[i] = wd_l[i];
    do_read(1, 2, 0, 0, ncap);
    cmp_read("sppr: the repaired row works", 8, 0, 64'h0, ncap);
    close_row(1, 2);
    end_test("sppr");
  endtask

  // ---------------------------------------------------------------- T16: gear-down (2N command timing, DDR4-2666 and up)
  // static command: the pins are held 2 clocks before and 2 after the 1N CS_n pulse (tGEAR_setup/hold)
  task automatic gd_static(input logic [17:0] a_v, input int n_v, input bit nop);
    logic [17:0] sa;
    sa = a_v;
    pins_des(); n_a = sa; n_bg = {1'b0, n_v[2]}; n_ba = n_v[1:0];
    if (nop) begin n_bg = 0; n_ba = 0; end
    n_cs = 1; slot(); slot();
    n_cs = 0; slot(); ce = cyc;
    n_cs = 1; slot(); slot();
  endtask

  task automatic init_gear();
    int order [0:5];
    int m, s;
    order[0] = 6; order[1] = 5; order[2] = 4; order[3] = 2; order[4] = 1; order[5] = 0;
    par_on = 0; pl_n = 0; cal_n = 0; gd_on = 0; par_flip = 0; cmdp = 0;
    for (int l = 0; l < 8; l++) begin wdly[l] = SKEW_BASE; cap_dly[l] = tck * 3 / 20; end
    pins_des();
    n_cke = 0; idle(12);
    n_reset = 0; idle(RST_CYC);
    n_reset = 1; idle(CKE_CYC);
    n_cke = 1; idle(P_TXPR + 2);
    // the gear-down MRS (MR3 A3 = 1) first, a static command; the sync pulse an even number of clocks (>= tMOD + 4) later
    gd_static({4'b0, mrv[3][13:0] | 14'h8}, 3, 0);
    m = ce;
    s = m + (((t_mod + 4) + 1) & ~1);
    idle(s - 3 - cyc);
    gd_static(18'h1c000, 0, 1);
    chk(ce == s, $sformatf("gear-down: sync pulse at edge %0d, wanted %0d", ce, s));
    gd_on = 1; gd_sync = ce;
    idle(s + t_mod - ((neg == 15) ? 2 : 0) - 1 - cyc);   // tCMD_GEAR = tMOD after the sync pulse (+NEG=15: two clocks early, the 2N step)
    for (int i = 0; i < 6; i++) begin
      c_mrs(order[i], mrv[order[i]]);
      idle(t_mrd + 8 + ((i == 5) ? t_mod : 0));
    end
    c_zqcl();
    idle(((P_TZQINIT > t_dllk) ? P_TZQINIT : t_dllk) + 4);
    cl_v = icl; cwl_v = icwl; al_v = P_AL;
    set_lat();
  endtask

  task automatic t_gear();
    begin_test(16, "gear_down");
    if (P_RATE < 2666) begin
      $display("DDR4 BFM TEST 16 gear_down: skipped (gear-down needs DDR4-2666 or faster, this run is %0d MT/s)", P_RATE);
      return;
    end
    mr_defaults();
    init_gear();
    refresh_now();
    mem_test("gear-down 2N", 8, 64'h6ea);
    end_test("gear_down");
  endtask

  // ---------------------------------------------------------------- T17: DLL off (slow clock) and the switching procedure
  task automatic sre_enter();
    n_cke = 0;
    c_ref();
    idle(t_cksre + t_ckesr + 8);
  endtask
  task automatic srx_exit(input int good);
    idle(good);
    n_cke = 1; idle(1);
  endtask
  task automatic set_clock(input int period);
    tck = period;
    ck_hi = period - period / 2;
    ck_lo = period / 2;
  endtask

  task automatic t_dlloff();
    begin_test(17, "dll_off");
    if (tck != P_TCK_PS) begin
      $display("DDR4 BFM TEST 17 dll_off: skipped (the clock was changed by the frequency-change test of this run: run it with +TESTMASK=20000)");
      return;
    end
    mr_defaults();
    fresh(1);
    mem_test("dll on", 2, 64'hd11);
    refresh_now();
    mrs(1, mrs_cur[1] & ~18'h1);                         // DLL off
    sre_enter();
    set_clock(8000);                                     // 125 MHz: tCK(DLL_OFF) = 8..20 ns
    srx_exit(40);
    idle(t_xs + 8);
    mrs(0, P_MR0_CL10 & ~18'h100);                       // CL = 10, no DLL reset
    mrs(2, P_MR2_CWL9);                                  // CWL = 9
    cl_v = 10; cwl_v = 9; dlloff = 1; set_lat();
    chk(rl == 9 && wl == 9, $sformatf("dll off: RL = AL + CL - 1 = %0d, WL = %0d", rl, wl));
    refresh_now();
    mem_test("dll off", 6, 64'hd12);
    end_test("dll_off");
  endtask

  // ---------------------------------------------------------------- T18: input clock frequency change through self refresh
  task automatic t_freq();
    begin_test(18, "frequency_change");
    if (P2_TCK_PS == P_TCK_PS) begin
      $display("DDR4 BFM TEST 18 frequency_change: skipped (no second operating point: build with -t2)");
      return;
    end
    mr_defaults();
    fresh(1);
    mem_test("first clock", 3, 64'hf01);
    refresh_now();
    mrs(6, (mrs_cur[6] & ~(18'h7 << 10)) | (P2_MR6 & (18'h7 << 10)));      // tCCD_L of the new clock
    sre_enter();
    set_clock(P2_TCK_PS);
    t_rcd = P2_TRCD; t_rp = P2_TRP; t_wr = P2_TWR; t_rfc = P2_TRFC; t_mrd = P2_TMRD; t_xs = P2_TXS; t_xsdll = P2_TXSDLL; t_mod = P2_TMOD;
    t_dllk = P2_TDLLK; t_cksre = P2_TCKSRE; t_ckesr = P2_TCKESR; t_cksrx = P2_TCKSRX; t_xp = P2_TXP;
    srx_exit(P2_TCKSRX + 40);
    idle(t_xs + 8);
    mrs(0, P2_MR0 & ~18'h100);                           // CL, WR / RTP of the new clock, no DLL reset
    mrs(2, P2_MR2);                                      // CWL
    mrs_cur[0] = P2_MR0 & ~18'h100; mrs_cur[2] = P2_MR2; mrs_cur[6] = (mrs_cur[6] & ~(18'h7 << 10)) | (P2_MR6 & (18'h7 << 10));
    cl_v = P2_CL; cwl_v = P2_CWL; set_lat();
    idle(t_xsdll + 16);
    refresh_now();
    mem_test("second clock", 8, 64'hf02);
    end_test("frequency_change");
  endtask
