// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of one PMD control function of the PAM4 link training (IEEE 802.3-2022 136.8.11; V162 = 1: the variant of 802.3ck 162.8.11 / 163.8.11), written from the clause
// independently of crates/eth: one evaluation per training frame (`clk` is the frame clock: the symbol level wrapper eth_pam4_tx.sv pulses it once per frame, the frame level testbench
// runs it at FRAME_PS). It holds the training frame lock diagram (Figure 136-8), the coefficient update state diagram (Figure 136-9) with UPDATE_IC / UPDATE_C, the modulation and precoding
// setting (136.8.11.5), the PMD control state diagram (Figure 136-7) with max_wait_timer, holdoff_timer, wait_timer and lost_training_lock in time ($time), and a request script (what is
// requested, in what order, and when local_trained is set are implementation dependent, 136.8.11.4): a preset, the modulation request, coefficient steps.
// The coefficients are integers in units of 1/ONE of the full swing (ONE = 40 for Clause 136, 80 for Clause 162; the presets, the ranges and the equalization limit are this model's choice).
//
// Plusargs: +RDELAY=n frames between the arrival of a request and its processing (default 0), +MAXWAIT_PS, +HOLD_PS, +WAIT_PS, +LOST_PS (timer terminal counts in ps), +BADN / +GOODN
// (frame lock diagram: 5 / 2), +RRUN (consecutive frames for remote_tf_lock / remote_rx_ready: 3), +USEQ (use_quiet_in_training: V162 default 1, Clause 136 default 0).
//   +FAULT=n  180 ETH-K3 reserved control bit 15 set in frame 6   181 ETH-K4 reserved status bit 6 set in frame 6   182 ETH-K5 parity bit wrong in frame 6   183 ETH-K9 frame lock bit 1 from the start
//             184 ETH-K10 the preset request carries a coefficient request   185 ETH-K11 the first coefficient request changes from decrement to increment before it is answered
//             186 ETH-K12 coefficient status "not supported" for the c(1) request   187 ETH-K15 node B goes from SEND_TF to TRAIN_LOCAL without remote_tf_lock
//             189 ETH-K22 precoding flag wrong in SEND_DATA   190 ETH-K23 training frames are still reported in QUIET
`timescale 1ps/1ps

module eth_pmd136 #(
  parameter int WHO = 0,
  parameter int V162 = 0
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic        enable,
  input  logic        restart,
  input  logic [15:0] rx_ctl,
  input  logic [15:0] rx_sts,
  input  logic        rx_marker_ok,
  input  logic        rx_valid,
  output logic [15:0] tx_ctl,
  output logic [15:0] tx_sts,
  output logic [3:0]  state,
  output logic        lock,
  output logic        rlock,
  output logic        rready,
  output logic        trained,
  output logic [1:0]  rmode,
  output logic [1:0]  pat_mode,
  output logic [1:0]  tp_mode,
  output logic        uq,
  output logic [1:0]  tx_mode,
  output logic        tx_pre,
  output logic        rx_pre,
  output logic        mk_used,
  output logic [31:0] ticks
);
  localparam integer ONE = V162 ? 80 : 40;
  localparam integer KMIN = V162 ? -3 : -2;

  // plusargs
  longint maxwait_ps, hold_ps, wait_ps, lost_ps;
  integer rdelay, badn, goodn, rrun, useq, pv, adapt, notrain, adapt_cnt;
  reg adapt_on, mk_eff;
  longint lv;

  // frame lock diagram
  integer good, bad;
  // received fields
  integer lock_run, ready_run;
  reg [15:0] pipe [0:4095];
  integer wr, rd;
  reg [15:0] last_rx_ctl;
  // coefficient update diagram
  integer cs_state, ck, ic_sts, coef_sts;
  integer c [0:4];
  integer it, ic_q, sel_q, req_q, kk, ask, cmin, cmax, sum, fin;
  reg [15:0] pc;
  // pmd control
  integer ns;
  longint now_t, t_entry, t_train, nolock;
  reg entry_pending;
  // request script
  integer sc, ph, wcnt;
  integer st_kind [0:15];
  integer st_a [0:15];
  integer st_b [0:15];
  integer nsteps;
  reg [1:0] req_mode, pm_new;
  reg [3:0] sc_ic;
  reg [1:0] sc_req, sc_mod;
  reg [2:0] sc_sel;
  reg [2:0] r_echo;
  reg [2:0] r_cs;
  reg r_ic;
  reg [15:0] cu, su;
  reg lrr, lockbit;
  integer i;

  function integer presetv(input integer n, input integer idx);   // coefficient index idx = k + 3
    begin
      presetv = 0;
      if (V162 == 0) begin
        if (n == 2) begin if (idx == 2) presetv = -6; if (idx == 3) presetv = 30; if (idx == 4) presetv = -4; end
        else if (n == 3) begin if (idx == 2) presetv = -10; if (idx == 3) presetv = 30; end
        else begin if (idx == 3) presetv = 40; end
      end else begin
        if (n == 2) begin if (idx == 3) presetv = 40; end
        else if (n == 3) begin if (idx == 2) presetv = -6; if (idx == 3) presetv = 60; end
        else if (n == 4) begin if (idx == 1) presetv = 4; if (idx == 2) presetv = -16; if (idx == 3) presetv = 60; end
        else if (n == 5) begin if (idx == 0) presetv = -2; if (idx == 1) presetv = 6; if (idx == 2) presetv = -20; if (idx == 3) presetv = 52; end
        else begin if (idx == 3) presetv = 80; end
      end
    end
  endfunction

  function integer icdec(input [15:0] w);    // 0 individual control, n preset n, -1 reserved
    begin
      if (V162 == 0) icdec = w[13:12];
      else begin
        case (w[13:11])
          3'b000: icdec = 0;
          3'b010: icdec = 1;
          3'b100: icdec = 2;
          3'b110: icdec = 3;
          3'b001: icdec = 4;
          3'b011: icdec = 5;
          default: icdec = -1;
        endcase
      end
    end
  endfunction

  function [15:0] icenc(input integer n);
    begin
      if (V162 == 0) icenc = n << 12;
      else begin
        case (n)
          1: icenc = 16'h2 << 11;
          2: icenc = 16'h4 << 11;
          3: icenc = 16'h6 << 11;
          4: icenc = 16'h1 << 11;
          5: icenc = 16'h3 << 11;
          default: icenc = 0;
        endcase
      end
    end
  endfunction

  function integer rmin(input integer k);
    begin
      case (k)
        -3: rmin = V162 ? -8 : -4;
        -2: rmin = V162 ? -12 : -6;
        -1: rmin = V162 ? -24 : -12;
        0: rmin = V162 ? 24 : 12;
        default: rmin = V162 ? -16 : -8;
      endcase
    end
  endfunction

  function integer rmax(input integer k);
    begin
      case (k)
        -3: rmax = V162 ? 8 : 4;
        -2: rmax = V162 ? 12 : 6;
        -1: rmax = V162 ? 8 : 4;
        0: rmax = ONE;
        default: rmax = V162 ? 16 : 8;
      endcase
    end
  endfunction

  // the sum of the magnitudes of the coefficients with c(k) = ask exceeds the full swing (CHECK_EQ)
  function integer check_eq(input integer k, input integer askv);
    integer j, s;
    begin
      s = 0;
      for (j = 0; j < 5; j = j + 1) s = s + ((j == k + 3) ? (askv < 0 ? -askv : askv) : (c[j] < 0 ? -c[j] : c[j]));
      check_eq = (s > ONE) ? 1 : 0;
    end
  endfunction

  task update_ic(input integer n);
    integer j;
    begin
      if (n == 0) ic_sts = 0;
      else begin
        for (j = 0; j < 5; j = j + 1) c[j] = presetv(n, j);
        ic_sts = 1;
      end
    end
  endtask

  task update_c(input integer rq);
    begin
      if (ck < KMIN || ck > 1) coef_sts = 3;
      else begin
        cmin = rmin(ck); cmax = rmax(ck);
        if (rq == 1) ask = c[ck + 3] + 1;
        else if (rq == 2) ask = c[ck + 3] - 1;
        else if (rq == 3) ask = (ck == 0) ? ONE : 0;
        else ask = c[ck + 3];
        if (ask > cmax) begin c[ck + 3] = cmax; coef_sts = check_eq(ck, ask) ? 6 : 2; end
        else if (ask < cmin) begin c[ck + 3] = cmin; coef_sts = check_eq(ck, ask) ? 6 : 2; end
        else if (check_eq(ck, ask)) coef_sts = 4;
        else begin c[ck + 3] = ask; coef_sts = 1; end
      end
    end
  endtask

  // one evaluation of Figure 136-9 for the control field pc
  task coef_fsm(input reg [15:0] w, input reg tf_lock);
    integer rq, sk;
    begin
      ic_q = icdec(w);
      sk = $signed({w[4], w[4], w[4:2]}) ;
      rq = w[1:0];
      if (ic_q >= 0) begin
        for (it = 0; it < 8; it = it + 1) begin
          fin = 1;
          case (cs_state)
            0: if (tf_lock) begin cs_state = 1; ck = sk; coef_sts = 0; ic_sts = 0; fin = 0; end
            1: begin
              if (ic_q != 0) begin cs_state = 4; update_ic(ic_q); end
              else if (sk != ck) begin ck = sk; coef_sts = 0; ic_sts = 0; fin = 0; end
              else if (rq != 0) begin cs_state = 2; update_c(rq); end
            end
            2: if (rq == 0 || sk != ck) begin cs_state = 3; coef_sts = 0; fin = 0; end
            3: begin
              if (ic_q != 0) begin cs_state = 4; update_ic(ic_q); end
              else if (sk != ck) begin cs_state = 1; ck = sk; coef_sts = 0; ic_sts = 0; fin = 0; end
              else if (rq != 0) begin cs_state = 2; update_c(rq); end
            end
            4: if (ic_q == 0) begin cs_state = 1; ck = sk; coef_sts = 0; ic_sts = 0; fin = 0; end
            default: ;
          endcase
          if (fin) it = 8;
        end
      end
    end
  endtask

  task init_internal;
    begin
      good = 0; bad = 0; lock_run = 0; ready_run = 0; wr = 0; rd = 0; cs_state = 0; ck = 0; ic_sts = 0; coef_sts = 0;
      for (i = 0; i < 5; i = i + 1) c[i] = presetv(1, i);
      for (i = 0; i < 4096; i = i + 1) pipe[i] = 16'h0;
      sc = 0; ph = 0; wcnt = 0; sc_ic = 0; sc_req = 0; sc_mod = 0; sc_sel = 0; last_rx_ctl = 16'h0;
      t_entry = 0; t_train = 0; nolock = -1; entry_pending = 1'b0;
      r_echo = 3'd0; r_cs = 3'd0; r_ic = 1'b0; adapt_on = 1'b0; adapt_cnt = 0; mk_eff = 1'b0;
    end
  endtask

  initial begin
    maxwait_ps = V162 ? 64'd12000000000000 : 64'd3000000000000;
    hold_ps = 64'd80000000000; wait_ps = 64'd100000000; lost_ps = 64'd20000000000;
    rdelay = 0; badn = 5; goodn = 2; rrun = 3; useq = V162; adapt = 0; notrain = 0;
    if ($value$plusargs("MAXWAIT_PS=%d", lv)) maxwait_ps = lv;
    if ($value$plusargs("HOLD_PS=%d", lv)) hold_ps = lv;
    if ($value$plusargs("WAIT_PS=%d", lv)) wait_ps = lv;
    if ($value$plusargs("LOST_PS=%d", lv)) lost_ps = lv;
    if ($value$plusargs("RDELAY=%d", pv)) rdelay = pv;
    if ($value$plusargs("BADN=%d", pv)) badn = pv;
    if ($value$plusargs("GOODN=%d", pv)) goodn = pv;
    if ($value$plusargs("RRUN=%d", pv)) rrun = pv;
    if ($value$plusargs("USEQ=%d", pv)) useq = pv;
    if ($value$plusargs("ADAPT=%d", pv)) adapt = pv;
    if ($value$plusargs("NOTRAIN=%d", pv)) notrain = pv;
    uq = useq[0];
    // the request script: 1 preset a, 2 modulation request a, 3 coefficient a (index) request b, 4 done
    nsteps = 0;
    st_kind[nsteps] = 1; st_a[nsteps] = V162 ? 5 : 1; st_b[nsteps] = 0; nsteps = nsteps + 1;     // a preset (the initial condition request process)
    st_kind[nsteps] = 2; st_a[nsteps] = 2; st_b[nsteps] = 0; nsteps = nsteps + 1;                // PAM4
    st_kind[nsteps] = 3; st_a[nsteps] = 0; st_b[nsteps] = 2; nsteps = nsteps + 1;                // c(0) decrement: updated
    st_kind[nsteps] = 3; st_a[nsteps] = 1; st_b[nsteps] = 1; nsteps = nsteps + 1;                // c(1) increment: updated (the sum of the magnitudes reaches the full swing)
    st_kind[nsteps] = 3; st_a[nsteps] = -1; st_b[nsteps] = 2; nsteps = nsteps + 1;               // c(-1) decrement: equalization limit
    if (V162) begin st_kind[nsteps] = 3; st_a[nsteps] = -3; st_b[nsteps] = 1; nsteps = nsteps + 1; end   // c(-3) increment (Clause 162 only)
    st_kind[nsteps] = 2; st_a[nsteps] = 3; st_b[nsteps] = 0; nsteps = nsteps + 1;                // precoded PAM4
    st_kind[nsteps] = 4; st_a[nsteps] = 0; st_b[nsteps] = 0; nsteps = nsteps + 1;
    ticks = 0; mk_used = 1'b0; state = 0; lock = 0; rlock = 0; rready = 0; trained = 0; rmode = 0; pat_mode = 0; tp_mode = 0;
    tx_ctl = 16'h0; tx_sts = 16'h0;
    init_internal;
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      state <= 4'd0; lock <= 1'b0; rlock <= 1'b0; rready <= 1'b0; trained <= 1'b0; rmode <= 2'd0; pat_mode <= 2'd0; tp_mode <= 2'd0; ticks <= 32'd0;
      init_internal;
    end else begin
      now_t = $time;
      // bookkeeping of the state entered in the previous evaluation (the time at which it is first seen)
      if (entry_pending) begin
        t_entry = now_t;
        if (state == 4'd2) t_train = now_t;
        entry_pending = 1'b0;
      end
      if (lock) nolock = -1; else if (nolock < 0) nolock = now_t;
      // ---- the PMD control state diagram (Figure 136-7) from the values visible now
      ns = state;
      if (restart) ns = 0;
      else case (state)
        4'd0: ns = enable ? 1 : 5;
        4'd1: if (lock && rlock) ns = 2;
              else if (fault == 8'd187 && WHO == 1 && lock) ns = 2;
        4'd2: begin
          if (now_t - t_train >= maxwait_ps) ns = 6;
          else if (uq && nolock >= 0 && !lock && (now_t - nolock >= lost_ps)) ns = 7;
          else if (trained && rmode != 2'd0) ns = 3;
        end
        4'd3: begin
          if (now_t - t_train >= maxwait_ps) ns = 6;
          else if (uq && nolock >= 0 && !lock && (now_t - nolock >= lost_ps)) ns = 7;
          else if (rready) ns = 4;
        end
        4'd4: if (now_t - t_entry >= wait_ps) ns = 5;
        4'd6: if (now_t - t_entry >= hold_ps) ns = uq ? 7 : 8;
        4'd7: if (now_t - t_entry >= hold_ps) ns = 8;
        default: ;
      endcase
      if (ns != state) entry_pending = 1'b1;
      state <= ns[3:0];
      // ---- the training frame lock diagram (Figure 136-8): one marker test per frame
      if (rx_marker_ok && !adapt_on) begin adapt_on = 1'b1; adapt_cnt = 0; end
      if (adapt_on) adapt_cnt = adapt_cnt + 1;
      mk_eff = rx_marker_ok && adapt_on && (adapt_cnt >= adapt);
      mk_used <= mk_eff;
      if (restart) begin good = 0; bad = 0; lock <= 1'b0; adapt_on = 1'b0; end
      else if (mk_eff) begin
        good = good + 1; bad = 0;
        if (good >= goodn) lock <= 1'b1;
      end else begin
        bad = bad + 1; good = 0;
        if (bad >= badn || !lock) begin lock <= 1'b0; bad = 0; end
      end
      // ---- the received status: remote_tf_lock, remote_rx_ready, remote_tp_mode
      if (rx_marker_ok && rx_valid) begin
        lock_run = rx_sts[9] ? lock_run + 1 : 0;
        ready_run = rx_sts[15] ? ready_run + 1 : 0;
        rmode <= rx_sts[11:10];
        last_rx_ctl = rx_ctl;
        r_echo = rx_sts[5:3]; r_cs = rx_sts[2:0]; r_ic = rx_sts[8];
      end else begin
        lock_run = 0; ready_run = 0;
      end
      rlock <= (lock_run >= rrun);
      rready <= (ready_run >= rrun);
      // ---- the requests of the partner, processed rdelay frames after they arrive
      pipe[wr % 4096] = last_rx_ctl;
      wr = wr + 1;
      pc = ((wr - 1 - rdelay) < 0) ? 16'h0 : pipe[(wr - 1 - rdelay) % 4096];
      if (restart) begin cs_state = 0; ck = 0; ic_sts = 0; coef_sts = 0; for (i = 0; i < 5; i = i + 1) c[i] = presetv(1, i); end
      else coef_fsm(pc, lock);
      req_mode = pc[9:8];
      pm_new = (req_mode != 2'b01) ? req_mode : pat_mode;
      if (restart) pm_new = 2'd0;
      pat_mode <= pm_new;
      tp_mode <= pm_new;
      // ---- the request script
      if (restart) begin sc = 0; ph = 0; wcnt = 0; sc_ic = 0; sc_req = 0; sc_mod = 0; sc_sel = 0; trained <= 1'b0; end
      else if (state == 4'd2 && sc < nsteps && rx_marker_ok && rx_valid) begin
        case (st_kind[sc])
          1: begin
            if (ph == 0) begin sc_ic = st_a[sc]; sc_req = (fault == 8'd184) ? 2'd1 : 2'd0; ph = 1; end
            else if (ph == 1) begin if (rx_sts[8] && rx_sts[2:0] == 3'd0) begin sc_ic = 0; sc_req = 0; ph = 2; end end
            else if (!rx_sts[8] && rx_sts[2:0] == 3'd0) begin ph = 0; sc = sc + 1; end
          end
          2: begin
            if (ph == 0) begin sc_mod = st_a[sc]; ph = 1; end
            else if (rx_sts[11:10] == st_a[sc]) begin ph = 0; sc = sc + 1; end
          end
          3: begin
            if (ph == 0) begin sc_sel = st_a[sc]; sc_req = st_b[sc]; ph = 1; wcnt = 0; end
            else if (ph == 1) begin
              wcnt = wcnt + 1;
              if (fault == 8'd185 && sc == 2 && wcnt == 1) sc_req = 2'd1;
              if (rx_sts[2:0] != 3'd0 && rx_sts[5:3] == sc_sel) begin sc_req = 0; ph = 2; end
            end else if (rx_sts[2:0] == 3'd0) begin ph = 0; sc = sc + 1; end
          end
          4: begin if (notrain == 0) trained <= 1'b1; sc = sc + 1; end
          default: ;
        endcase
      end
      // ---- the fields of the frame sent in this period
      cu = icenc(sc_ic);
      cu[9:8] = sc_mod;
      cu[4:2] = sc_sel;
      cu[1:0] = sc_req;
      if (fault == 8'd180 && ticks == 32'd6) cu[15] = 1'b1;
      lrr = (state == 4'd3 || state == 4'd4 || state == 4'd5);
      lockbit = (lock && state >= 4'd1 && state <= 4'd4) || (fault == 8'd183);
      su = 16'h0;
      su[15] = lrr; su[11:10] = pm_new; su[9] = lockbit; su[8] = ic_sts[0];
      su[5:3] = ck[2:0]; su[2:0] = coef_sts[2:0];
      if (fault == 8'd186 && coef_sts != 0 && ck == 1) su[2:0] = 3'd3;
      if (fault == 8'd181 && ticks == 32'd6) su[6] = 1'b1;
      su[7] = ^{cu, su[15:8], su[6:0]};
      if (fault == 8'd182 && ticks == 32'd6) su[7] = ~su[7];
      tx_ctl <= cu;
      tx_sts <= su;
      ticks <= ticks + 1;
    end
  end

  // the outputs of the PMD: what the PMA is told at SEND_DATA (136.8.11.7.5) and the transmit mode of the state
  assign tx_mode = (state == 4'd7 && fault != 8'd190) ? 2'd1 : (state == 4'd5) ? 2'd2 : 2'd0;
  assign tx_pre = (state == 4'd5) && ((tp_mode == 2'd3) != (fault == 8'd189));
  assign rx_pre = (state == 4'd5) && (rmode == 2'd3);
endmodule
