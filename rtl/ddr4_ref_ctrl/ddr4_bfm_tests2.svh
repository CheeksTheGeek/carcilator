// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Directed feature tests, part 2 (included by ddr4_bfm_tests.svh): read preamble training, VrefDQ training, write CRC, CA parity,
// ODT, CAL, PDA.

  // ---------------------------------------------------------------- shared helpers of the feature tests
  // the byte a component returns on a serial MPR read (UI0 = bit 7): component c's DQ0 over the 8 UIs of rd_l
  function automatic logic [7:0] comp_mpr(input int c);
    logic [7:0] r;
    for (int ui = 0; ui < 8; ui++) r[7 - ui] = rd_l[ui][c * P_DQ_BITS];
    return r;
  endfunction

  // serial MPR read of one location with the page selected (MR3 A1:A0) and MPR enabled; leaves MPR mode on
  task automatic mpr_page_read(input int page, input int loc, output int ncap);
    mrs(3, (mrs_cur[3] & ~18'h3 & ~(18'h3 << 11)) | 18'h4 | page[1:0]);
    mpr_read_loc(loc, ncap);
  endtask
  task automatic mpr_off();
    mrs(3, mrs_cur[3] & ~18'h4 & ~18'h3 & ~(18'h3 << 11));
  endtask

  function automatic int n_ns(input int ns);
    return (ns * 1000 + tck - 1) / tck;
  endfunction

  // ---------------------------------------------------------------- T5: read preamble training
  task automatic t_rpt();
    time t_ce;
    int ncap, meas;
    begin_test(5, "read_preamble_training");
    mr_defaults();
    fresh(1);
    for (int variant = 0; variant < 2; variant++) begin
      if (variant == 1 && P_RATE < 2400) continue;           // the 2 tCK preamble exists from DDR4-2400
      mrs(3, mrs_cur[3] | 18'h4);                            // MPR mode (page 0, serial)
      if (variant == 1) mrs(4, mrs_cur[4] | (18'h1 << 11));  // 2 tCK read preamble
      mrs(4, mrs_cur[4] | (18'h1 << 10));                    // read preamble training: legal inside MPR mode only
      idle(n_ns(30) + t_mod);
      #(tck / 4);
      for (int l = 0; l < 8; l++) chk(dqs_t[l] === 1'b0 && dqs_c[l] === 1'b1, $sformatf("rpt: DQS driven low/high before the read (lane %0d: %b %b)", l, dqs_t[l], dqs_c[l]));
      rpt_n = 0; rpt_mon = 1;
      c_col(0, 0, 0, 0, 0, 0);
      t_ce = $time;
      start_capture(8);
      n_rd = n_rd + 1;
      idle(rl + 12);
      rpt_mon = 0;
      chk(rpt_n >= 4, $sformatf("rpt variant %0d: only %0d DQS rising edges", variant, rpt_n));
      // the first DQS edge of the burst that is not the preamble: the first rising edge after RL - 0.5 tCK
      meas = -1;
      for (int i = 0; i < rpt_n; i++)
        if (meas < 0 && rpt_t[i] > t_ce + (rl * tck) - tck / 2) meas = int'((rpt_t[i] - t_ce - skew_of_lane(0) + tck / 2) / tck);
      chk(meas == rl, $sformatf("rpt variant %0d: DQS toggles %0d clocks after the read command, RL = %0d", variant, meas, rl));
      #(tck / 4);
      for (int l = 0; l < 8; l++) chk(dqs_t[l] === 1'b0 && dqs_c[l] === 1'b1, $sformatf("rpt: DQS static after the burst (lane %0d: %b %b)", l, dqs_t[l], dqs_c[l]));
      mrs(4, mrs_cur[4] & ~(18'h1 << 10) & ~(18'h1 << 11));   // training off first, then the preamble back to 1 tCK
      mpr_off();
    end
    mem_test("after rpt", 3, 64'h5151);
    end_test("read_preamble_training");
  endtask

  // ---------------------------------------------------------------- T6: VrefDQ training (entry, value sweep, exit) and the MPR readout
  task automatic t_vref();
    int ncap, n150;
    logic [17:0] b6;
    logic [7:0] mp1;
    begin_test(6, "vrefdq_training");
    mr_defaults();
    fresh(1);
    n150 = n_ns(150) + 8;
    b6 = mrs_cur[6] & ~18'hff;
    for (int range = 0; range < 2; range++) begin
      c_mrs(6, b6 | (18'h1 << 7) | (range << 6) | 18'h2a);      // entry: A7 = 1, A6 = range, A5:A0 not captured
      idle(n150);
      open_row(1, 1, 18'h2a5);
      for (int v = 0; v <= 50; v += 10) begin
        c_mrs(6, b6 | (18'h1 << 7) | (range << 6) | v[5:0]);
        idle(n150);                                             // the internal VrefDQ settles (Vref_time)
        fill_data(64'h6000 + v, 8);
        do_write(1, 1, 8 * (v / 10 + 1), 0, 0);
        do_read(1, 1, 8 * (v / 10 + 1), 0, ncap);
        cmp_read($sformatf("vref range %0d value %0d", range, v), 8, 0, 64'h0, ncap);
      end
      close_row(1, 1);
      c_mrs(6, b6 | (18'h1 << 7) | (range << 6) | 18'd25);      // the chosen value
      idle(n150);
      c_mrs(6, b6 | 18'h15);                                    // exit (A7 = 0; A6:A0 are not written)
      idle(n150 + 8);
      mrs_cur[6] = b6;
      // the MPR page 2 readout holds the effective VrefDQ: {range, value, gear-down}
      mpr_page_read(2, 1, ncap);
      mp1 = comp_mpr(0);
      chk(mp1 === {range[0], 6'd25, 1'b0}, $sformatf("vref: MPR page 2 MPR1 = %b, want %b", mp1, {range[0], 6'd25, 1'b0}));
      mpr_off();
    end
    mem_test("after vref", 3, 64'h6161);
    end_test("vrefdq_training");
  endtask

  // ---------------------------------------------------------------- T7: write CRC (frames, injected errors, ALERT_n, MR5 status, DM + CRC)
  task automatic crc_error_case(input string what, input int g, input int b, input int col, input bit bc4, input bit with_dm,
                                input int tamper_bit, input logic [63:0] seed, input logic [63:0] old [0:7], input bit old_valid);
    int ncap, a0, lane, nb;
    fill_data(seed, 8);
    for (int i = 0; i < 8; i++) wmask[i] = 8'h00;
    a0 = alert_n_cnt;
    crc_tamper = tamper_bit;
    do_write(g, b, col, bc4, with_dm);
    inj_crc = inj_crc + 1;
    chk(alert_n_cnt == a0 + 1, $sformatf("%s: ALERT_n pulses seen %0d (want 1)", what, alert_n_cnt - a0));
    chk(alert_w_ps >= 6 * tck - 100 && alert_w_ps <= 10 * tck + 100, $sformatf("%s: ALERT_n width %0d ps = %0d nCK, want 6..10", what, alert_w_ps, alert_w_ps / tck));
    do_read(g, b, col, bc4, ncap);
    nb = bc4 ? 4 : 8;
    lane = (tamper_bit % 64) / 8;
    for (int i = 0; i < nb; i++) begin
      for (int l = 0; l < 8; l++) begin
        logic [7:0] exp8;
        exp8 = wd_l[i][8*l +: 8];
        if (l == lane) begin
          if (with_dm && old_valid) chk(rd_l[i][8*l +: 8] === old[i][8*l +: 8], $sformatf("%s: blocked lane %0d beat %0d keeps the old data (got %h want %h)", what, l, i, rd_l[i][8*l +: 8], old[i][8*l +: 8]));
          else if (!with_dm) chk((^rd_l[i][8*l +: 8]) === 1'bx, $sformatf("%s: lane %0d stores X without DM (got %h)", what, l, rd_l[i][8*l +: 8]));
        end else chk(rd_l[i][8*l +: 8] === exp8, $sformatf("%s: lane %0d beat %0d got %h want %h", what, l, i, rd_l[i][8*l +: 8], exp8));
      end
    end
  endtask

  task automatic t_crc();
    int ncap, a0;
    logic [63:0] old [0:7];
    logic [7:0] st;
    begin_test(7, "write_crc");
    // ---- CRC without DM
    mr_defaults();
    mrv[2] = P_MR2 | (18'h1 << 12);
    fresh(1);
    crc_on = 1;
    a0 = alert_n_cnt;
    mem_test("crc", 8, 64'hc0c);
    chk(alert_n_cnt == a0, "crc: no ALERT_n for correct CRC");
    open_row(2, 3, 18'h0f0);
    crc_error_case("crc error BL8", 2, 3, 8, 0, 0, 64 * 3 + 5, 64'hc1, old, 0);
    crc_error_case("crc error BC4", 2, 3, 16, 1, 0, 64 * 2 + 8 * 4 + 1, 64'hc2, old, 0);
    close_row(2, 3);
    // CRC error status: MPR page 1 MPR3 bit 7 (MR5 A3), cleared by writing 0 to MR5 A3
    mpr_page_read(1, 3, ncap);
    st = comp_mpr(5 / P_DQ_BITS);                              // the component whose byte lane carries the flipped bit (DQ5 of beat 3)
    chk(st[7] === 1'b1, $sformatf("crc: MPR page 1 MPR3 = %b, CRC error status (bit 7) must be set", st));
    mpr_off();
    mrs(5, mrs_cur[5]);                                        // A3 = 0: clear the status
    mpr_page_read(1, 3, ncap);
    st = comp_mpr(5 / P_DQ_BITS);                              // the component whose byte lane carries the flipped bit (DQ5 of beat 3)
    chk(st[7] === 1'b0, $sformatf("crc: status cleared, MPR3 = %b", st));
    mpr_off();
    mem_test("crc after the errors", 4, 64'hc3c);
    // ---- CRC with DM (x8 / x16): the failing byte lane's write is blocked
    if (!X4 && P_TWR_CRC_DM <= 26) begin      // (above 26 nCK no WR code of MR0 reaches tWR_CRC_DM: DDR4-2933/3200, see the README)
      // DM and CRC together need WR >= tWR_CRC_DM and the write command latency of MR3 A10:A9 (Table 24): programmed after the
      // initialization (the MRS order of 3.3.1 enables DM before MR0 is written), CRC last
      mr_defaults();
      mrv[5] = P_MR5 | (18'h1 << 10);
      fresh(1);
      dm_on = 1;
      mrs(0, P_MR0_CRCDM & ~18'h100);
      mrs(3, mrs_cur[3] | (((P_RATE <= 1600) ? 18'd0 : (P_RATE <= 2666) ? 18'd1 : 18'd2) << 9));
      mrs(2, mrs_cur[2] | (18'h1 << 12));
      crc_on = 1;
      open_row(3, 2, 18'h1e1);
      fill_data(64'hd1, 8);
      for (int i = 0; i < 8; i++) wmask[i] = 8'h00;
      do_write(3, 2, 8, 0, 1);
      for (int i = 0; i < 8; i++) old[i] = wd_l[i];
      do_read(3, 2, 8, 0, ncap);
      cmp_read("crc+dm base", 8, 0, 64'h0, ncap);
      crc_error_case("crc+dm error", 3, 2, 8, 0, 1, 64 * 1 + 8 * 2 + 3, 64'hd2, old, 1);
      fill_data(64'hd3, 8);                                       // masks random: write with DM and CRC together
      do_write(3, 2, 16, 0, 1);
      do_read(3, 2, 16, 0, ncap);
      chk(ncap == 8, "crc+dm: beats");
      close_row(3, 2);
      // tWR_CRC_DM at its limit between the end of the data and the PRECHARGE (+NEG=11: one clock short)
      if (P_TWR_CRC_DM > 0) begin
        int nb;
        open_row(0, 1, 18'h77);
        fill_data(64'hd4, 8);
        for (int i = 0; i < 8; i++) wmask[i] = 8'h00;
        nb = build_wire(0);
        c_col(1, 0, 1, 8, 0, 0);
        drive_write(nb, 8'hff, 1);
        n_wr = n_wr + 1;
        idle(wl + 4 + P_TWR_CRC_DM - 1 - ((neg == 11) ? 1 : 0));
        c_pre(0, 1);
        idle(t_rp + 2 + 8);
      end
      crc_on = 0; dm_on = 0;
    end
    end_test("write_crc");
  endtask

  // ---------------------------------------------------------------- T8: CA parity (traffic with parity, an injected error, the log, recovery)
  task automatic t_parity();
    int ncap, a0, pcode, a_base;
    logic [7:0] m0, m1, m2, m3;
    logic [17:0] la;
    logic [1:0] lbg, lba;
    logic lact, lpar;
    time t_err;
    begin_test(8, "ca_parity");
    mr_defaults();
    fresh(1);
    a_base = alert_n_cnt;
    mrs(5, mrs_cur[5] | P_PL_CODE[2:0]);                 // CA parity latency PL (the MRS itself is not checked)
    chk(par_on && pl_n == P_PL, "parity: enabled");
    mem_test("parity traffic", 6, 64'hba5e);
    a0 = alert_n_cnt;
    chk(a0 == a_base, "parity: no ALERT_n for correct parity");
    // an ACT with wrong parity (bank group 1, bank 2, row 0x2a9)
    la = 18'h2a9; lbg = 1; lba = 2;
    par_flip = 1;
    t_err = $time;
    c_act(1, 2, la);
    lact = 0; lpar = ^{1'b0, la[16:0], lbg, lba} ^ 1'b1;
    inj_par = inj_par + 1;
    idle(P_TPAR_ALERT_PW_MAX + pl_n + 40);
    chk(alert_n_cnt == a0 + 1, $sformatf("parity: ALERT_n pulses %0d (want 1)", alert_n_cnt - a0));
    chk(alert_fall_t > t_err && alert_fall_t - t_err <= pl_n * tck + 6000 + tck, $sformatf("parity: ALERT_n %0d ps after the errant command, want <= PL nCK + 6 ns", alert_fall_t - t_err));
    chk(alert_w_ps >= P_TPAR_ALERT_PW_MIN * tck - 100 && alert_w_ps <= P_TPAR_ALERT_PW_MAX * tck + 100,
        $sformatf("parity: ALERT_n width %0d ps = %0d nCK, want %0d..%0d", alert_w_ps, alert_w_ps / tck, P_TPAR_ALERT_PW_MIN, P_TPAR_ALERT_PW_MAX));
    // the status and the logged command (MPR page 1: MPR0 = A7..A0, MPR1 = A15 A14 A13..A8, MPR2 = PAR ACT_n BG1 BG0 BA1 BA0 A17 A16, MPR3 = status)
    mpr_page_read(1, 0, ncap); m0 = comp_mpr(0);
    mpr_read_loc(1, ncap); m1 = comp_mpr(0);
    mpr_read_loc(2, ncap); m2 = comp_mpr(0);
    mpr_read_loc(3, ncap); m3 = comp_mpr(0);
    chk(m0 === la[7:0], $sformatf("parity log MPR0 = %h, want %h", m0, la[7:0]));
    chk(m1 === {la[15], la[14], la[13:8]}, $sformatf("parity log MPR1 = %h, want %h", m1, {la[15], la[14], la[13:8]}));
    chk(m2 === {lpar, lact, (P_DQ_BITS == 16) ? 1'b0 : lbg[1], lbg[0], lba[1], lba[0], 1'b0, la[16]}, $sformatf("parity log MPR2 = %b", m2));
    chk(m3[6] === 1'b1 && m3[7] === 1'b0 && m3[5:3] === P_PL_CODE[2:0], $sformatf("parity status MPR3 = %b (bit 6 = 1, PL code %0d)", m3, P_PL_CODE));
    mpr_off();
    // checking is off until MR5 A4 is written 0; the errant ACT was ignored, so the bank is closed and a plain ACT works
    mrs(5, mrs_cur[5] | P_PL_CODE[2:0]);                 // A4 = 0
    mem_test("parity after recovery", 4, 64'hba5f);
    chk(alert_n_cnt == a0 + 1, "parity: no further ALERT_n");
    // persistent mode (MR5 A9): checking stays on; the controller must send DES within tPAR_ALERT_RSP of ALERT_n going low
    // (the command at that limit is ignored but legal; +NEG=12: one clock later)
    mrs(5, mrs_cur[5] | P_PL_CODE[2:0] | (18'h1 << 9));
    mrs_cur[5] = mrs_cur[5] | (18'h1 << 9);
    par_flip = 1;
    c_act(0, 0, 18'h9);
    inj_par = inj_par + 1;
    begin
      int e_err, start, k;
      e_err = ce; start = e_err + pl_n;
      k = P_TPAR_ALERT_RSP_PS / tck + ((neg == 12) ? 1 : 0);
      idle(start + k - 1 - cyc);
      c_act(1, 0, 18'h2);
    end
    idle(P_TPAR_ALERT_PW_MAX + pl_n + 40);
    mrs_cur[5] = mrs_cur[5] & ~(18'h1 << 9);
    mrs(5, mrs_cur[5] | P_PL_CODE[2:0]);
    end_test("ca_parity");
  endtask

  // ---------------------------------------------------------------- T9: ODT (RTT_NOM, RTT_PARK, RTT_WR, dynamic ODT, read disable)
  task automatic odt_sample(output int dq0, output int dqs0);
    #(tck / 4);
    dq0 = odt_st[15:0];
    dqs0 = odt_st[47:32];
  endtask

  task automatic t_odt();
    int d, s, ncap;
    int nom, park, wrt, e1, e2;
    begin_test(9, "odt");
    nom = 120; park = 40; wrt = 80;                       // RTT_NOM code 2 = RZQ/2, RTT_PARK code 3 = RZQ/6, RTT_WR code 4 = RZQ/3 (RZQ = 240 ohm)
    mr_defaults();
    mrv[1] = P_MR1 | (18'd2 << 8);
    mrv[5] = P_MR5 | (18'd3 << 6);
    fresh(1);
    mrs(2, mrs_cur[2] | (18'd4 << 9));                    // RTT_WR needs the DLL on: programmed after the initialization
    d = wl - 2;                                            // DODTLon = DODTLoff = WL - 2
    // ODT low: RTT_PARK
    odt_sample(s, e1);
    chk(s == park && e1 == park, $sformatf("odt: ODT low -> RTT_PARK %0d (dq %0d dqs %0d)", park, s, e1));
    // ODT high for a few clocks: RTT_NOM from DODTLon after the sampling edge, back to RTT_PARK DODTLoff after the low sample
    n_odt = 1; idle(1);
    idle(d - 2);
    odt_sample(s, e1);
    chk(s == park, $sformatf("odt: before DODTLon still RTT_PARK (%0d)", s));
    idle(3);
    odt_sample(s, e1);
    chk(s == nom && e1 == nom, $sformatf("odt: after DODTLon RTT_NOM %0d (dq %0d dqs %0d)", nom, s, e1));
    idle(4);
    n_odt = 0; idle(1);
    idle(d - 2);
    odt_sample(s, e1);
    chk(s == nom, $sformatf("odt: before DODTLoff still RTT_NOM (%0d)", s));
    idle(3);
    odt_sample(s, e1);
    chk(s == park, $sformatf("odt: after DODTLoff RTT_PARK (%0d)", s));
    // dynamic ODT: a write selects RTT_WR from WL - 2 after the command
    open_row(1, 1, 18'h3c);
    fill_data(64'h0d7, 8);
    begin
      int nb;
      nb = build_wire(0);
      c_col(1, 1, 1, 8, 0, 0);
      drive_write(nb, 8'hff, 0);
      n_wr = n_wr + 1;
      idle(wl - 3 - 1);
      odt_sample(s, e1);
      chk(s == park, $sformatf("odt: before ODTLcnw RTT_PARK (%0d)", s));
      idle(3);
      odt_sample(s, e1);
      chk(s == wrt && e1 == wrt, $sformatf("odt: dynamic ODT RTT_WR %0d during the write (dq %0d dqs %0d)", wrt, s, e1));
      idle(12);
      odt_sample(s, e1);
      chk(s == park, $sformatf("odt: after the write back to RTT_PARK (%0d)", s));
      idle(t_wr + 8);
    end
    // reads: with ODT high and RTT_NOM on, the termination is disabled during the data (RODTLoff = RL - 2 .. RL + 4)
    n_odt = 1; idle(d + 4);
    c_col(0, 1, 1, 8, 0, 0);
    start_capture(8);
    n_rd = n_rd + 1;
    idle(rl - 3 - 1);
    odt_sample(s, e1);
    chk(s == nom, $sformatf("odt: before the read data RTT_NOM (%0d)", s));
    idle(3);
    odt_sample(s, e1);
    chk(s == 0 && e1 == 0, $sformatf("odt: terminations off during the read data (dq %0d dqs %0d)", s, e1));
    idle(12);
    odt_sample(s, e1);
    chk(s == nom, $sformatf("odt: after the read RTT_NOM again (%0d)", s));
    n_odt = 0; idle(d + 4);
    ncap = decode_read(8);
    cmp_read("odt read", 8, 0, 64'h0, ncap);
    close_row(1, 1);
    // ODT high for exactly ODTH4 = 4 clocks (+NEG=13: one clock short)
    n_odt = 1; idle(4 - ((neg == 13) ? 1 : 0));
    n_odt = 0; idle(d + 8);
    end_test("odt");
  endtask

  // ---------------------------------------------------------------- T10: CS_n to command/address latency
  task automatic t_cal();
    int ncap;
    begin_test(10, "cal");
    mr_defaults();
    fresh(1);
    // the MRS that enables CAL, then the next command tMOD + tCAL after it (+NEG=14: one clock earlier)
    c_mrs(4, mrs_cur[4] | (P_CAL_CODE[2:0] << 6));
    chk(cal_n == P_CAL, "cal: enabled");
    idle(P_TMOD_CAL - ((neg == 14) ? 1 : 0) - cal_n - 1);
    c_act(2, 1, 18'h10);
    idle(P_TRAS + 4 + cal_n);
    c_pre(2, 1);
    idle(t_rp + 2 + cal_n);
    mem_test("cal traffic", 8, 64'hca1);
    // CAL with a different latency (8)
    mrs(4, (mrs_cur[4] & ~(18'h7 << 6)) | (18'd5 << 6));
    chk(cal_n == 8, "cal: 8");
    mem_test("cal 8", 4, 64'hca2);
    mrs(4, mrs_cur[4] & ~(18'h7 << 6));
    chk(cal_n == 0, "cal: off");
    mem_test("after cal", 2, 64'hca3);
    end_test("cal");
  endtask

  // ---------------------------------------------------------------- T11: PDA (one component programmed through DQ0), checked by MPR readback
  task automatic pda_mrs(input int n, input logic [17:0] op, input logic [15:0] low_comps);
    for (int i = 0; i < 10; i++) begin w_dq[i] = {64{1'b1}}; w_dm[i] = 8'hff; end
    for (int i = 0; i < 8; i++) for (int c = 0; c < NCOMP; c++) if (low_comps[c]) w_dq[i][c * P_DQ_BITS] = 1'b0;
    pda_mrs_mode = 1;
    c_mrs(n, op);
    pda_mrs_mode = 0;
    drive_write(8, 8'hff, 0, 1);
    idle(wl + 40);
  endtask

  task automatic t_pda();
    int ncap, tgt;
    logic [7:0] got, want;
    logic [17:0] mr1_t;
    begin_test(11, "pda");
    mr_defaults();
    fresh(1);
    tgt = NCOMP / 2;
    mrs(3, mrs_cur[3] | (18'h1 << 4));                          // PDA on (reaches every DRAM)
    mr1_t = mrs_cur[1] | (18'd2 << 8);                          // RTT_NOM = RZQ/2 for the target only
    pda_mrs(1, mr1_t, 16'h1 << tgt);                            // only the DRAM whose DQ0 is low executes it
    pda_mrs(1, mrs_cur[1] | (18'd3 << 8), 16'h0);              // nobody is addressed (every DQ0 high): ignored
    pda_mrs(3, mrs_cur[3] & ~(18'h1 << 4), 16'hffff);           // leave PDA: every DRAM
    mrs_cur[3] = mrs_cur[3] & ~(18'h1 << 4);
    idle(P_TMOD_PDA + 24);
    mpr_page_read(2, 3, ncap);
    for (int c = 0; c < NCOMP; c++) begin
      logic [17:0] m1;
      m1 = (c == tgt) ? mr1_t : mrs_cur[1];
      want = {m1[10], m1[9], m1[8], mrs_cur[5][8], mrs_cur[5][7], mrs_cur[5][6], m1[2], m1[1]};
      got = comp_mpr(c);
      chk(got === want, $sformatf("pda: component %0d MPR page 2 MPR3 = %b, want %b", c, got, want));
    end
    mpr_off();
    mem_test("after pda", 3, 64'hbda);
    end_test("pda");
  endtask
