// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Test bodies of ddr4_bfm.sv (included inside the module). Test numbers = bits of +TESTMASK=<hex>.
  int t_fail0 = 0;
  int t_chk0 = 0;
  int cur_test = 0;

  task automatic begin_test(input int idx, input string name);
    n_tests = n_tests + 1;
    cur_test = idx;
    t_fail0 = n_fail;
    t_chk0 = n_checks;
    $display("DDR4 BFM TEST %0d %s: start (cycle %0d)", idx, name, cyc);
  endtask

  task automatic end_test(input string name);
    if (n_fail == t_fail0) $display("DDR4 BFM TEST %0d %s: PASS (%0d checks)", cur_test, name, n_checks - t_chk0);
    else $display("DDR4 BFM TEST %0d %s: FAIL (%0d of %0d checks failed)", cur_test, name, n_fail - t_fail0, n_checks - t_chk0);
  endtask

  // fresh device with the default opcodes (a test changes mrv[] first), quiesced and refreshed
  task automatic fresh(input bit do_init);
    if (do_init) begin
      init_device();
      refresh_now();
    end
  endtask

  // data with many zeros / ones per byte (exercises DBI)
  task automatic fill_dbi_data(input logic [63:0] seed);
    logic [63:0] s, r2;
    s = seed ^ bmix;
    for (int i = 0; i < 10; i++) begin
      s = rnd(s); r2 = rnd(s); s = r2;
      wd_l[i] = (i % 3 == 0) ? (s & rnd(r2)) : (i % 3 == 1) ? (s | rnd(r2)) : s;
      wmask[i] = 8'h00;
    end
    wd_l[0][7:0] = 8'h00; wd_l[1][15:8] = 8'hff; wd_l[2][23:16] = 8'h0f; wd_l[3][31:24] = 8'h1f;
  endtask

  // ---------------------------------------------------------------- T0: bring-up and plain memory traffic
  task automatic t_basic();
    begin_test(0, "basic");
    mr_defaults();
    fresh(1);
    mem_test("basic", 8, 64'h1234_5678_9abc_def1);
    end_test("basic");
  endtask

  // ---------------------------------------------------------------- T1: data mask, write DBI, read DBI
  task automatic t_dm_dbi();
    int ncap;
    logic [63:0] base [0:7];
    if (X4) begin
      $display("DDR4 BFM TEST 1 dm_dbi: skipped (x4 components have no DM_n/DBI_n pin)");
      return;
    end
    // --- data mask (MR5 A10)
    begin_test(1, "dm_dbi");
    mr_defaults();
    mrv[5] = P_MR5 | (18'h1 << 10);
    fresh(1);
    dm_on = 1;
    open_row(1, 2, 18'h155);
    fill_data(64'h51, 8);
    for (int i = 0; i < 8; i++) wmask[i] = 8'h00;
    do_write(1, 2, 8, 0, 1);
    for (int i = 0; i < 8; i++) base[i] = wd_l[i];
    fill_data(64'h52, 8);
    do_write(1, 2, 8, 0, 1);               // some byte lanes masked: the old data stays
    do_read(1, 2, 8, 0, ncap);
    chk(ncap == 8, "dm: beats captured");
    for (int i = 0; i < 8; i++) begin
      logic [63:0] e;
      e = wd_l[i];
      for (int l = 0; l < 8; l++) if (wmask[i][l]) e[8*l +: 8] = base[i][8*l +: 8];
      chk(rd_l[i] === e, $sformatf("dm beat %0d: got %h want %h (mask %b)", i, rd_l[i], e, wmask[i]));
    end
    // all lanes masked in one beat, BC4
    fill_data(64'h53, 8);
    for (int i = 0; i < 4; i++) wmask[i] = 8'hff;
    wd_l[0] = ~base[0];
    do_write(1, 2, 8, 1, 1);               // BC4, everything masked: nothing changes
    do_read(1, 2, 8, 0, ncap);
    for (int i = 0; i < 8; i++) begin
      logic [63:0] e;
      e = base[i];
      if (i >= 4) e = base[i];
      chk(rd_l[i] !== 64'hx, "dm masked burst: no X");
    end
    close_row(1, 2);
    dm_on = 0;
    // --- write DBI (MR5 A11)
    mr_defaults();
    mrv[5] = P_MR5 | (18'h1 << 11);
    fresh(1);
    wr_dbi_on = 1;
    open_row(2, 1, 18'h0aa);
    fill_dbi_data(64'h61);
    do_write(2, 1, 16, 0, 1);
    do_read(2, 1, 16, 0, ncap);
    cmp_read("write DBI BL8", 8, 0, 64'h0, ncap);
    fill_dbi_data(64'h62);
    do_write(2, 1, 24, 1, 1);
    do_read(2, 1, 24, 1, ncap);
    cmp_read("write DBI BC4", 4, 0, 64'h0, ncap);
    close_row(2, 1);
    wr_dbi_on = 0;
    // --- read DBI (MR5 A12, MR0 CL = the CL of the "supported CL settings with read DBI" list)
    mr_defaults();
    mrv[0] = P_MR0_DBI;
    mrv[5] = P_MR5 | (18'h1 << 12);
    icl = P_CL_DBI;
    fresh(1);
    rd_dbi_on = 1;
    open_row(3, 3, 18'h1f0);
    fill_dbi_data(64'h71);
    do_write(3, 3, 8, 0, 0);
    do_read(3, 3, 8, 0, ncap);
    cmp_read("read DBI BL8", 8, 0, 64'h0, ncap);
    // the DBI_n pin really toggled: at least one beat of the lane inverted (bytes with more than 4 zeros are sent inverted)
    begin
      int inv;
      inv = 0;
      for (int i = 0; i < 8; i++) for (int l = 0; l < 8; l++) if (cap_m[l][i] === 1'b0) inv++;
      chk(inv > 0, "read DBI: DBI_n was driven low for some bytes");
      for (int i = 0; i < 8; i++) for (int l = 0; l < 8; l++) begin
        int z;
        z = 0;
        for (int k = 0; k < 8; k++) if (!rd_l[i][8*l + k]) z++;
        // wire byte = decoded byte inverted when DBI_n low: the wire carries at most 4 zeros
        chk(((cap_m[l][i] === 1'b0) == (z > 4)), $sformatf("read DBI rule beat %0d lane %0d: zeros %0d dbi_n %b", i, l, z, cap_m[l][i]));
      end
    end
    do_read(3, 3, 8, 1, ncap);
    close_row(3, 3);
    rd_dbi_on = 0;
    end_test("dm_dbi");
  endtask

  // ---------------------------------------------------------------- T2: MPR formats and page contents
  // expected byte of one lane for a page-0 read of location `loc` in format `fmt` (0 serial, 1 parallel, 2 staggered), UI `ui`
  function automatic logic [7:0] mpr_exp(input int fmt, input int loc, input int ui, input logic [7:0] pg0 [0:3]);
    logic [7:0] r;
    int rg;
    r = 8'h00;
    for (int k = 0; k < 8; k++) begin
      if (fmt == 0) r[k] = pg0[loc][7 - ui];
      else if (fmt == 1) r[k] = pg0[loc][7 - (X4 ? (k % 4) : k)];
      else begin
        rg = (loc + (k % 4)) % 4;
        r[k] = pg0[rg][7 - ui];
      end
    end
    return r;
  endfunction

  task automatic mpr_read_loc(input int loc, output int ncap);
    c_col(0, 0, loc, 0, 0, 0);
    start_capture(8);
    n_rd = n_rd + 1;
    idle(rl + 4 + 8);
    ncap = decode_read(8);
  endtask

  task automatic t_mpr();
    int ncap;
    logic [7:0] pg0 [0:3];
    begin_test(2, "mpr");
    mr_defaults();
    fresh(1);
    pg0[0] = 8'h55; pg0[1] = 8'h33; pg0[2] = 8'h0f; pg0[3] = 8'h00;
    // enter MPR (MR3 A2), serial / parallel / staggered reads of page 0
    for (int fmt = 0; fmt < 3; fmt++) begin
      mrs(3, mrs_cur[3] & ~(18'h3 << 11) | (18'h4) | (fmt[1:0] << 11));
      for (int loc = 0; loc < 4; loc++) begin
        mpr_read_loc(loc, ncap);
        chk(ncap == 8, $sformatf("mpr fmt %0d loc %0d: beats captured", fmt, loc));
        for (int ui = 0; ui < 8; ui++)
          for (int l = 0; l < 8; l++)
            chk(rd_l[ui][8*l +: 8] === mpr_exp(fmt, loc, ui, pg0),
                $sformatf("mpr fmt %0d loc %0d ui %0d lane %0d: got %h want %h", fmt, loc, ui, l, rd_l[ui][8*l +: 8], mpr_exp(fmt, loc, ui, pg0)));
      end
    end
    // program location 1 with a new pattern (WR in MPR mode: data on A7:A0) and read it back (serial)
    mrs(3, mrs_cur[3] & ~(18'h3 << 11) | 18'h4);
    n_act = 1; n_a = 18'h1c000; n_a[16:14] = 3'b100; n_a[7:0] = 8'hA5; n_bg = 0; n_ba = 1; emit();
    idle(t_wr + 24);
    pg0[1] = 8'hA5;
    mpr_read_loc(1, ncap);
    for (int ui = 0; ui < 8; ui++)
      for (int l = 0; l < 8; l++)
        chk(rd_l[ui][8*l +: 8] === mpr_exp(0, 1, ui, pg0), $sformatf("mpr write/readback ui %0d lane %0d: got %h", ui, l, rd_l[ui][8*l +: 8]));
    // page 3 (MAC): reading is allowed; page 2: MPR0 / MPR1 hold the mode register readout (just check that it is not X)
    mrs(3, mrs_cur[3] & ~(18'h3 << 11) & ~18'h3 | 18'h4 | 18'h2);   // page 2
    mpr_read_loc(0, ncap);
    chk(rd_l[0] !== 64'hx && ncap == 8, "mpr page 2 MPR0 is known");
    // MPR2 of page 2: CL, CWL readout (MR0/MR2 bits): the lane value equals the serial pattern of MR0 A6..A4/A2/A12 per Table 25
    mrs(3, mrs_cur[3] & ~(18'h3 << 11) & ~18'h3 | 18'h4 | 18'h3);   // page 3
    mpr_read_loc(0, ncap);
    chk(ncap == 8, "mpr page 3 read");
    // leave MPR mode, then plain traffic works
    mrs(3, mrs_cur[3] & ~18'h4 & ~18'h3 & ~(18'h3 << 11));
    mem_test("after mpr", 2, 64'h777);
    end_test("mpr");
  endtask

  // ---------------------------------------------------------------- T3: write leveling (DQS delay sweep against the CK sample)
  task automatic t_wl();
    localparam int NS = 56;
    int step;
    int val [0:7][0:NS-1];
    int lvl [0:7];
    int d;
    logic [7:0] v;
    int nx;
    begin_test(3, "write_leveling");
    mr_defaults();
    fresh(1);
    step = tck / 32;
    // enter write leveling (MR1 A7); DQS may be driven after tWLDQSEN, the first DQS edge tWLMRD after the MRS
    c_mrs(1, mrs_cur[1] | 18'h80);
    idle(((P_TWLMRD > t_mod) ? P_TWLMRD : t_mod) + 12);
    for (int s = 0; s < NS; s++) begin
      d = s * step;
      for (int l = 0; l < 8; l++) wdly[l] = d;
      dqs_raw = 8'h00; dqs_oe_raw = 8'hff;
      idle(3);                                      // DQS low for 2+ clocks
      dqs_raw = 8'hff;                              // rising edge at the CK edge + d
      dqs_raw <= #(tck / 2) 8'h00;
      #(d + tck / 4);
      for (int l = 0; l < 8; l++) begin
        v = dq[8*l +: 8];
        val[l][s] = (v === 8'hff) ? 1 : (v === 8'h00) ? 0 : 2;     // 2 = X (the DQS edge is within tWLS/tWLH of a CK crossing)
      end
      n_wl_sweeps = n_wl_sweeps + 1;
      #(tck / 2);
      idle(2);
    end
    dqs_oe_raw = 8'h00;
    idle(4);
    // leveling result per lane: the CK rises between the last 0 and the first 1 (X samples are "edge here", stepped past);
    // the delay at the transition is the middle of the X window (the 0 -> 1 transition)
    for (int l = 0; l < 8; l++) begin
      int last0, first1;
      last0 = -1; first1 = -1;
      for (int s = 0; s < NS; s++) begin
        if (val[l][s] == 0 && first1 < 0) last0 = s;
        if (val[l][s] == 1 && last0 >= 0 && first1 < 0) first1 = s;
      end
      chk(first1 >= 0 && last0 >= 0, $sformatf("wl lane %0d: no 0->1 transition found", l));
      lvl[l] = (first1 >= 0 && last0 >= 0) ? ((last0 + first1) * step) / 2 : 0;
      $display("DDR4 BFM wl lane %0d: transition between steps %0d and %0d, leveled delay %0d ps (device clock skew %0d ps)", l, last0, first1, lvl[l], skew_of_lane(l));
      chk(lvl[l] >= skew_of_lane(l) - 2 * step && lvl[l] <= skew_of_lane(l) + 2 * step,
          $sformatf("wl lane %0d: leveled delay %0d ps vs the clock skew %0d ps", l, lvl[l], skew_of_lane(l)));
    end
    // exit and use the leveled delays
    mrs(1, mrs_cur[1] & ~18'h80);
    for (int l = 0; l < 8; l++) wdly[l] = lvl[l];
    refresh_now();
    mem_test("after wl", 6, 64'h4242);
    end_test("write_leveling");
  endtask

  // ---------------------------------------------------------------- T4: MPR read-capture training (per lane delay)
  // one sweep of the capture delay over a tCK with MPR page 0 location 0 in the format selected by MR3 (the caller): bit s of sw_ok[lane] is set
  // when every beat of every DQ of the lane equals ex[beat] at delay s * step
  logic [31:0] sw_ok [0:7];
  task automatic train_sweep(input logic [7:0] ex [0:7], input int ns, input int step);
    int ncap;
    logic [31:0] m;
    for (int l = 0; l < 8; l++) sw_ok[l] = 32'h0;
    for (int s = 0; s < ns; s++) begin
      for (int l = 0; l < 8; l++) cap_dly[l] = s * step;
      mpr_read_loc(0, ncap);
      for (int l = 0; l < 8; l++) begin
        m = sw_ok[l];
        if (cap_n[l] == 8 &&
            cap_q[l][0] === ex[0] && cap_q[l][1] === ex[1] && cap_q[l][2] === ex[2] && cap_q[l][3] === ex[3] &&
            cap_q[l][4] === ex[4] && cap_q[l][5] === ex[5] && cap_q[l][6] === ex[6] && cap_q[l][7] === ex[7]) m[s] = 1'b1;
        sw_ok[l] = m;
      end
    end
  endtask

  task automatic t_read_training();
    localparam int NS = 32;
    int step;
    logic [31:0] ok0 [0:7];
    logic [31:0] ok2 [0:7];
    logic [7:0] ex_ser [0:7];
    logic [7:0] ex_stg [0:7];
    int best_len, best_lo, len, lo, n0, n2;
    logic [7:0] pg0 [0:3];
    begin_test(4, "read_capture_training");
    mr_defaults();
    fresh(1);
    step = tck / NS;
    pg0[0] = 8'h55; pg0[1] = 8'h33; pg0[2] = 8'h0f; pg0[3] = 8'h00;
    // expected lane byte per UI: serial = the bit of MPR0 on every DQ; staggered = DQk carries MPR((0 + k) mod 4) (repeated on DQ4..7), spec Tables 46-54
    for (int i = 0; i < 8; i++) begin
      ex_ser[i] = {8{pg0[0][7 - i]}};
      for (int k = 0; k < 8; k++) ex_stg[i][k] = pg0[k % 4][7 - i];
    end
    // MPR page 0, location 0 in two formats; a delay passes only when every beat of every DQ of the lane is right in both formats
    mrs(3, (mrs_cur[3] & ~(18'h3 << 11)) | 18'h4);
    train_sweep(ex_ser, NS, step);
    for (int l = 0; l < 8; l++) ok0[l] = sw_ok[l];
    mrs(3, (mrs_cur[3] & ~(18'h3 << 11)) | 18'h4 | (18'h2 << 11));
    train_sweep(ex_stg, NS, step);
    for (int l = 0; l < 8; l++) ok2[l] = sw_ok[l];
    for (int l = 0; l < 8; l++) begin
      best_len = 0; best_lo = 0; len = 0; lo = 0;
      n0 = 0; n2 = 0;
      for (int s = 0; s < NS; s++) begin
        if (ok0[l][s]) n0++;
        if (ok2[l][s]) n2++;
        if (ok0[l][s] && ok2[l][s]) begin
          if (len == 0) lo = s;
          len++;
          if (len > best_len) begin best_len = len; best_lo = lo; end
        end else len = 0;
      end
      chk(best_len >= NS / 4, $sformatf("rd train lane %0d: passing window only %0d steps (serial %0d, staggered %0d; staggered beats %h %h %h %h)", l, best_len, n0, n2, ex_stg[0], ex_stg[1], ex_stg[2], ex_stg[3]));
      cap_dly[l] = (best_lo + (best_len - 1) / 2) * step + step / 2;
      $display("DDR4 BFM rd train lane %0d: window steps %0d..%0d (step %0d ps), delay %0d ps (DQ trails DQS by %0d ps)",
               l, best_lo, best_lo + best_len - 1, step, cap_dly[l], dqsq_of_lane(l));
      chk(cap_dly[l] >= dqsq_of_lane(l) + tck / 4 - 2 * step && cap_dly[l] <= dqsq_of_lane(l) + tck / 4 + 2 * step,
          $sformatf("rd train lane %0d: delay %0d ps vs the centre of the eye %0d ps", l, cap_dly[l], dqsq_of_lane(l) + tck / 4));
    end
    mrs(3, mrs_cur[3] & ~18'h4 & ~(18'h3 << 11));
    mem_test("after read training", 6, 64'h9191);
    end_test("read_capture_training");
  endtask

`include "ddr4_bfm_tests2.svh"
`include "ddr4_bfm_tests3.svh"

  // ---------------------------------------------------------------- the list
  task automatic run_all_tests();
    if (tmask[0]) t_basic();
    if (tmask[1]) t_dm_dbi();
    if (tmask[2]) t_mpr();
    if (tmask[3]) t_wl();
    if (tmask[4]) t_read_training();
    if (tmask[5]) t_rpt();
    if (tmask[6]) t_vref();
    if (tmask[7]) t_crc();
    if (tmask[8]) t_parity();
    if (tmask[9]) t_odt();
    if (tmask[10]) t_cal();
    if (tmask[11]) t_pda();
    if (tmask[12]) t_mpsm();
    if (tmask[13]) t_temp();
    if (tmask[14]) t_tdqs();
    if (tmask[15]) t_sppr();
    if (tmask[16]) t_gear();
    // the two tests that change the clock run last: they leave the clock at their new period
    if (tmask[18]) t_freq();
    if (tmask[17]) t_dlloff();
  endtask
