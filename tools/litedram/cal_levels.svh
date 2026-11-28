// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Second half of the CSR driver (see cal_driver.svh for the conventions and the list of deviations): the centring,
// write-leveling, read-leveling (MPR and data), write-latency calibration and top-level flow of LiteX's sdram.c
// (litex cb7527b6a2e731e6e126d34756ba2c1d9fb86f0a). Included inside mi tb after cal_driver.svh.

integer leveling_center_delay;
integer tck_taps;                         // _sdram_tck_taps
integer lvl_fail = 0;                     // set when a stage reports failure (the BIOS prints it and carries on)
integer mpr_valid = 0;
integer mpr_bitslip [0:MODULES-1];
integer mpr_delay   [0:MODULES-1];

// sdram_leveling_center_module(): largest passing delay window of the current bitslip, then park at its centre.
task center_module(input integer mi, input integer rst_act, input integer inc_act, output integer ok);
  integer done, working, last_working, errors, delay, delay_min, delay_max, cur_delay_min, cur_len, best_len, delay_mid, retries, np, i;
  begin
    np = DELAYS / TS; delay = 0; working = 0; delay_min = -1; delay_max = -1; cur_delay_min = -1; errors = 1;
    act_do(mi, rst_act);
    done = 0;
    while (!done) begin                                                // Find smallest working delay
      run_test_pattern(mi, errors); last_working = working; working = (errors == 0);
      if (working && last_working && delay_min < 0) begin delay_min = delay - 1; done = 1; end
      else begin
        delay = delay + 1;
        if (delay >= np) done = 1; else act_rep(mi, inc_act, TS);
      end
    end
    delay_max = delay_min; cur_delay_min = delay_min;
    done = 0;
    while (!done) begin                                                // Find largest working delay range
      run_test_pattern(mi, errors); working = (errors == 0);
      if (working) begin
        cur_len = delay - cur_delay_min; best_len = delay_max - delay_min;
        if (cur_len > best_len) begin delay_min = cur_delay_min; delay_max = delay; end
      end else cur_delay_min = delay + 1;
      delay = delay + 1;
      if (delay >= np) done = 1; else act_rep(mi, inc_act, TS);
    end
    if (delay_max < 0) delay_max = delay;
    delay_mid = ((delay_min + delay_max) / 2) % np;
    leveling_center_delay = (delay_min >= 0) ? delay_mid * TS : -1;
    if (verbose) begin
      if (delay_min < 0) $display("    m%0d delays: -", mi);
      else $display("    m%0d delays: %0d+-%0d taps (probe stride %0d)", mi, delay_mid * TS, ((delay_max - delay_min) / 2) * TS, TS);
    end
    if (delay_min >= 0) begin                                          // Set delay to the middle and check
      retries = 8;
      while (retries > 0) begin
        act_do(mi, rst_act); cdelay(100);
        for (i = 0; i < delay_mid; i = i + 1) begin act_rep(mi, inc_act, TS); cdelay(100); end
        run_test_pattern(mi, errors);
        if (errors == 0) retries = 0; else retries = retries - 1;
      end
    end
    ok = (delay_min >= 0 && errors == 0);
  end
endtask

// ---- Write leveling ----------------------------------------------------------------------------------------------------
integer WL_SETTLE = 350;   // sys cycles (1.75 us) between the write-leveling MRS and the first strobe: the BIOS's cdelay(100) is ~350 CPU cycles; the scaled
                           // cdelay (14 cycles) put the first DQS 31 ns after the MRS and the model rightly reported tWLMRD (40 nCK = 50 ns) and tWLDQSEN
task write_leveling_on; begin
  mode_register_write(DDRX_MR_WRLVL_ADDRESS, DDRX_MR_WRLVL_RESET ^ (1 << DDRX_MR_WRLVL_BIT));
  csr_wr(CSR_WLEVEL_EN, 1);
  repeat (WL_SETTLE) @(posedge user_clk);
end endtask
task write_leveling_off; begin
  mode_register_write(DDRX_MR_WRLVL_ADDRESS, DDRX_MR_WRLVL_RESET);
  csr_wr(CSR_WLEVEL_EN, 0);
end endtask
task wl_sample(input integer mi, input integer loops, output integer one);   // sdram_write_leveling_sample()
  integer k, zc, oc, idx; reg [31:0] w;
  begin
    zc = 0; oc = 0; idx = 3 - (MODULES - 1 - mi);
    for (k = 0; k < loops; k = k + 1) begin
      csr_wr(CSR_WLEVEL_STROBE, 1); cdelay(100);
      pix_rddata_read(0, w);
      if (((w >> (8 * idx)) & 8'hff) != 0) oc = oc + 1; else zc = zc + 1;
    end
    one = (oc > zc);
  end
endtask
integer wl_scan [0:DELAYS-1];                 // per-probe samples
// sdram_write_leveling_find_delay() over n probes taken every `stride` taps starting at tap `base`
task wl_find_delay(input integer base, input integer stride, input integer n, output integer delay_tap, output integer found);
  integer j, active, wstart, wcount, bstart, bcount;
  begin
    active = 0; wstart = 0; wcount = 0; bstart = 0; bcount = -1; delay_tap = -1;
    for (j = 0; j < n + 1; j = j + 1) begin
      if (active) begin
        if (j == n || wl_scan[j] == 0) begin
          active = 0; wcount = j - wstart;
          if (wcount > bcount) begin bstart = wstart; bcount = wcount; end
        end
      end else begin
        if (j != n && wl_scan[j]) begin active = 1; wstart = j; end
      end
    end
    found = ((bstart > 0 && bcount > 0) || (base == 0 && bstart == 0 && bcount * stride > tck_taps / 4));
    if (found) delay_tap = base + bstart * stride;
  end
endtask
task wl_set_dat_delay(input integer mi, input integer delay);   // sdram_write_leveling_set_dat_delay()
  integer j;
  begin
    act_do(mi, A_WRITE_RST_DELAY); cdelay(100);
    for (j = 0; j < delay; j = j + 1) begin act_do(mi, A_WRITE_INC_DELAY); cdelay(100); end
  end
endtask
integer wl_delays [0:MODULES-1];
// sdram_write_leveling_scan(): per-mi delay scan; `loops` strobes per probe
task wl_scan_all(input integer loops, output integer ok);
  integer i, j, n, one, found, d;
  begin
    n = (DELAYS - tck_taps / 4) / TS;
    write_leveling_on; cdelay(100);
    for (i = 0; i < MODULES; i = i + 1) begin
      act_do(i, A_WRITE_RST_DELAY); cdelay(100);
      for (j = 0; j < n; j = j + 1) begin
        wl_sample(i, loops, one); wl_scan[j] = one;
        act_rep(i, A_WRITE_INC_DELAY, TS); cdelay(100);
      end
      wl_find_delay(0, TS, n, d, found); wl_delays[i] = found ? d : -1;
      if (wl_delays[i] >= 0) wl_set_dat_delay(i, wl_delays[i]);
      if (verbose) begin
        $write("    wl m%0d: |", i); for (j = 0; j < n; j = j + 1) $write("%0d", wl_scan[j]);
        if (wl_delays[i] == -1) $display("| delay: -"); else $display("| delay: %0d", wl_delays[i]);
      end
    end
    write_leveling_off;
    ok = 1; for (i = 0; i < MODULES; i = i + 1) if (wl_delays[i] < 0) ok = 0;
  end
endtask
// sdram_write_leveling_validate_delays(): rescan around each candidate with the deep loop count (finer stride)
task wl_validate(output integer ok);
  integer i, j, n, one, found, d, start, stop, stride, delay;
  begin
    ok = 1; stride = (TS / 4 < 1) ? 1 : TS / 4;
    write_leveling_on; cdelay(100);
    for (i = 0; i < MODULES; i = i + 1) begin
      delay = wl_delays[i];
      if (delay >= 0) begin
        start = delay - WL_VALIDATE_RANGE; if (start < 0) start = 0;
        stop = delay + WL_VALIDATE_RANGE + 1; if (stop > DELAYS - tck_taps / 4) stop = DELAYS - tck_taps / 4;
        if (start == 0 && stop < tck_taps / 4 + WL_VALIDATE_RANGE + 1) stop = tck_taps / 4 + WL_VALIDATE_RANGE + 1;
        if (stop > DELAYS - tck_taps / 4) stop = DELAYS - tck_taps / 4;
        n = (stop - start) / stride;
        if (n <= 0) ok = 0;
        else begin
          act_do(i, A_WRITE_RST_DELAY); cdelay(100);
          for (j = 0; j < start; j = j + 1) begin act_do(i, A_WRITE_INC_DELAY); cdelay(100); end
          for (j = 0; j < n; j = j + 1) begin
            wl_sample(i, WL_LOOPS_VALIDATE, one); wl_scan[j] = one;
            act_rep(i, A_WRITE_INC_DELAY, stride);
          end
          wl_find_delay(start, stride, n, d, found);
          if (found) begin wl_delays[i] = d; wl_set_dat_delay(i, d); end else ok = 0;
          if (verbose) begin
            $write("    wl-validate m%0d [%0d..%0d step %0d]: |", i, start, stop, stride);
            for (j = 0; j < n; j = j + 1) $write("%0d", wl_scan[j]);
            $display("| delay: %0d", found ? d : -1);
          end
        end
      end else ok = 0;
    end
    write_leveling_off;
  end
endtask
task write_leveling(output integer ok);                             // sdram_write_leveling()
  integer r;
  begin
    csr_rd(CSR_HALF_TAPS, r); tck_taps = r * 4;
    if (verbose) $display("  tCK equivalent taps: %0d", tck_taps);
    // CMD delay: forced (WL_CMD_SCAN = 0): reset the clock delay line, no taps
    csr_wr(CSR_CDLY_RST, 1); cdelay(100);
    if (verbose) $display("  Setting Cmd/Clk delay to 0 taps.");
    wl_scan_all(WL_LOOPS_FAST, ok);
    if (ok) begin
      wl_validate(ok);
      if (!ok) begin if (verbose) $display("  Fast validation failed, re-running full scan."); wl_scan_all(128, ok); end
    end
  end
endtask

// ---- Read leveling -------------------------------------------------------------------------------------------------------
integer rl_best_start, rl_best_len;
// sdram_read_leveling_scan_window()
task rl_scan_window(input integer mi, input integer seed_count, input integer step, input integer min_window,
                    input integer bitslip, input integer show, output integer has);
  integer eff, np, i, good, gstart, bgstart, blen, errors;
  begin
    eff = (step < TS) ? TS : step; np = DELAYS / eff;
    good = 0; gstart = 0; bgstart = -1; blen = 0;
    act_do(mi, A_READ_RST_DLY);
    if (show) $write("    rl m%0d b%0d: |", mi, bitslip);
    for (i = 0; i < np; i = i + 1) begin
      run_test_pattern_seeds(mi, seed_count, errors);
      if (errors == 0) begin
        if (good == 0) gstart = i * eff;
        good = good + 1;
        if (good > blen) begin bgstart = gstart; blen = good; end
      end else good = 0;
      if (show) $write("%0d", errors == 0);
      if (i != np - 1) act_rep(mi, A_READ_INC_DLY, eff);
    end
    if (show) $write("| ");
    rl_best_start = bgstart; rl_best_len = blen;
    has = (blen >= min_window);
  end
endtask
task rl_set_bitslip(input integer mi, input integer bitslip);
  integer i;
  begin act_do(mi, A_READ_RST_BS); for (i = 0; i < bitslip; i = i + 1) act_do(mi, A_READ_INC_BS); end
endtask
// sdram_read_leveling_scan_module(): exhaustive score of one bitslip
task rl_score(input integer mi, input integer bitslip, input integer show, output integer score);
  integer i, np, errors, maxerr;
  begin
    maxerr = 3 * (8 * PHASES * 4 / MODULES);      // _seed_array_length * READ_CHECK_TEST_PATTERN_MAX_ERRORS
    np = DELAYS / TS; score = 0;
    act_do(mi, A_READ_RST_DLY);
    for (i = 0; i < np; i = i + 1) begin
      run_test_pattern(mi, errors);
      score = score + ((errors == 0) ? maxerr * np : 0) + (maxerr - errors);
      act_rep(mi, A_READ_INC_DLY, TS);
    end
  end
endtask
integer rl_cand [0:BITSLIPS-1];
// sdram_read_leveling_fast_bitslip(): returns -1 when ambiguous
task rl_fast_bitslip(input integer mi, output integer best);
  integer b, groups, in_group, best_len, best_cnt, has, minw;
  begin
    groups = 0; in_group = 0; best = -1; best_len = 0; best_cnt = 0; minw = 2;
    act_do(mi, A_READ_RST_BS);
    for (b = 0; b < BITSLIPS; b = b + 1) begin
      rl_scan_window(mi, 1, 8, minw, b, 0, has); rl_cand[b] = has;
      if (b != BITSLIPS - 1) act_do(mi, A_READ_INC_BS);
    end
    for (b = 0; b < BITSLIPS; b = b + 1) begin
      if (rl_cand[b] && !in_group) begin groups = groups + 1; in_group = 1; end
      else if (!rl_cand[b]) in_group = 0;
    end
    if (verbose) begin $write("    rl-fast m%0d candidates:", mi); for (b = 0; b < BITSLIPS; b = b + 1) $write(" %0d", rl_cand[b]); $display(" groups=%0d", groups); end
    if (groups != 1) best = -1;
    else begin
      for (b = 0; b < BITSLIPS; b = b + 1) if (rl_cand[b]) begin
        rl_set_bitslip(mi, b);
        rl_scan_window(mi, 3, 1, minw, b, 1, has); $display("");
        if (has) begin
          if (rl_best_len > best_len) begin best = b; best_len = rl_best_len; best_cnt = 1; end
          else if (rl_best_len == best_len) best_cnt = best_cnt + 1;
        end
      end
      if (best_cnt != 1) best = -1;
    end
  end
endtask
task rl_mpr_update(input integer mi, input integer bitslip, input integer ok);
  integer i;
  begin
    if (mpr_mode) begin
      mpr_bitslip[mi] = ok ? bitslip : -1; mpr_delay[mi] = ok ? leveling_center_delay : -1;
    end else if (!ok && mpr_valid && mpr_bitslip[mi] >= 0) begin
      act_do(mi, A_READ_RST_BS); for (i = 0; i < mpr_bitslip[mi]; i = i + 1) act_do(mi, A_READ_INC_BS);
      act_do(mi, A_READ_RST_DLY); for (i = 0; i < mpr_delay[mi]; i = i + 1) act_do(mi, A_READ_INC_DLY);
      if (verbose) $display("    (kept MPR b%0d delay %0d)", mpr_bitslip[mi], mpr_delay[mi]);
    end
  end
endtask
integer rl_ok [0:MODULES-1];
task read_leveling;                                                  // sdram_read_leveling()
  integer mi, bitslip, ok, score, best_score, best_bitslip;
  begin
    for (mi = 0; mi < MODULES; mi = mi + 1) begin
      best_score = 0; best_bitslip = -1;
      rl_fast_bitslip(mi, best_bitslip);
      if (best_bitslip < 0) begin
        best_bitslip = 0; act_do(mi, A_READ_RST_BS);
        for (bitslip = 0; bitslip < BITSLIPS; bitslip = bitslip + 1) begin
          rl_score(mi, bitslip, 1, score);
          if (score > best_score) begin best_bitslip = bitslip; best_score = score; end
          if (bitslip != BITSLIPS - 1) act_do(mi, A_READ_INC_BS);
        end
      end
      if (verbose) $display("  best: m%0d, b%0d", mi, best_bitslip);
      rl_set_bitslip(mi, best_bitslip);
      center_module(mi, A_READ_RST_DLY, A_READ_INC_DLY, ok);
      rl_mpr_update(mi, best_bitslip, ok);
      rl_ok[mi] = ok; if (!ok) lvl_fail = lvl_fail + 1;
    end
  end
endtask
task read_leveling_mpr;                                              // sdram_read_leveling_mpr()
  integer mi;
  begin
    for (mi = 0; mi < MODULES; mi = mi + 1) mpr_bitslip[mi] = -1;
    mpr_set(1); mpr_mode = 1;
    read_leveling;
    mpr_mode = 0; mpr_set(0); mpr_valid = 1;
  end
endtask

// ---- Write latency calibration -------------------------------------------------------------------------------------------
task wlc_set_bitslip(input integer mi, input integer bitslip);
  integer i;
  begin act_do(mi, A_WRITE_RST_BS); for (i = 0; i < bitslip; i = i + 1) act_do(mi, A_WRITE_INC_BS); end
endtask
task wlc_fast_bitslip(input integer mi, output integer cand_bitslip);   // sdram_write_latency_fast_bitslip()
  integer bitslip, i, has, has_window, candidates;
  begin
    candidates = 0; cand_bitslip = -1;
    for (bitslip = 0; bitslip < BITSLIPS; bitslip = bitslip + 2) begin
      has_window = 0;
      wlc_set_bitslip(mi, bitslip); act_do(mi, A_READ_RST_BS);
      for (i = 0; i < BITSLIPS && !has_window; i = i + 1) begin
        rl_scan_window(mi, 1, 8, 2, -1, 0, has);
        if (has) has_window = 1; else if (i != BITSLIPS - 1) act_do(mi, A_READ_INC_BS);
      end
      if (verbose) $display("    wlc m%0d wb%0d: %0s", mi, bitslip, has_window ? "window" : "-");
      if (has_window) begin candidates = candidates + 1; cand_bitslip = bitslip; end
    end
    if (candidates != 1) cand_bitslip = -1;
  end
endtask
task wlc_has_window(input integer mi, input integer bitslip, output integer has_window);
  integer i, has;
  begin
    has_window = 0;
    wlc_set_bitslip(mi, bitslip); act_do(mi, A_READ_RST_BS);
    for (i = 0; i < BITSLIPS && !has_window; i = i + 1) begin
      rl_scan_window(mi, 3, 1, 2, -1, 0, has);
      if (has) has_window = 1; else if (i != BITSLIPS - 1) act_do(mi, A_READ_INC_BS);
    end
  end
endtask
integer wlc_bitslip [0:MODULES-1];
task write_latency_calibration;                                      // sdram_write_latency_calibration()
  integer mi, bitslip, score, subscore, i, best_score, best, hw;
  begin
    for (mi = 0; mi < MODULES; mi = mi + 1) begin
      best_score = 0; best = -1;
      wlc_fast_bitslip(mi, bitslip);
      if (bitslip >= 0) begin wlc_has_window(mi, bitslip, hw); if (hw) best = bitslip; end
      if (best < 0) begin
        for (bitslip = 0; bitslip < BITSLIPS; bitslip = bitslip + 2) begin
          score = 0; wlc_set_bitslip(mi, bitslip); act_do(mi, A_READ_RST_BS);
          for (i = 0; i < BITSLIPS; i = i + 1) begin
            rl_score(mi, i, 0, subscore); if (subscore > score) score = subscore;
            if (i != BITSLIPS - 1) act_do(mi, A_READ_INC_BS);
          end
          if (score > best_score) begin best = bitslip; best_score = score; end
        end
      end
      wlc_bitslip[mi] = best;
      if (verbose) $display("  write latency: m%0d:%0d", mi, best);
      if (best < 0) lvl_fail = lvl_fail + 1;
      wlc_set_bitslip(mi, best < 0 ? 0 : best);
    end
  end
endtask

// ---- sdram_leveling() and sdram_init() ----------------------------------------------------------------------------------
task sdram_leveling;
  integer mi, ok;
  begin
    software_control_on;
    for (mi = 0; mi < MODULES; mi = mi + 1) begin
      act_do(mi, A_WRITE_RST_DELAY); act_do(mi, A_WRITE_RST_BS);
      act_do(mi, A_READ_RST_DLY);    act_do(mi, A_READ_RST_BS);
    end
    $display("[%0t] Write leveling:", $time);
    write_leveling(ok); if (!ok) lvl_fail = lvl_fail + 1;
    $display("[%0t] Read leveling (MPR):", $time);
    read_leveling_mpr;
    $display("[%0t] Write latency calibration:", $time);
    write_latency_calibration;
    $display("[%0t] Read leveling:", $time);
    read_leveling;
    software_control_off;
  end
endtask
task sdram_init(output integer ok);
  reg [31:0] v;
  begin
    csr_wr(CSR_INIT_DONE, 0); csr_wr(CSR_INIT_ERROR, 0);
    csr_wr(CSR_RDPHASE, SDRAM_PHY_RDPHASE); csr_wr(CSR_WRPHASE, SDRAM_PHY_WRPHASE);
    software_control_on;
    csr_wr(CSR_PHY_RST, 1); cdelay(1000); csr_wr(CSR_PHY_RST, 0); cdelay(1000);
    $display("[%0t] init_sequence", $time);
    init_sequence;
    sdram_leveling;
    ok = (lvl_fail == 0);
    csr_wr(CSR_INIT_DONE, 1);
    csr_rd(CSR_INIT_DONE, v);
    $display("[%0t] SDRAM init %0s (level failures %0d), init_done csr=%0d", $time, ok ? "OK" : "FAILED", lvl_fail, v);
  end
endtask
