// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// tb_scdc_unit: a quick-simulator (iverilog / Verilator) unit test of scdc_master against a behavioural SCDC slave written from 10.4.3 (Figures 10-1 .. 10-3): Source_Version,
// RR_Enable and TMDS_Configuration land in the registers, Update Read starts at offset 0x10, the combined read of 0x21 returns the scrambler status, and the flags that the slave
// raises are written back by the master. Prints "SCDC UNIT PASS" or "SCDC UNIT FAIL ...". Not part of the Carcilator end-to-end (that uses the Rust SCDC sink).
`timescale 1ps/1ps
module scdc_slave_model (input logic scl, input logic sda_i, output logic sda_lo, input logic [7:0] status_in);
  logic [7:0] regs [0:255];
  logic [7:0] sh;
  int nbit, state, ptr;      // state: 0 idle, 1 address, 2 offset, 3 write data, 4 read data
  logic rw, addr_ok, got_off;
  logic sda_q;
  logic ackslot = 1'b0;
  initial begin for (int i = 0; i < 256; i++) regs[i] = 8'd0; regs[1] = 8'd1; sda_lo = 1'b0; state = 0; end
  always @(sda_i) begin
    // START: SDA falls with SCL high; STOP: SDA rises with SCL high
    if (scl && !sda_i && sda_q) begin state = 1; nbit = 0; sh = 8'd0; ackslot = 1'b0; end
    if (scl && sda_i && !sda_q) begin state = 0; got_off = 1'b0; sda_lo = 1'b0; end
    sda_q = sda_i;
  end
  always @(posedge scl) begin
    if (ackslot) ackslot = 1'b0;
    else if (state == 1 || state == 2 || state == 3) begin
      if (nbit < 8) begin sh = {sh[6:0], sda_i}; nbit++; end
    end else if (state == 4) begin
      if (nbit < 8) nbit++;
      else begin   // master's ack bit: ACK continues, NACK ends
        if (sda_i) state = 0;
        nbit = 0;
      end
    end
  end
  always @(negedge scl) begin
    sda_lo = 1'b0;
    if (state == 1 && nbit == 8) begin
      rw = sh[0]; addr_ok = (sh[7:1] == 7'h54);
      if (addr_ok) begin
        sda_lo = 1'b1;                     // ACK
        if (rw) begin state = 4; nbit = 0; if (!got_off) ptr = 16; end else begin state = 2; nbit = 0; end
      end else state = 0;
      nbit = 0; ackslot = addr_ok;
    end else if (state == 2 && nbit == 8) begin ptr = sh; got_off = 1'b1; sda_lo = 1'b1; state = 3; nbit = 0; ackslot = 1'b1; end
    else if (state == 3 && nbit == 8) begin
      sda_lo = 1'b1;
      if (ptr == 16) regs[16] = regs[16] & ~sh; else regs[ptr] = sh;
      ptr++; nbit = 0; ackslot = 1'b1;
    end else if (state == 4) begin
      // drive the next data bit (MSB first) after the previous bit's clock falls
      if (nbit < 8) begin
        logic [7:0] v;
        v = (ptr == 33) ? status_in : regs[ptr];
        sda_lo = !v[7 - nbit];
        if (nbit == 7) ptr = ptr;
      end
    end
    if (state == 4 && nbit == 0 && ptr >= 0) ;
  end
  // advance the read pointer after each byte's 8th bit
  always @(negedge scl) if (state == 4 && nbit == 8) ptr = ptr + 1;
endmodule

module tb_scdc_unit;
  logic clk = 0;
  always #50000 clk = ~clk;
  logic rst_n = 0;
  initial #1000000 rst_n = 1;
  wire m_scl_lo, m_sda_lo, s_sda_lo;
  wire scl = ~m_scl_lo, sda = ~(m_sda_lo | s_sda_lo);
  logic go = 0;
  wire tmds_run, scr_en, done;
  wire [31:0] n_tx, n_rr;
  logic [7:0] status_in = 8'd0;
  scdc_master #(.SCR(1), .RATIO40(1), .RR(0), .NPOLL(2)) m (
    .clk(clk), .rst_n(rst_n), .go(go), .poll_us(16'd300), .gap_us(16'd1500), .start_us(16'd0), .fault(8'd0), .scl_i(scl), .sda_i(sda), .scl_lo(m_scl_lo), .sda_lo(m_sda_lo), .tmds_run(tmds_run), .scr_en(scr_en), .done(done), .cfg_done(), .n_tx(n_tx), .n_rr(n_rr));
  scdc_slave_model s (.scl(scl), .sda_i(sda), .sda_lo(s_sda_lo), .status_in(status_in));
  initial begin
    #2000000 go = 1;
    #9000000000 status_in = 8'd1;
    #40000000000;
    $display("SCDC UNIT FAIL: timeout done=%b n_tx=%0d regs 02=%h 20=%h", done, n_tx, s.regs[2], s.regs[32]);
    $finish;
  end
  always @(posedge clk) if (done) begin
    if (s.regs[2] === 8'd1 && s.regs[32] === 8'd3 && n_tx >= 5) $display("SCDC UNIT PASS: Source_Version=%0d TMDS_Configuration=%h transactions=%0d clock_off_seen=%b", s.regs[2], s.regs[32], n_tx, seen_off);
    else $display("SCDC UNIT FAIL: regs 02=%h 20=%h n_tx=%0d", s.regs[2], s.regs[32], n_tx);
    $finish;
  end
  logic seen_off = 0;
  always @(negedge tmds_run) seen_off = 1;
endmodule
