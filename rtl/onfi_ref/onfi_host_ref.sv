// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// ONFI reference host: an independent behavioural NAND controller in SystemVerilog. It bit-bangs the SDR data interface of ONFI 5.2
// and, with IFACE = 2 / 3, the NV-DDR2 / NV-DDR3 data interfaces (Section 4.20.3: WE_n latched command / address cycles, DQS data input bursts,
// RE_n / DQS data output; the timing constants of those modes are typed in below, again independently of the Rust tables)
// (Section 4.18.2 / 4.20.1, timing modes of Tables 4-72 / 4-73, typed in below independently of the Rust tables), resets and
// identifies the target, reads and CRC-checks the parameter page, selects an SDR timing mode with Set Features, then erases,
// programs and reads back pages against a mirror memory and polls status. Every gap is exactly at its table limit; `fault` offsets
// ONE gap by one picosecond (or makes one protocol error) and the Rust checker must report exactly the named rule:
//    1 ONFI-S5 tWP     2 ONFI-S6 tWH     3 ONFI-S7 tWC     4 ONFI-S1 tCLS    5 ONFI-S3 tALS   6 ONFI-S2 tCLH   7 ONFI-S4 tALH
//    8 ONFI-S8 tDS     9 ONFI-S9 tDH    10 ONFI-C6 tCS    11 ONFI-C4 tCEH   12 ONFI-C5 tCH   13 ONFI-S10 tRP  14 ONFI-S11 tREH
//   15 ONFI-S12 tRC   16 ONFI-C8 tWHR   17 ONFI-C10 tRR  18 ONFI-C11 tRHW  19 ONFI-C7 tADL  20 ONFI-C2 tWB   21 ONFI-C3 tWW
//   22 ONFI-C13 tITC  23 ONFI-C1 (a command while R/B_n is low)   24 ONFI-C9 tCCS
// NV-DDR2 / NV-DDR3 only: 30 ONFI-D2 tDQSH  31 ONFI-D3 tDQSL  32 ONFI-D4 tDS  33 ONFI-D5 tDH  34 ONFI-D6 tWPRE  35 ONFI-D7 tWPST
//   36 ONFI-D8 tWPSTH  37 ONFI-D9 tDBS
`timescale 1ps/1ps

module onfi_host #(
  parameter int MODE = 0,
  parameter int N = 6,
  parameter int SEED = 1,
  parameter longint START_PS = 2000000,
  parameter int IFACE = 0          // 0 SDR, 2 NV-DDR2, 3 NV-DDR3 (NV-DDR: not implemented in this host)
) (
  output reg ce_n,
  output reg cle,
  output reg ale,
  output reg we_n,
  output reg re_n,
  output reg wp_n,
  output reg [7:0] dq_o,
  output reg dq_oe,
  input wire [7:0] dq_i,
  output reg dqs_o,
  output reg dqs_oe,
  input wire dqs_i,
  input wire rb_n,
  input wire [7:0] fault,
  input wire [31:0] seed_i,
  output reg done,
  output reg fail
);
  // ------------------------------------------------------------------------------------------------------ SDR timing, ps
  // ONFI 5.2 Tables 4-72, 4-73 (mode 0..5). Order of the arguments: id, mode.
  localparam int I_ADL=0, I_ALH=1, I_ALS=2, I_AR=3, I_CEH=4, I_CH=5, I_CLH=6, I_CLR=7, I_CLS=8, I_CR=9, I_CR2=10, I_CR2ID=11, I_CS=12,
                 I_DH=13, I_DS=14, I_ITC=15, I_RC=16, I_REA=17, I_REH=18, I_RHW=19, I_RLOH=20, I_RP=21, I_RR=22, I_WB=23, I_WC=24,
                 I_WH=25, I_WHR=26, I_WP=27, I_WW=28, I_CS3=29;
  // ------------------------------------------------------------------------------ NV-DDR2 / NV-DDR3 constants, ps (Tables 4-75, 4-77, 4-79)
  function automatic longint d_per(input int m);   // tDSC(avg) = tRC(avg) minimum of timing mode m (0..12)
    case (m) 0: d_per = 30000; 1: d_per = 25000; 2: d_per = 15000; 3: d_per = 12000; 4: d_per = 10000; 5: d_per = 7500; 6: d_per = 6000;
             7: d_per = 5000; 8: d_per = 3750; 9: d_per = 3000; 10: d_per = 2500; 11: d_per = 1875; default: d_per = 1667; endcase
  endfunction
  function automatic longint d_ds(input int m);    // tDS = tDH (relaxed value where the table gives two) of mode m
    case (m) 0: d_ds = 4000; 1: d_ds = 3300; 2: d_ds = 2000; 3: d_ds = 1100; 4: d_ds = 900; 5: d_ds = 750; 6: d_ds = 550;
             7: d_ds = 400; 8: d_ds = 350; 9: d_ds = 310; 10: d_ds = 260; 11: d_ds = 250; default: d_ds = 230; endcase
  endfunction
  function automatic longint dlim(input int id, input int m);
    longint v;
    v = 0;
    case (id)
      I_ADL: v = 400000;
      I_ALH, I_CLH: v = 5000;                   // tCALH
      I_ALS, I_CLS: v = 15000;                  // tCALS
      I_AR, I_CLR, I_CR: v = 10000;
      I_CEH: v = 20000;
      I_CH:  v = 5000;
      I_CR2: v = 100000;
      I_CR2ID: v = 150000;
      I_CS3: v = 100000;
      I_CS:  v = 20000;
      I_DH:  v = 5000;                          // tCAH
      I_DS:  v = 5000;                          // tCAS
      I_ITC: v = 1000000;
      I_RHW: v = 100000;
      I_RR:  v = 20000;
      I_WB:  v = 100000;
      I_WC:  v = 25000;
      I_WH:  v = 11000;
      I_WHR: v = 80000;
      I_WP:  v = 11000;
      I_WW:  v = 100000;
      default: v = 0;
    endcase
    dlim = v;
  endfunction
  int ifc;         // interface in use now: 0 SDR, 2 NV-DDR2, 3 NV-DDR3
  reg dqs_low;     // DQS was left low by a data input burst
  longint t_last_dqs;

  function automatic longint lim(input int id, input int m);
    longint v;
    v = 0;
    if (ifc >= 2) begin
      return dlim(id, m);
    end
    case (id)
      I_ADL: v = 400000;
      I_ALH: case (m) 0: v = 20000; 1, 2: v = 10000; default: v = 5000; endcase
      I_ALS: case (m) 0: v = 50000; 1: v = 25000; 2: v = 15000; default: v = 10000; endcase
      I_AR:  case (m) 0: v = 25000; default: v = 10000; endcase
      I_CEH: v = 20000;
      I_CH:  case (m) 0: v = 20000; 1, 2: v = 10000; default: v = 5000; endcase
      I_CLH: case (m) 0: v = 20000; 1, 2: v = 10000; default: v = 5000; endcase
      I_CLR: case (m) 0: v = 20000; default: v = 10000; endcase
      I_CLS: case (m) 0: v = 50000; 1: v = 25000; 2: v = 15000; default: v = 10000; endcase
      I_CR:  v = 10000;
      I_CR2: v = 100000;
      I_CR2ID: v = 150000;
      I_CS3: v = 100000;
      I_CS:  case (m) 0: v = 70000; 1: v = 35000; 2: v = 25000; 3: v = 25000; 4: v = 20000; default: v = 15000; endcase
      I_DH:  case (m) 0: v = 20000; 1: v = 10000; default: v = 5000; endcase
      I_DS:  case (m) 0: v = 40000; 1: v = 20000; 2: v = 15000; 3: v = 10000; 4: v = 10000; default: v = 7000; endcase
      I_ITC: v = 1000000;
      I_RC:  case (m) 0: v = 100000; 1: v = 50000; 2: v = 35000; 3: v = 30000; 4: v = 25000; default: v = 20000; endcase
      I_REA: case (m) 0: v = 40000; 1: v = 30000; 2: v = 25000; 3, 4: v = 20000; default: v = 16000; endcase
      I_REH: case (m) 0: v = 30000; 1, 2: v = 15000; 3, 4: v = 10000; default: v = 7000; endcase
      I_RHW: case (m) 0: v = 200000; default: v = 100000; endcase
      I_RLOH: case (m) 4, 5: v = 5000; default: v = 0; endcase
      I_RP:  case (m) 0: v = 50000; 1: v = 25000; 2: v = 17000; 3: v = 15000; 4: v = 12000; default: v = 10000; endcase
      I_RR:  case (m) 0: v = 40000; default: v = 20000; endcase
      I_WB:  case (m) 0: v = 200000; default: v = 100000; endcase
      I_WC:  case (m) 0: v = 100000; 1: v = 45000; 2: v = 35000; 3: v = 30000; 4: v = 25000; default: v = 20000; endcase
      I_WH:  case (m) 0: v = 30000; 1, 2: v = 15000; 3, 4: v = 10000; default: v = 7000; endcase
      I_WHR: case (m) 0: v = 120000; default: v = 80000; endcase
      I_WP:  case (m) 0: v = 50000; 1: v = 25000; 2: v = 17000; 3: v = 15000; 4: v = 12000; default: v = 10000; endcase
      I_WW:  v = 100000;
      default: v = 0;
    endcase
    lim = v;
  endfunction

  int m;           // current timing mode
  longint t_we_rise, t_re_rise, t_re_fall, t_confirm, t_addr, t_wp, t_ce_rise, t_ce_fall, t_rb_rise, t_itc, t_cle_fall, t_ale_fall, t_we_last;
  reg ce_pend;
  int fcnt;
  int last_kind;   // 0 cmd 1 addr 2 din 3 none
  reg [7:0] last_op;
  integer errors;
  reg [31:0] rs;

  function automatic [31:0] rnd(input int dummy);
    reg [31:0] x;
    x = rs;
    x = x ^ (x << 13);
    x = x ^ (x >> 17);
    x = x ^ (x << 5);
    rs = x;
    rnd = x;
  endfunction

  function automatic longint mx(input longint a, input longint b);
    mx = (a > b) ? a : b;
  endfunction

  // ------------------------------------------------------------------------------------------------ event queue (<= 12)
  longint et [0:11];
  int eid [0:11];
  reg [7:0] ev [0:11];
  int en;

  task automatic put(input longint t, input int id, input reg [7:0] v);
    int i, j;
    i = en;
    while (i > 0 && et[i-1] > t) begin
      et[i] = et[i-1]; eid[i] = eid[i-1]; ev[i] = ev[i-1];
      i = i - 1;
    end
    et[i] = t; eid[i] = id; ev[i] = v;
    en = en + 1;
  endtask

  task automatic apply(input int id, input reg [7:0] v);
    case (id)
      1: ce_n = 1'b0;
      2: ce_n = 1'b1;
      3: cle = 1'b1;
      4: cle = 1'b0;
      5: ale = 1'b1;
      6: ale = 1'b0;
      7: begin dq_o = v; dq_oe = 1'b1; end
      8: dq_oe = 1'b0;
      9: we_n = 1'b0;
      10: we_n = 1'b1;
      11: re_n = 1'b0;
      12: re_n = 1'b1;
      13: wp_n = v[0];
      14: dqs_o = 1'b1;
      15: dqs_o = 1'b0;
      16: dqs_oe = 1'b1;
      17: dqs_oe = 1'b0;
      default: ;
    endcase
  endtask

  // run every queued event with time <= t, in order, then advance to t
  task automatic run_to(input longint t);
    while (en > 0 && et[0] <= t) begin
      if (et[0] > $time) #(et[0] - $time);
      apply(eid[0], ev[0]);
      begin : shift
        int k;
        for (k = 0; k < en - 1; k = k + 1) begin et[k] = et[k+1]; eid[k] = eid[k+1]; ev[k] = ev[k+1]; end
      end
      en = en - 1;
    end
    if (t > $time) #(t - $time);
  endtask

  // ------------------------------------------------------------------------------------------------------- one latch cycle
  // kind: 0 command, 1 address, 2 data in
  task automatic latch(input int kind, input reg [7:0] v);
    longint f, r, base, p, tcs, cef;
    longint dcls, dals, dds, dclh, dalh, ddh;
    p = t_we_rise;
    f = $time;
    if (p != 0) f = mx(f, p + lim(I_WH, m));
    if (t_re_rise != 0) f = mx(f, t_re_rise + lim(I_RHW, m));
    if (t_confirm != 0) f = mx(f, t_confirm + lim(I_WB, m));
    if (t_wp != 0) f = mx(f, t_wp + lim(I_WW, m));
    if (t_itc != 0) f = mx(f, t_itc + lim(I_ITC, m));
    if (kind == 2 && last_kind == 1) f = mx(f, t_addr + lim(I_ADL, m));
    if (dqs_low) f = mx(f, t_last_dqs + 25000);            // tWPSTH
    if (fault == 36 && dqs_low) f = t_last_dqs + 25000 - 1;
    // faults on the fall side
    if (fault == 2 && p != 0 && kind != 2 && p + lim(I_WH, m) - 1 >= $time) f = p + lim(I_WH, m) - 1;          // tWH (only where it is the binding gap)
    if (fault == 18 && t_re_rise != 0 && t_re_rise + lim(I_RHW, m) - 1 >= $time) f = t_re_rise + lim(I_RHW, m) - 1;
    if (fault == 19 && kind == 2 && last_kind == 1 && t_addr + lim(I_ADL, m) - 1 >= $time) f = t_addr + lim(I_ADL, m) - 1;
    if (fault == 20 && t_confirm != 0 && t_confirm + lim(I_WB, m) - 1 >= $time) f = t_confirm + lim(I_WB, m) - 1;
    if (fault == 21 && t_wp != 0 && t_wp + lim(I_WW, m) - 1 >= $time) f = t_wp + lim(I_WW, m) - 1;
    if (fault == 22 && t_itc != 0 && t_itc + lim(I_ITC, m) - 1 >= $time) f = t_itc + lim(I_ITC, m) - 1;
    // rise
    r = f + lim(I_WP, m);
    if (p != 0) r = mx(r, p + lim(I_WC, m));
    if (ifc >= 2 && r - mx(mx(lim(I_CLS, m), lim(I_ALS, m)), lim(I_DS, m)) < $time) begin
      // the setups (tCALS 15 ns) are longer than tWP (11 ns): leave room for them before the rising edge
      r = $time + mx(mx(lim(I_CLS, m), lim(I_ALS, m)), lim(I_DS, m));
      f = mx(f, r - lim(I_WP, m));
    end
    if (fault == 1) f = r - lim(I_WP, m) + 1;                      // tWP one ps short, cycle time unchanged
    if (fault == 3 && p != 0 && p + lim(I_WC, m) - 1 - lim(I_WP, m) >= f) begin
      r = p + lim(I_WC, m) - 1;                                     // tWC
      f = r - lim(I_WP, m);
    end
    // chip select: CE_n falls tCS before the first rise
    tcs = lim(I_CS, m);
    if (ce_pend) begin
      if (fault == 10) tcs = tcs - 1;
      cef = r - tcs;
      if (t_ce_rise != 0 && cef < t_ce_rise + lim(I_CEH, m)) begin
        cef = t_ce_rise + lim(I_CEH, m);
        if (fault == 11) cef = cef - 1;
        r = cef + tcs;
        f = mx(f, r - lim(I_WP, m));
        if (fault == 1) f = r - lim(I_WP, m) + 1;
      end
      if (cef < $time) begin cef = $time; r = cef + tcs; f = mx(f, r - lim(I_WP, m)); end
      put(cef, 1, 0);
      t_ce_fall = cef;
      ce_pend = 1'b0;
    end
    dcls = lim(I_CLS, m); dals = lim(I_ALS, m); dds = lim(I_DS, m);
    dclh = lim(I_CLH, m); dalh = lim(I_ALH, m); ddh = lim(I_DH, m);
    if (fault == 4) dcls = dcls - 1;
    if (fault == 5) dals = dals - 1;
    if (fault == 8) dds = dds - 1;
    if (fault == 6) dclh = dclh - 1;
    if (fault == 7) dalh = dalh - 1;
    if (fault == 9) ddh = ddh - 1;
    if (kind == 0 && dqs_low && fault == 35) put(t_last_dqs + 6500 - 1, 3, 0);          // tWPST (the confirm command's CLE rises early)
    else if (kind == 0) put(r - dcls, 3, 0);
    if (kind == 1) put(r - dals, 5, 0);
    put(r - dds, 7, v);
    put(f, 9, 0);
    put(r, 10, 0);
    if (kind == 0) begin put(r + dclh, 4, 0); t_cle_fall = r + dclh; end
    if (kind == 1) begin put(r + dalh, 6, 0); t_ale_fall = r + dalh; end
    put(r + ddh, 8, 0);
    if (dqs_low) begin
      // DQS returns high tDBS before the CLE / ALE fall (the idle state)
      put((kind == 0 ? r + dclh : r + dalh) - (fault == 37 ? 4999 : 5000), 14, 0);
      dqs_low = 1'b0;
    end
    // play everything up to the rise now; the holds stay queued until the next operation needs time to pass
    run_to(r);
    t_we_last = r;
    t_we_rise = r;
    t_re_rise = 0;
    last_kind = kind;
    if (kind == 1) t_addr = r;
    if (kind == 0) begin
      last_op = v;
      fcnt = 0;
      case (v)
        8'h30, 8'h31, 8'h32, 8'h35, 8'h3F, 8'h10, 8'h11, 8'h15, 8'hD0, 8'hD1, 8'hFF, 8'hFC, 8'hFA: t_confirm = r;
        default: ;
      endcase
    end
    if (kind == 1 && (last_op == 8'hEC || last_op == 8'hEE)) t_confirm = r;
    if (kind == 2 && last_op == 8'hEF) begin
      fcnt = fcnt + 1;
      if (fcnt == 4) t_confirm = r;
    end
  endtask

  task automatic cmd(input reg [7:0] v);  latch(0, v); endtask
  task automatic addr(input reg [7:0] v); latch(1, v); endtask
  task automatic din(input reg [7:0] v);  latch(2, v); endtask

  task automatic ce_low();
    ce_pend = 1'b1;
    if (fault == 11 && t_ce_rise != 0 && $time <= t_ce_rise + lim(I_CEH, m)) begin
      // tCEH fault: CE_n falls one picosecond before CE_n has been high for tCEH
      run_to(t_ce_rise + lim(I_CEH, m) - 1);
      ce_n = 1'b0;
      t_ce_fall = $time;
      ce_pend = 1'b0;
    end
  endtask

  task automatic ce_high();
    longint t;
    t = mx($time, t_we_rise + lim(I_CH, m));
    if (fault == 12) t = t_we_rise + lim(I_CH, m) - 1;
    run_to(t);
    ce_n = 1'b1;
    t_ce_rise = $time;
    t_we_rise = 0; t_re_rise = 0; t_re_fall = 0;
    ce_pend = 1'b0;
    run_to($time);
  endtask

  task automatic idle(input longint d);
    run_to($time + d);
  endtask

  // wait for R/B_n high; the target is allowed tWB to drop it, so look only after that
  task automatic wait_ready();
    longint t;
    t = mx($time, t_confirm + lim(I_WB, m) + 20000);
    run_to(t);
    if (rb_n !== 1'b1) @(posedge rb_n);
    t_rb_rise = $time;
  endtask

  // read n bytes into buf
  reg [7:0] rbuf [0:1023];
  task automatic dout(input int n);
    int i;
    longint f, r, w, ts;
    reg edo;
    if (ifc >= 2) begin
      dout_ddr(n);
      return;
    end
    edo = (lim(I_RC, m) < 30000);
    // release DQ
    run_to(mx($time, t_we_rise + lim(I_DH, m)));
    dq_oe = 1'b0;
    for (i = 0; i < n; i = i + 1) begin
      f = $time;
      if (t_re_fall != 0) f = mx(f, t_re_fall + lim(I_RC, m));
      if (t_re_rise != 0 && i > 0) f = mx(f, t_re_rise + lim(I_REH, m));
      if (i == 0) begin
        if (t_we_rise != 0) begin
          if (last_op == 8'h70 || last_op == 8'h78 || last_op == 8'h90) f = mx(f, t_we_rise + lim(I_WHR, m));
          if (last_op == 8'hE0) f = mx(f, t_we_rise + 500000);
          if (fault == 16 && (last_op == 8'h70)) f = t_we_rise + lim(I_WHR, m) - 1;
          if (fault == 24 && last_op == 8'hE0) f = t_we_rise + 500000 - 1;
        end
        if (t_cle_fall != 0) f = mx(f, t_cle_fall + lim(I_CLR, m));
        if (t_ale_fall != 0) f = mx(f, t_ale_fall + lim(I_AR, m));
        if (t_rb_rise != 0) f = mx(f, t_rb_rise + lim(I_RR, m));
        if (fault == 17 && t_rb_rise != 0 && last_op == 8'h30) f = t_rb_rise + lim(I_RR, m) - 1;
        f = mx(f, t_ce_fall + lim(I_CR, m));
      end
      if (fault == 15 && t_re_fall != 0 && i > 0) f = t_re_fall + lim(I_RC, m) - 1;
      w = lim(I_RP, m);
      if (!edo) w = mx(w, lim(I_REA, m) + 2000);
      if (fault == 13) w = lim(I_RP, m) - 1;
      if (fault == 14) w = mx(w, lim(I_RC, m) - lim(I_REH, m) + 1);
      if (fault == 14 && i > 0 && t_re_rise != 0) f = t_re_rise + lim(I_REH, m) - 1;
      run_to(f);
      re_n = 1'b0;
      t_re_fall = $time;
      r = f + w;
      ts = f + lim(I_REA, m) + 2000;
      if (ts <= r) begin
        run_to(ts);
        rbuf[i] = dq_i;
        run_to(r);
        re_n = 1'b1;
      end else begin
        run_to(r);
        re_n = 1'b1;
        run_to(ts);
        rbuf[i] = dq_i;
      end
      t_re_rise = r;
    end
    last_kind = 3;
  endtask


  // ------------------------------------------------------------------------------ NV-DDR2 / NV-DDR3 data bursts (Section 4.20.3)
  reg [7:0] ibuf [0:127];      // data input burst bytes (already doubled for Set Features)
  reg [7:0] cbuf [0:1100];     // data output items captured on the DQS edges
  int cap_n;
  reg cap_en, cap_started;
  // every DQS edge of the target after its first rising edge is one data item (the first transition is the target taking the line low)
  always @(posedge dqs_i) if (cap_en) begin
    #1;
    if (dqs_i === 1'b1) begin    // 0 -> X (the target releasing the line) is not an edge
      cap_started = 1'b1;
      cbuf[cap_n] = dq_i;
      cap_n = cap_n + 1;
    end
  end
  always @(negedge dqs_i) if (cap_en && cap_started) begin
    #1;
    if (dqs_i === 1'b0) begin
      cbuf[cap_n] = dq_i;
      cap_n = cap_n + 1;
    end
  end

  // data input burst of nb bytes (even): DQS low tWPRE before the first rising edge, one byte per DQS edge (tDQSH = tDQSL = tDSC / 2,
  // DQ set up tDS before and held tDH after its edge), DQS left low (postamble) for the next cycle to return it
  task automatic din_burst(input int nb);
    longint per, hi, lo, r0, e, pe, ds, dh, pre, td;
    int j;
    per = d_per(m);
    hi = per / 2;
    lo = per - hi;
    ds = d_ds(m);
    dh = d_ds(m);
    pre = 15000;
    if (fault == 30) begin hi = (45 * per + 99) / 100 - 1; lo = per - hi; end      // tDQSH(abs) = 0.45 tDSC, one ps short
    if (fault == 31) begin lo = (45 * per + 99) / 100 - 1; hi = per - lo; end      // tDQSL(abs)
    if (fault == 32) ds = ds - 1;                                                  // tDS
    if (fault == 34) pre = 14999;                                                  // tWPRE
    if (en > 0) run_to(et[en-1]);
    r0 = $time + pre;
    if (last_kind == 1) r0 = mx(r0, t_addr + lim(I_ADL, m));
    run_to(r0 - pre);
    dqs_o = 1'b0;                                                                  // preamble
    pe = 0;
    e = 0;
    for (j = 0; j < nb; j = j + 1) begin
      e = r0 + (j / 2) * per + ((j % 2) ? hi : 0);
      td = e - ds;
      if (j > 0 && fault == 33) td = pe + dh - 1;                                  // tDH
      run_to(td);
      dq_o = ibuf[j];
      dq_oe = 1'b1;
      run_to(e);
      dqs_o = (j % 2 == 0);
      pe = e;
    end
    t_last_dqs = e;
    run_to(e + dh);
    dq_oe = 1'b0;
    dqs_low = 1'b1;
    last_kind = 2;
    if (last_op == 8'hEF) t_confirm = e;                                           // ECN 002: tWB from the last falling DQS edge
  endtask

  // data output of n bytes (Read ID / Status / Get Features repeat each byte): RE_n falls (preamble), then one RE_n edge per item
  task automatic dout_ddr(input int n);
    longint f, per, lo, hi, t, tail, pre;
    int i, items;
    reg dup, lvl;
    dup = (last_op == 8'h70 || last_op == 8'h78 || last_op == 8'h90 || last_op == 8'hEE);
    items = dup ? 2 * n : n;
    per = d_per(m);
    lo = per / 2;
    hi = per - lo;
    run_to(mx($time, t_we_rise + lim(I_DH, m)));
    dq_oe = 1'b0;
    f = $time;
    if (t_we_rise != 0) begin
      if (last_op == 8'h70 || last_op == 8'h78 || last_op == 8'h90) f = mx(f, t_we_rise + lim(I_WHR, m));
      if (last_op == 8'hE0) f = mx(f, t_we_rise + 500000);
    end
    if (t_cle_fall != 0) f = mx(f, t_cle_fall + lim(I_CLR, m));
    if (t_ale_fall != 0) f = mx(f, t_ale_fall + lim(I_AR, m));
    if (t_rb_rise != 0) f = mx(f, t_rb_rise + lim(I_RR, m));
    f = mx(f, t_ce_fall + lim(I_CR, m));
    run_to(f);
    dqs_oe = 1'b0;                                       // the host releases DQS with the RE_n fall
    cap_n = 0;
    cap_started = 1'b0;
    cap_en = 1'b1;
    re_n = 1'b0;
    t_re_fall = $time;
    pre = mx(lo, 25000);                                 // the first rise comes after tDQSD(max) = 18 ns (and a faulty target's 23 ns)
    t = f;
    lvl = 1'b0;
    for (i = 0; i < items; i = i + 1) begin
      t = t + (lvl ? hi : (i == 0 ? pre : lo));
      lvl = !lvl;
      run_to(t);
      re_n = lvl;
    end
    t_re_rise = t;
    run_to(t + 30000);                                   // tDQSRE(max) = 25 ns plus the target's wake granularity
    cap_en = 1'b0;
    for (i = 0; i < n; i = i + 1) rbuf[i] = dup ? cbuf[2 * i] : cbuf[i];
    if (cap_n != items) begin
      errors = errors + 1;
      $display("ONFI HOST dout: captured %0d DQS edges, expected %0d at %0t", cap_n, items, $time);
    end
    tail = 2 * (per + 25000);
    run_to(t + tail);
    re_n = 1'b1;
    dqs_o = 1'b1;
    dqs_oe = 1'b1;
    last_kind = 3;
  endtask

  // ------------------------------------------------------------------------------------------------------ commands
  reg [15:0] crc;
  task automatic crc_add(input reg [7:0] b);
    int j;
    reg bt;
    for (j = 7; j >= 0; j = j - 1) begin
      bt = crc[15];
      crc = crc << 1;
      if (b[j] ^ bt) crc = crc ^ 16'h8005;
    end
  endtask

  reg [7:0] mirror [0:16*8*528-1];
  reg [7:0] status;

  task automatic row_addr(input int blk, input int pg);
    int row;
    row = blk * 8 + pg;
    addr(row[7:0]); addr(row[15:8]); addr(8'h00);
  endtask

  task automatic read_status();
    cmd(8'h70);
    dout(1);
    status = rbuf[0];
  endtask

  task automatic do_reset();
    cmd(8'hFF);
    if (fault == 20) cmd(8'h70);
    wait_ready();
    read_status();
  endtask

  task automatic chk(input reg [7:0] got, input reg [7:0] exp, input int what);
    if (got !== exp) begin
      errors = errors + 1;
      if (errors < 8) $display("ONFI HOST mismatch %0d: got %h expected %h at %0t", what, got, exp, $time);
    end
  endtask

  task automatic select_mode(input int nm);
    reg [7:0] p1;
    int ii;
    p1 = {nm[4], 3'b000, nm[3:0]} | ((IFACE == 0 ? 0 : IFACE) << 4);
    cmd(8'hEF);
    addr(8'h01);
    if (ifc >= 2) begin
      ibuf[0] = p1; ibuf[1] = p1;
      for (ii = 2; ii < 8; ii = ii + 1) ibuf[ii] = 8'h00;
      din_burst(8);
      t_itc = t_last_dqs;
    end else begin
      din(p1); din(8'h00); din(8'h00); din(8'h00);
      t_itc = t_we_rise;
    end
    if (fault == 22) cmd(8'h70);
    wait_ready();
    ce_high();
    if (IFACE >= 2) begin dqs_o = 1'b1; dqs_oe = 1'b1; dqs_low = 1'b0; end      // DQS idles high while CE_n is high (tDBS before the next selection)
    idle(2000000);
    m = nm;
    ifc = IFACE;
    t_itc = 0;
    ce_low();
  endtask

  task automatic program_page(input int blk, input int pg, input int col, input int len);
    int i;
    reg [7:0] d;
    cmd(8'h80);
    addr(col[7:0]); addr(col[15:8]); row_addr(blk, pg);
    for (i = 0; i < len; i = i + 1) begin
      d = rnd(0);
      if (ifc >= 2) ibuf[i] = d; else din(d);
      mirror[((blk * 8 + pg) * 528) + col + i] = mirror[((blk * 8 + pg) * 528) + col + i] & d;
    end
    if (ifc >= 2) din_burst(len);
    cmd(8'h10);
    wait_ready();
    read_status();
    chk(status & 8'h61, 8'h60, 100);
  endtask

  task automatic read_page(input int blk, input int pg, input int col, input int len);
    int i;
    cmd(8'h00);
    addr(col[7:0]); addr(col[15:8]); row_addr(blk, pg);
    cmd(8'h30);
    wait_ready();
    dout(len);
    for (i = 0; i < len; i = i + 1) chk(rbuf[i], mirror[((blk * 8 + pg) * 528) + col + i], 200);
  endtask

  task automatic erase_block(input int blk);
    int i;
    cmd(8'h60);
    addr(blk[7:0] * 8); addr(8'h00); addr(8'h00);
    cmd(8'hD0);
    if (fault == 11) begin ce_high(); ce_low(); end
    wait_ready();
    read_status();
    chk(status & 8'h61, 8'h60, 300);
    for (i = 0; i < 8 * 528; i = i + 1) mirror[blk * 8 * 528 + i] = 8'hFF;
  endtask

  int it, blk, pg, col, len, k;
  reg [7:0] pp [0:255];
  initial begin
    ce_n = 1'b1; cle = 1'b0; ale = 1'b0; we_n = 1'b1; re_n = 1'b1; wp_n = 1'b1; dq_o = 8'h00; dq_oe = 1'b0;
    done = 1'b0; fail = 1'b0; errors = 0; en = 0; m = 0; rs = 32'h1234567;
    ifc = (IFACE == 3) ? 3 : 0; dqs_o = 1'b1; dqs_oe = (IFACE == 3); dqs_low = 1'b0; t_last_dqs = 0; cap_en = 1'b0; cap_n = 0; cap_started = 1'b0;
    t_we_rise = 0; t_re_rise = 0; t_re_fall = 0; t_confirm = 0; t_addr = 0; t_wp = 0; t_ce_rise = 0; t_ce_fall = 0; t_rb_rise = 0; t_itc = 0;
    t_cle_fall = 0; t_ale_fall = 0; t_we_last = 0; last_kind = 3; last_op = 0; ce_pend = 1'b0;
    for (k = 0; k < 16 * 8 * 528; k = k + 1) mirror[k] = 8'hFF;
    #(START_PS);
    rs = 32'h1234567 + (SEED + seed_i) * 32'h9E3779B1;
    ce_low();
    do_reset();
    chk(status & 8'hE0, 8'hE0, 1);
    // Read ID
    cmd(8'h90); addr(8'h20); dout(4);
    chk(rbuf[0], "O", 2); chk(rbuf[1], "N", 2); chk(rbuf[2], "F", 2); chk(rbuf[3], "I", 2);
    // Read Parameter Page: signature and CRC-16 (poly 8005h, init 4F4Eh, bytes 0..253, little endian at 254)
    cmd(8'hEC); addr(8'h00); wait_ready(); dout(256);
    crc = 16'h4F4E;
    for (k = 0; k < 254; k = k + 1) crc_add(rbuf[k]);
    chk(rbuf[0], "O", 3);
    chk(rbuf[254], crc[7:0], 4);
    chk(rbuf[255], crc[15:8], 4);
    if (fault == 23) begin
      // a read command latched while the target is busy
      cmd(8'h00); addr(8'h00); addr(8'h00); row_addr(0, 0); cmd(8'h30);
      idle(2000000);
      cmd(8'h00);
      wait_ready();
      do_reset();
    end
    // Set / Get Features of a vendor address: busy tFEAT, the bytes come back
    cmd(8'hEF); addr(8'h80);
    if (ifc >= 2) begin
      ibuf[0] = 8'h11; ibuf[1] = 8'h11; ibuf[2] = 8'h22; ibuf[3] = 8'h22; ibuf[4] = 8'h33; ibuf[5] = 8'h33; ibuf[6] = 8'h44; ibuf[7] = 8'h44;
      din_burst(8);
    end else begin
      din(8'h11); din(8'h22); din(8'h33); din(8'h44);
    end
    wait_ready();
    cmd(8'hEE); addr(8'h80); wait_ready(); dout(4);
    chk(rbuf[0], 8'h11, 5); chk(rbuf[1], 8'h22, 5); chk(rbuf[2], 8'h33, 5); chk(rbuf[3], 8'h44, 5);
    if (MODE != 0 || IFACE == 2) begin
      select_mode(MODE);
    end
    if (fault == 21) begin
      idle(400000); wp_n = 1'b0; t_wp = $time; idle(1000); wp_n = 1'b1; t_wp = $time; cmd(8'h70); dout(1);
    end
    for (it = 0; it < N; it = it + 1) begin
      blk = rnd(0) % 16;
      pg = rnd(0) % 8;
      erase_block(blk);
      col = rnd(0) % 400;
      len = 1 + rnd(0) % 48;
      if (ifc >= 2 && (len % 2) == 1) len = len + 1;
      program_page(blk, pg, col, len);
      read_page(blk, pg, col, len);
      // change read column
      cmd(8'h05); addr((col + 1) % 256); addr((col + 1) / 256); cmd(8'hE0);
      dout(len - 1 > 0 ? len - 1 : 1);
      for (k = 0; k < len - 1; k = k + 1) chk(rbuf[k], mirror[((blk * 8 + pg) * 528) + col + 1 + k], 400);
      if (it % 2 == 1) begin
        if (fault == 12) cmd(8'h70);
        ce_high(); idle(300000); ce_low();
      end
    end
    ce_high();
    idle(20000000);
    done = 1'b1;
    fail = (errors != 0);
  end
endmodule
