// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SD reference host: a behavioural SD host (bit-banging the SD bus pins at 400 kHz and 25 MHz) that initialises a card in SD bus mode or in
// SPI mode, then writes and reads back multiple blocks (CMD25 + CMD12, CMD18 + CMD12) and single blocks (CMD24, CMD17), in 1-bit or 4-bit
// bus mode, SDSC (byte addressed) or SDHC (block addressed, CMD8 + ACMD41 with HCS). It drives CLK, CMD (DI) and DAT[3:0] (DAT0 = DO,
// DAT3 = CS in SPI mode) and compares everything it reads with what it wrote. Written from the SanDisk SD manual rev 1.9 (command formats
// 4.1, data blocks 4.4.2, CRC 4.6, SPI 5.x), the same document the periph::sd checker implements.
//
// Timing convention (docs/ref/sd/README.md): both sides launch on the rising clock edge and sample on the next one; this host launches
// SKEW_PS after the edge and samples at the edge.
//
// Faults (`fault` input; the testbench connects +FAULT=n), each must be caught by exactly the named checker rule:
//   1 SD-C1   command transmitter bit 0 (the CMD13 after the first write)      2 SD-C2  command end bit 0 (same command)
//   3 SD-C5   next command 1 clock early after a response                       4 SD-D3  bad CRC16 in the second block of the first write
//   5 SD-D2   end bit 0 of the first block of the first write                   6 SD-D6  data starts 1 clock after the response of CMD25
//   7 SD-T2   outputs change 2 ns after the clock edge (tIH)                    8 SD-T7  25 MHz clock with a 30 ns period
//   9 SDP-C1  SPI command byte 1 with bit 6 = 0 (CMD13)                          10 SDP-C3 SPI command with a wrong CRC7 and CRC protection on (CMD13)
//  11 SDP-D5  SPI single block write started with the multiple block token      12 SDP-D4 SPI write token with no byte after the R1 (NWR)
`timescale 1ps/1ps

module sd_host_ref #(
  parameter int SPI = 0,
  parameter int BUS4 = 0,
  parameter int HC = 0,
  parameter int CRC_ON = 0,       // SPI: CMD59 turns CRC protection on
  parameter int NBLK = 4,
  parameter int BASE = 100,
  parameter longint HALF_PS = 20000,
  parameter longint IDENT_HALF_PS = 1250000,
  parameter longint SKEW_PS = 8000,
  parameter longint START_PS = 1000000
) (
  output reg sd_clk,
  output reg cmd_o,
  output reg cmd_oe,
  output reg [3:0] dat_o,
  output reg [3:0] dat_oe,
  input wire cmd_i,
  input wire [3:0] dat_i,
  input wire [7:0] fault,
  output reg done,
  output reg fail
);
  localparam [31:0] OCR_WINDOW = 32'h00ff8000;

  // ------------------------------------------------------------------------------------------------------------ state
  longint half;
  longint skew;
  reg spi;       // the host talks SPI (after CMD0 with CS low)
  reg bus4;
  reg hc;
  reg cs;        // SPI chip select level (1 = deselected)
  reg [15:0] rca;
  reg cin;
  reg [3:0] din;
  reg [47:0] r48;
  reg [135:0] r136;
  reg r_to;       // the last response timed out
  reg r_crc_ok;
  reg [7:0] sp_r1;
  reg [31:0] sp_arg;
  reg [7:0] sp_rx;
  reg fault_fired;
  integer errs;
  integer cmd_no;
  integer i, j, k, n;
  reg [7:0] wbuf [0:2047];
  reg [7:0] rbuf [0:2047];
  reg [7:0] blk [0:511];
  reg [15:0] crc_l [0:3];
  reg crc_ok_all;
  reg to_flag;
  reg armed;      // the data phase has started: faults may fire
  reg wr_acc;

  // ------------------------------------------------------------------------------------------------------------ CRC
  function automatic [6:0] crc7_step(input [6:0] c, input b);
    reg fb;
    begin
      fb = c[6] ^ b;
      crc7_step = {c[5:0], 1'b0} ^ (fb ? 7'h09 : 7'h00);
    end
  endfunction

  function automatic [15:0] crc16_step(input [15:0] c, input b);
    reg fb;
    begin
      fb = c[15] ^ b;
      crc16_step = {c[14:0], 1'b0} ^ (fb ? 16'h1021 : 16'h0000);
    end
  endfunction

  // CRC7 over the 40 content bits {start, tx, index, argument}
  function automatic [6:0] crc7_of(input [39:0] v);
    reg [6:0] c;
    integer q;
    begin
      c = 7'd0;
      for (q = 39; q >= 0; q = q - 1) c = crc7_step(c, v[q]);
      crc7_of = c;
    end
  endfunction

  // ------------------------------------------------------------------------------------------------------------ bus
  // One clock: the lines are driven now (SKEW after the previous rising edge), the falling and the next rising edge follow, the card's
  // outputs are sampled at the rising edge.
  task cyc(input coe, input c, input [3:0] doe, input [3:0] d);
    begin
      cmd_oe = coe;
      cmd_o = c;
      dat_oe = doe;
      dat_o = d;
      #(half - skew) sd_clk = 1'b0;
      #(half) sd_clk = 1'b1;
      cin = cmd_i;
      din = dat_i;
      #(skew);
    end
  endtask

  task idle(input integer cnt);
    integer q;
    begin
      for (q = 0; q < cnt; q = q + 1) cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
    end
  endtask

  // ---------------------------------------------------------------------------------------------------------- SD bus mode
  task sd_cmd(input [5:0] idx, input [31:0] arg, input integer rsp_bits, input integer post);
    reg [47:0] f;
    reg [6:0] cr;
    integer q, w;
    begin
      cr = crc7_of({2'b01, idx, arg});
      f = {2'b01, idx, arg, cr, 1'b1};
      if (fault == 8'd1 && !fault_fired && idx == 6'd13 && armed) begin f[46] = 1'b0; fault_fired = 1'b1; end
      if (fault == 8'd2 && !fault_fired && idx == 6'd13 && armed) begin f[0] = 1'b0; fault_fired = 1'b1; end
      for (q = 47; q >= 0; q = q - 1) cyc(1'b1, f[q], 4'b0000, 4'b0000);
      cmd_no = cmd_no + 1;
      r_to = 1'b0;
      r_crc_ok = 1'b1;
      if (rsp_bits == 0) begin
        idle(post);
      end else begin
        // wait for the start bit
        w = 0;
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        while (cin == 1'b1 && w < 80) begin
          cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
          w = w + 1;
        end
        if (cin == 1'b1) begin
          r_to = 1'b1;
          idle(post);
        end else begin
          r136 = 136'd0;
          r136[0] = 1'b0;
          for (q = 1; q < rsp_bits; q = q + 1) begin
            cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
            r136 = {r136[134:0], cin};
          end
          // r136[rsp_bits-1:0] holds the response, start bit first (msb)
          if (rsp_bits == 48) begin
            r48 = r136[47:0];
            // R3 has no CRC (index field 111111 and CRC 1111111)
            if (r48[45:40] != 6'h3f) begin
              r_crc_ok = (crc7_of(r48[47:8]) == r48[7:1]) && r48[0];
            end
          end
          if (fault == 8'd3 && !fault_fired && armed && idx == 6'd13) begin
            fault_fired = 1'b1;
            idle(7);
          end else begin
            idle(post);
          end
        end
      end
    end
  endtask

  // wait for the end of the busy signal on DAT0 (R1b, programming)
  task sd_busy;
    integer q;
    begin
      q = 0;
      while (din[0] == 1'b0 && q < 3000000) begin
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        q = q + 1;
      end
      if (q >= 3000000) begin errs = errs + 1; to_flag = 1'b1; end
    end
  endtask

  task sd_r1b_cmd(input [5:0] idx, input [31:0] arg);
    integer q, w;
    reg [47:0] f;
    reg [6:0] cr;
    begin
      // like sd_cmd, but the busy period follows the response end bit: no idle clocks in between
      cr = crc7_of({2'b01, idx, arg});
      f = {2'b01, idx, arg, cr, 1'b1};
      for (q = 47; q >= 0; q = q - 1) cyc(1'b1, f[q], 4'b0000, 4'b0000);
      cmd_no = cmd_no + 1;
      w = 0;
      cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
      while (cin == 1'b1 && w < 80) begin
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        w = w + 1;
      end
      r_to = (cin == 1'b1);
      if (!r_to) begin
        r48 = 48'd0;
        for (q = 1; q < 48; q = q + 1) begin
          cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
          r48 = {r48[46:0], cin};
        end
        r48[47] = 1'b0;
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        sd_busy;
        idle(8);
      end else begin
        errs = errs + 1;
        idle(8);
      end
    end
  endtask

  // read one data block from the card (SD bus mode), `crc_ok_all` is cleared on a CRC error
  task sd_rd_block(input integer base_idx);
    integer q, w, nib_cnt;
    reg [3:0] nb;
    reg [15:0] rc [0:3];
    reg [15:0] cc [0:3];
    begin
      w = 0;
      while (din[0] == 1'b1 && w < 200000) begin
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        w = w + 1;
      end
      if (din[0] == 1'b1) begin
        errs = errs + 1;
        to_flag = 1'b1;
      end else begin
        for (q = 0; q < 4; q = q + 1) begin cc[q] = 16'd0; rc[q] = 16'd0; end
        if (bus4) begin
          for (q = 0; q < 1024; q = q + 1) begin
            cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
            nb = din;
            for (j = 0; j < 4; j = j + 1) cc[j] = crc16_step(cc[j], nb[j]);
            if (q % 2 == 0) rbuf[base_idx + q / 2][7:4] = nb;
            else rbuf[base_idx + q / 2][3:0] = nb;
          end
          for (q = 0; q < 16; q = q + 1) begin
            cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
            for (j = 0; j < 4; j = j + 1) rc[j] = {rc[j][14:0], din[j]};
          end
          for (j = 0; j < 4; j = j + 1) if (rc[j] != cc[j]) crc_ok_all = 1'b0;
        end else begin
          for (q = 0; q < 4096; q = q + 1) begin
            cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
            cc[0] = crc16_step(cc[0], din[0]);
            rbuf[base_idx + q / 8][7 - (q % 8)] = din[0];
          end
          for (q = 0; q < 16; q = q + 1) begin
            cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
            rc[0] = {rc[0][14:0], din[0]};
          end
          if (rc[0] != cc[0]) crc_ok_all = 1'b0;
        end
        // end bit
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        if (din[0] != 1'b1) crc_ok_all = 1'b0;
      end
    end
  endtask

  // write one data block (SD bus mode) from wbuf[base_idx ..]; bad_crc / bad_end are fault hooks
  task sd_wr_block(input integer base_idx, input bad_crc, input bad_end);
    integer q, w;
    reg [3:0] nb;
    reg [15:0] cc [0:3];
    reg [3:0] oe;
    reg [3:0] v;
    begin
      oe = bus4 ? 4'b1111 : 4'b0001;
      for (q = 0; q < 4; q = q + 1) cc[q] = 16'd0;
      // start bit
      cyc(1'b0, 1'b1, oe, 4'b0000);
      if (bus4) begin
        for (q = 0; q < 1024; q = q + 1) begin
          nb = (q % 2 == 0) ? wbuf[base_idx + q / 2][7:4] : wbuf[base_idx + q / 2][3:0];
          for (j = 0; j < 4; j = j + 1) cc[j] = crc16_step(cc[j], nb[j]);
          cyc(1'b0, 1'b1, oe, nb);
        end
        if (bad_crc) cc[0] = ~cc[0];
        for (q = 15; q >= 0; q = q - 1) begin
          for (j = 0; j < 4; j = j + 1) v[j] = cc[j][q];
          cyc(1'b0, 1'b1, oe, v);
        end
        cyc(1'b0, 1'b1, oe, bad_end ? 4'b0000 : 4'b1111);
      end else begin
        for (q = 0; q < 4096; q = q + 1) begin
          cc[0] = crc16_step(cc[0], wbuf[base_idx + q / 8][7 - (q % 8)]);
          cyc(1'b0, 1'b1, oe, {3'b000, wbuf[base_idx + q / 8][7 - (q % 8)]});
        end
        if (bad_crc) cc[0] = ~cc[0];
        for (q = 15; q >= 0; q = q - 1) cyc(1'b0, 1'b1, oe, {3'b000, cc[0][q]});
        cyc(1'b0, 1'b1, oe, bad_end ? 4'b0000 : 4'b0001);
      end
      // release the lines; the CRC status token follows two clocks after the end bit
      w = 0;
      cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
      while (din[0] == 1'b1 && w < 40) begin
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        w = w + 1;
      end
      if (din[0] == 1'b1) begin
        errs = errs + 1;
        to_flag = 1'b1;
      end else begin
        // 3 status bits then the end bit
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        k = {29'd0, din[0]} << 2;
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        k = k | ({29'd0, din[0]} << 1);
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        k = k | {29'd0, din[0]};
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        wr_acc = (k == 2);
        if (k != 2 && !bad_crc) errs = errs + 1;
        // busy
        cyc(1'b0, 1'b1, 4'b0000, 4'b0000);
        sd_busy;
      end
    end
  endtask

  // ------------------------------------------------------------------------------------------------------------- SPI mode
  task sp_byte(input [7:0] tx);
    integer q;
    begin
      sp_rx = 8'd0;
      for (q = 7; q >= 0; q = q - 1) begin
        cyc(1'b1, tx[q], 4'b1000, {cs, 3'b000});
        sp_rx = {sp_rx[6:0], din[0]};
      end
    end
  endtask

  task sp_trailing;
    begin
      cs = 1'b1;
      for (n = 0; n < 8; n = n + 1) cyc(1'b1, 1'b1, 4'b1000, 4'b1000);
    end
  endtask

  // a command: the 6 command bytes, the R1 (and `extra` more bytes); chip select stays low
  task sp_cmd(input [5:0] idx, input [31:0] arg, input integer extra);
    reg [47:0] f;
    reg [6:0] cr;
    integer q, w;
    begin
      cr = crc7_of({2'b01, idx, arg});
      if (fault == 8'd10 && !fault_fired && idx == 6'd13 && armed) begin cr = ~cr; fault_fired = 1'b1; end
      f = {2'b01, idx, arg, cr, 1'b1};
      if (fault == 8'd9 && !fault_fired && idx == 6'd13 && armed) begin f[46] = 1'b0; fault_fired = 1'b1; end
      cs = 1'b0;
      for (q = 5; q >= 0; q = q - 1) sp_byte(f[q * 8 +: 8]);
      cmd_no = cmd_no + 1;
      w = 0;
      sp_byte(8'hff);
      while (sp_rx == 8'hff && w < 16) begin
        sp_byte(8'hff);
        w = w + 1;
      end
      sp_r1 = sp_rx;
      r_to = (sp_rx == 8'hff);
      sp_arg = 32'd0;
      for (q = 0; q < extra; q = q + 1) begin
        sp_byte(8'hff);
        sp_arg = {sp_arg[23:0], sp_rx};
      end
    end
  endtask

  task sp_finish;
    begin
      sp_trailing;
    end
  endtask

  task sp_busy;
    integer q;
    begin
      q = 0;
      sp_byte(8'hff);
      while (sp_rx == 8'h00 && q < 200000) begin
        sp_byte(8'hff);
        q = q + 1;
      end
      if (q >= 200000) begin errs = errs + 1; to_flag = 1'b1; end
    end
  endtask

  task sp_rd_block(input integer base_idx);
    integer q, w;
    reg [15:0] cc;
    reg [15:0] rc;
    begin
      w = 0;
      sp_byte(8'hff);
      while (sp_rx == 8'hff && w < 100000) begin
        sp_byte(8'hff);
        w = w + 1;
      end
      if (sp_rx != 8'hfe) begin
        errs = errs + 1;
        to_flag = 1'b1;
      end else begin
        cc = 16'd0;
        for (q = 0; q < 512; q = q + 1) begin
          sp_byte(8'hff);
          rbuf[base_idx + q] = sp_rx;
          for (j = 7; j >= 0; j = j - 1) cc = crc16_step(cc, sp_rx[j]);
        end
        sp_byte(8'hff);
        rc[15:8] = sp_rx;
        sp_byte(8'hff);
        rc[7:0] = sp_rx;
        if (rc != cc) crc_ok_all = 1'b0;
      end
    end
  endtask

  // a block with its token; the data response and the busy period follow
  task sp_wr_block(input integer base_idx, input [7:0] tok);
    integer q, w;
    reg [15:0] cc;
    begin
      cc = 16'd0;
      sp_byte(tok);
      for (q = 0; q < 512; q = q + 1) begin
        sp_byte(wbuf[base_idx + q]);
        for (j = 7; j >= 0; j = j - 1) cc = crc16_step(cc, wbuf[base_idx + q][j]);
      end
      sp_byte(cc[15:8]);
      sp_byte(cc[7:0]);
      w = 0;
      sp_byte(8'hff);
      while (sp_rx == 8'hff && w < 16) begin
        sp_byte(8'hff);
        w = w + 1;
      end
      if (sp_rx[4:0] != 5'b00101) begin errs = errs + 1; end
      sp_busy;
    end
  endtask

  // ----------------------------------------------------------------------------------------------------------- sequences
  function automatic [31:0] addr(input integer blk_no);
    addr = hc ? blk_no : blk_no * 512;
  endfunction

  task init_sd;
    integer q, w;
    reg v2;
    reg ready;
    begin
      idle(80);
      sd_cmd(6'd0, 32'd0, 0, 8);
      v2 = 1'b0;
      if (HC != 0) begin
        sd_cmd(6'd8, 32'h000001aa, 48, 8);
        v2 = !r_to && r48[19:8] == 12'h1aa;
        if (!v2) errs = errs + 1;
      end
      ready = 1'b0;
      w = 0;
      while (!ready && w < 200) begin
        sd_cmd(6'd55, 32'd0, 48, 8);
        sd_cmd(6'd41, OCR_WINDOW | ((HC != 0) ? 32'h40000000 : 32'd0), 48, 8);
        ready = !r_to && r48[39];
        w = w + 1;
      end
      if (!ready) begin errs = errs + 1; to_flag = 1'b1; end
      hc = ready && r48[38];
      sd_cmd(6'd2, 32'd0, 136, 8);
      if (r_to) errs = errs + 1;
      sd_cmd(6'd3, 32'd0, 48, 8);
      rca = r48[39:24];
      if (r_to || rca == 16'd0 || !r_crc_ok) errs = errs + 1;
      sd_cmd(6'd9, {rca, 16'd0}, 136, 8);
      if (r_to) errs = errs + 1;
      half = HALF_PS;
      if (fault == 8'd8) half = 15000;
      if (fault == 8'd7) skew = 2000;
      sd_r1b_cmd(6'd7, {rca, 16'd0});
      if (BUS4 != 0) begin
        sd_cmd(6'd55, {rca, 16'd0}, 48, 8);
        sd_cmd(6'd6, 32'd2, 48, 8);
        bus4 = 1'b1;
      end
      if (!hc) begin
        sd_cmd(6'd16, 32'd512, 48, 8);
        if (r_to) errs = errs + 1;
      end
    end
  endtask

  task init_spi;
    integer w;
    reg ready;
    begin
      idle(80);
      // CMD0 with chip select low selects SPI mode
      cs = 1'b0;
      spi = 1'b1;
      sp_cmd(6'd0, 32'd0, 0);
      if (sp_r1 != 8'h01) errs = errs + 1;
      sp_finish;
      if (HC != 0) begin
        sp_cmd(6'd8, 32'h000001aa, 4);
        if (r_to || sp_arg[11:0] != 12'h1aa) errs = errs + 1;
        sp_finish;
      end
      ready = 1'b0;
      w = 0;
      while (!ready && w < 200) begin
        sp_cmd(6'd55, 32'd0, 0);
        sp_finish;
        sp_cmd(6'd41, OCR_WINDOW | ((HC != 0) ? 32'h40000000 : 32'd0), 0);
        ready = (sp_r1 == 8'h00);
        sp_finish;
        w = w + 1;
      end
      if (!ready) begin errs = errs + 1; to_flag = 1'b1; end
      sp_cmd(6'd58, 32'd0, 4);
      hc = sp_arg[30];
      if (!sp_arg[31]) errs = errs + 1;
      sp_finish;
      if (CRC_ON != 0) begin
        sp_cmd(6'd59, 32'd1, 0);
        sp_finish;
      end
      half = HALF_PS;
      if (fault == 8'd8) half = 15000;
      if (fault == 8'd7) skew = 2000;
      if (!hc) begin
        sp_cmd(6'd16, 32'd512, 0);
        sp_finish;
      end
    end
  endtask

  task compare(input integer base_idx, input integer nbytes);
    integer q, bad;
    begin
      bad = 0;
      for (q = 0; q < nbytes; q = q + 1) if (rbuf[base_idx + q] !== wbuf[base_idx + q]) bad = bad + 1;
      if (bad != 0) errs = errs + 1;
    end
  endtask

  task data_sd;
    integer b;
    reg ok;
    begin
      armed = 1'b1;
      // multiple block write, CMD25 .. CMD12
      sd_cmd(6'd25, addr(BASE), 48, (fault == 8'd6) ? 1 : 2);
      wr_acc = 1'b1;
      for (b = 0; b < NBLK; b = b + 1) begin
        if (wr_acc) sd_wr_block(b * 512, (fault == 8'd4 && b == 1), (fault == 8'd5 && b == 0));
      end
      idle(8);
      sd_r1b_cmd(6'd12, 32'd0);
      sd_cmd(6'd13, {rca, 16'd0}, 48, 8);
      // multiple block read, CMD18 .. CMD12
      crc_ok_all = 1'b1;
      sd_cmd(6'd18, addr(BASE), 48, 0);
      for (b = 0; b < NBLK; b = b + 1) sd_rd_block(b * 512);
      idle(8);
      sd_r1b_cmd(6'd12, 32'd0);
      if (!crc_ok_all) errs = errs + 1;
      if (fault == 8'd0) compare(0, NBLK * 512);
      // single block write and read back
      for (i = 0; i < 512; i = i + 1) wbuf[i] = wbuf[i] ^ 8'h5a;
      sd_cmd(6'd24, addr(BASE + 10), 48, 2);
      sd_wr_block(0, 1'b0, 1'b0);
      idle(8);
      for (i = 0; i < 512; i = i + 1) rbuf[i] = 8'h00;
      crc_ok_all = 1'b1;
      sd_cmd(6'd17, addr(BASE + 10), 48, 0);
      sd_rd_block(0);
      idle(8);
      if (!crc_ok_all) errs = errs + 1;
      if (fault == 8'd0) compare(0, 512);
      sd_cmd(6'd13, {rca, 16'd0}, 48, 8);
      ok = !r_to && (r48[20:17] == 4'd4);
      if (!ok) errs = errs + 1;
    end
  endtask

  task data_spi;
    integer b;
    begin
      // multiple block write: CMD25, tokens FCh, stop tran token FDh
      armed = 1'b1;
      sp_cmd(6'd25, addr(BASE), 0);
      if (sp_r1 != 8'h00) errs = errs + 1;
      if (fault != 8'd12) sp_byte(8'hff);
      for (b = 0; b < NBLK; b = b + 1) sp_wr_block(b * 512, 8'hfc);
      sp_byte(8'hfd);
      sp_byte(8'hff);
      sp_byte(8'hff);
      sp_busy;
      sp_finish;
      sp_cmd(6'd13, 32'd0, 1);
      if (r_to || sp_r1 != 8'h00) errs = errs + 1;
      sp_finish;
      // multiple block read, CMD18 .. CMD12
      crc_ok_all = 1'b1;
      sp_cmd(6'd18, addr(BASE), 0);
      if (sp_r1 != 8'h00) errs = errs + 1;
      for (b = 0; b < NBLK; b = b + 1) sp_rd_block(b * 512);
      sp_finish;
      sp_cmd(6'd12, 32'd0, 0);
      sp_busy;
      sp_finish;
      if (!crc_ok_all) errs = errs + 1;
      if (fault == 8'd0) compare(0, NBLK * 512);
      // single block write and read back
      for (i = 0; i < 512; i = i + 1) wbuf[i] = wbuf[i] ^ 8'h5a;
      sp_cmd(6'd24, addr(BASE + 10), 0);
      if (sp_r1 != 8'h00) errs = errs + 1;
      sp_byte(8'hff);
      sp_wr_block(0, (fault == 8'd11) ? 8'hfc : 8'hfe);
      sp_finish;
      for (i = 0; i < 512; i = i + 1) rbuf[i] = 8'h00;
      crc_ok_all = 1'b1;
      sp_cmd(6'd17, addr(BASE + 10), 0);
      if (sp_r1 != 8'h00) errs = errs + 1;
      sp_rd_block(0);
      sp_finish;
      if (!crc_ok_all) errs = errs + 1;
      if (fault == 8'd0) compare(0, 512);
      sp_cmd(6'd13, 32'd0, 1);
      if (r_to || sp_r1 != 8'h00) errs = errs + 1;
      sp_finish;
    end
  endtask

  initial begin
    sd_clk = 1'b0;
    cmd_o = 1'b1;
    cmd_oe = 1'b0;
    dat_o = 4'hf;
    dat_oe = 4'h0;
    done = 1'b0;
    fail = 1'b0;
    half = IDENT_HALF_PS;
    skew = SKEW_PS;
    spi = 1'b0;
    bus4 = 1'b0;
    hc = 1'b0;
    cs = 1'b1;
    rca = 16'd0;
    errs = 0;
    cmd_no = 0;
    fault_fired = 1'b0;
    armed = 1'b0;
    wr_acc = 1'b1;
    crc_ok_all = 1'b1;
    to_flag = 1'b0;
    cin = 1'b1;
    din = 4'hf;
    for (i = 0; i < NBLK * 512; i = i + 1) wbuf[i] = i * 7 + (i >> 8) * 13 + 3;
    for (i = 0; i < NBLK * 512; i = i + 1) rbuf[i] = 8'h00;
    #(START_PS) sd_clk = 1'b1;
    #(skew);
    if (SPI != 0) begin
      init_spi;
      if (errs == 0 && !to_flag) data_spi;
    end else begin
      init_sd;
      if (errs == 0 && !to_flag) data_sd;
    end
    idle(16);
    fail = (errs != 0);
    done = 1'b1;
    $display("SD SV HOST: finished, errors=%0d", errs);
  end
endmodule
