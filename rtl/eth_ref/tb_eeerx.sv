// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH LPI receive diagram of the 10GBASE-R PCS (IEEE 802.3-2022 49.2.13.3.1 Figure 49-13): the testbench is the line (energy, block lock, LPI blocks and other blocks, one evaluation per
// block time of 6.4 ns); a script takes the receiver (eth_eee_rx.sv) through ACTIVE, SLEEP, QUIET, WAKE and back, a wake time fault (TWR 11.5 us), WTF to LINK_FAIL (TWTF 10 ms), QUIET to
// LINK_FAIL and SLEEP without energy to LINK_FAIL (TQR 2 ms). The Carcilator monitor eth_eeerx_mon compares rx_lpi_active, the QUIET mode and block_lock with the diagram (ETH-E7, `LpiRxJudge`).
//
//   +TQR_PS=n +TWR_PS=n +TWTF_PS=n +FAULT=230 (eth_eee_rx.sv)
`timescale 1ps/1ps

module tb;
  localparam longint CLK = 6400;
  logic clk = 1'b0;
  always #3200 clk = ~clk;

  logic [7:0] fault;
  integer fv;
  reg energy, lock, li, other, fin;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire lpi_active, quiet, block_lock;
  eth_eee_rx dut (.clk(clk), .fault(fault), .energy(energy), .lock(lock), .li(li), .other(other), .lpi_active(lpi_active), .quiet(quiet), .block_lock(block_lock));

  task go_sleep;
    begin energy = 1; lock = 1; other = 0; li = 1; #(1000 * CLK); end
  endtask
  task go_quiet;
    begin li = 0; lock = 0; energy = 0; #(100 * CLK); end
  endtask
  initial begin
    energy = 1; lock = 1; li = 0; other = 1; fin = 1'b0;
    #(100 * CLK);
    // SLEEP, QUIET, a normal wake
    go_sleep; go_quiet; energy = 1; #(200 * CLK); lock = 1; other = 1; li = 0; #(100 * CLK);
    // a wake time fault (no lock for longer than TWR), then the lock returns
    go_sleep; go_quiet; energy = 1; #(4688 * CLK); lock = 1; other = 1; #(100 * CLK);
    // WTF to LINK_FAIL after TWTF
    go_sleep; go_quiet; energy = 1; #(4688 * CLK); #(1578125 * CLK); other = 1; lock = 1; #(100 * CLK);
    // QUIET for longer than TQR
    go_sleep; go_quiet; #(500000 * CLK); energy = 1; lock = 1; other = 1; #(100 * CLK);
    // SLEEP with the lock but without energy for TQR
    go_sleep; energy = 0; #(500000 * CLK); energy = 1; other = 1; li = 0; #(100 * CLK);
    fin = 1'b1;
  end

  wire [31:0] viol;
  wire done;
  eth_eeerx_mon mon (.clk(clk), .energy(energy), .lock(lock), .li(li), .other(other), .lpi_active(lpi_active), .quiet(quiet), .block_lock(block_lock), .ext_done(fin), .viol(viol), .done(done));

  initial begin
    #(64'd60000000000);
    $display("ETH E2E FAIL: watchdog viol=%0d", viol);
    $finish;
  end
endmodule
