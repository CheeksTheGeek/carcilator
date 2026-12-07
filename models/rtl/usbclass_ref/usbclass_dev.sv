// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A USB 2.0 device front end (the link side of UTMI, 8-bit, 60 MHz, full speed or high speed after the chirp handshake) with one
// class function behind it: FUNC 1 mass storage Bulk-Only (uc_msc: a SCSI block device of 64 KiB), 2 HID (uc_hid: a boot keyboard
// and a report-ID device), 3 CDC-NCM with NTB16 (uc_ncm: an Ethernet loopback), 4 UVC with an isochronous payload and 6 UVC with a bulk
// payload (uc_uvc: payload headers, probe / commit), 5 UAC2 (uc_uac: a speaker with a clock source, an isochronous OUT endpoint and an
// isochronous feedback endpoint). The front end is the one of rtl/usb_ref/usb_dev_utmi.sv (SYNC / EOP stripped by the PHY, PID first,
// CRC checked here, handshakes, data toggles, the speed negotiation of USB 2.0 7.1.7.5, suspend and reset recognition) with the
// bulk / interrupt / isochronous endpoints and the class requests moved into the function module, so that every class device is the
// same front end plus a small function.
//
// Function interface (all signals are in this module's clock domain; "defined here" is the contract between front end and function):
//   * descriptors: d_sel / d_idx / d_off -> d_byte (the byte being sent), q_sel / q_idx -> q_len (the length, asked at SETUP, 0: STALL).
//     d_sel 1 device, 2 configuration, 4 string d_idx, 5 interface descriptor ({wIndex[3:0], type[3:0]}: 1 HID, 2 HID report).
//   * class and vendor requests: cls_p (one clock) with s_bm .. s_len; the function answers within 4 clocks with cls_st (1 STALL,
//     2 ok without data, 3 data) and cls_len; an IN data stage reads cls_rdb at cls_rdi; an OUT data stage streams cw_valid / cw_idx /
//     cw_data (CRC bytes are not sent) and ends with cw_commit_p after the last packet was accepted.
//   * endpoints 1 .. 3 (index e - 1): in_st (0 no answer, 1 NAK, 2 STALL, 3 data of in_len bytes at rd_ep / rd_idx -> rd_data), in_ack_p
//     when the host acknowledged it (at once for an isochronous endpoint), out_st (0 no answer, 1 NAK, 2 STALL, 3 accept), the bytes of
//     the packet at wr_valid / wr_idx / wr_data and out_commit_p with out_commit_len once the packet was accepted.
//   * state: hs, cfgd (SET_CONFIGURATION value), alt_if (2 bits per interface), setif_p, cfg_p, bus_rst_p, halt_clr_p, ms_p.
// Only the 8-bit data path is built. Suspend: after 3.1 ms of bus idle the link lowers SuspendM; remote wakeup is not offered.
`timescale 1ps/1ps

module usbclass_dev #(
  parameter FUNC   = 1,
  parameter HS_CAP = 0
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [15:0] rx_data,
  input  logic        rx_valid,
  input  logic        rx_valid_h,
  input  logic        rx_active,
  input  logic        rx_error,
  input  logic        tx_ready,
  input  logic [1:0]  line_state,
  output logic [1:0]  xcvr_select,
  output logic        term_select,
  output logic        suspend_m,
  output logic [1:0]  op_mode,
  output logic        tx_valid,
  output logic        tx_valid_h,
  output logic [15:0] tx_data,
  input  logic [3:0]  fault
);
  localparam CLKM = 60;
  localparam SE0_MIN     = 3 * CLKM;
  localparam CHIRP_DELAY = 120 * CLKM;
  localparam CHIRP_LEN   = 1500 * CLKM;
  localparam SEG_MIN     = 2 * CLKM;
  localparam LISTEN_MAX  = 2000 * CLKM;
  localparam SUSP_IDLE   = 3100 * CLKM;
  localparam SAMPLE_WAIT = 100 * CLKM;
  localparam MS_CLKS     = 1000 * CLKM;
  localparam WAIT_FS     = 12;
  localparam WAIT_HS     = 2;

  localparam [3:0] P_OUT = 4'h1, P_IN = 4'h9, P_SOF = 4'h5, P_SETUP = 4'hD, P_DATA0 = 4'h3, P_DATA1 = 4'hB,
                   P_ACK = 4'h2, P_NAK = 4'hA, P_STALL = 4'hE, P_PING = 4'h4, P_NYET = 4'h6, P_DATA2 = 4'h7, P_MDATA = 4'hF;

  // ---------------------------------------------------------------------------------------------------------------------------
  // function interface
  // ---------------------------------------------------------------------------------------------------------------------------
  logic        hs;
  logic [7:0]  cfgd;
  logic [7:0]  alt_if;
  logic        bus_rst_p, cfg_p, setif_p, halt_clr_p, ms_p;
  logic [1:0]  setif_if, setif_alt;
  logic [3:0]  halt_clr_ep;
  logic [3:0]  d_sel, q_sel;
  logic [7:0]  d_idx, q_idx;
  logic [11:0] d_off;
  wire  [7:0]  d_byte;
  wire  [11:0] q_len;
  logic        cls_p;
  logic [7:0]  s_bm, s_req;
  logic [15:0] s_val, s_idx, s_len;
  wire  [1:0]  cls_st;
  wire  [11:0] cls_len;
  logic [11:0] cls_rdi;
  wire  [7:0]  cls_rdb;
  logic        cw_valid, cw_commit_p;
  logic [10:0] cw_idx;
  logic [7:0]  cw_data;
  wire  [5:0]  in_st, out_st;
  wire  [32:0] in_len;
  wire  [2:0]  in_iso, out_iso;
  wire  [5:0]  in_hb;
  logic [1:0]  rd_ep;
  logic [10:0] rd_idx;
  wire  [7:0]  rd_data;
  logic        in_ack_p;
  logic [1:0]  in_ack_ep;
  logic        wr_valid, out_commit_p;
  logic [1:0]  wr_ep, out_commit_ep;
  logic [10:0] wr_idx, out_commit_len;
  logic [7:0]  wr_data;
  wire  [2:0]  n_if;
  wire  [7:0]  alt_max;
  wire  [5:0]  ep_if_in, ep_if_out;

  uc_func #(.FUNC(FUNC)) fn (
    .clk(clk), .rst(rst), .fault(fault), .hs(hs), .cfgd(cfgd), .alt_if(alt_if), .bus_rst_p(bus_rst_p), .cfg_p(cfg_p),
    .setif_p(setif_p), .setif_if(setif_if), .setif_alt(setif_alt), .halt_clr_p(halt_clr_p), .halt_clr_ep(halt_clr_ep), .ms_p(ms_p),
    .d_sel(d_sel), .d_idx(d_idx), .d_off(d_off), .d_byte(d_byte), .q_sel(q_sel), .q_idx(q_idx), .q_len(q_len),
    .cls_p(cls_p), .s_bm(s_bm), .s_req(s_req), .s_val(s_val), .s_idx(s_idx), .s_len(s_len), .cls_st(cls_st), .cls_len(cls_len),
    .cls_rdi(cls_rdi), .cls_rdb(cls_rdb), .cw_valid(cw_valid), .cw_idx(cw_idx), .cw_data(cw_data), .cw_commit_p(cw_commit_p),
    .in_st(in_st), .in_len(in_len), .in_iso(in_iso), .in_hb(in_hb), .out_st(out_st), .out_iso(out_iso), .rd_ep(rd_ep), .rd_idx(rd_idx), .rd_data(rd_data),
    .in_ack_p(in_ack_p), .in_ack_ep(in_ack_ep), .wr_valid(wr_valid), .wr_ep(wr_ep), .wr_idx(wr_idx), .wr_data(wr_data),
    .out_commit_p(out_commit_p), .out_commit_ep(out_commit_ep), .out_commit_len(out_commit_len),
    .n_if(n_if), .alt_max(alt_max), .ep_if_in(ep_if_in), .ep_if_out(ep_if_out));

  // ---------------------------------------------------------------------------------------------------------------------------
  // CRCs (USB 2.0 8.3.5), reflected forms
  // ---------------------------------------------------------------------------------------------------------------------------
  function automatic [15:0] crc16_byte(input [15:0] c, input [7:0] d);
    reg [15:0] r;
    integer k;
    begin
      r = c ^ {8'h00, d};
      for (k = 0; k < 8; k = k + 1) r = r[0] ? ((r >> 1) ^ 16'hA001) : (r >> 1);
      crc16_byte = r;
    end
  endfunction
  function automatic crc5_ok(input [10:0] field, input [4:0] bits);
    reg [4:0] r;
    reg t;
    integer k;
    begin
      r = 5'h1F;
      for (k = 0; k < 11; k = k + 1) begin
        t = r[4] ^ field[k];
        r = {r[3:0], 1'b0};
        if (t) r = r ^ 5'h05;
      end
      for (k = 0; k < 5; k = k + 1) begin
        t = r[4] ^ bits[k];
        r = {r[3:0], 1'b0};
        if (t) r = r ^ 5'h05;
      end
      crc5_ok = (r == 5'b01100);
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------
  // state
  // ---------------------------------------------------------------------------------------------------------------------------
  logic [6:0]  addr;
  logic [6:0]  addr_next;
  logic        addr_pend;
  logic        rwake_en;
  logic [3:1]  halt_i, halt_o;           // ENDPOINT_HALT of the IN / OUT endpoints 1 .. 3
  logic [3:1]  tog_i, tog_o;             // next DATA PID of IN endpoints (1: DATA1), expected PID of OUT endpoints

  // control transfer
  logic [2:0]  c_stage;   // 0 idle, 1 data stage (IN), 2 status stage by IN (ZLP), 3 status stage by OUT (ZLP), 4 data stage (OUT)
  logic        c_stall;
  logic [2:0]  c_src;     // 1 descriptor, 2 small value, 3 class function
  logic [1:0]  c_val_n;   // bytes of the small value
  logic [15:0] c_val;
  logic [10:0] c_total, c_sent, c_chunk;
  logic        c_zlp;
  logic        c_out_exp, c_in_tog;
  logic [3:0]  c_dsel;
  logic [7:0]  c_didx;
  logic [3:0]  c_res;     // clocks until the class function's answer is taken
  logic        c_cls_out; // class request with an OUT data stage
  logic        c_apply_cfg, c_apply_if;
  logic [7:0]  c_cfgval;
  logic [1:0]  c_if, c_alt;
  logic        c_clear_halt;
  logic [3:0]  c_ep_idx;
  logic [10:0] c_wr;

  // receive capture
  logic [7:0]  hdr [0:15];
  logic [10:0] rxn;
  logic [15:0] rcrc;
  logic        rx_act_d, rx_bad;
  logic        proc;
  logic        tk_valid;
  logic [3:0]  tk_pid;
  logic [3:0]  tk_ep;
  logic [7:0]  sh1, sh2;

  // transmit
  localparam [1:0] T_IDLE = 2'd0, T_WAIT = 2'd1, T_SEND = 2'd2;
  logic [1:0]  tstate;
  logic [7:0]  twait;
  logic [3:0]  t_pid;
  logic        t_data;
  logic [1:0]  t_src;       // 0 control, 1 endpoint data
  logic [1:0]  t_ep;
  logic [10:0] t_len;
  logic [10:0] t_idx;
  logic [15:0] t_crc;
  logic        t_badpid, t_badcrc;
  logic        await_ack;
  logic        await_ctl;   // the data awaiting its ACK is a control data / status packet
  logic [1:0]  await_ep;
  logic        iso_tx;      // an isochronous IN packet is being sent
  logic [1:0]  iso_ep;

  // speed negotiation, suspend and resume
  localparam [3:0] S_FS = 4'd0, S_CW = 4'd1, S_CHIRP = 4'd2, S_LISTEN = 4'd3, S_HS = 4'd4, S_RSTEND = 4'd5, S_SUSP = 4'd6, S_RSM = 4'd8;
  logic [3:0]  sstate;
  logic [31:0] scnt;
  logic [31:0] se0_cnt;
  logic [31:0] idle_cnt;
  logic [3:0]  settle;
  logic [1:0]  ls_prev;
  logic [31:0] seg_cnt;
  logic [2:0]  kj;
  logic [16:0] ms_cnt;

  // ---------------------------------------------------------------------------------------------------------------------------
  // the setup packet as seen by the function: the hdr bytes (valid between the SETUP data packet and the next packet)
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [7:0]  rb0   = hdr[0];
  wire        pid_ok = (rb0[3:0] == ~rb0[7:4]);
  wire [10:0] tfield = {hdr[2][2:0], hdr[1]};
  wire        tok_crc_ok = crc5_ok(tfield, hdr[2][7:3]);
  wire [6:0]  t_addr = tfield[6:0];
  wire [3:0]  t_ep_f = tfield[10:7];
  wire        dcrc_ok = (rcrc == 16'hB001);
  wire [10:0] dlen = rxn - 11'd3;
  wire        is_data_pid = (rb0[3:0] == P_DATA0) || (rb0[3:0] == P_DATA1);
  wire [10:0] mps_ep0 = 11'd64;

  // length query of a GET_DESCRIPTOR at SETUP time
  always_comb begin
    q_sel = 4'd0; q_idx = 8'd0;
    if (hdr[1] == 8'h80 && hdr[2] == 8'd6) begin
      case (hdr[4])
        8'd1: q_sel = 4'd1;
        8'd2: q_sel = 4'd2;
        8'd3: q_sel = 4'd4;
        default: q_sel = 4'd0;
      endcase
      q_idx = hdr[3];
    end else if (hdr[1] == 8'h81 && hdr[2] == 8'd6) begin
      q_sel = 4'd5; q_idx = {hdr[5][3:0], hdr[4][3:0]};
    end
  end

  assign d_sel = c_dsel;
  assign d_idx = c_didx;

  // ---------------------------------------------------------------------------------------------------------------------------
  // transmit data path
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [10:0] total_bytes = t_data ? (t_len + 11'd3) : 11'd1;
  wire [7:0]  pid_byte = t_badpid ? {t_pid, t_pid} : {~t_pid, t_pid};
  wire [10:0] pk_i = t_idx - 11'd1;                       // index of the payload byte in the packet
  wire [11:0] ctl_off = {1'b0, c_sent} + {1'b0, pk_i};
  assign rd_ep    = t_ep;
  assign rd_idx   = pk_i;
  assign d_off    = ctl_off;
  assign cls_rdi  = ctl_off;

  logic [7:0] pay;
  always_comb begin
    pay = 8'h00;
    if (t_src == 2'd1) pay = rd_data;
    else begin
      case (c_src)
        3'd1: pay = d_byte;
        3'd2: pay = (ctl_off == 12'd0) ? c_val[7:0] : c_val[15:8];
        3'd3: pay = cls_rdb;
        default: pay = 8'h00;
      endcase
    end
  end

  logic [7:0]  b0;
  logic [15:0] crc_a;
  always_comb begin
    b0 = 8'h00; crc_a = t_crc;
    if (t_idx == 0) b0 = pid_byte;
    else if (t_idx <= t_len) begin
      b0 = pay;
      crc_a = crc16_byte(t_crc, b0);
    end else if (t_idx == t_len + 11'd1) b0 = ~t_crc[7:0] ^ (t_badcrc ? 8'h10 : 8'h00);
    else b0 = ~t_crc[15:8];
  end
  wire chirp_now = (sstate == S_CHIRP);
  assign tx_data    = chirp_now ? 16'h0000 : {8'h00, b0};
  assign tx_valid_h = 1'b0;

  task automatic start_tx(input [3:0] pid, input data, input [1:0] src, input [1:0] ep, input [10:0] len, input [7:0] wait_clks);
    begin
      t_pid <= pid; t_data <= data; t_src <= src; t_ep <= ep; t_len <= len; t_idx <= 11'd0; t_crc <= 16'hFFFF;
      twait <= wait_clks; tstate <= T_WAIT; t_badpid <= 1'b0; t_badcrc <= 1'b0;
    end
  endtask

  wire [7:0] rwait = hs ? WAIT_HS : WAIT_FS;

  // ---------------------------------------------------------------------------------------------------------------------------
  // the clocked behaviour
  // ---------------------------------------------------------------------------------------------------------------------------
  logic        h_ok;
  logic [7:0]  r_bm, r_req;
  logic [15:0] r_val, r_idx, r_len;
  logic        r_dirin;
  logic [1:0]  e1;          // endpoint index 0..2 of endpoint 1..3
  logic        idle_now;
  logic [10:0] n_chunk;
  logic        std_ok;
  logic [3:0]  ep_n;
  logic        ep_dir;
  integer      ii;

  always @(posedge clk) begin
    if (rst) begin
      addr <= 7'd0; addr_next <= 7'd0; addr_pend <= 1'b0; cfgd <= 8'd0; alt_if <= 8'd0; halt_i <= 3'd0; halt_o <= 3'd0;
      tog_i <= 3'd0; tog_o <= 3'd0; rwake_en <= 1'b0;
      c_stage <= 3'd0; c_stall <= 1'b0; c_src <= 3'd0; c_val <= 16'd0; c_val_n <= 2'd0; c_total <= 11'd0; c_sent <= 11'd0; c_chunk <= 11'd0;
      c_zlp <= 1'b0; c_out_exp <= 1'b1; c_in_tog <= 1'b1; c_dsel <= 4'd0; c_didx <= 8'd0; c_res <= 4'd0; c_cls_out <= 1'b0;
      c_apply_cfg <= 1'b0; c_apply_if <= 1'b0; c_cfgval <= 8'd0; c_if <= 2'd0; c_alt <= 2'd0; c_clear_halt <= 1'b0; c_ep_idx <= 4'd0; c_wr <= 11'd0;
      rxn <= 11'd0; rcrc <= 16'hFFFF; rx_act_d <= 1'b0; rx_bad <= 1'b0; proc <= 1'b0; tk_valid <= 1'b0; tk_pid <= 4'd0; tk_ep <= 4'd0;
      sh1 <= 8'd0; sh2 <= 8'd0;
      tstate <= T_IDLE; twait <= 8'd0; tx_valid <= 1'b0; t_pid <= 4'd0; t_data <= 1'b0; t_src <= 2'd0; t_ep <= 2'd0; t_len <= 11'd0; t_idx <= 11'd0;
      t_crc <= 16'hFFFF; t_badpid <= 1'b0; t_badcrc <= 1'b0; await_ack <= 1'b0; await_ctl <= 1'b0; await_ep <= 2'd0; iso_tx <= 1'b0; iso_ep <= 2'd0;
      xcvr_select <= 2'd1; term_select <= 1'b1; op_mode <= 2'd0; hs <= 1'b0; suspend_m <= 1'b1;
      sstate <= S_FS; scnt <= 32'd0; se0_cnt <= 32'd0; idle_cnt <= 32'd0; settle <= 4'd0; ls_prev <= 2'd1; seg_cnt <= 32'd0; kj <= 3'd0;
      bus_rst_p <= 1'b0; cfg_p <= 1'b0; setif_p <= 1'b0; setif_if <= 2'd0; setif_alt <= 2'd0; halt_clr_p <= 1'b0; halt_clr_ep <= 4'd0; ms_p <= 1'b0; ms_cnt <= 17'd0;
      cls_p <= 1'b0; s_bm <= 8'd0; s_req <= 8'd0; s_val <= 16'd0; s_idx <= 16'd0; s_len <= 16'd0;
      cw_valid <= 1'b0; cw_idx <= 11'd0; cw_data <= 8'd0; cw_commit_p <= 1'b0;
      in_ack_p <= 1'b0; in_ack_ep <= 2'd0; wr_valid <= 1'b0; wr_ep <= 2'd0; wr_idx <= 11'd0; wr_data <= 8'd0;
      out_commit_p <= 1'b0; out_commit_ep <= 2'd0; out_commit_len <= 11'd0;
    end else begin
      // one-clock pulses
      bus_rst_p <= 1'b0; cfg_p <= 1'b0; setif_p <= 1'b0; halt_clr_p <= 1'b0; cls_p <= 1'b0; cw_valid <= 1'b0; cw_commit_p <= 1'b0;
      in_ack_p <= 1'b0; wr_valid <= 1'b0; out_commit_p <= 1'b0;
      // the millisecond tick
      if (ms_cnt == MS_CLKS - 1) begin ms_cnt <= 17'd0; ms_p <= 1'b1; end else begin ms_cnt <= ms_cnt + 17'd1; ms_p <= 1'b0; end

      // ----------------------------------------------------------------------------------------------------------------------
      // receive capture (UTMI: PID first, CRC bytes included, SYNC / EOP stripped); the data bytes go to the function two bytes late so
      // that the two CRC bytes never reach it
      // ----------------------------------------------------------------------------------------------------------------------
      rx_act_d <= rx_active;
      if (rx_active && !rx_act_d) begin
        rxn <= 11'd0; rcrc <= 16'hFFFF; rx_bad <= 1'b0;
      end
      if (rx_active && rx_error) rx_bad <= 1'b1;
      if (rx_active && rx_valid) begin
        if (rxn < 16) hdr[rxn[3:0]] <= rx_data[7:0];
        if (rxn != 0) rcrc <= crc16_byte(rcrc, rx_data[7:0]);
        sh1 <= rx_data[7:0];
        sh2 <= sh1;
        if (rxn >= 3 && tk_valid && tk_pid == P_OUT) begin
          if (tk_ep == 4'd0) begin
            if (c_stage == 3'd4 && c_src == 3'd3) begin
              cw_valid <= 1'b1; cw_idx <= c_wr + rxn - 11'd3; cw_data <= sh2;
            end
          end else if (tk_ep <= 4'd3) begin
            wr_valid <= 1'b1; wr_ep <= tk_ep[1:0] - 2'd1; wr_idx <= rxn - 11'd3; wr_data <= sh2;
          end
        end
        rxn <= rxn + 11'd1;
      end
      if (rx_act_d && !rx_active) proc <= 1'b1;

      // ----------------------------------------------------------------------------------------------------------------------
      // the class function's answer to a class request
      // ----------------------------------------------------------------------------------------------------------------------
      if (c_res != 0) begin
        c_res <= c_res - 4'd1;
        if (c_res == 4'd1) begin
          if (cls_st == 2'd1) begin
            c_stall <= 1'b1;
            c_stage <= (s_len != 16'd0) ? (s_bm[7] ? 3'd1 : 3'd4) : 3'd2;
            c_total <= 11'd0;
          end else if (s_bm[7] && s_len != 16'd0) begin
            c_total <= (cls_len > s_len[11:0]) ? s_len[10:0] : cls_len[10:0];
            c_zlp <= (cls_len < s_len[11:0]) && (cls_len[5:0] == 6'd0);
            c_stage <= 3'd1;
          end else if (!s_bm[7] && s_len != 16'd0) begin
            c_stage <= 3'd4;
          end else begin
            c_stage <= 3'd2;
          end
        end
      end

      // ----------------------------------------------------------------------------------------------------------------------
      // a packet has been received: decide
      // ----------------------------------------------------------------------------------------------------------------------
      if (proc) begin
        proc <= 1'b0;
        if (sstate != S_FS && sstate != S_HS) begin
          // speed negotiation, suspend or resume in progress: no packets
        end else if (!rx_bad && pid_ok) begin
          // ---- tokens
          if ((rb0[3:0] == P_OUT || rb0[3:0] == P_IN || rb0[3:0] == P_SETUP || (rb0[3:0] == P_PING && hs)) && rxn == 3 && tok_crc_ok) begin
            tk_valid <= (t_addr == addr);
            tk_pid <= rb0[3:0]; tk_ep <= t_ep_f;
            if (t_addr == addr) begin
              if (rb0[3:0] == P_IN) begin
                if (t_ep_f == 4'd0) begin
                  if (c_stall || (c_stage == 3'd2 && c_src == 3'd3 && cls_st == 2'd1)) start_tx(P_STALL, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                  else if (c_stage == 3'd1) begin
                    n_chunk = (c_total - c_sent > mps_ep0) ? mps_ep0 : (c_total - c_sent);
                    c_chunk <= n_chunk;
                    start_tx(c_in_tog ? P_DATA1 : P_DATA0, 1'b1, 2'd0, 2'd0, n_chunk, rwait);
                    await_ack <= 1'b1; await_ctl <= 1'b1;
                  end else if (c_stage == 3'd2) begin
                    start_tx(P_DATA1, 1'b1, 2'd0, 2'd0, 11'd0, rwait);
                    await_ack <= 1'b1; await_ctl <= 1'b1;
                  end else start_tx(P_NAK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                end else if (t_ep_f <= 4'd3 && cfgd != 8'd0) begin
                  e1 = t_ep_f[1:0] - 2'd1;
                  if (halt_i[t_ep_f[1:0]]) start_tx(P_STALL, 1'b0, 2'd1, e1, 11'd0, rwait);
                  else case (in_st[2*e1 +: 2])
                    2'd1: start_tx(P_NAK, 1'b0, 2'd1, e1, 11'd0, rwait);
                    2'd2: begin
                      halt_i[t_ep_f[1:0]] <= 1'b1;
                      start_tx(P_STALL, 1'b0, 2'd1, e1, 11'd0, rwait);
                    end
                    2'd3: begin
                      start_tx(in_iso[e1] ? ((in_hb[2*e1 +: 2] == 2'd2) ? P_DATA2 : (in_hb[2*e1 +: 2] == 2'd1) ? P_DATA1 : P_DATA0) : (tog_i[t_ep_f[1:0]] ? P_DATA1 : P_DATA0), 1'b1, 2'd1, e1, in_len[11*e1 +: 11], rwait);
                      if (in_iso[e1]) begin
                        // isochronous: no handshake; the function is told when the packet has been sent
                        iso_tx <= 1'b1; iso_ep <= e1;
                      end else begin
                        await_ack <= 1'b1; await_ctl <= 1'b0; await_ep <= e1;
                      end
                    end
                    default: ;
                  endcase
                end
              end else if (rb0[3:0] == P_PING && t_ep_f >= 4'd1 && t_ep_f <= 4'd3 && cfgd != 8'd0) begin
                e1 = t_ep_f[1:0] - 2'd1;
                if (halt_o[t_ep_f[1:0]]) start_tx(P_STALL, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                else if (out_st[2*e1 +: 2] == 2'd3) start_tx(P_ACK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                else if (out_st[2*e1 +: 2] == 2'd2) start_tx(P_STALL, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                else start_tx(P_NAK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
              end
            end
          // ---- data after OUT / SETUP
          end else if ((is_data_pid || (hs && (rb0[3:0] == P_DATA2 || rb0[3:0] == P_MDATA) && tk_pid == P_OUT && tk_ep >= 4'd1 && tk_ep <= 4'd3 && out_iso[tk_ep[1:0] - 2'd1])) && rxn >= 3 && dcrc_ok && tk_valid && (tk_pid == P_OUT || tk_pid == P_SETUP)) begin
            tk_valid <= 1'b0;
            h_ok = (rb0[3:0] == P_DATA1);
            if (tk_pid == P_SETUP && tk_ep == 4'd0 && rb0[3:0] == P_DATA0 && dlen == 11'd8) begin
              // ---- SETUP: parse the request
              r_bm = hdr[1]; r_req = hdr[2]; r_val = {hdr[4], hdr[3]}; r_idx = {hdr[6], hdr[5]}; r_len = {hdr[8], hdr[7]};
              r_dirin = r_bm[7];
              s_bm <= r_bm; s_req <= r_req; s_val <= r_val; s_idx <= r_idx; s_len <= r_len;
              c_out_exp <= 1'b1; c_in_tog <= 1'b1; c_stall <= 1'b0; c_sent <= 11'd0; c_stage <= 3'd0; await_ack <= 1'b0; c_zlp <= 1'b0;
              c_apply_cfg <= 1'b0; c_apply_if <= 1'b0; c_clear_halt <= 1'b0; c_src <= 3'd0; c_wr <= 11'd0; c_total <= 11'd0; c_res <= 4'd0;
              c_dsel <= q_sel; c_didx <= q_idx;
              if (r_bm[6:5] != 2'd0) begin
                // class or vendor request: the function answers
                cls_p <= 1'b1; c_src <= 3'd3; c_res <= 4'd5;
              end else if (r_bm == 8'h80 && r_req == 8'd6 && q_sel != 4'd0 && q_len != 12'd0) begin
                // GET_DESCRIPTOR (device, configuration, string)
                c_src <= 3'd1;
                c_total <= (r_len < {4'd0, q_len}) ? r_len[10:0] : q_len[10:0];
                c_zlp <= (r_len > {4'd0, q_len}) && (q_len[5:0] == 6'd0);
                c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h81 && r_req == 8'd6 && q_len != 12'd0) begin
                c_src <= 3'd1;
                c_total <= (r_len < {4'd0, q_len}) ? r_len[10:0] : q_len[10:0];
                c_zlp <= (r_len > {4'd0, q_len}) && (q_len[5:0] == 6'd0);
                c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h00 && r_req == 8'd5) begin
                addr_next <= r_val[6:0]; addr_pend <= 1'b1; c_stage <= 3'd2;
              end else if (r_bm == 8'h00 && r_req == 8'd9) begin
                if (r_val > 16'd1) begin c_stall <= 1'b1; c_stage <= 3'd2; end
                else begin c_apply_cfg <= 1'b1; c_cfgval <= r_val[7:0]; c_stage <= 3'd2; end
              end else if (r_bm == 8'h80 && r_req == 8'd8) begin
                c_src <= 3'd2; c_val <= {8'd0, cfgd}; c_total <= (r_len < 1) ? r_len[10:0] : 11'd1; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h80 && r_req == 8'd0) begin
                c_src <= 3'd2; c_val <= {14'd0, rwake_en, 1'b0}; c_total <= (r_len < 2) ? r_len[10:0] : 11'd2; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h81 && r_req == 8'd0) begin
                c_src <= 3'd2; c_val <= 16'd0; c_total <= (r_len < 2) ? r_len[10:0] : 11'd2; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h82 && r_req == 8'd0) begin
                // GET_STATUS of an endpoint: bit 0 the halt; an endpoint that does not exist is a request error (9.4.5)
                ep_n = r_idx[3:0]; ep_dir = r_idx[7];
                if (ep_n == 4'd0 || ep_n <= 4'd3) begin
                  c_val <= {15'd0, (ep_n == 4'd0) ? 1'b0 : (ep_dir ? halt_i[ep_n[1:0]] : halt_o[ep_n[1:0]])};
                end else c_stall <= 1'b1;
                c_src <= 3'd2; c_total <= (r_len < 2) ? r_len[10:0] : 11'd2; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h02 && (r_req == 8'd1 || r_req == 8'd3) && r_val == 16'd0) begin
                // ENDPOINT_HALT: set, or clear with the data toggle of that endpoint reset to DATA0 (9.4.1, 5.8.5)
                ep_n = r_idx[3:0]; ep_dir = r_idx[7];
                if (ep_n >= 4'd1 && ep_n <= 4'd3) begin
                  if (ep_dir) begin
                    halt_i[ep_n[1:0]] <= (r_req == 8'd3);
                    if (r_req == 8'd1) tog_i[ep_n[1:0]] <= 1'b0;
                  end else begin
                    halt_o[ep_n[1:0]] <= (r_req == 8'd3);
                    if (r_req == 8'd1) tog_o[ep_n[1:0]] <= 1'b0;
                  end
                  if (r_req == 8'd1) begin halt_clr_p <= 1'b1; halt_clr_ep <= {ep_dir, 1'b0, ep_n[1:0]}; end
                end else c_stall <= 1'b1;
                c_stage <= 3'd2;
              end else if (r_bm == 8'h00 && (r_req == 8'd1 || r_req == 8'd3) && r_val == 16'd1) begin
                rwake_en <= (r_req == 8'd3); c_stage <= 3'd2;
              end else if (r_bm == 8'h01 && r_req == 8'd11) begin
                // SET_INTERFACE: the interface and its alternate setting must exist (9.4.10); applied after the status stage
                if (cfgd == 8'd0 || r_idx >= {13'd0, n_if} || r_val > {8'd0, 6'd0, alt_max[2*r_idx[1:0] +: 2]}) c_stall <= 1'b1;
                else begin c_apply_if <= 1'b1; c_if <= r_idx[1:0]; c_alt <= r_val[1:0]; end
                c_stage <= 3'd2;
              end else if (r_bm == 8'h81 && r_req == 8'd10) begin
                c_src <= 3'd2; c_val <= {14'd0, alt_if[2*r_idx[1:0] +: 2]}; c_total <= (r_len < 1) ? r_len[10:0] : 11'd1; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
                if (r_idx >= {13'd0, n_if}) c_stall <= 1'b1;
              end else begin
                c_stall <= 1'b1; c_stage <= (r_len != 0 && r_dirin) ? 3'd1 : 3'd2;
              end
              start_tx(P_ACK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
            end else if (tk_pid == P_OUT && tk_ep == 4'd0) begin
              // control OUT: a data stage packet of a write, or the status stage of a read
              if (c_stall) start_tx(P_STALL, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
              else begin
                if (c_stage == 3'd4) begin
                  if (h_ok == c_out_exp) begin
                    c_wr <= c_wr + dlen;
                    c_out_exp <= !c_out_exp;
                    if (dlen < mps_ep0 || (c_wr + dlen) >= s_len[10:0]) begin
                      c_stage <= 3'd2;
                      cw_commit_p <= 1'b1;
                    end
                  end
                end else if (h_ok == c_out_exp && dlen == 0 && (c_stage == 3'd3 || c_stage == 3'd1)) begin
                  c_stage <= 3'd0;
                  c_out_exp <= !c_out_exp;
                end
                start_tx(P_ACK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
              end
            end else if (tk_pid == P_OUT && tk_ep >= 4'd1 && tk_ep <= 4'd3 && cfgd != 8'd0) begin
              // ---- OUT endpoints 1 .. 3
              e1 = tk_ep[1:0] - 2'd1;
              if (out_iso[e1]) begin
                // isochronous: no handshake, no retry (8.5.5)
                if (out_st[2*e1 +: 2] == 2'd3) begin out_commit_p <= 1'b1; out_commit_ep <= e1; out_commit_len <= dlen; end
              end else if (halt_o[tk_ep[1:0]]) start_tx(P_STALL, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
              else case (out_st[2*e1 +: 2])
                2'd1: start_tx(P_NAK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                2'd2: begin
                  halt_o[tk_ep[1:0]] <= 1'b1;
                  start_tx(P_STALL, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                end
                2'd3: begin
                  if (h_ok != tog_o[tk_ep[1:0]]) begin
                    // a retransmission after a lost ACK: acknowledge, discard (8.6.4)
                    start_tx(P_ACK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                  end else begin
                    out_commit_p <= 1'b1; out_commit_ep <= e1; out_commit_len <= dlen;
                    tog_o[tk_ep[1:0]] <= !tog_o[tk_ep[1:0]];
                    start_tx(P_ACK, 1'b0, 2'd0, 2'd0, 11'd0, rwait);
                  end
                end
                default: ;
              endcase
            end
          // ---- host handshake for our data
          end else if (rb0[3:0] == P_ACK && rxn == 1 && await_ack) begin
            await_ack <= 1'b0;
            if (!await_ctl) begin
              in_ack_p <= 1'b1; in_ack_ep <= await_ep;
              tog_i[await_ep + 2'd1] <= !tog_i[await_ep + 2'd1];
            end else if (c_stage == 3'd1) begin
              c_sent <= c_sent + c_chunk;
              c_in_tog <= !c_in_tog;
              if (c_chunk < mps_ep0 || ((c_sent + c_chunk) >= c_total && !c_zlp)) c_stage <= 3'd3;
              else if (c_chunk == 11'd0) c_stage <= 3'd3;
            end else if (c_stage == 3'd2) begin
              // the status stage of a no-data request is complete: the request takes effect now
              c_stage <= 3'd0;
              if (addr_pend) begin addr <= addr_next; addr_pend <= 1'b0; end
              if (c_apply_cfg) begin
                cfgd <= c_cfgval; c_apply_cfg <= 1'b0; cfg_p <= 1'b1;
                tog_i <= 3'd0; tog_o <= 3'd0; halt_i <= 3'd0; halt_o <= 3'd0; alt_if <= 8'd0;
              end
              if (c_apply_if) begin
                c_apply_if <= 1'b0; setif_p <= 1'b1; setif_if <= c_if; setif_alt <= c_alt;
                alt_if[2*c_if +: 2] <= c_alt;
                halt_i <= 3'd0; halt_o <= 3'd0;
                for (ii = 0; ii < 3; ii = ii + 1) begin
                  if (ep_if_in[2*ii +: 2] == c_if) tog_i[ii + 1] <= 1'b0;
                  if (ep_if_out[2*ii +: 2] == c_if) tog_o[ii + 1] <= 1'b0;
                end
              end
            end
          end
        end
      end

      // ----------------------------------------------------------------------------------------------------------------------
      // transmit
      // ----------------------------------------------------------------------------------------------------------------------
      case (tstate)
        T_IDLE: ;
        T_WAIT: begin
          if (twait != 0) twait <= twait - 8'd1;
          else if (!rx_active) begin
            tx_valid <= 1'b1; tstate <= T_SEND;
          end
        end
        T_SEND: begin
          if (tx_valid && tx_ready) begin
            t_crc <= crc_a;
            t_idx <= t_idx + 11'd1;
            if ((t_idx + 11'd1) >= total_bytes) begin
              tx_valid <= 1'b0; tstate <= T_IDLE;
              if (iso_tx) begin in_ack_p <= 1'b1; in_ack_ep <= iso_ep; iso_tx <= 1'b0; end
            end
          end
        end
        default: tstate <= T_IDLE;
      endcase

      // ----------------------------------------------------------------------------------------------------------------------
      // bus reset recognition, the high-speed detection handshake (USB 2.0 7.1.7.5), suspend and resume (7.1.7.6, 7.1.7.7)
      // ----------------------------------------------------------------------------------------------------------------------
      ls_prev <= line_state;
      if (line_state == ls_prev) seg_cnt <= seg_cnt + 1; else seg_cnt <= 32'd1;
      if (line_state == 2'd0 && !rx_active) se0_cnt <= se0_cnt + 1; else se0_cnt <= 32'd0;
      idle_now = !rx_active && !(tstate != T_IDLE) &&
                 (((sstate == S_HS) && line_state == 2'd0) || ((sstate == S_FS || sstate == S_SUSP) && line_state == 2'd1));
      if (settle != 0) settle <= settle - 4'd1;
      else if (idle_now) idle_cnt <= idle_cnt + 1;
      else idle_cnt <= 32'd0;
      case (sstate)
        S_FS: begin
          if (se0_cnt >= SE0_MIN) begin
            // reset: default state, address 0, unconfigured
            addr <= 7'd0; addr_pend <= 1'b0; cfgd <= 8'd0; alt_if <= 8'd0; halt_i <= 3'd0; halt_o <= 3'd0; hs <= 1'b0; rwake_en <= 1'b0;
            tog_i <= 3'd0; tog_o <= 3'd0; c_out_exp <= 1'b1; c_in_tog <= 1'b1; c_stage <= 3'd0; c_stall <= 1'b0; c_res <= 4'd0;
            await_ack <= 1'b0; tk_valid <= 1'b0; tstate <= T_IDLE; tx_valid <= 1'b0; bus_rst_p <= 1'b1;
            scnt <= 32'd0; idle_cnt <= 32'd0;
            sstate <= (HS_CAP != 0) ? S_CW : S_RSTEND;
          end else if (idle_cnt >= SUSP_IDLE) begin
            suspend_m <= 1'b0; sstate <= S_SUSP; tx_valid <= 1'b0; tstate <= T_IDLE;
          end
        end
        S_CW: begin
          scnt <= scnt + 1;
          if (scnt >= CHIRP_DELAY) begin
            xcvr_select <= 2'd0; term_select <= 1'b1; op_mode <= 2'd2;
            sstate <= S_CHIRP; scnt <= 32'd0;
          end
        end
        S_CHIRP: begin
          scnt <= scnt + 1;
          if (scnt >= 1 && scnt < CHIRP_LEN) tx_valid <= 1'b1;
          if (scnt >= CHIRP_LEN) begin
            tx_valid <= 1'b0; sstate <= S_LISTEN; scnt <= 32'd0; kj <= 3'd0;
          end
        end
        S_LISTEN: begin
          scnt <= scnt + 1;
          if (line_state != ls_prev && seg_cnt >= SEG_MIN && (ls_prev == 2'd2 || ls_prev == 2'd1)) begin
            if (ls_prev == 2'd2 && (kj == 3'd0 || kj == 3'd2 || kj == 3'd4)) kj <= kj + 3'd1;
            else if (ls_prev == 2'd1 && (kj == 3'd1 || kj == 3'd3 || kj == 3'd5)) kj <= kj + 3'd1;
            else kj <= (ls_prev == 2'd2) ? 3'd1 : 3'd0;
          end
          if (kj == 3'd6) begin
            term_select <= 1'b0; op_mode <= 2'd0; hs <= 1'b1; sstate <= S_HS; idle_cnt <= 32'd0;
            c_out_exp <= 1'b1; c_in_tog <= 1'b1; tog_i <= 3'd0; tog_o <= 3'd0;
          end else if (scnt >= LISTEN_MAX) begin
            xcvr_select <= 2'd1; term_select <= 1'b1; op_mode <= 2'd0; sstate <= S_RSTEND;
          end
        end
        S_RSTEND: begin
          if (line_state != 2'd0) begin sstate <= S_FS; se0_cnt <= 32'd0; idle_cnt <= 32'd0; end
        end
        S_HS: begin
          if (idle_cnt >= SUSP_IDLE) begin
            xcvr_select <= 2'd1; term_select <= 1'b1; sstate <= S_FS; se0_cnt <= 32'd0; idle_cnt <= SUSP_IDLE - SAMPLE_WAIT; settle <= 4'd8;
          end
        end
        S_SUSP: begin
          if (line_state == 2'd2 && seg_cnt >= SEG_MIN) begin
            suspend_m <= 1'b1; sstate <= S_RSM; scnt <= 32'd0;
          end else if (se0_cnt >= SE0_MIN) begin
            suspend_m <= 1'b1; sstate <= S_FS;
          end
        end
        S_RSM: begin
          scnt <= scnt + 1;
          if (line_state != 2'd2 && scnt >= 4) begin
            idle_cnt <= 32'd0; se0_cnt <= 32'd0;
            if (hs) begin xcvr_select <= 2'd0; term_select <= 1'b0; sstate <= S_HS; end
            else sstate <= S_FS;
          end
        end
        default: sstate <= S_FS;
      endcase
    end
  end
endmodule
