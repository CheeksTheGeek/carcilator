// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SSIC Remote Register Access Protocol (SuperSpeed Inter-Chip supplement 1.02, 2.5.2): an RRAP Master and an RRAP Target over a digital interface that is **defined here** (the M-PHY PWM-BURST
// below it is not modelled): one serial line per direction with a valid qualifier, one bit per clock of `clk` (1 MHz: a PWM-G1 class bit rate), a 32-bit packet is 32 consecutive valid bits,
// byte 0 first and bit 0 first within a byte (Figure 2-1 and the bit order of 3.1: the first bit on the line is bit 0 of byte 0, the type field). Packet layout (Figure 2-1, read from the rendered
// figure of page 23): byte 3 bit 7 = P (odd parity over the 32 bits), bits 6..0 reserved; byte 2 = Data; byte 1 = LowerAddr; byte 0 bits 7..4 = UpperAddr, bits 3..2 reserved, bits 1..0 the type
// (00 Write Command, 01 Write Response, 10 Read Command, 11 Read Response); a Write Response has only P and the type, a Read Command no Data, a Read Response only Data.
// +SSICFAULT=n (the Master and the Target read it): 1 the Target's first response has even parity (SSIC-1), 2 a reserved bit set in the Target's responses (SSIC-2), 3 the Target sends its first
// response twice (SSIC-3), 4 the Target drops the response to the third command and the Master retries after 62 ms (SSIC-4), 5 the same but the Master retries after 10 ms (SSIC-5), 6 a read
// of a reserved register returns 5Ah (SSIC-6), 7 the Master's second command has even parity and the Target, rightly, does not answer it (SSIC-1).
`timescale 1ps/1ps

module rrap_target (
  input  logic clk,
  input  logic m2t_v,
  input  logic m2t_d,
  output logic t2m_v,
  output logic t2m_d
);
  integer fault, fv;
  logic [7:0] mem [0:4095];
  logic [31:0] rxw, txw, rsp;
  integer rxn, txn, wait_n, ncmd, nrsp, dly, again;
  logic pending, sending, dropped, bad, rsv;
  logic [3:0] up;
  logic [7:0] lo, dat;
  integer k;

  // Table 2-5: UpperAddr 4H / LowerAddr 05H .. FEH, 5H / 01H .. FFH and 6H .. DH are reserved (writes ignored, reads zero)
  function automatic logic is_rsvd(input logic [3:0] u, input logic [7:0] l);
    begin
      is_rsvd = (u == 4'd4 && l >= 8'd5 && l <= 8'hfe) || (u == 4'd5 && l >= 8'd1) || (u >= 4'd6 && u <= 4'd13);
    end
  endfunction

  function automatic logic [31:0] with_parity(input logic [31:0] w);
    logic [31:0] x;
    begin
      x = w & 32'h7fff_ffff;
      x[31] = ~(^x[30:0]);
      with_parity = x;
    end
  endfunction

  initial begin
    fault = 0;
    if ($value$plusargs("SSICFAULT=%d", fv)) fault = fv;
    for (k = 0; k < 4096; k = k + 1) mem[k] = 8'h00;
    mem[12'h500] = 8'h11;   // PAIR_CAPABILITY (defined here)
    rxw = 0; txw = 0; rxn = 0; txn = 0; wait_n = 0; ncmd = 0; nrsp = 0; dly = 0; again = 0;
    pending = 0; sending = 0; dropped = 0; bad = 0; rsv = 0; up = 0; lo = 0; dat = 0; rsp = 0;
    t2m_v = 0; t2m_d = 0;
  end

  always @(posedge clk) begin
    // receive a packet
    if (m2t_v) begin
      rxw[rxn] = m2t_d;
      rxn = rxn + 1;
      if (rxn == 32) begin
        rxn = 0;
        // a Target sends no response until the Command is fully received with a valid parity (2.5.2)
        if ((^rxw) == 1'b1 && (rxw[1:0] == 2'b00 || rxw[1:0] == 2'b10)) begin
          up = rxw[7:4]; lo = rxw[15:8]; dat = rxw[23:16];
          ncmd = ncmd + 1;
          if (rxw[1:0] == 2'b00) begin
            if (!is_rsvd(up, lo) && up != 4'd14) mem[{up, lo}] = dat;
            rsp = 32'h0000_0001;
          end else begin
            rsp = 32'h0000_0003 | ({24'd0, (is_rsvd(up, lo) ? ((fault == 6) ? 8'h5a : 8'h00) : mem[{up, lo}])} << 16);
          end
          if ((fault == 4 || fault == 5) && ncmd == 3 && !dropped) dropped = 1;
          else begin pending = 1; wait_n = 8; end
        end
      end
    end else rxn = 0;
    // transmit the response
    if (pending && !sending) begin
      if (wait_n > 0) wait_n = wait_n - 1;
      else begin
        pending = 0;
        txw = with_parity(rsp);
        if (fault == 1 && nrsp == 0) txw[31] = ~txw[31];
        if (fault == 2) txw = with_parity(txw | 32'h0000_0100);
        sending = 1; txn = 0;
        nrsp = nrsp + 1;
        if (fault == 3 && nrsp == 1) again = 1;
      end
    end
    if (sending) begin
      t2m_v <= 1'b1; t2m_d <= txw[txn];
      txn = txn + 1;
      if (txn == 32) begin sending = 0; if (again == 1) begin again = 2; pending = 1; wait_n = 20; end end
    end else begin
      t2m_v <= 1'b0; t2m_d <= 1'b0;
    end
  end
endmodule

module rrap_master (
  input  logic clk,
  output logic m2t_v,
  output logic m2t_d,
  input  logic t2m_v,
  input  logic t2m_d,
  output logic done,
  output logic bad
);
  localparam integer NCMD = 8;
  integer fault, fv;
  integer st, idx, txn, rxn, gap, waitc, tmo, retried, passes;
  logic [31:0] w, rxw;
  logic [3:0] up;
  logic [7:0] lo, dat;
  logic [1:0] kind;
  logic want_resp;

  // the program: write / read pairs, reserved registers, the DSP_DISCONNECT register
  task automatic cmd(input integer i);
    begin
      case (i)
        0: begin kind = 2'b00; up = 4'd0; lo = 8'h10; dat = 8'hA5; end
        1: begin kind = 2'b10; up = 4'd0; lo = 8'h10; dat = 8'h00; end
        2: begin kind = 2'b00; up = 4'd1; lo = 8'h20; dat = 8'h3C; end
        3: begin kind = 2'b10; up = 4'd1; lo = 8'h20; dat = 8'h00; end
        4: begin kind = 2'b10; up = 4'd6; lo = 8'h00; dat = 8'h00; end
        5: begin kind = 2'b00; up = 4'd6; lo = 8'h01; dat = 8'hFF; end
        6: begin kind = 2'b10; up = 4'd5; lo = 8'h00; dat = 8'h00; end
        default: begin kind = 2'b00; up = 4'd4; lo = 8'h00; dat = 8'h01; end
      endcase
      w = 32'h0;
      w[1:0] = kind; w[7:4] = up; w[15:8] = lo;
      if (kind == 2'b00) w[23:16] = dat;
      w[31] = ~(^w[30:0]);
    end
  endtask

  function automatic logic [7:0] expect_data(input integer i);
    begin
      case (i)
        1: expect_data = 8'hA5;
        3: expect_data = 8'h3C;
        6: expect_data = 8'h11;
        default: expect_data = 8'h00;
      endcase
    end
  endfunction

  initial begin
    fault = 0;
    if ($value$plusargs("SSICFAULT=%d", fv)) fault = fv;
    st = 0; idx = 0; txn = 0; rxn = 0; gap = 0; waitc = 0; retried = 0; passes = 0;
    tmo = (fault == 5) ? 10000 : 62000;
    w = 0; rxw = 0; up = 0; lo = 0; dat = 0; kind = 0; want_resp = 1;
    m2t_v = 0; m2t_d = 0; done = 0; bad = 0;
  end

  always @(posedge clk) begin
    m2t_v <= 1'b0; m2t_d <= 1'b0;
    case (st)
      0: begin   // gap, then build the command
        gap = gap + 1;
        if (gap >= 30 && !done) begin
          gap = 0;
          cmd(idx);
          want_resp = 1;
          // fault 7: the second command goes out with even parity the first time (no response is due); the Master waits tRRAPInitiatorResponse and sends it again
          if (fault == 7 && idx == 1 && retried == 0) begin w[31] = ~w[31]; want_resp = 0; end
          txn = 0; st = 1;
        end
      end
      1: begin   // transmit
        m2t_v <= 1'b1; m2t_d <= w[txn];
        txn = txn + 1;
        if (txn == 32) begin st = 2; waitc = 0; rxn = 0; end
      end
      3: begin end
      default: begin   // wait for the response or tRRAPInitiatorResponse
        waitc = waitc + 1;
        if (t2m_v) begin
          rxw[rxn] = t2m_d; rxn = rxn + 1;
          if (rxn == 32) begin
            rxn = 0;
            if (rxw[1:0] != ((kind == 2'b00) ? 2'b01 : 2'b11)) bad = 1;
            if (kind == 2'b10 && rxw[23:16] != expect_data(idx)) bad = 1;
            retried = 0; idx = idx + 1; st = 0;
            if (idx == NCMD) begin done <= 1'b1; st = 3; end
          end
        end else rxn = 0;
        if (waitc >= tmo && !t2m_v) begin
          // no response within the time: send the same command again (a fault 7 command with bad parity is simply sent right)
          retried = 1; st = 0; gap = 0;
        end
      end
    endcase
  end
endmodule
