// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Retry mechanism of the 256B flits in the reference device (CXL 4.0 6.2.3.1, Table 6-5; PCI Express Base 6.0 4.2.3.4.2.1), written independently of crates/cxl/src/retry256.rs.
// Included into the module body of cxl_dev. Subset: every payload flit (CXL.io, CXL.cachemem, ALMP) carries an EXPLICIT Flit Sequence Number (Replay Command 00b, 1 to 1023,
// rolling over from 1023 to 1); Ack (Replay Command 01b) and Standard Nak (10b) are NOP flits (Flit Type 00b) carrying the sequence number of the last valid flit received
// (1023 when none); a Nak replays all unacknowledged flits. NOT modelled: implicit sequence numbers, Selective Nak, NAK withdrawal, the IDLE handshake phase.
// "Defined here": 16 flits of retry buffer, an Ack after 4 valid flits or 40 idle clocks, REPLAY timer 3000 clocks.
//
// +FAULT knobs: 80 the 12th payload flit skips a sequence number (CXL-XF15), 81 Ack flits carry a sequence number eight flits too early (XF16), 82 a bad flit is never
// answered with a Nak (XF17), 83 a replay starts with the newest flit (XF18), 84 flits are never acknowledged (XF19).

logic [9:0]     p_ntx, p_ackd, p_expect, p_last;
logic [1935:0]  p_rb [0:15];
logic [9:0]     p_rs [0:15];
integer         p_rn, p_repn, p_repi, p_slots, p_ackcnt, p_ackidle, p_npay;
logic           p_nak_sched, p_nak_due, p_acc, p_took, p_hold;

function automatic [9:0] p_next(input [9:0] s);
  p_next = (s >= 10'd1023) ? 10'd1 : s + 10'd1;
endfunction

function automatic integer p_dist(input [9:0] a, input [9:0] b);
  integer d;
  begin
    d = (b >= a) ? (b - a) : (b + 1023 - a);
    p_dist = d % 1023;
  end
endfunction

task automatic p256_reset;
  begin
    p_ntx = 10'd1; p_ackd = 10'd1023; p_expect = 10'd1; p_last = 10'd1023;
    p_rn = 0; p_repn = 0; p_repi = 0; p_slots = 0; p_ackcnt = 0; p_ackidle = 0; p_npay = 0;
    p_nak_sched = 1'b0; p_nak_due = 1'b0; p_acc = 1'b1; p_took = 1'b0; p_hold = 1'b0;
  end
endtask

// a payload flit about to go on the wire in tb[1935:0]: give it the next sequence number and keep it in the retry buffer
task automatic p256_stamp;
  reg [9:0] sq;
  begin
    if (tb[7:6] != 2'b00 && p_rn < 16) begin
      if (fault == 8'd80 && p_npay == 11) p_ntx = p_next(p_ntx);
      sq = p_ntx;
      tb[3:2]  = 2'b00;
      tb[1:0]  = sq[9:8];
      tb[15:8] = sq[7:0];
      p_rb[p_rn] = tb[1935:0];
      p_rs[p_rn] = sq;
      p_rn = p_rn + 1;
      p_ntx = p_next(sq);
      p_npay = p_npay + 1;
    end
  end
endtask

// the unacknowledged flits up to and including `s` are acknowledged
task automatic p256_ack_upto(input [9:0] s);
  integer j, f, k;
  begin
    f = -1;
    for (j = 0; j < p_rn; j = j + 1) if (p_rs[j] == s) f = j;
    if (f >= 0) begin
      for (k = f + 1; k < p_rn; k = k + 1) begin
        p_rb[k - f - 1] = p_rb[k];
        p_rs[k - f - 1] = p_rs[k];
      end
      p_rn = p_rn - f - 1;
      p_ackd = s;
      p_slots = 0;
      if (p_repn > p_rn) p_repn = p_rn;
    end
  end
endtask

task automatic p256_nak;
  begin
    if (!p_nak_sched && fault != 8'd82) begin p_nak_sched = 1'b1; p_nak_due = 1'b1; end
  end
endtask

// a 256B flit arrived (`ok`: valid after the FEC): `acc` = a payload flit in sequence to be processed by the upper layers
task automatic p256_rx(input [1935:0] b, input ok);
  reg [9:0] sq;
  begin
    p_acc = 1'b0;
    sq = {b[1:0], b[15:8]};
    if (!ok) p256_nak();
    else if (b[7:6] == 2'b00 || b[3:2] != 2'b00) begin
      if (b[3:2] == 2'b01) p256_ack_upto(sq);
      else if (b[3:2] == 2'b10 || b[3:2] == 2'b11) begin
        p256_ack_upto(sq);
        if (p_rn > 0 && p_repn == 0) begin p_repn = p_rn; p_repi = 0; p_slots = 0; end
      end
    end else if (sq == p_expect) begin
      p_last = sq; p_expect = p_next(sq); p_nak_sched = 1'b0; p_ackcnt = p_ackcnt + 1; p_ackidle = 0; p_acc = 1'b1;
    end else if (p_dist(sq, p_expect) < 512) begin
      if (p_ackcnt == 0) p_ackcnt = 1;
    end else p256_nak();
  end
endtask

// a NOP flit with Replay Command `cmd` and the last valid sequence number
task automatic p256_nop(input [1:0] cmd);
  reg [9:0] sq;
  integer k;
  begin
    sq = p_last;
    if (fault == 8'd81 && cmd == 2'b01) for (k = 0; k < 8; k = k + 1) sq = (sq <= 10'd1) ? 10'd1023 : sq - 10'd1;
    tb = 1952'd0;
    tb[7:0]  = {2'b00, prior, 1'b0, cmd, sq[9:8]};
    tb[15:8] = sq[7:0];
  end
endtask

function automatic p256_work(input integer dummy);
  p256_work = p_nak_due || p_repn > 0 || (p_rn > 0 && p_slots >= 3000)
           || (fault != 8'd84 && p_ackcnt > 0 && (p_ackcnt >= 4 || p_ackidle >= 40));
endfunction
