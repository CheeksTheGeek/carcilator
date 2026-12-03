// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: ZipCPU/sdspi (rtl/spi/sdspi.v, the SPI-mode SD card controller with a WISHBONE slave and two 128-word FIFOs) as the host of our
// SD card model in SPI mode (periph_sd_card with SPI=1: CMD = DI = MOSI, DAT0 = DO = MISO, DAT3 = CS_n) with the protocol checker
// (periph_sd_mon). The driver is the design's own C driver sw/sdspidrv.c ported to WISHBONE tasks: SETAUX at 400 kHz, CMD0, CMD8,
// ACMD41 loop, CMD58, then SETAUX at 25 MHz, CMD24 / CMD17 of 8 sectors each with a different pattern, read back and compared.
// Output: "SDSPI: PASS (<n> sectors checked)" or "SDSPI: FAIL ...", then "SDSPI viol <n>".
`timescale 1ps/1ps

module tb;
  parameter int HC = 1;
  parameter int NSEC = 8;
  parameter int HOLD_PS = 8000;  // IO + board delay of the host's SCK-referenced outputs (the card model's time contract)

  logic clk = 1'b0;
  always #5000 clk = ~clk;
  logic wake = 1'b0;
  always #1000 wake = ~wake;

  logic cyc = 0, stb = 0, we = 0; logic [1:0] adr = 0; logic [31:0] dwr = 0; logic [3:0] sel = 4'hf;
  wire stall, ack, cs_n, sck, mosi, miso, intr; wire [31:0] drd, dbg;
  reg cs_n_d = 1'b1, mosi_d = 1'b1;
  always @(cs_n) cs_n_d <= #(HOLD_PS) cs_n;
  always @(mosi) mosi_d <= #(HOLD_PS) mosi;
  wire c_cmd_o, c_cmd_oe; wire [3:0] c_dat_o, c_dat_oe;
  wire [31:0] viol;
  assign miso = c_dat_oe[0] ? c_dat_o[0] : 1'b1;

  sdspi dut (.i_clk(clk), .i_sd_reset(1'b0), .i_wb_cyc(cyc), .i_wb_stb(stb), .i_wb_we(we), .i_wb_addr(adr), .i_wb_data(dwr), .i_wb_sel(sel),
             .o_wb_stall(stall), .o_wb_ack(ack), .o_wb_data(drd), .o_cs_n(cs_n), .o_sck(sck), .o_mosi(mosi), .i_miso(miso),
             .i_card_detect(1'b1), .o_int(intr), .i_bus_grant(1'b1), .o_debug(dbg));

  wire [3:0] dat = {cs_n_d, 1'b1, 1'b1, miso};
  periph_sd_card #(.SPI(1), .BUS4(0), .HC(HC), .CRC(0), .FAT(0), .WAKE_PS(2000))
    card (.wake(wake), .clk(sck), .cmd(mosi_d), .dat(dat), .cmd_o(c_cmd_o), .cmd_oe(c_cmd_oe), .dat_o(c_dat_o), .dat_oe(c_dat_oe));
  periph_sd_mon #(.SPI(1), .BUS4(0), .HC(HC), .CRC(0), .FAT(0), .WAKE_PS(2000))
    mon (.wake(wake), .clk(sck), .cmd(mosi_d), .dat(dat), .h_cmd_oe(1'b1), .h_dat_oe(4'b1000), .c_cmd_oe(c_cmd_oe), .c_dat_oe(c_dat_oe),
         .viol(viol));

  // WISHBONE master (pipelined: one request, wait for the acknowledge)
  task automatic wr(input [1:0] a, input [31:0] d);
    @(posedge clk); #1; while (stall) begin @(posedge clk); #1; end
    cyc = 1; stb = 1; we = 1; adr = a; dwr = d; sel = 4'hf;
    @(posedge clk); #1; stb = 0;
    while (!ack) begin @(posedge clk); #1; end
    cyc = 0; we = 0;
  endtask
  task automatic rd(input [1:0] a, output [31:0] d);
    @(posedge clk); #1; while (stall) begin @(posedge clk); #1; end
    cyc = 1; stb = 1; we = 0; adr = a;
    @(posedge clk); #1; stb = 0;
    while (!ack) begin @(posedge clk); #1; end
    d = drd; cyc = 0;
  endtask

  // register bits of sdspidrv.c
  localparam [31:0] SETAUX = 32'h0000ff, READAUX = 32'h0000bf, CMD = 32'h40, FIFO_OP = 32'h800, WRITEOP = 32'hc00, BUSY = 32'h4000,
                    ERROR = 32'h8000, CLEARERR = 32'h8000, REMOVED = 32'h40000, PRESENTN = 32'h80000, READREG = 32'h200,
                    SECTOR_512B = 32'h090000, SPEED_SLOW = 32'h7c, SPEED_FAST = 32'h01;
  localparam [1:0] A_CTRL = 2'd0, A_DATA = 2'd1, A_FIFO0 = 2'd2;

  integer errors = 0, sectors_ok = 0;
  logic [31:0] v, vd;
  task automatic wait_busy(output bit failed);
    int g = 0;
    failed = 0;
    forever begin
      rd(A_CTRL, v);
      if (v & (ERROR | PRESENTN)) break;
      if (!(v & BUSY)) break;
      if (++g > 2000000) begin failed = 1; break; end
    end
  endtask
  task automatic command(input [31:0] ctrl, input [31:0] data, output [31:0] rc, output [31:0] rd_data);
    bit f;
    wr(A_DATA, data); wr(A_CTRL, ctrl);
    wait_busy(f);
    if (f) begin errors++; $display("SDSPI: command %h never finished", ctrl); end
    rd(A_CTRL, rc); rd(A_DATA, rd_data);
  endtask

  function automatic [31:0] pat(input integer sec, input integer i);
    pat = (sec * 32'h9e3779b1) ^ (i * 32'h85ebca6b) ^ 32'h5a5a1234;
  endfunction

  logic [31:0] rc, rdat, w;
  integer iter;
  initial begin
    repeat (1200) @(posedge clk);   // the design debounces i_card_detect over 1024 clocks
    wr(A_DATA, SECTOR_512B | SPEED_SLOW); wr(A_CTRL, SETAUX);
    wr(A_DATA, 0); wr(A_CTRL, CLEARERR | READAUX);
    rd(A_CTRL, v);
    if (v & PRESENTN) begin errors++; $display("SDSPI: FAIL no card present bit %h", v); end
    // CMD0
    command(REMOVED | CLEARERR | CMD | 0, 0, rc, rdat);
    if (rc & ERROR) begin errors++; $display("SDSPI: FAIL CMD0 %h", rc); end
    if (HC) begin
      command(CMD | READREG | 8, 32'h1a5, rc, rdat);
      if (rdat[11:0] !== 12'h1a5) begin errors++; $display("SDSPI: FAIL CMD8 R7 %h (ctrl %h)", rdat, rc); end
    end
    iter = 0;
    do begin
      command(32'h40 + 55, 0, rc, rdat);
      command(CMD + 41, HC ? 32'h40000000 : 32'h0, rc, rdat);
      iter++;
    end while ((rc & 1) && iter < 1500);
    if ((rc & 32'hff) != 0) begin errors++; $display("SDSPI: FAIL ACMD41 never ready (ctrl %h, %0d iterations)", rc, iter); end
    $display("SDSPI: ACMD41 ready after %0d iterations", iter);
    command((CMD | READREG) + 58, 0, rc, rdat);
    $display("SDSPI: OCR %h", rdat);
    if (!rdat[31]) begin errors++; $display("SDSPI: FAIL OCR busy bit"); end
    // transfers at 25 MHz, sectors NSEC .. 2*NSEC-1
    for (int s = 0; s < NSEC; s++) begin
      wr(A_DATA, SECTOR_512B | SPEED_FAST); wr(A_CTRL, SETAUX);
      for (int i = 0; i < 128; i++) wr(A_FIFO0, pat(s, i));
      command(CMD | CLEARERR | WRITEOP | 24, HC ? 32'(NSEC + s) : 32'((NSEC + s) * 512), rc, rdat);
      if ((rc & ERROR) || (rdat[4:0] != 5'h05)) begin errors++; $display("SDSPI: FAIL write sector %0d ctrl %h token %h", s, rc, rdat); end
    end
    for (int s = NSEC - 1; s >= 0; s--) begin
      int bad = 0;
      wr(A_DATA, SECTOR_512B | SPEED_FAST); wr(A_CTRL, SETAUX);
      command(CMD | CLEARERR | FIFO_OP | 17, HC ? 32'(NSEC + s) : 32'((NSEC + s) * 512), rc, rdat);
      if (rc & ERROR) begin errors++; $display("SDSPI: FAIL read sector %0d ctrl %h", s, rc); end
      for (int i = 0; i < 128; i++) begin
        rd(A_FIFO0, w);
        if (w !== pat(s, i)) begin if (bad < 4) $display("SDSPI: sector %0d word %0d got %h want %h", s, i, w, pat(s, i)); bad++; end
      end
      if (bad) begin errors++; $display("SDSPI: FAIL sector %0d (%0d words differ)", s, bad); end else sectors_ok++;
    end
    #2000000;
    if (errors == 0) $display("SDSPI: PASS (%0d sectors checked)", sectors_ok);
    else $display("SDSPI: FAIL (%0d errors)", errors);
    $display("SDSPI viol %0d", viol);
    $finish;
  end

  initial begin
    #(64'd300000 * 64'd1000000);
    $display("SDSPI: FAIL watchdog");
    $finish;
  end
endmodule
