// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// LPM (L1) device link controller: the RTL twin of the Rust `LpmDevice` (crates/usb/src/lpm_sim.rs). Interface "defined here"
// (packet level, one tick of TICK_PS per cycle): the bench delivers a decoded packet in the first tick at or after its end, the
// device answers in a later tick, enters L1 (removes its HS termination) 9 us after the ACK, and drives remote-wake K for 60 us.
//   a (bench -> RTL): [0] pkt_v  [4:1] pkt_pid (PID nibble; the SubPID of an extended token)  [5] pkt_ok  [16:6] pkt_field (11-bit token
//                     field: ADDR + ENDP, or bmAttributes)  [17] host_k  [18] host_eor  [19] wake_req  [20] nyet_req
//   b (RTL -> bench): [0] hs_v  [4:1] hs_pid  [5] fs_mode  [6] drive_k  [7] l1
// fault: 1 L1 entry 3 us late (LPM-9), 2 remote wake although bRemoteWake was 0 (LPM-12), 3 device K 30 us (LPM-13),
//        4 ACK to an unsupported link state (LPM-7), 5 handshake 5 ticks late (LPM-8), 6 L1 entry after NYET (LPM-10), 7 NAK (LPM-6).
`timescale 1ps/1ps

module lpm_dev #(
  parameter int TICK_PS = 100000,
  parameter int ADDR = 5
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  localparam int TPU = 1000000 / TICK_PS;          // ticks per microsecond
  localparam int ENTRY_TICKS = 9 * TPU;            // TL1TokenRetry 8 - 10 us
  localparam int RESIDENCY_TICKS = 50 * TPU;       // TL1Residency
  localparam int K_TICKS = 60 * TPU;               // device remote wake K

  localparam logic [3:0] PID_ACK = 4'b0010, PID_NYET = 4'b0110, PID_STALL = 4'b1110, PID_NAK = 4'b1010;

  wire        pkt_v    = a[0];
  wire [3:0]  pkt_pid  = a[4:1];
  wire        pkt_ok   = a[5];
  wire [10:0] pkt_field = a[16:6];
  wire        host_k   = a[17];
  wire        host_eor = a[18];
  wire        wake_req = a[19];
  wire        nyet_req = a[20];

  logic        ext_seen, pending, since_v, fs, l1, rwake, nyet_enter;
  logic [3:0]  pend_pid;
  logic [31:0] pend_wait, since_ack, k_left, nyet_ticks;

  logic [3:0]  resp;
  logic [31:0] entry_at;
  logic        o_hs_v, o_k;
  logic [3:0]  o_pid;
  logic        n_ext_seen, n_pending, n_since_v, n_fs, n_l1, n_rwake, n_nyet_enter;
  logic [3:0]  n_pend_pid;
  logic [31:0] n_pend_wait, n_since_ack, n_k_left, n_nyet_ticks;

  always_comb begin
    n_ext_seen = ext_seen; n_pending = pending; n_since_v = since_v; n_fs = fs; n_l1 = l1; n_rwake = rwake;
    n_nyet_enter = nyet_enter; n_pend_pid = pend_pid; n_pend_wait = pend_wait; n_since_ack = since_ack;
    n_k_left = k_left; n_nyet_ticks = nyet_ticks;
    o_hs_v = 1'b0; o_pid = 4'b0; o_k = 1'b0;
    resp = PID_ACK;
    entry_at = (fault == 4'd1) ? ENTRY_TICKS + 30 : ENTRY_TICKS;

    if (pkt_v && pkt_ok) begin
      if (ext_seen) begin
        n_ext_seen = 1'b0;
        if (pkt_pid == 4'b0011) begin
          if (pkt_field[3:0] != 4'b0001 && fault != 4'd4) resp = PID_STALL;
          else if (nyet_req) resp = PID_NYET;
          else if (fault == 4'd7) resp = PID_NAK;
          else resp = PID_ACK;
          n_pending = 1'b1;
          n_pend_pid = resp;
          n_pend_wait = 32'd1 + ((fault == 4'd5) ? 32'd5 : 32'd0);
          if (resp == PID_ACK) n_rwake = pkt_field[8];
          if (resp == PID_NYET && fault == 4'd6) begin
            n_nyet_enter = 1'b1;
            n_nyet_ticks = 32'd0;
          end
        end
      end else if (pkt_pid == 4'b0000 && pkt_field[6:0] == ADDR[6:0]) begin
        n_ext_seen = 1'b1;
      end
    end

    if (pending) begin
      if (pend_wait > 1) begin
        n_pend_wait = pend_wait - 1;
      end else begin
        o_hs_v = 1'b1;
        o_pid = pend_pid;
        n_pending = 1'b0;
        if (pend_pid == PID_ACK) begin
          n_since_v = 1'b1;
          n_since_ack = 32'd0;
        end
      end
    end else if (since_v) begin
      n_since_ack = since_ack + 1;
      if (since_ack + 1 >= entry_at && !fs) begin
        n_fs = 1'b1;
        n_l1 = 1'b1;
      end
    end else if (nyet_enter) begin
      n_nyet_ticks = nyet_ticks + 1;
      if (nyet_ticks + 1 >= ENTRY_TICKS) begin
        n_fs = 1'b1;
        n_nyet_enter = 1'b0;
      end
    end

    if (l1) begin
      if (k_left == 0 && !host_k && wake_req && (rwake || fault == 4'd2) && (since_v ? since_ack : 32'd0) >= RESIDENCY_TICKS)
        n_k_left = (fault == 4'd3) ? K_TICKS - 30 * TPU : K_TICKS;
      if (host_eor) begin
        n_l1 = 1'b0;
        n_fs = 1'b0;
        n_since_v = 1'b0;
        n_k_left = 32'd0;
      end
    end
    if (n_k_left > 0 && !(l1 && host_eor)) begin
      o_k = 1'b1;
      n_k_left = n_k_left - 1;
    end
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      ext_seen <= 1'b0; pending <= 1'b0; since_v <= 1'b0; fs <= 1'b0; l1 <= 1'b0; rwake <= 1'b0; nyet_enter <= 1'b0;
      pend_pid <= 4'b0; pend_wait <= 32'd0; since_ack <= 32'd0; k_left <= 32'd0; nyet_ticks <= 32'd0;
      b <= 32'd0;
    end else begin
      ext_seen <= n_ext_seen; pending <= n_pending; since_v <= n_since_v; fs <= n_fs; l1 <= n_l1; rwake <= n_rwake;
      nyet_enter <= n_nyet_enter; pend_pid <= n_pend_pid; pend_wait <= n_pend_wait; since_ack <= n_since_ack;
      k_left <= n_k_left; nyet_ticks <= n_nyet_ticks;
      b <= {24'd0, n_l1, o_k, n_fs, o_pid, o_hs_v};
    end
  end
endmodule
