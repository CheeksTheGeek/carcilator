// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: nbdd0121/sdhci (`sd_host_intf`, an SD Host Controller with the SDHCI register set, PIO only, Apache-2.0) as the SD host of our SD card model
// (periph_sd_card, crates/periph-carc) with the protocol checker (periph_sd_mon). The registers are driven through the BRAM style port by
// sdhci_nbdd_br (crates/sdx-carc NbddBridge), which runs the SAME driver program (sdx::sdhci::Driver::run_pio) the behavioural model runs:
// reset, power, clock, CMD0 / CMD8 / ACMD41 / CMD2 / CMD3 / CMD7 / CMD16, ACMD6 (4-bit), PIO writes (CMD24; CMD25 + Auto CMD12; CMD23 + CMD25) and
// PIO read-backs (CMD17; CMD18 + Auto CMD12; CMD23 + CMD18). The clocks: clk_i 100 MHz, sd_base_clock 50 MHz (2 x the 25 MHz SD base clock).
// Output: "NBDD: PASS ..." / "NBDD: FAIL ...", then "NBDD viol <n>" (checker violations, classified by the gate script).
`timescale 1ps/1ps

module tb;
  parameter int HOLD_PS = 8000;      // host output delay after the SD clock edge (the IO + board of our SD model's time contract, as tb_sdc.sv)
  parameter longint WATCH_US = 60000;    // watchdog

  logic clk_i = 1'b0;
  always #5000 clk_i = ~clk_i;
  logic sd_base_clock = 1'b0;
  always #10000 sd_base_clock = ~sd_base_clock;
  logic wake = 1'b0;
  always #1000 wake = ~wake;
  logic rst_ni = 1'b0;
  initial #200000 rst_ni = 1'b1;

  wire cmd_o, cmd_t, sdclk_o, sdpower_o, led_o, irq_o, wakeup_o;
  wire [3:0] dat_o, dat_t;
  // board: the controller's pad outputs reach the card HOLD_PS after the SD clock edge
  reg cmd_o_d = 1'b1, cmd_t_d = 1'b1;
  reg [3:0] dat_o_d = 4'hf, dat_t_d = 4'hf;
  always @(cmd_o) cmd_o_d <= #(HOLD_PS) cmd_o;
  always @(cmd_t) cmd_t_d <= #(HOLD_PS) cmd_t;
  always @(dat_o) dat_o_d <= #(HOLD_PS) dat_o;
  always @(dat_t) dat_t_d <= #(HOLD_PS) dat_t;
  wire c_cmd_o, c_cmd_oe;
  wire [3:0] c_dat_o, c_dat_oe;
  wire cmd = (cmd_o_d | cmd_t_d) & (c_cmd_o | ~c_cmd_oe);
  wire [3:0] dat = (dat_o_d | dat_t_d) & (c_dat_o | ~c_dat_oe);
  wire [31:0] viol;

  wire bram_en; wire [3:0] bram_we; wire [7:0] bram_addr; wire [31:0] bram_wrdata, bram_rddata;
  wire done, fail;

  sd_host_intf #(.DebouncePeriod(40), .SdBaseClockFreq(25), .Voltage(3'b111)) dut (
    .clk_i(clk_i), .rst_ni(rst_ni), .sd_base_clock(sd_base_clock),
    .cmd_i(cmd), .cmd_o(cmd_o), .cmd_t(cmd_t), .dat_i(dat), .dat_o(dat_o), .dat_t(dat_t),
    .sdwp_ni(1'b1), .sdcd_ni(1'b0), .sdpower_o(sdpower_o), .sdclk_o(sdclk_o), .led_o(led_o), .irq_o(irq_o), .wakeup_o(wakeup_o), .slot_irq_i(8'h00),
    .bram_en(bram_en), .bram_we(bram_we), .bram_addr(bram_addr), .bram_wrdata(bram_wrdata), .bram_rddata(bram_rddata));

  sdhci_nbdd_br #(.START_PS(5000000)) br (.clk(clk_i), .rddata(bram_rddata), .en(bram_en), .we(bram_we), .addr(bram_addr), .wrdata(bram_wrdata),
    .done(done), .fail(fail));

  periph_sd_card #(.SPI(0), .BUS4(1), .HC(1), .CRC(0), .FAT(0), .WAKE_PS(2000))
    card (.wake(wake), .clk(sdclk_o), .cmd(cmd), .dat(dat), .cmd_o(c_cmd_o), .cmd_oe(c_cmd_oe), .dat_o(c_dat_o), .dat_oe(c_dat_oe));
  periph_sd_mon #(.SPI(0), .BUS4(1), .HC(1), .CRC(0), .FAT(0), .WAKE_PS(2000))
    mon (.wake(wake), .clk(sdclk_o), .cmd(cmd), .dat(dat), .h_cmd_oe(~cmd_t_d), .h_dat_oe(~dat_t_d), .c_cmd_oe(c_cmd_oe),
         .c_dat_oe(c_dat_oe), .viol(viol));

  // +NBDD_TRACE_FROM=<ns> +NBDD_TRACE_TO=<ns>: the bus at each SD clock rising edge in that window
  integer tr_from = -1, tr_to = -1;
  initial begin
    if ($value$plusargs("NBDD_TRACE_FROM=%d", tr_from)) begin end
    if ($value$plusargs("NBDD_TRACE_TO=%d", tr_to)) begin end
  end
  always @(posedge sdclk_o) if (tr_from >= 0 && $time >= tr_from * 1000 && $time <= tr_to * 1000)
    $display("NBDD trace t=%0t cmd=%b dat=%b host_oe=%b%b", $time, cmd, dat, ~cmd_t_d, ~dat_t_d);

  always @(posedge clk_i) if (tr_from >= 0 && $time > 5000000 && $time < 5200000)
    $display("NBDD reg t=%0t en=%b we=%b addr=%h wd=%h rd=%h", $time, bram_en, bram_we, bram_addr, bram_wrdata, bram_rddata);

  // FINDING F1 monitor (docs/ref/oss-sdhci-nbdd.md): at an SD clock edge where sd_dat_intf consumes a byte of the write buffer (tx_ready_o, `buffer_read`)
  // the DAT side read pointer of the controller must advance. It does not when the "empty to not empty" prefetch item of the `unique case (1'b1)` of
  // sd_host_intf.sv (the line the simulator warns about: "case statement has more than one matching item") is selected as well: the byte is sent twice.
  // The monitor prints each lost increment with the signals of the cause; the gate script classifies every seed by it. No effect on the design.
  integer f1_n = 0;
  always @(posedge sdclk_o) if (rst_ni && dut.buffer_read === 1'b1 && dut.reset_buf_r === 1'b0 && dut.reset_buf_w === 1'b0
                                && (dut.buffer_dat_ptr_sdclk_d == dut.buffer_dat_ptr_sdclk_q) === 1'b1) begin
    f1_n = f1_n + 1;
    if (f1_n <= 40)
      $display("NBDD FINDING F1 t=%0t dat_ptr=%0d host_ptr_sdclk=%0d empty=%b empty_q=%b w_mode=%b data_count=%0d: byte consumed (tx_ready_o) but the read pointer did not advance",
        $time, dut.buffer_dat_ptr_sdclk_q, dut.buffer_host_ptr_sdclk, dut.buffer_is_empty_sdclk, dut.buffer_is_empty_sdclk_q, dut.w_mode_sdclk_q,
        dut.dat_ctrl.dat_intf.data_count);
  end

  // +NBDD_WT_FROM=<ns> +NBDD_WT_TO=<ns>: the write data path of the controller (DAT engine state, buffer pointers, the prefetch decision) at each SD clock edge
  // in that window, and every access to the Buffer Data Port (the evidence of docs/ref/oss-sdhci-nbdd.md, finding "buffer pointer")
  integer wt_from = -1, wt_to = -1;
  initial begin
    if ($value$plusargs("NBDD_WT_FROM=%d", wt_from)) begin end
    if ($value$plusargs("NBDD_WT_TO=%d", wt_to)) begin end
  end
  always @(posedge sdclk_o) if (wt_from >= 0 && $time >= wt_from * 1000 && $time <= wt_to * 1000)
    $display("NBDD wt t=%0t st=%0d dst=%0d cnt=%0d dcnt=%0d txr=%b ptr=%0d hptr_sd=%0d empty=%b empty_q=%b rd=%b rd_q=%b wmode=%b rdata=%h dat_o=%b",
      $time, dut.dat_ctrl.state_q, dut.dat_ctrl.dat_intf.state, dut.dat_ctrl.dat_intf.count, dut.dat_ctrl.dat_intf.data_count, dut.buffer_read,
      dut.buffer_dat_ptr_sdclk_q, dut.buffer_host_ptr_sdclk, dut.buffer_is_empty_sdclk, dut.buffer_is_empty_sdclk_q, dut.buffer_read_d, dut.buffer_read_q,
      dut.w_mode_sdclk_q, dut.buffer_rdata, dat_o);
  always @(posedge clk_i) if (wt_from >= 0 && $time >= wt_from * 1000 && $time <= wt_to * 1000 && bram_en && bram_addr == 8'h20)
    $display("NBDD bdp t=%0t we=%b wd=%h hptr=%0d", $time, bram_we, bram_wrdata, dut.buffer_host_ptr_q);

  initial begin
    #(WATCH_US * 1000000);
    $display("NBDD: FAIL watchdog (%0d us) done=%b", WATCH_US, done);
    $display("NBDD viol %0d", viol);
    $finish;
  end

  always @(posedge done) begin
    #5000000;
    $display("NBDD viol %0d", viol);
    $finish;
  end
endmodule
