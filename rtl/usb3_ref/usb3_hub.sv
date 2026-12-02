// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A USB 3.x (SuperSpeed, Gen 1) hub with NDP downstream ports (README 7.43, 7.47): the upstream port is a usb3_dev_pipe with HUB = 1 (hub controller on endpoint 0: hub descriptor,
// SET_HUB_DEPTH, GET_PORT_STATUS, SET_PORT_FEATURE, CLEAR_PORT_FEATURE per port; transaction packets whose route string nibble of the hub's depth names a downstream port are handed to the
// forwarder at their header), each downstream port is a usb3_dev_pipe with DSP = 1 (its own LTSSM and link layer in the downstream role, Hot Reset initiation, ITPs, every transaction
// packet the device sends is handed to the forwarder). usb3_hub_copy moves a held header packet to the other port at once (store and forward of the header, 10.7) and its payload
// byte by byte behind the receiver (the repeater of 10.7, a payload follows its header immediately, 10.9.2.3); an error at the end of the payload aborts the forwarded payload
// (EDB, 10.9.2.4 / 10.9.4.2). Each port keeps its own sequence numbers, credits and retry buffer.
//   +FAULT=n (the hub chosen by +HUBF, default 0; the faults of usb3_dev_pipe act on its upstream port):
//     92  every forwarded header packet carries Hub Depth 1 without the Deferred bit (U3-S8)    94  the ACK that ends an IN stream's Move Data is forwarded down with Retry set (U3-S7)
//     97  400 ns of extra delay going down, the packet not marked delayed (U3-H1)               98  a duplicate of every TP goes to the next port as well (U3-H2, needs NDP >= 2)
//     99  the wake-up of a link in U1 / U2 comes 1.2 us late (U3-H3)                            100 the ITP goes on with its Delta / Correction unchanged (U3-H5)
//     101 an error at the end of a payload is not forwarded: the payload goes on as a good one (U3-H6, with +FAULTD=104: the device's first IN payload has a wrong CRC-32)
//     102 PORT_RESET sets C_PORT_RESET at once and does not reset the link (U3-H7)               103 the deferred copy carries the wrong Hub Depth (U3-H4)
//     106 a deferred packet from below is forwarded upstream with this hub's own depth (U3-H4, needs a chain of hubs: hubux2 +HUBF=0)
`timescale 1ps/1ps

// ---- the Tx header packet queue of a hub port (10.7.4): see the comment of the original module in README 7.48 ----
module usb3_hub_txq #(
  parameter integer DEPTH = 4
) (
  input  logic        pclk,
  input  logic        in_valid,
  input  logic [95:0] in_hdr,
  input  logic [10:0] in_len,
  input  logic        in_df, in_dl,
  input  logic [2:0]  in_depth,
  input  logic        in_wr_en,
  input  logic [10:0] in_wr_addr,
  input  logic [7:0]  in_wr_data,
  input  logic        in_done,
  input  logic        in_abort,
  input  logic        in2_valid,
  input  logic [95:0] in2_hdr,
  input  logic        in2_df,
  input  logic [2:0]  in2_depth,
  output logic        room,         // one more packet can be handed in
  output logic        full3,        // three or more entries: no second packet in the same clock
  output logic [3:0]  count,
  output logic        o_valid,
  output logic [95:0] o_hdr,
  output logic [10:0] o_len,
  output logic        o_df, o_dl,
  output logic [2:0]  o_depth,
  output logic        o_wr_en,
  output logic [10:0] o_wr_addr,
  output logic [7:0]  o_wr_data,
  output logic        o_abort,
  input  logic        o_ready,      // the port takes the next packet (its Tx stage is free)
  input  logic        flush,        // the link of the port is not in U0 / U1 / U2 / Recovery: nothing is forwarded, the queue is emptied
  input  logic [6:0]  fault
);
  logic [95:0] eh   [0:DEPTH-1];
  logic [10:0] el   [0:DEPTH-1];
  logic        edf  [0:DEPTH-1];
  logic        edl  [0:DEPTH-1];
  logic [2:0]  edp  [0:DEPTH-1];
  logic [10:0] ewr  [0:DEPTH-1];     // payload bytes written so far
  logic        edone[0:DEPTH-1];
  logic        eab  [0:DEPTH-1];
  logic [10:0] ebase[0:DEPTH-1];
  integer      et   [0:DEPTH-1];
  logic [7:0]  ring [0:2047];
  integer      rd, wr, n, cyc, i;
  logic [10:0] wbase;
  integer      ph;                  // 0 idle, 1 sending the payload of the head, 2 wait for the port to finish
  integer      sent, wcur;
  integer      limit;
  logic        acc, opn;
  logic dbg;
  initial dbg = $test$plusargs("DBG");
  initial begin opn = 0; rd = 0; wr = 0; n = 0; cyc = 0; wbase = 0; ph = 0; sent = 0; wcur = 0; o_valid = 0; o_hdr = 0; o_len = 0; o_df = 0; o_dl = 0; o_depth = 0; o_wr_en = 0; o_wr_addr = 0; o_wr_data = 0; o_abort = 0; end
  assign limit = (fault == 7'd119) ? 1 : DEPTH;   // fault 119: a queue of one packet (U3-H13)
  assign room = (n < limit);
  assign full3 = (n >= 3);
  assign count = n[3:0];
  always @(posedge pclk) begin
    cyc = cyc + 1;
    o_valid <= 1'b0; o_wr_en <= 1'b0; o_abort <= 1'b0;
    if (flush) begin
      n = 0; rd = 0; wr = 0; ph = 0;
    end else begin
      // hand in (a packet with a payload: the forwarder's header handoff, then its bytes)
      if (in_valid && n < DEPTH) begin
        eh[wr] = in_hdr; el[wr] = in_len; edf[wr] = in_df; edl[wr] = in_dl; edp[wr] = in_depth; ewr[wr] = 0; edone[wr] = (in_len == 0); eab[wr] = 0; ebase[wr] = wbase; et[wr] = cyc;
        wcur = wr; opn = 1; wbase = wbase + in_len; wr = (wr + 1) % DEPTH; n = n + 1;
      end
      if (in2_valid && n < DEPTH) begin
        eh[wr] = in2_hdr; el[wr] = 0; edf[wr] = in2_df; edl[wr] = 1'b0; edp[wr] = in2_depth; ewr[wr] = 0; edone[wr] = 1'b1; eab[wr] = 0; ebase[wr] = wbase; et[wr] = cyc;
        wr = (wr + 1) % DEPTH; n = n + 1;
      end
      if (in_wr_en) begin
        ring[(ebase[wcur] + in_wr_addr) & 2047] = in_wr_data;
        if (in_wr_addr + 1 > ewr[wcur]) ewr[wcur] = in_wr_addr + 1;
      end
      if (in_done && opn) begin edone[wcur] = 1'b1; if (in_abort) eab[wcur] = 1'b1; opn = 0; end
      if (ph != 0 && !o_ready) acc = 1;
      if (dbg && (in_valid || in2_valid || in_done || o_valid)) $display("DBG %m txq cyc=%0d in_valid=%0d in_done=%0d n=%0d ph=%0d o_ready=%0d room=%0d in_df=%0d in_depth=%0d o_depth=%0d", cyc, in_valid, in_done, n, ph, o_ready, room, in_df, in_depth, o_depth);
      // send the oldest
      case (ph)
        0: if (n > 0 && o_ready) begin
          o_valid <= 1'b1; o_hdr <= eh[rd]; o_len <= el[rd]; o_df <= edf[rd]; o_dl <= edl[rd] || (cyc - et[rd] > 150); o_depth <= edp[rd];
          sent = 0; acc = 0; ph = (el[rd] != 0 && !edf[rd]) ? 1 : 2;
        end
        1: begin
          // one byte per clock once it has arrived; the last one only after the source payload ended (its error is known then)
          if (sent < el[rd] && sent < ewr[rd] && (sent < el[rd] - 1 || edone[rd])) begin
            o_wr_en <= 1'b1; o_wr_addr <= sent[10:0]; o_wr_data <= ring[(ebase[rd] + sent) & 2047]; sent = sent + 1;
          end
          if (sent >= el[rd] && edone[rd]) begin o_abort <= eab[rd]; ph = 2; sent = 0; end
        end
        2: begin
          // the packet is the port's now; the next one can follow once the port is ready again (it raises `o_ready` when its Tx stage is free)
          sent = sent + 1;
          if (sent >= 8) begin
            // the port took it (its ready dropped) or the pulse was missed: send it again
            if (acc) begin rd = (rd + 1) % DEPTH; n = n - 1; end
            ph = 0;
          end
        end
        default: ph = 0;
      endcase
    end
  end
endmodule

module usb3_hub_copy (
  input  logic        pclk,
  input  logic        fw_req,
  input  logic [95:0] fw_hdr,
  input  logic [10:0] fw_len,
  input  logic        fw_df, fw_dl,
  input  logic [2:0]  fw_depth,
  input  logic [7:0]  fw_data,
  output logic [10:0] fw_addr,
  input  logic [10:0] fw_avail,
  input  logic        fw_end, fw_err,
  output logic        fw_done,
  output logic        fi_valid,
  output logic [95:0] fi_hdr,
  output logic [10:0] fi_len,
  output logic        fi_df, fi_dl,
  output logic [2:0]  fi_depth,
  output logic        fi_wr_en,
  output logic [10:0] fi_wr_addr,
  output logic [7:0]  fi_wr_data,
  output logic        fi_abort,
  input  logic        fi_ready,
  input  logic [1:0]  dst_mode,    // Table 10-3: 0 discard (the link is not in U0, U1, U2 or Recovery), 1 queue (U0 / Recovery), 2 the link is in U1 / U2: wake it, defer the packet, 3 the link is in U1 / U2 and the packet is a PING: wake it, queue
  input  logic [2:0]  hub_depth,   // the hub's depth (the Hub Depth field of a deferred packet)
  input  logic        grant,
  input  logic [6:0]  fault,
  output logic        want, want_nd, wake, dfr,
  output logic [31:0] n_fwd,
  output logic [31:0] n_drop
);
  // 0: idle, 1: waiting for the destination, 2: payload copy (one byte per clock, written two clocks later), 3: drain, 4: wait for the end of the source payload, 5: wait for fw_req to drop
  integer ph, i;
  logic       waited, dbg;
  integer     wd;
  logic [1:0] mode;
  logic       v1, v2;
  logic [10:0] a1, a2;
  initial begin dbg = $test$plusargs("DBG"); ph = 0; i = 0; v1 = 0; v2 = 0; a1 = 0; a2 = 0; fw_addr = 0; fw_done = 0; fi_valid = 0; fi_hdr = 0; fi_len = 0; fi_df = 0; fi_dl = 0; fi_depth = 0; fi_wr_en = 0; fi_wr_addr = 0; fi_wr_data = 0; fi_abort = 0; want = 0; want_nd = 0; wake = 0; dfr = 0; waited = 0; mode = 0; wd = 0; n_fwd = 0; n_drop = 0; end
  always @(posedge pclk) begin
    fw_done <= 1'b0;
    fi_valid <= 1'b0;
    fi_wr_en <= v2;
    fi_wr_addr <= a2;
    fi_wr_data <= fw_data;
    v2 <= v1; a2 <= a1;
    v1 <= 1'b0;
    case (ph)
      0: if (fw_req) begin
        fi_hdr <= fw_hdr; fi_len <= fw_len; fi_df <= fw_df; fi_dl <= fw_dl; fi_abort <= 1'b0;
        // fault 106: a deferred packet that goes through this hub carries the hub's own depth afterwards (DF and Hub Depth shall not be reset by a subsequent hub, Table 8-2: U3-H4)
        fi_depth <= (fault == 7'd106 && fw_df) ? hub_depth : fw_depth;
        i = 0; ph = 1; want <= 1'b1; want_nd <= (fw_hdr[4:0] == 5'b00100); mode = dst_mode; waited = 0; dfr = 0; wd = 0;
      end
      1: begin
        if (!(fi_ready && grant)) waited = 1;
        // fault 99: the hub initiates U0 entry 1.2 us late, not within tDownLinkStateChange (U3-H3)
        if (fault == 7'd99 && wd < 600) wd = wd + 1;
        wake <= (mode == 2'd2 || mode == 2'd3) && (fault != 7'd99 || wd >= 600);
        if (mode == 2'd0) begin
          // routed to a disabled, nonexistent or not-up port: silently discarded together with its payload (Table 10-3)
          n_drop <= n_drop + 1; ph = 4; want <= 1'b0; i = 100000;
        end else if (fault == 7'd97 && i < 200) i = i + 1;   // fault 97: 400 ns of extra delay in the hub, the packet not marked delayed (U3-H1)
        else if (fi_ready && grant) begin
          fi_valid <= 1'b1; i = 0; n_fwd <= n_fwd + 1; wake <= 1'b0;
          if (dbg) $display("DBG %m handoff len=%0d mode=%0d", fw_len, mode);
          fi_dl <= fw_dl || waited;
          if (mode == 2'd2) begin
            // the link was asleep: the packet goes on marked deferred with the hub's depth and without its payload (10.9.4.4.1: the DPP is silently discarded)
            fi_df <= 1'b1; fi_depth <= hub_depth; fi_len <= 11'd0; dfr = 1; ph = 4; i = 100000;
          end else ph = 2;
        end
      end
      2: begin
        // the header is handed over; the payload bytes go behind the receiver (byte i once it was received)
        if (i < fi_len) begin
          if (fw_avail > i) begin fw_addr <= i[10:0]; v1 <= 1'b1; a1 <= i[10:0]; i = i + 1; end
        end else begin i = 0; ph = 3; end
      end
      3: begin i = i + 1; if (i >= 6) ph = 4; end
      4: begin
        if (fw_end && dbg) $display("DBG %m end err=%0d", fw_err);
        if (fw_end) begin fi_abort <= fw_err && i != 100000 && fault != 7'd101 && !dfr; fw_done <= 1'b1; ph = 5; i = 0; end   // fault 101: an error at the end of the payload is not forwarded (the payload goes on as a good one, U3-H6)
      end
      5: begin i = i + 1; if (!fw_req && i >= 8) begin ph = 0; want <= 1'b0; wake <= 1'b0; end end
      default: ph = 0;
    endcase
  end
endmodule

module usb3_hub #(
  parameter integer NDP       = 2,
  parameter integer TSEQ_SETS = 65536,
  parameter integer QUIET     = 6000000,
  parameter integer POLL_TO   = 180000000,
  parameter integer ACT_TO    = 6000000,
  parameter integer WARM_DET  = 0,        // Warm Reset detection time of the upstream port in cycles (0: none)
  parameter integer LDM       = 0,        // the upstream port is an LDM Requester (8.4.8.3.1): LDM_MAX TS Requests LDM_GAP cycles apart once the hub is configured; the Link Delay measured goes into the ITPs of the ports
  parameter integer LDM_GAP   = 3000,
  parameter integer LDM_CAL   = 26,       // the pipeline of the upstream port in cycles (a round trip through the hub's own PIPE logic is no link delay)
  parameter integer WARM      = 50000000, // Warm Reset LFPS the downstream ports send (BH_PORT_RESET, a reset of the upstream link), cycles
  parameter integer US_CYC    = 500       // PCLK cycles per microsecond (2000 ps at 5 GT/s): the unit of the U1 / U2 inactivity timers (10.4.1)
) (
  input  logic        pclk,
  // upstream port PIPE (MAC side), lane 0
  output logic        reset_n,
  output logic [3:0]  power_down,
  output logic [7:0]  tx_data,
  output logic        tx_data_k,
  output logic        tx_elec_idle,
  output logic        tx_detect_rx,
  output logic        rx_termination,
  output logic        rx_polarity,
  output logic [3:0]  rate,
  output logic        tx_start_block,
  output logic [3:0]  tx_sync_header,
  output logic        tx_data_valid,
  output logic        tx_ones_zeros,
  input  logic        phy_status,
  input  logic        rx_valid,
  input  logic [7:0]  rx_data,
  input  logic        rx_data_k,
  input  logic        rx_elec_idle,
  input  logic [2:0]  rx_status,
  input  logic        rx_start_block,
  input  logic [3:0]  rx_sync_header,
  input  logic        rx_data_valid,
  // downstream ports' PIPE (MAC side), lane 0: port p (0-based) is bit p / bits [4p +: 4] / [8p +: 8] of each vector
  output logic [NDP-1:0]   d_reset_n,
  output logic [4*NDP-1:0] d_power_down,
  output logic [8*NDP-1:0] d_tx_data,
  output logic [NDP-1:0]   d_tx_data_k,
  output logic [NDP-1:0]   d_tx_elec_idle,
  output logic [NDP-1:0]   d_tx_detect_rx,
  output logic [NDP-1:0]   d_rx_termination,
  output logic [NDP-1:0]   d_rx_polarity,
  output logic [4*NDP-1:0] d_rate,
  input  logic [NDP-1:0]   d_phy_status,
  input  logic [NDP-1:0]   d_rx_valid,
  input  logic [8*NDP-1:0] d_rx_data,
  input  logic [NDP-1:0]   d_rx_data_k,
  input  logic [NDP-1:0]   d_rx_elec_idle,
  input  logic [3*NDP-1:0] d_rx_status,
  input  logic [6:0]  fault,
  output logic [31:0] n_down, n_up
);
  // upstream port <-> forwarder
  wire        u_fw_req, u_fw_df, u_fw_dl, u_fi_ready, u_fw_end, u_fw_err, u_fi_abort;
  wire [95:0] u_fw_hdr;
  wire [10:0] u_fw_len, u_fw_addr, u_fw_avail;
  wire [3:0]  u_fw_port;
  wire [2:0]  u_fw_depth;
  wire [7:0]  u_fw_data;
  wire        u_fw_done;
  wire        u_fi_valid, u_fi_df, u_fi_dl, u_fi_wr_en;
  wire [95:0] u_fi_hdr;
  wire [10:0] u_fi_len, u_fi_wr_addr;
  wire [2:0]  u_fi_depth;
  wire [7:0]  u_fi_wr_data;
  wire [7:0]  hub_power, hub_reset;
  wire        u_itp_v;
  wire [26:0] u_itp_ts;
  wire [13:0] u_itp_corr;
  wire [31:0] u_itp_rxc;
  wire [2:0]  u_depth;
  wire [23:0] u_go;
  wire [7:0]  u_go_v;
  wire [3:0]  u_pls;
  wire        up_wake;
  wire [4:0]  u_st;
  wire        u_hold;
  wire [NDP-1:0] q_room, q_full3;
  wire [4*NDP-1:0] q_cnt;
  wire        o_v;
  wire [95:0] o_hdr;
  wire [3:0]  o_port;
  wire        o_df;
  wire [2:0]  o_depth;
  wire         qu_room;
  wire [3:0]   qu_cnt;
  wire        u_rq_v;
  wire [3:0]  u_rq_port;
  wire [7:0]  u_rq_sel, u_rq_d, u_ev;
  wire [8*NDP-1:0] d_ev;
  logic [NDP-1:0]   d_cmd_v;
  logic [4*NDP-1:0] d_cmd;
  logic [8*NDP-1:0] d_cmd_d;
  logic             u_cmd_v;
  logic [3:0]       u_cmd;
  logic [NDP-1:0]   t_go_v;
  logic [3*NDP-1:0] t_go;
  // downstream ports <-> forwarder
  wire [NDP-1:0]    d_fw_req, d_fw_df, d_fw_dl, d_fi_ready, d_fw_end, d_fw_err, d_fi_abort;
  wire [96*NDP-1:0] d_fw_hdr;
  wire [11*NDP-1:0] d_fw_len, d_fw_addr, d_fw_avail;
  wire [4*NDP-1:0]  d_fw_port;
  wire [3*NDP-1:0]  d_fw_depth;
  wire [8*NDP-1:0]  d_fw_data;
  wire [NDP-1:0]    d_fw_done, d_fi_valid, d_fi_df, d_fi_dl, d_fi_wr_en;
  wire [96*NDP-1:0] d_fi_hdr;
  wire [11*NDP-1:0] d_fi_len, d_fi_wr_addr;
  wire [3*NDP-1:0]  d_fi_depth;
  wire [8*NDP-1:0]  d_fi_wr_data;
  wire [NDP-1:0]    d_hub_power, d_hub_reset, d_rdone, d_conn, d_en;
  wire [4*NDP-1:0]  d_pls;
  wire [5*NDP-1:0]  d_st;
  wire [NDP-1:0]    d_hot, d_wake;
  wire [NDP-1:0]    unused_sb_d, unused_valid_d, unused_oz_d;
  wire [4*NDP-1:0]  unused_sh_d;
  wire [3:0]        dummy_nibble;

  wire [7:0]  hub_conn_v = {{(8-NDP){1'b0}}, d_conn};
  wire [7:0]  hub_en_v   = {{(8-NDP){1'b0}}, d_en};
  wire [31:0] hub_pls_v  = {{(32-4*NDP){1'b0}}, d_pls};
  wire [7:0]  hub_rdone_v = {{(8-NDP){1'b0}}, d_rdone};
  // a hot reset is requested on the rising edge of the hub controller's reset request of the port
  logic [7:0] rst_prev;
  logic [NDP-1:0] hot_pulse;
  // a reset of the upstream link (10.3.1.6, 10.11): every downstream port that is not powered off or disconnected starts a Hot Reset (a Warm Reset for a Warm Reset of the upstream link) before the
  // upstream link goes to U0 (the upstream port waits in Hot Reset.Exit until all of them have started: `u_hold`). Fault 111: the upstream reset is not propagated (U3-H9); fault 112: a Warm
  // Reset of the upstream link is propagated as a Hot Reset (U3-H9).
  wire [NDP-1:0] up_act = hub_power[NDP-1:0] & d_en;
  logic [NDP-1:0] prop_wait;
  wire [NDP-1:0] hot_started;
  integer prop_t, hd_cnt;
  initial begin prop_wait = 0; prop_t = 0; hd_cnt = 0; end
  always @(posedge pclk) begin
    rst_prev <= hub_reset;
    hot_pulse <= (hub_reset[NDP-1:0] & ~rst_prev[NDP-1:0]) | ((u_ev[1] && fault != 7'd111) ? up_act : {NDP{1'b0}}) | ((fault == 7'd111 && hd_cnt == 1) ? up_act : {NDP{1'b0}}) | ((u_ev[2] && fault == 7'd112) ? up_act : {NDP{1'b0}})
                 | ((u_rq_v && u_rq_sel == 8'd28 && fault == 7'd109 && u_rq_port < NDP) ? ({{(NDP-1){1'b0}}, 1'b1} << u_rq_port) : {NDP{1'b0}});
    // fault 111: the downstream ports start their Hot Reset 6 us late, after the upstream link is in U0 again (U3-H9)
    if (fault == 7'd111) begin
      if (u_ev[1]) hd_cnt <= 3000; else if (hd_cnt != 0) hd_cnt <= hd_cnt - 1;
    end
    if (u_ev[1] && fault != 7'd111) begin prop_wait <= up_act; prop_t <= 0; end
    else begin
      prop_t <= prop_t + 1;
      prop_wait <= prop_wait & ~hot_started;
      if (prop_t > 20000) prop_wait <= {NDP{1'b0}};
    end
  end
  genvar hp_g;
  generate for (hp_g = 0; hp_g < NDP; hp_g = hp_g + 1) begin : g_hs
    assign hot_started[hp_g] = (d_pls[4*hp_g +: 4] == 4'd9);
  end endgenerate
  // holding the upstream port in Hot Reset.Exit until the downstream ports have started loses the first packets of the host (it leaves the reset by itself): the downstream resets start within a
  // few cycles of the upstream port's Hot Reset.Active and are under way long before it reaches U0, so nothing is held (`hub_hold` stays an input of the port, tied low)
  assign u_hold = 1'b0;
  assign d_hot = hot_pulse;

  usb3_dev_pipe #(.TSEQ_SETS(TSEQ_SETS), .QUIET(QUIET), .POLL_TO(POLL_TO), .ACT_TO(ACT_TO), .HUB(1), .NDP(NDP), .WARM_DET(WARM_DET), .LDM(LDM), .LDM_GAP(LDM_GAP), .LDM_CAL(LDM_CAL)) up (
    .pclk(pclk), .reset_n(reset_n), .power_down(power_down), .tx_data(tx_data), .tx_data_k(tx_data_k), .tx_elec_idle(tx_elec_idle),
    .tx_detect_rx(tx_detect_rx), .rx_termination(rx_termination), .rx_polarity(rx_polarity),
    .rate(rate), .tx_start_block(tx_start_block), .tx_sync_header(tx_sync_header), .tx_data_valid(tx_data_valid), .tx_ones_zeros(tx_ones_zeros),
    .phy_status(phy_status), .rx_valid(rx_valid), .rx_data(rx_data), .rx_data_k(rx_data_k), .rx_elec_idle(rx_elec_idle), .rx_status(rx_status),
    .rx_start_block(rx_start_block), .rx_sync_header(rx_sync_header), .rx_data_valid(rx_data_valid),
    .power_down1(), .tx_data1(), .tx_data_k1(), .tx_elec_idle1(), .tx_detect_rx1(), .rx_termination1(), .rx_polarity1(),
    .phy_status1(1'b0), .rx_valid1(1'b0), .rx_data1(8'h00), .rx_data_k1(1'b0), .rx_elec_idle1(1'b1), .rx_status1(3'b000),
    .tx_start_block1(), .tx_sync_header1(), .rx_start_block1(1'b0), .rx_sync_header1(4'b0000), .rx_data_valid1(1'b0),
    .fault(fault),
    .fw_req(u_fw_req), .fw_hdr(u_fw_hdr), .fw_len(u_fw_len), .fw_df(u_fw_df), .fw_dl(u_fw_dl), .fw_depth(u_fw_depth), .fw_port(u_fw_port), .fw_avail(u_fw_avail), .fw_end(u_fw_end), .fw_err(u_fw_err),
    .fw_data(u_fw_data), .fw_addr(u_fw_addr), .fw_done(u_fw_done),
    .fi_abort(u_fi_abort), .fi_valid(u_fi_valid), .fi_hdr(u_fi_hdr), .fi_len(u_fi_len), .fi_df(u_fi_df), .fi_dl(u_fi_dl), .fi_depth(u_fi_depth), .fi_wr_en(u_fi_wr_en), .fi_wr_addr(u_fi_wr_addr), .fi_wr_data(u_fi_wr_data), .fi_ready(u_fi_ready),
    .hub_conn(hub_conn_v), .hub_en(hub_en_v), .hub_pen(8'hff), .hub_pls(hub_pls_v), .hub_rdone(hub_rdone_v), .hub_power(hub_power), .hub_reset(hub_reset),
    .hub_hot(1'b0), .hub_go(3'd0), .hub_go_v(1'b0), .hub_wake(up_wake), .itp_v(1'b0), .itp_ts(27'd0), .itp_corr(14'd0), .itp_rxc(32'd0),
    .itp_o_v(u_itp_v), .itp_o_ts(u_itp_ts), .itp_o_corr(u_itp_corr), .itp_o_rxc(u_itp_rxc), .hub_depth_o(u_depth), .hub_go_o(u_go), .hub_go_vo(u_go_v),
    .rdone_o(), .pls_o(u_pls), .conn_o(), .en_o(), .st_o(u_st),
    .hub_full({{(8-NDP){1'b0}}, q_full3}), .fw2_v(o_v), .fw2_hdr(o_hdr), .fw2_port(o_port), .fw2_df(o_df), .fw2_depth(o_depth), .hub_hold(u_hold), .hub_cmd_v(u_cmd_v), .hub_cmd(u_cmd), .hub_cmd_d(8'd0), .hub_req_v(u_rq_v), .hub_req_port(u_rq_port), .hub_req_sel(u_rq_sel), .hub_req_d(u_rq_d), .ev_o(u_ev));

  genvar p;
  generate for (p = 0; p < NDP; p = p + 1) begin : g_dsp
    usb3_dev_pipe #(.TSEQ_SETS(TSEQ_SETS), .QUIET(QUIET), .POLL_TO(POLL_TO), .ACT_TO(ACT_TO), .DSP(1), .WARM_TX((WARM != 0) ? WARM : 50000000)) down (
      .pclk(pclk), .reset_n(d_reset_n[p]), .power_down(d_power_down[4*p +: 4]), .tx_data(d_tx_data[8*p +: 8]), .tx_data_k(d_tx_data_k[p]), .tx_elec_idle(d_tx_elec_idle[p]),
      .tx_detect_rx(d_tx_detect_rx[p]), .rx_termination(d_rx_termination[p]), .rx_polarity(d_rx_polarity[p]),
      .rate(d_rate[4*p +: 4]), .tx_start_block(unused_sb_d[p]), .tx_sync_header(unused_sh_d[4*p +: 4]), .tx_data_valid(unused_valid_d[p]), .tx_ones_zeros(unused_oz_d[p]),
      .phy_status(d_phy_status[p]), .rx_valid(d_rx_valid[p]), .rx_data(d_rx_data[8*p +: 8]), .rx_data_k(d_rx_data_k[p]), .rx_elec_idle(d_rx_elec_idle[p]), .rx_status(d_rx_status[3*p +: 3]),
      .rx_start_block(1'b0), .rx_sync_header(4'b0000), .rx_data_valid(1'b1),
      .power_down1(), .tx_data1(), .tx_data_k1(), .tx_elec_idle1(), .tx_detect_rx1(), .rx_termination1(), .rx_polarity1(),
      .phy_status1(1'b0), .rx_valid1(1'b0), .rx_data1(8'h00), .rx_data_k1(1'b0), .rx_elec_idle1(1'b1), .rx_status1(3'b000),
      .tx_start_block1(), .tx_sync_header1(), .rx_start_block1(1'b0), .rx_sync_header1(4'b0000), .rx_data_valid1(1'b0),
      .fault((fault == 7'd92 || fault == 7'd94 || fault == 7'd100 || fault == 7'd118) ? fault : 7'd0),
      .fw_req(d_fw_req[p]), .fw_hdr(d_fw_hdr[96*p +: 96]), .fw_len(d_fw_len[11*p +: 11]), .fw_df(d_fw_df[p]), .fw_dl(d_fw_dl[p]), .fw_depth(d_fw_depth[3*p +: 3]), .fw_port(),
      .fw_avail(d_fw_avail[11*p +: 11]), .fw_end(d_fw_end[p]), .fw_err(d_fw_err[p]), .fw_data(d_fw_data[8*p +: 8]), .fw_addr(d_fw_addr[11*p +: 11]), .fw_done(d_fw_done[p]),
      .fi_abort(d_fi_abort[p]), .fi_valid(d_fi_valid[p]), .fi_hdr(d_fi_hdr[96*p +: 96]), .fi_len(d_fi_len[11*p +: 11]), .fi_df(d_fi_df[p]), .fi_dl(d_fi_dl[p]), .fi_depth(d_fi_depth[3*p +: 3]),
      .fi_wr_en(d_fi_wr_en[p]), .fi_wr_addr(d_fi_wr_addr[11*p +: 11]), .fi_wr_data(d_fi_wr_data[8*p +: 8]), .fi_ready(d_fi_ready[p]),
      .hub_conn(8'd0), .hub_en(8'd0), .hub_pen({7'd0, hub_power[p]}), .hub_pls(32'd0), .hub_rdone(8'd0), .hub_power(), .hub_reset(),
      .hub_hot(d_hot[p]), .hub_go(t_go_v[p] ? t_go[3*p +: 3] : u_go[3*p +: 3]), .hub_go_v(u_go_v[p] | t_go_v[p]), .hub_wake(d_wake[p]), .itp_v(u_itp_v), .itp_ts(u_itp_ts), .itp_corr(u_itp_corr), .itp_rxc(u_itp_rxc),
      .itp_o_v(), .itp_o_ts(), .itp_o_corr(), .itp_o_rxc(), .hub_depth_o(), .hub_go_o(), .hub_go_vo(), .rdone_o(d_rdone[p]), .pls_o(d_pls[4*p +: 4]), .conn_o(d_conn[p]), .en_o(d_en[p]), .st_o(d_st[5*p +: 5]),
      .hub_full(8'd0), .fw2_v(), .fw2_hdr(), .fw2_port(), .fw2_df(), .fw2_depth(), .hub_hold(1'b0), .hub_cmd_v(d_cmd_v[p]), .hub_cmd(d_cmd[4*p +: 4]), .hub_cmd_d(d_cmd_d[8*p +: 8]), .hub_req_v(), .hub_req_port(), .hub_req_sel(), .hub_req_d(), .ev_o(d_ev[8*p +: 8]));
  end endgenerate

  // ---- U1 / U2 inactivity timers of the downstream ports (10.4.1, 10.4.2.1, 10.16.2.10): PORT_U1_TIMEOUT (X us, 1..127, FFh infinite) / PORT_U2_TIMEOUT (Y x 256 us, 1..FEh): a port whose link is in U0
  // and has seen no packet but ITPs for that long initiates U1 / U2 entry (LGO_Ux through the downstream port); the timers restart at every packet and every time a timeout is set. Fault 107: the
  // timers run twice too fast (an entry before the timeout, U3-H8); fault 108: they never fire (the entry never comes, U3-H8).
  logic [7:0] u1to [0:NDP-1];
  logic [7:0] u2to [0:NDP-1];
  integer     tcnt [0:NDP-1];
  integer     tp, thr1, thr2;
  // ---- U3 and remote wake (10.10, Table 10-19): while the upstream link is in U3 (or entering it) the downstream ports hold the wake-up of their links in U3 (DSP command 5); a remote wake that a
  // downstream port reports (event 3) makes the hub drive wake-up signaling on its upstream port (command 6 to the upstream port, within tHubPropRemoteWakeUpstream, 1 ms) and, once the upstream
  // link is back in U0, complete the wake-up of the downstream link (DSP command 3, a handshake within tHubDriveResume). With the upstream link not in U3 the downstream port answers the
  // remote wake itself at once (tHubDriveRemoteWakeDownstream, 1 us). Fault 115: the upstream wake-up comes 1.2 ms late (U3-H11); fault 116: the downstream ports hold the wake-up of their
  // links for good (a remote wake with the upstream link awake is not answered, U3-H11).
  wire        up_u3 = (u_pls == 4'd3);
  logic       up_u3_q, rw_pend, f116_sent;
  logic [NDP-1:0] wake_seen;
  integer     rw_t;
  initial begin up_u3_q = 0; rw_pend = 0; f116_sent = 0; wake_seen = 0; rw_t = 0; u_cmd_v = 0; u_cmd = 0; end
  initial begin for (tp = 0; tp < NDP; tp = tp + 1) begin u1to[tp] = 0; u2to[tp] = 0; tcnt[tp] = 0; end d_cmd_v = 0; d_cmd = 0; d_cmd_d = 0; t_go_v = 0; t_go = 0; end
  always @(posedge pclk) begin
    t_go_v <= {NDP{1'b0}}; d_cmd_v <= {NDP{1'b0}}; u_cmd_v <= 1'b0;
    up_u3_q <= up_u3;
    if (up_u3 != up_u3_q && fault != 7'd116) for (tp = 0; tp < NDP; tp = tp + 1) begin d_cmd_v[tp] <= 1'b1; d_cmd[4*tp +: 4] <= 4'd5; d_cmd_d[8*tp +: 8] <= {7'd0, up_u3}; end
    if (fault == 7'd116 && !f116_sent) begin f116_sent <= 1'b1; for (tp = 0; tp < NDP; tp = tp + 1) begin d_cmd_v[tp] <= 1'b1; d_cmd[4*tp +: 4] <= 4'd5; d_cmd_d[8*tp +: 8] <= 8'd1; end end
    for (tp = 0; tp < NDP; tp = tp + 1) if (d_ev[8*tp + 3] && up_u3) begin wake_seen[tp] <= 1'b1; rw_pend <= 1'b1; rw_t <= 0; end
    if (rw_pend && up_u3) begin
      rw_t <= rw_t + 1;
      if (rw_t >= ((fault == 7'd115) ? 600000 : 0)) begin u_cmd_v <= 1'b1; u_cmd <= 4'd6; rw_pend <= 1'b0; end
    end
    if (wake_seen != {NDP{1'b0}} && !up_u3 && u_pls == 4'd0) begin
      for (tp = 0; tp < NDP; tp = tp + 1) if (wake_seen[tp]) begin d_cmd_v[tp] <= 1'b1; d_cmd[4*tp +: 4] <= 4'd3; end
      wake_seen <= {NDP{1'b0}};
    end
    if (u_ev[2] && fault != 7'd111 && fault != 7'd112) for (tp = 0; tp < NDP; tp = tp + 1) if (up_act[tp]) begin d_cmd_v[tp] <= 1'b1; d_cmd[4*tp +: 4] <= 4'd2; end
    // the Link Delay the upstream port measured (fault 117: the hub does not apply it, U3-H5)
    if (u_rq_v && u_rq_sel == 8'hf0) for (tp = 0; tp < NDP; tp = tp + 1) begin d_cmd_v[tp] <= 1'b1; d_cmd[4*tp +: 4] <= 4'd7; d_cmd_d[8*tp +: 8] <= (fault == 7'd117) ? 8'd0 : u_rq_d; end
    if (u_rq_v && u_rq_port < NDP && u_rq_sel == 8'd28 && fault != 7'd109) begin d_cmd_v[u_rq_port] <= 1'b1; d_cmd[4*u_rq_port +: 4] <= 4'd2; end
    if (u_rq_v && u_rq_port < NDP && u_rq_sel != 8'hf0) begin
      tcnt[u_rq_port] = 0;
      if (u_rq_sel == 8'd23) u1to[u_rq_port] = u_rq_d;
      if (u_rq_sel == 8'd24) begin u2to[u_rq_port] = u_rq_d; d_cmd_v[u_rq_port] <= 1'b1; d_cmd[4*u_rq_port +: 4] <= 4'd1; d_cmd_d[8*u_rq_port +: 8] <= u_rq_d; end
    end
    for (tp = 0; tp < NDP; tp = tp + 1) begin
      if (d_ev[8*tp] || d_pls[4*tp +: 4] != 4'd0 || (u_rq_v && u_rq_port == tp)) tcnt[tp] = 0; else tcnt[tp] = tcnt[tp] + 1;
      thr1 = u1to[tp] * US_CYC; thr2 = u2to[tp] * 256 * US_CYC;
      if (fault == 7'd107) begin thr1 = thr1 / 2; thr2 = thr2 / 2; end
      if (fault != 7'd108) begin
        if (u1to[tp] >= 8'd1 && u1to[tp] <= 8'd127 && tcnt[tp] == thr1 && d_pls[4*tp +: 4] == 4'd0) begin t_go_v[tp] <= 1'b1; t_go[3*tp +: 3] <= 3'd1; end
        else if (u2to[tp] >= 8'd1 && u2to[tp] <= 8'd254 && tcnt[tp] == thr2 && d_pls[4*tp +: 4] == 4'd0) begin t_go_v[tp] <= 1'b1; t_go[3*tp +: 3] <= 3'd2; end
      end
    end
  end

  // ---- upstream -> downstream: one copy engine; the destination port is the route string nibble of the held packet (10.9.4.4.1)
  wire [10:0] c_dn_addr;
  wire        c_dn_valid, c_dn_df, c_dn_dl, c_dn_wr_en, c_dn_abort, c_dn_want, c_dn_nd;
  wire [95:0] c_dn_hdr;
  wire [10:0] c_dn_len, c_dn_wr_addr;
  wire [2:0]  c_dn_depth;
  wire [7:0]  c_dn_wr_data;
  wire [31:0] n_dn_drop;
  logic [3:0] dn_sel;
  wire        dn_ready = (dn_sel >= 4'd1 && dn_sel <= NDP) ? q_room[dn_sel - 1] : 1'b0;
  wire [3:0]  dn_pls = (dn_sel >= 4'd1 && dn_sel <= NDP) ? d_pls[4 * (dn_sel - 1) +: 4] : 4'd15;
  wire        dn_pw  = (dn_sel >= 4'd1 && dn_sel <= NDP) ? hub_power[dn_sel - 1] && d_en[dn_sel - 1] : 1'b0;
  wire        dn_ping = (u_fw_hdr[4:0] == 5'b00100) && (u_fw_hdr[35:32] == 4'd7);
  // Table 10-3 for a transaction packet routed to a downstream port: U0 and Recovery queue it, U1 / U2 wake the link (a PING is queued, any other packet deferred), the other states discard it
  wire [1:0]  dn_mode = !dn_pw ? 2'd0 : (dn_pls == 4'd0 || dn_pls == 4'd8) ? 2'd1 : (dn_pls == 4'd1 || dn_pls == 4'd2) ? (dn_ping ? 2'd3 : 2'd2) : 2'd0;
  wire        c_dn_wake, c_dn_dfr;
  always @(posedge pclk) if (u_fw_req) dn_sel <= u_fw_port;
  usb3_hub_copy c_down (.pclk(pclk), .fw_req(u_fw_req), .fw_hdr(u_fw_hdr), .fw_len(u_fw_len), .fw_df(u_fw_df), .fw_dl(u_fw_dl), .fw_depth(u_fw_depth), .fw_data(u_fw_data), .fw_addr(u_fw_addr),
    .fw_avail(u_fw_avail), .fw_end(u_fw_end), .fw_err(u_fw_err), .fw_done(u_fw_done),
    .fi_valid(c_dn_valid), .fi_hdr(c_dn_hdr), .fi_len(c_dn_len), .fi_df(c_dn_df), .fi_dl(c_dn_dl), .fi_depth(c_dn_depth), .fi_wr_en(c_dn_wr_en), .fi_wr_addr(c_dn_wr_addr), .fi_wr_data(c_dn_wr_data), .fi_abort(c_dn_abort),
    .fi_ready(dn_ready), .dst_mode(dn_mode), .hub_depth(u_depth), .grant(1'b1), .fault(fault), .want(c_dn_want), .want_nd(c_dn_nd), .wake(c_dn_wake), .dfr(c_dn_dfr), .n_fwd(n_down), .n_drop(n_dn_drop));
  // fault 98: a duplicate of every header packet without payload goes to the next port too (a packet appears on a port it was not routed to, U3-H2)
  wire        c_dp_valid, c_dp_df, c_dp_dl, c_dp_wr_en, c_dp_abort, c_dp_want, c_dp_nd;
  wire [95:0] c_dp_hdr;
  wire [10:0] c_dp_len, c_dp_wr_addr, c_dp_addr;
  wire [2:0]  c_dp_depth;
  wire [7:0]  c_dp_wr_data;
  wire [31:0] c_dp_nf, c_dp_nd2;
  wire [3:0]  dp_sel = (NDP >= 2 && dn_sel >= 4'd1 && dn_sel <= NDP) ? ((dn_sel == NDP) ? 4'd1 : dn_sel + 4'd1) : 4'd0;
  wire        dp_ready = (dp_sel >= 4'd1 && dp_sel <= NDP) ? d_fi_ready[dp_sel - 1] : 1'b0;
  wire        dp_req = u_fw_req && fault == 7'd98 && u_fw_hdr[4:0] == 5'b00100 && NDP >= 2;
  usb3_hub_copy c_dup (.pclk(pclk), .fw_req(dp_req), .fw_hdr(u_fw_hdr), .fw_len(11'd0), .fw_df(u_fw_df), .fw_dl(u_fw_dl), .fw_depth(u_fw_depth), .fw_data(8'd0), .fw_addr(c_dp_addr),
    .fw_avail(11'd0), .fw_end(1'b1), .fw_err(1'b0), .fw_done(),
    .fi_valid(c_dp_valid), .fi_hdr(c_dp_hdr), .fi_len(c_dp_len), .fi_df(c_dp_df), .fi_dl(c_dp_dl), .fi_depth(c_dp_depth), .fi_wr_en(c_dp_wr_en), .fi_wr_addr(c_dp_wr_addr), .fi_wr_data(c_dp_wr_data), .fi_abort(c_dp_abort),
    .fi_ready(dp_ready), .dst_mode(2'd1), .hub_depth(u_depth), .grant(1'b1), .fault(7'd0), .want(c_dp_want), .want_nd(c_dp_nd), .wake(), .dfr(), .n_fwd(c_dp_nf), .n_drop(c_dp_nd2));
  // the header packets the receive queue moved ahead of packets for a blocked port (README 7.48): header-only packets for a port whose Tx queue has room
  generate for (p = 0; p < NDP; p = p + 1) begin : g_dn
    wire dup = c_dp_valid && (dp_sel == p + 1);
    wire ooo = o_v && (o_port == p + 1);
    usb3_hub_txq txq (.pclk(pclk),
      .in_valid(c_dn_valid && (dn_sel == p + 1)), .in_hdr(c_dn_hdr), .in_len(c_dn_len), .in_df(c_dn_df), .in_dl(c_dn_dl), .in_depth(c_dn_depth),
      .in_wr_en(c_dn_wr_en && (dn_sel == p + 1)), .in_wr_addr(c_dn_wr_addr), .in_wr_data(c_dn_wr_data),
      .in_done(u_fw_done && (dn_sel == p + 1)), .in_abort(c_dn_abort && (dn_sel == p + 1)),
      .in2_valid(dup || ooo), .in2_hdr(dup ? c_dp_hdr : o_hdr), .in2_df(dup ? c_dp_df : o_df), .in2_depth(dup ? c_dp_depth : o_depth),
      .room(q_room[p]), .full3(q_full3[p]), .count(q_cnt[4*p +: 4]),
      .o_valid(d_fi_valid[p]), .o_hdr(d_fi_hdr[96*p +: 96]), .o_len(d_fi_len[11*p +: 11]), .o_df(d_fi_df[p]), .o_dl(d_fi_dl[p]), .o_depth(d_fi_depth[3*p +: 3]),
      .o_wr_en(d_fi_wr_en[p]), .o_wr_addr(d_fi_wr_addr[11*p +: 11]), .o_wr_data(d_fi_wr_data[8*p +: 8]), .o_abort(d_fi_abort[p]),
      .o_ready(d_fi_ready[p]), .flush(!(d_pls[4*p +: 4] == 4'd0 || d_pls[4*p +: 4] == 4'd1 || d_pls[4*p +: 4] == 4'd2 || d_pls[4*p +: 4] == 4'd8)), .fault(fault));
    // a packet waits in the Tx queue of a link in U1 / U2: the hub initiates U0 entry at once; fault 99: 1.2 us late (600 clocks, U3-H3)
    logic [9:0] qw_wd;
    initial qw_wd = 10'd0;
    wire q_sleep = (q_cnt[4*p +: 4] != 4'd0 && (d_pls[4*p +: 4] == 4'd1 || d_pls[4*p +: 4] == 4'd2));
    always @(posedge pclk) qw_wd <= q_sleep ? ((qw_wd < 10'd600) ? qw_wd + 10'd1 : qw_wd) : 10'd0;
    assign d_wake[p]       = (c_dn_wake && (dn_sel == p + 1)) || (q_sleep && (fault != 7'd99 || qw_wd >= 10'd600));
  end endgenerate

  // ---- downstream -> upstream: one copy engine per downstream port; the upstream port takes one packet at a time (arbitration among the downstream ports and the hub controller
  // is not specified, 10.9.4.4.3: a non-data header packet goes before a data packet header, otherwise the lowest port first)
  wire [NDP:0]    e_valid, e_df, e_dl, e_wr_en, e_abort, e_want, e_nd;   // index NDP: the deferred copies of the packets for sleeping downstream ports
  wire [96*(NDP+1)-1:0] e_hdr;
  wire [11*(NDP+1)-1:0] e_len, e_wr_addr;
  wire [3*(NDP+1)-1:0]  e_depth;
  wire [8*(NDP+1)-1:0]  e_wr_data;
  wire [32*(NDP+1)-1:0] e_nfwd, e_ndrop;
  wire  [NDP:0] e_done;
  assign e_done[NDP-1:0] = d_fw_done;
  logic [NDP:0] gnt;
  integer gi;
  always @(posedge pclk) begin
    if (gnt != {(NDP+1){1'b0}}) begin
      if ((gnt & e_want) == {(NDP+1){1'b0}}) gnt <= {(NDP+1){1'b0}};
    end else begin
      // pick: non-data first
      // a TP before a data packet, the lowest port first (10.9.4.4.3: "prioritize a non-data header over a data packet header", otherwise not specified)
      for (gi = NDP; gi >= 0; gi = gi - 1) if (e_want[gi] && !e_nd[gi]) gnt <= ({(NDP+1){1'b0}} | (1 << gi));
      for (gi = NDP; gi >= 0; gi = gi - 1) if (e_want[gi] && e_nd[gi]) gnt <= ({(NDP+1){1'b0}} | (1 << gi));
    end
  end
  generate for (p = 0; p < NDP; p = p + 1) begin : g_up
    usb3_hub_copy c_up (.pclk(pclk), .fw_req(d_fw_req[p]), .fw_hdr(d_fw_hdr[96*p +: 96]), .fw_len(d_fw_len[11*p +: 11]), .fw_df(d_fw_df[p]), .fw_dl(d_fw_dl[p]), .fw_depth(d_fw_depth[3*p +: 3]),
      .fw_data(d_fw_data[8*p +: 8]), .fw_addr(d_fw_addr[11*p +: 11]), .fw_avail(d_fw_avail[11*p +: 11]), .fw_end(d_fw_end[p]), .fw_err(d_fw_err[p]), .fw_done(d_fw_done[p]),
      .fi_valid(e_valid[p]), .fi_hdr(e_hdr[96*p +: 96]), .fi_len(e_len[11*p +: 11]), .fi_df(e_df[p]), .fi_dl(e_dl[p]), .fi_depth(e_depth[3*p +: 3]),
      .fi_wr_en(e_wr_en[p]), .fi_wr_addr(e_wr_addr[11*p +: 11]), .fi_wr_data(e_wr_data[8*p +: 8]), .fi_abort(e_abort[p]),
      .fi_ready(qu_room), .dst_mode(2'd1), .hub_depth(u_depth), .grant(gnt[p]), .fault((fault == 7'd97) ? 7'd0 : fault), .want(e_want[p]), .want_nd(e_nd[p]), .wake(), .dfr(), .n_fwd(e_nfwd[32*p +: 32]), .n_drop(e_ndrop[32*p +: 32]));
  end endgenerate
  usb3_hub_copy c_def (.pclk(pclk), .fw_req(u_fw_req && dn_mode == 2'd2), .fw_hdr(u_fw_hdr), .fw_len(11'd0), .fw_df(1'b1), .fw_dl(1'b0), .fw_depth((fault == 7'd103) ? u_depth + 3'd1 : u_depth),   // fault 103: the deferred copy carries the wrong hub depth (U3-H4)
    .fw_data(8'd0), .fw_addr(),
    .fw_avail(11'd0), .fw_end(1'b1), .fw_err(1'b0), .fw_done(e_done[NDP]),
    .fi_valid(e_valid[NDP]), .fi_hdr(e_hdr[96*NDP +: 96]), .fi_len(e_len[11*NDP +: 11]), .fi_df(e_df[NDP]), .fi_dl(e_dl[NDP]), .fi_depth(e_depth[3*NDP +: 3]),
    .fi_wr_en(e_wr_en[NDP]), .fi_wr_addr(e_wr_addr[11*NDP +: 11]), .fi_wr_data(e_wr_data[8*NDP +: 8]), .fi_abort(e_abort[NDP]),
    .fi_ready(qu_room), .dst_mode(2'd1), .hub_depth(u_depth), .grant(gnt[NDP]), .fault(7'd0), .want(e_want[NDP]), .want_nd(e_nd[NDP]), .wake(), .dfr(), .n_fwd(e_nfwd[32*NDP +: 32]), .n_drop(e_ndrop[32*NDP +: 32]));
  // the granted engine drives the upstream port's forwarding inputs
  logic        m_valid, m_df, m_dl, m_wr_en, m_abort, m_done;

  logic [95:0] m_hdr;
  logic [10:0] m_len, m_wr_addr;
  logic [2:0]  m_depth;
  logic [7:0]  m_wr_data;
  integer      mi;
  always @* begin
    m_done = 0; m_valid = 0; m_df = 0; m_dl = 0; m_wr_en = 0; m_abort = 0; m_hdr = 0; m_len = 0; m_wr_addr = 0; m_depth = 0; m_wr_data = 0;
    for (mi = 0; mi <= NDP; mi = mi + 1) if (gnt[mi]) begin
      m_done = e_done[mi]; m_valid = e_valid[mi]; m_df = e_df[mi]; m_dl = e_dl[mi]; m_wr_en = e_wr_en[mi]; m_abort = e_abort[mi];
      m_hdr = e_hdr[96*mi +: 96]; m_len = e_len[11*mi +: 11]; m_wr_addr = e_wr_addr[11*mi +: 11]; m_depth = e_depth[3*mi +: 3]; m_wr_data = e_wr_data[8*mi +: 8];
    end
  end
  usb3_hub_txq txq_up (.pclk(pclk),
    .in_valid(m_valid), .in_hdr(m_hdr), .in_len(m_len), .in_df(m_df), .in_dl(m_dl), .in_depth(m_depth),
    .in_wr_en(m_wr_en), .in_wr_addr(m_wr_addr), .in_wr_data(m_wr_data), .in_done(m_done), .in_abort(m_abort),
    .in2_valid(1'b0), .in2_hdr(96'd0), .in2_df(1'b0), .in2_depth(3'd0),
    .room(qu_room), .full3(), .count(qu_cnt),
    .o_valid(u_fi_valid), .o_hdr(u_fi_hdr), .o_len(u_fi_len), .o_df(u_fi_df), .o_dl(u_fi_dl), .o_depth(u_fi_depth),
    .o_wr_en(u_fi_wr_en), .o_wr_addr(u_fi_wr_addr), .o_wr_data(u_fi_wr_data), .o_abort(u_fi_abort),
    .o_ready(u_fi_ready), .flush(1'b0), .fault(fault));
  integer ni;
  always @* begin n_up = 0; for (ni = 0; ni < NDP; ni = ni + 1) n_up = n_up + e_nfwd[32*ni +: 32]; end
  // a packet waiting for an upstream link that is in U1 / U2: the upstream port initiates the exit (tHubPort2PortExitLat, 10.19)
  assign up_wake = ((|e_want[NDP-1:0]) || qu_cnt != 4'd0) && (u_pls == 4'd1 || u_pls == 4'd2);
endmodule
