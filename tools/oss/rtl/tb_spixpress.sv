// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Bench for ZipCPU/qspiflash rtl/spixpress.v (unmodified) against the xSPI NOR flash model in its power-up 1S-1S-1S mode.
// The design is a WISHBONE slave: memory reads use the 8'h03 command (JESD251D Table 3 "Read Zero Latency") with a 24-bit address; its
// control port sends arbitrary single bytes (JEDEC ID 9Fh, WREN 06h, RDSR 05h, 64 KB erase D8h, page program 02h).
//
// Pin mapping: MOSI = IO0, MISO = IO1. The design registers `o_spi_sck` (a clock ENABLE) and its documentation / bench treat the SCK pin as the
// clock gated by it (an ODDR: SCK rises at the first clock edge after the enable, falls at the next falling edge). The ODDR is modelled here.
// The design changes MOSI on the same clock edge that raises SCK, so the bench adds a 4 ns output delay on MOSI (the usual IOB / board delay;
// without it the hold time tIH is 0): setup = 20 ns - 4 ns, hold = 4 ns at the 50 MHz clock the design is specified for (it uses 03h).
`timescale 1ps/1ps

module tb;
  logic clk = 1'b0;
  always #10000 clk = ~clk;           // 50 MHz: the 03h read command is limited to 50 MHz
  // wake clock of the models: 500 MHz while CS# is LOW (the device answers at the clock edges), 1 MHz otherwise (busy timers only)
  logic fclk = 1'b0;
  logic cclk = 1'b0;
  wire cs_n;
  always #1000 if (!cs_n) fclk = ~fclk;
  always #500000 cclk = ~cclk;
  wire wake = fclk ^ cclk;
  logic rst = 1'b1;

  // WISHBONE
  logic        cyc, stb, cfg_stb, we;
  logic [21:0] addr;
  logic [31:0] wdata;
  wire         stall, ack;
  wire  [31:0] rdata;
  wire         sck_en, mosi;
  wire         miso;

  spixpress #(.OPT_PIPE(1'b1), .OPT_CFG(1'b1)) dut (
    .i_clk(clk), .i_reset(rst), .i_wb_cyc(cyc), .i_wb_stb(stb), .i_cfg_stb(cfg_stb), .i_wb_we(we), .i_wb_addr(addr), .i_wb_data(wdata),
    .o_wb_stall(stall), .o_wb_ack(ack), .o_wb_data(rdata), .o_spi_cs_n(cs_n), .o_spi_sck(sck_en), .o_spi_mosi(mosi), .i_spi_miso(miso));

  // ODDR model of the SCK pin and the MOSI output delay
  // (the design's own comment: "SCK is delayed by one clock from our request": the pin is the ODDR of the enable delayed by one more clock, so the
  // first SCK rising edge samples the first command bit on MOSI, not the design's 1'b0 pad bit of its shift register)
  logic sck = 1'b0;
  logic sck_en_d = 1'b0;
  always @(posedge clk) sck_en_d <= sck_en;
  always @(posedge clk) sck <= sck_en_d;
  always @(negedge clk) sck <= 1'b0;
  logic mosi_d = 1'b0;
  always @(mosi) #4000 mosi_d = mosi;
  // +CSDELAY=<ps>: an output delay on CS# only (the IOB / board skew between the CS# register and the SCK ODDR); default 0 (edge aligned)
  integer csdelay;
  initial begin csdelay = 0; void'($value$plusargs("CSDELAY=%d", csdelay)); end
  logic cs_d = 1'b1;
  always @(cs_n) #(csdelay) cs_d = cs_n;

  wire [7:0] t_o, t_oe;
  wire       t_dso, t_dsoe;
  wire       miso_w = t_o[1] & t_oe[1];
  wire [7:0] io = {6'b0, miso_w, mosi_d};
  assign miso = miso_w;

  xspi_dev #(.GRADE(0), .PROFILE(1), .SIZE_LOG2(20))
    flash (.wake(wake), .cs_n(cs_d), .ck(sck), .io(io), .ds(1'b0), .io_o(t_o), .io_oe(t_oe), .ds_o(t_dso), .ds_oe(t_dsoe));

  wire [31:0] viol;
  xspi_mon #(.GRADE(0), .MODE(0), .PROFILE(1))
    mon (.wake(wake), .cs_n(cs_d), .ck(sck), .io(io), .c_oe(8'h01), .t_oe(t_oe), .ds(1'b0), .c_ds_oe(1'b0), .t_ds_oe(t_dsoe), .viol(viol));

  // ---- WISHBONE tasks
  integer errors = 0;
  task automatic wb_idle();
    @(posedge clk); #1 cyc = 0; stb = 0; cfg_stb = 0; we = 0;
  endtask
  // one control-port write (bit 8 = 0: send bits 7:0; bit 8 = 1: release CS#) and wait for the acknowledge
  task automatic cfg_wr(input logic [8:0] v);
    @(posedge clk); #1 cyc = 1; cfg_stb = 1; stb = 0; we = 1; wdata = {23'b0, v};
    while (stall) @(posedge clk);
    @(posedge clk); #1 cfg_stb = 0; we = 0;
    while (!ack) @(posedge clk);
    @(posedge clk); #1 cyc = 0;
  endtask
  task automatic cfg_rd(output logic [7:0] v);
    @(posedge clk); #1 cyc = 1; cfg_stb = 1; stb = 0; we = 0;
    while (stall) @(posedge clk);
    @(posedge clk); #1 cfg_stb = 0;
    while (!ack) @(posedge clk);
    v = rdata[7:0];
    @(posedge clk); #1 cyc = 0;
  endtask
  task automatic cmd_end();  cfg_wr(9'h100); endtask
  task automatic mem_rd(input logic [21:0] a, output logic [31:0] v);
    @(posedge clk); #1 cyc = 1; stb = 1; cfg_stb = 0; we = 0; addr = a;
    while (stall) @(posedge clk);
    @(posedge clk); #1 stb = 0;
    while (!ack) @(posedge clk);
    v = rdata;
    @(posedge clk); #1 cyc = 0;
  endtask
  // pipelined burst of n words from a
  logic [31:0] burst [0:15];
  task automatic mem_burst(input logic [21:0] a, input integer n);
    integer sent, got;
    sent = 0; got = 0;
    @(posedge clk); #1 cyc = 1; we = 0; cfg_stb = 0;
    while (got < n) begin
      stb = (sent < n); addr = a + sent;
      @(posedge clk);
      if (stb && !stall) sent = sent + 1;
      if (ack) begin burst[got] = rdata; got = got + 1; end
      #1;
    end
    stb = 0;
    @(posedge clk); #1 cyc = 0;
  endtask
  task automatic wren();  cfg_wr(9'h006); cmd_end(); endtask
  task automatic poll_wip();
    logic [7:0] s;
    s = 8'h01;
    while (s[0]) begin
      cfg_wr(9'h005); cfg_wr(9'h000); cfg_rd(s); cmd_end();
      if (s[0]) #(200000000);
    end
  endtask
  task automatic chk(input string what, input logic [31:0] got, input logic [31:0] want);
    if (got !== want) begin errors = errors + 1; $display("SPIXPRESS mismatch %s: got %08h want %08h", what, got, want); end
  endtask

  initial begin : prog
    logic [7:0] b0, b1, b2;
    logic [31:0] w;
    logic [7:0] dbyte;
    cyc = 0; stb = 0; cfg_stb = 0; we = 0; addr = 0; wdata = 0;
    #(100000); rst = 1'b0;
    #(100000);
    // JEDEC ID through the control port (9Fh, then three read bytes)
    cfg_wr(9'h09F); cfg_wr(9'h000); cfg_rd(b0); cfg_wr(9'h000); cfg_rd(b1); cfg_wr(9'h000); cfg_rd(b2); cmd_end();
    chk("jedec id", {8'h0, b0, b1, b2}, 32'h00EF4014);
    // erase the 64 KB sector at 0x010000, then read it through the memory port (03h): erased
    wren(); cfg_wr(9'h0D8); cfg_wr(9'h001); cfg_wr(9'h000); cfg_wr(9'h000); cmd_end(); poll_wip();
    mem_rd(22'h004000, w); chk("erased word", w, 32'hFFFFFFFF);
    // page program 16 bytes at 0x010100
    wren(); cfg_wr(9'h002); cfg_wr(9'h001); cfg_wr(9'h001); cfg_wr(9'h000);
    for (int i = 0; i < 16; i++) begin dbyte = 8'h20 + i; cfg_wr({1'b0, dbyte}); end
    cmd_end(); poll_wip();
    // read back: single reads and a pipelined burst of 8 words (OPT_PIPE keeps the transaction open for sequential addresses)
    mem_rd(22'h004040, w); chk("word 0", w, 32'h20212223);
    mem_rd(22'h004041, w); chk("word 1", w, 32'h24252627);
    mem_burst(22'h00403F, 8);
    chk("burst 0 (erased)", burst[0], 32'hFFFFFFFF);
    chk("burst 1", burst[1], 32'h20212223); chk("burst 2", burst[2], 32'h24252627);
    chk("burst 3", burst[3], 32'h28292A2B); chk("burst 4", burst[4], 32'h2C2D2E2F);
    chk("burst 5 (erased)", burst[5], 32'hFFFFFFFF);
    // a second program of the same bytes ANDs (NOR semantics): program 0x0F over 0x20 -> 0x00
    wren(); cfg_wr(9'h002); cfg_wr(9'h001); cfg_wr(9'h001); cfg_wr(9'h000); cfg_wr(9'h00F); cmd_end(); poll_wip();
    mem_rd(22'h004040, w); chk("and semantics", w, 32'h00212223);
    // erase again: back to erased
    wren(); cfg_wr(9'h0D8); cfg_wr(9'h001); cfg_wr(9'h000); cfg_wr(9'h000); cmd_end(); poll_wip();
    mem_rd(22'h004040, w); chk("erased again", w, 32'hFFFFFFFF);
    #(1000000);
    if (errors == 0) $display("SPIXPRESS: PASS");
    else $display("SPIXPRESS: FAIL (%0d mismatches)", errors);
    $finish;
  end

  initial begin
    #(4000000000000);
    $display("SPIXPRESS: FAIL (watchdog)");
    $finish;
  end
endmodule
