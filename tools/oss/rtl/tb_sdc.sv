// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: mczerski/SD-card-controller (OpenCores WISHBONE SD Card Controller, sdc_controller) as the SD host of our SD card model
// (periph_sd_card, crates/periph-carc) with the protocol checker (periph_sd_mon). The driver is what the design's own u-boot style
// example (sw/example/src/ocsdc.c) does: clock divider, software reset, command / argument registers, command and data interrupt status
// polling, DMA through the controller's WISHBONE master into a bench memory. Flow: CMD0, CMD8, ACMD41 (loop), CMD2, CMD3, CMD7, 1-bit
// block write + read back (CMD24 / CMD17), ACMD6 to 4 bit and the controller's bus-width bit, CMD23 + CMD25 / CMD18 (4 blocks), then CMD24
// at a second address, with every read block compared with what was written.
// Output: "SDC: PASS (<n> blocks checked)" or "SDC: FAIL ...", then "SDC viol <n>" (checker violations, classified by the gate script).
`timescale 1ps/1ps

module tb;
  parameter int HC = 1;
  parameter int DIVIDER = 1;   // SD clock = wb_clk / (2 * (DIVIDER + 1)) = 25 MHz at 100 MHz (transfer mode)
  parameter int DIVIDER_ID = 124; // identification: 100 MHz / (2 * 125) = 400 kHz
  parameter int HOLD_PS = 8000; // host output delay after the SD clock edge (the IO + board of our SD model's time contract)

  logic wb_clk = 1'b0;
  always #5000 wb_clk = ~wb_clk;
  logic wake = 1'b0;
  always #1000 wake = ~wake;
  logic wb_rst = 1'b1;

  // WISHBONE slave (control)
  logic [7:0] s_adr; logic [31:0] s_dat_w; wire [31:0] s_dat_r; logic [3:0] s_sel; logic s_we, s_cyc, s_stb; wire s_ack;
  // WISHBONE master (DMA)
  wire [31:0] m_adr, m_dat_o; wire [3:0] m_sel; wire m_we, m_cyc, m_stb; logic [31:0] m_dat_i; logic m_ack;
  wire [2:0] m_cti; wire [1:0] m_bte;
  wire sd_clk_o, int_cmd, int_data;
  wire [3:0] h_dat_out; wire h_dat_oe, h_cmd_out, h_cmd_oe;
  // board: the controller's pad outputs reach the card HOLD_PS after the SD clock edge
  reg [3:0] h_dat_out_d = 4'hf; reg h_dat_oe_d = 1'b0, h_cmd_out_d = 1'b1, h_cmd_oe_d = 1'b0;
  always @(h_dat_out) h_dat_out_d <= #(HOLD_PS) h_dat_out;
  always @(h_dat_oe) h_dat_oe_d <= #(HOLD_PS) h_dat_oe;
  always @(h_cmd_out) h_cmd_out_d <= #(HOLD_PS) h_cmd_out;
  always @(h_cmd_oe) h_cmd_oe_d <= #(HOLD_PS) h_cmd_oe;
  wire c_cmd_o, c_cmd_oe; wire [3:0] c_dat_o, c_dat_oe;
  wire cmd = (h_cmd_out_d | ~h_cmd_oe_d) & (c_cmd_o | ~c_cmd_oe);
  wire [3:0] dat = (h_dat_out_d | {4{~h_dat_oe_d}}) & (c_dat_o | ~c_dat_oe);
  wire [31:0] viol;

  sdc_controller dut (
    .wb_clk_i(wb_clk), .wb_rst_i(wb_rst), .wb_dat_i(s_dat_w), .wb_dat_o(s_dat_r), .wb_adr_i(s_adr), .wb_sel_i(s_sel), .wb_we_i(s_we),
    .wb_cyc_i(s_cyc), .wb_stb_i(s_stb), .wb_ack_o(s_ack),
    .m_wb_dat_o(m_dat_o), .m_wb_dat_i(m_dat_i), .m_wb_adr_o(m_adr), .m_wb_sel_o(m_sel), .m_wb_we_o(m_we), .m_wb_cyc_o(m_cyc),
    .m_wb_stb_o(m_stb), .m_wb_ack_i(m_ack), .m_wb_cti_o(m_cti), .m_wb_bte_o(m_bte),
    .sd_cmd_dat_i(cmd), .sd_cmd_out_o(h_cmd_out), .sd_cmd_oe_o(h_cmd_oe), .sd_dat_dat_i(dat), .sd_dat_out_o(h_dat_out),
    .sd_dat_oe_o(h_dat_oe), .sd_clk_o_pad(sd_clk_o), .sd_clk_i_pad(wb_clk), .int_cmd(int_cmd), .int_data(int_data));

  periph_sd_card #(.SPI(0), .BUS4(1), .HC(HC), .CRC(0), .FAT(0), .WAKE_PS(2000))
    card (.wake(wake), .clk(sd_clk_o), .cmd(cmd), .dat(dat), .cmd_o(c_cmd_o), .cmd_oe(c_cmd_oe), .dat_o(c_dat_o), .dat_oe(c_dat_oe));
  periph_sd_mon #(.SPI(0), .BUS4(1), .HC(HC), .CRC(0), .FAT(0), .WAKE_PS(2000))
    mon (.wake(wake), .clk(sd_clk_o), .cmd(cmd), .dat(dat), .h_cmd_oe(h_cmd_oe_d), .h_dat_oe({4{h_dat_oe_d}}), .c_cmd_oe(c_cmd_oe),
         .c_dat_oe(c_dat_oe), .viol(viol));

  // +SDC_TRACE_FROM=<ns> +SDC_TRACE_TO=<ns>: the bus bit by bit at each SD clock rising edge in that window
  integer tr_from = -1, tr_to = -1;
  initial begin
    if ($value$plusargs("SDC_TRACE_FROM=%d", tr_from)) begin end
    if ($value$plusargs("SDC_TRACE_TO=%d", tr_to)) begin end
  end
  always @(posedge sd_clk_o) if (tr_from >= 0 && $time >= 64'(tr_from) * 1000 && $time <= 64'(tr_to) * 1000)
    $display("SDC-TRACE t=%0t cmd=%b (h_oe=%b h_o=%b c_oe=%b c_o=%b) dat=%h", $time, cmd, h_cmd_oe_d, h_cmd_out_d, c_cmd_oe, c_cmd_o, dat);

  // +SDC_WBTRACE: every cycle of the controller's DMA master with its FIFO side (en_tx, wb_full, sd_empty) and the bench memory
  always @(posedge wb_clk) if ($test$plusargs("SDC_WBTRACE") && (m_cyc || dut.sd_fifo_filler0.en_tx_i || dut.sd_fifo_filler0.en_rx_i))
    $display("SDC-WB t=%0t cyc=%b stb=%b we=%b ack=%b adr=%h dato=%h dati=%h en_tx=%b en_rx=%b wbfull=%b sdempty=%b", $time, m_cyc, m_stb, m_we, m_ack, m_adr, m_dat_o, m_dat_i,
      dut.sd_fifo_filler0.en_tx_i, dut.sd_fifo_filler0.en_rx_i, dut.sd_fifo_filler0.wb_full_o, dut.sd_fifo_filler0.sd_empty_o);

  // DMA memory (word addressed, 4 KiB); a cycle is acknowledged one clock after it starts
  logic [31:0] mem [0:4095];
  integer dma_rd = 0, dma_wr = 0;
  // the slave takes MEM_WAIT extra clocks per beat (+MEM_WAIT=<n>, default 3): with a slave that acknowledges at once the controller loses the first word(s) of a
  // block it writes to the card (its transmit FIFO is still in reset when they arrive: finding of docs/ref/oss-sdc.md)
  integer mem_wait = 3, wcnt = 0;
  initial if ($value$plusargs("MEM_WAIT=%d", mem_wait)) begin end
  always @(posedge wb_clk) begin
    m_ack <= 1'b0;
    if (m_cyc && m_stb && !m_ack) begin
      if (wcnt >= mem_wait) begin
        wcnt = 0;
        m_ack <= 1'b1;
        if (m_we) begin
          if (m_sel[0]) mem[m_adr[13:2]][7:0]   <= m_dat_o[7:0];
          if (m_sel[1]) mem[m_adr[13:2]][15:8]  <= m_dat_o[15:8];
          if (m_sel[2]) mem[m_adr[13:2]][23:16] <= m_dat_o[23:16];
          if (m_sel[3]) mem[m_adr[13:2]][31:24] <= m_dat_o[31:24];
          dma_wr <= dma_wr + 1;
        end else begin
          m_dat_i <= mem[m_adr[13:2]];
          dma_rd <= dma_rd + 1;
        end
      end else wcnt = wcnt + 1;
    end else wcnt = 0;
  end

  // WISHBONE master tasks
  task automatic wb_write(input [7:0] a, input [31:0] d);
    @(posedge wb_clk); #1; s_adr = a; s_dat_w = d; s_sel = 4'hf; s_we = 1; s_cyc = 1; s_stb = 1;
    @(posedge wb_clk); while (!s_ack) @(posedge wb_clk);
    #1; s_cyc = 0; s_stb = 0; s_we = 0;
  endtask
  task automatic wb_read(input [7:0] a, output [31:0] d);
    @(posedge wb_clk); #1; s_adr = a; s_sel = 4'hf; s_we = 0; s_cyc = 1; s_stb = 1;
    @(posedge wb_clk); while (!s_ack) @(posedge wb_clk);
    d = s_dat_r; #1; s_cyc = 0; s_stb = 0;
  endtask

  integer errors = 0, blocks_ok = 0, cur_div = 0;
  integer STALE_CLKS = 4;
  initial if ($value$plusargs("STALE_CLKS=%d", STALE_CLKS)) begin end
  logic [31:0] resp [0:3];

  // registers of the design (rtl/verilog/sd_defines.h): ocsdc.c
  localparam [7:0] ARGUMENT = 8'h00, COMMAND = 8'h04, RESP0 = 8'h08, CONTROL = 8'h1c, CMD_TIMEOUT = 8'h20, CLOCK_D = 8'h24, RESET = 8'h28,
                   CMD_ISR = 8'h34, CMD_ISER = 8'h38, DATA_ISR = 8'h3c, DATA_ISER = 8'h40, BLKSIZE = 8'h44, BLKCNT = 8'h48, DMA_ADDR = 8'h60,
                   DATA_TIMEOUT = 8'h18;

  // ocsdc_send_cmd: command word = index << 8 | flags (resp 1 = short, 2 = long; busy 4; crc 8; opcode check 16; read 32; write 64)
  task automatic send_cmd(input [5:0] idx, input [31:0] arg, input [1:0] rtype, input busy, input crc, input opc, input [1:0] dir, input [31:0] dma,
                          input [31:0] nblk, output bit ok);
    logic [31:0] st, cw;
    int guard;
    cw = {18'd0, idx, 8'd0};
    cw[1:0] = rtype; cw[2] = busy; cw[3] = crc; cw[4] = opc; cw[6:5] = dir;
    if (dir != 0) begin
      wb_write(DMA_ADDR, dma); wb_write(BLKSIZE, 32'd511); wb_write(BLKCNT, nblk - 1);
    end
    wb_write(COMMAND, cw); wb_write(ARGUMENT, arg);
    ok = 0; guard = 0;
    forever begin
      wb_read(CMD_ISR, st);
      if ($test$plusargs("SDC_DEBUG") && (guard < 3 || guard % 4000 == 0)) $display("SDC-DBG t=%0t cmd %0d poll %0d isr=%h", $time, idx, guard, st);
      if (st[1]) begin $display("SDC: cmd %0d status %h (error)", idx, st); wb_write(CMD_ISR, 0); return; end
      if (st[0]) break;
      if (++guard > 200000) begin $display("SDC: cmd %0d no completion", idx); return; end
    end
    wb_write(CMD_ISR, 0);
    for (int i = 0; i < 4; i++) resp[i] = 0;
    wb_read(RESP0, resp[0]);
    if (rtype == 2'd2) begin wb_read(RESP0 + 8'h04, resp[1]); wb_read(RESP0 + 8'h08, resp[2]); wb_read(RESP0 + 8'h0c, resp[3]); end
    if (dir != 0) begin
      guard = 0;
      forever begin
        wb_read(DATA_ISR, st);
        if (st != 0) break;
        if (++guard > 400000) begin $display("SDC: cmd %0d data never completed", idx); return; end
      end
      wb_write(DATA_ISR, 0);
      if (st != 32'd1) begin $display("SDC: cmd %0d data status %h", idx, st); return; end
    end
    // a command written within one SD clock of the previous command's completion finishes at once with the previous response (the serial host's
    // finish flag is still set, finding F-STALE of docs/ref/oss-sdc.md): the bench waits several SD clocks, as no software of the design's own speed would
    repeat (STALE_CLKS * 2 * (cur_div + 1)) @(posedge wb_clk);
    ok = 1;
  endtask

  logic [15:0] rca;
  bit ok;
  task automatic cmd_nodata(input [5:0] idx, input [31:0] arg, input [1:0] rtype, input busy, input crc, input opc, input string what);
    send_cmd(idx, arg, rtype, busy, crc, opc, 2'd0, 0, 0, ok);
    if (!ok) begin errors++; $display("SDC: FAIL %s", what); end
  endtask

  function automatic [31:0] pat(input integer base, input integer i);
    pat = (base * 32'h9e3779b1) ^ (i * 32'h85ebca6b) ^ {i[15:0], 16'h5a5a};
  endfunction
  task automatic fill(input integer w0, input integer nw, input integer base);
    for (int i = 0; i < nw; i++) mem[w0 + i] = pat(base, i);
  endtask
  task automatic check(input integer w0, input integer nw, input integer base, input string what);
    int bad = 0;
    for (int i = 0; i < nw; i++) if (mem[w0 + i] !== pat(base, i)) begin
      if (bad < 4) $display("SDC: %s word %0d got %h want %h", what, i, mem[w0 + i], pat(base, i));
      bad++;
    end
    if (bad) begin errors++; $display("SDC: FAIL %s (%0d of %0d words differ)", what, bad, nw); end
    else blocks_ok += nw / 128;
  endtask

  initial begin
    s_adr = 0; s_dat_w = 0; s_sel = 0; s_we = 0; s_cyc = 0; s_stb = 0;
    for (int i = 0; i < 4096; i++) mem[i] = 32'hdead0000 + i;
    repeat (8) @(posedge wb_clk);
    wb_rst = 0;
    repeat (4) @(posedge wb_clk);
    // ocsdc_init + ocsdc_set_clock
    wb_write(CMD_TIMEOUT, 32'h7fff); wb_write(DATA_TIMEOUT, 32'hffffff); wb_write(CMD_ISER, 0); wb_write(DATA_ISER, 0);
    wb_write(CMD_ISR, 0); wb_write(DATA_ISR, 0);
    wb_write(RESET, 1); wb_write(CLOCK_D, DIVIDER_ID); wb_write(RESET, 0); cur_div = DIVIDER_ID;
    repeat (20000) @(posedge wb_clk);   // >= 74 SD clocks (at 400 kHz) before CMD0 (SD-PM 4.2.1), and the new divider and the released reset reach the SD clock domain
    cmd_nodata(0, 0, 2'd0, 0, 0, 0, "CMD0");
    if (HC) begin
      cmd_nodata(8, 32'h1aa, 2'd1, 0, 1, 1, "CMD8");
      if (resp[0][11:0] !== 12'h1aa) begin errors++; $display("SDC: FAIL CMD8 R7 %h", resp[0]); end
    end
    for (int i = 0; i < 100; i++) begin
      cmd_nodata(55, 0, 2'd1, 0, 1, 1, "CMD55");
      cmd_nodata(41, HC ? 32'h40ff8000 : 32'h00ff8000, 2'd1, 0, 0, 0, "ACMD41");
      if (resp[0][31]) break;
    end
    if (!resp[0][31]) begin errors++; $display("SDC: FAIL ACMD41 never ready"); end
    cmd_nodata(2, 0, 2'd2, 0, 1, 0, "CMD2");
    cmd_nodata(3, 0, 2'd1, 0, 1, 1, "CMD3");
    rca = resp[0][31:16];
    wb_write(RESET, 1); wb_write(CLOCK_D, DIVIDER); wb_write(RESET, 0); cur_div = DIVIDER;   // ocsdc_set_clock: transfer clock
    repeat (4000) @(posedge wb_clk);
    $display("SDC: RCA %h OCR-ready, CID %h", rca, {resp[0], resp[1]});
    cmd_nodata(7, {rca, 16'd0}, 2'd1, 1, 1, 1, "CMD7");
    // 1-bit single block write + read back
    fill(0, 128, 1);
    send_cmd(24, HC ? 32'd8 : 32'd4096, 2'd1, 0, 1, 1, 2'd2, 32'h0000, 1, ok);
    if (!ok) begin errors++; $display("SDC: FAIL CMD24"); end
    send_cmd(17, HC ? 32'd8 : 32'd4096, 2'd1, 0, 1, 1, 2'd1, 32'h2000, 1, ok);
    if (!ok) begin errors++; $display("SDC: FAIL CMD17"); end
    check(2048, 128, 1, "1-bit block");
    // 4-bit mode: ACMD6, then the controller's bus width bit
    cmd_nodata(55, {rca, 16'd0}, 2'd1, 0, 1, 1, "CMD55");
    cmd_nodata(6, 32'd2, 2'd1, 0, 1, 1, "ACMD6");
    wb_write(CONTROL, 1);
    fill(512, 128, 2);
    send_cmd(24, HC ? 32'd9 : 32'd4608, 2'd1, 0, 1, 1, 2'd2, 32'h0800, 1, ok);
    if (!ok) begin errors++; $display("SDC: FAIL CMD24 4-bit"); end
    send_cmd(17, HC ? 32'd9 : 32'd4608, 2'd1, 0, 1, 1, 2'd1, 32'h2800, 1, ok);
    if (!ok) begin errors++; $display("SDC: FAIL CMD17 4-bit"); end
    check(2560, 128, 2, "4-bit block");
    // multiple blocks with a predefined count (CMD23)
    fill(1024, 512, 3);
    cmd_nodata(23, 32'd4, 2'd1, 0, 1, 1, "CMD23");
    send_cmd(25, HC ? 32'd100 : 32'd51200, 2'd1, 0, 1, 1, 2'd2, 32'h1000, 4, ok);
    if (!ok) begin errors++; $display("SDC: FAIL CMD25"); end
    cmd_nodata(23, 32'd4, 2'd1, 0, 1, 1, "CMD23");
    send_cmd(18, HC ? 32'd100 : 32'd51200, 2'd1, 0, 1, 1, 2'd1, 32'h3000, 4, ok);
    if (!ok) begin errors++; $display("SDC: FAIL CMD18"); end
    check(3072, 512, 3, "4 blocks");
    // the first single block again (still intact after the multi-block write elsewhere)
    send_cmd(17, HC ? 32'd8 : 32'd4096, 2'd1, 0, 1, 1, 2'd1, 32'h3800, 1, ok);
    if (!ok) begin errors++; $display("SDC: FAIL CMD17 again"); end
    check(3584, 128, 1, "first block again");
    #5000000;
    if (errors == 0) $display("SDC: PASS (%0d blocks checked, dma rd=%0d wr=%0d)", blocks_ok, dma_rd, dma_wr);
    else $display("SDC: FAIL (%0d errors)", errors);
    $display("SDC viol %0d", viol);
    $finish;
  end

  initial begin
    #(64'd40000 * 64'd1000000);
    $display("SDC: FAIL watchdog");
    $finish;
  end
endmodule
