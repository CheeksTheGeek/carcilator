// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-DMAC testbench (eARC Differential Mode Audio Channel): the reference audio source dmac_src.sv against the Rust checker hdmi2_dmac_mon (hdmi::earc::dmac::DmacChecker).
//   +SEED=n         the audio samples, U-bit payload and the LFSR of the source (two seeds give different streams)
//   +DMAC_FAULT=n   the defect of dmac_src.sv (table at the end of that file)
// Plusarg +SCEN=n (see dmac_src.sv); parameter T (cell period in ps). Output: "EARC E2E PASS [...] counters" / "EARC E2E FAIL [...]" and "HDMI RULES [...] ids".
`timescale 1ps/1ps

module tb;
  parameter longint T = 100000;
  parameter int MIN_BLOCKS = 1;
  parameter longint WATCH_US = 4000000000;

  integer sv, fv, scen;
  logic [31:0] seed;
  logic [7:0] fault;
  initial begin
    seed = 32'd0; fault = 8'd0; scen = 0;
    if ($value$plusargs("SCEN=%d", sv)) scen = sv;
    if ($value$plusargs("SEED=%d", sv)) seed = sv[31:0];
    if ($value$plusargs("DMAC_FAULT=%d", fv)) fault = fv[7:0];
  end

  wire dm, done;
  dmac_src #(.T(T)) src (.scen(scen), .seed(seed), .fault(fault), .dm(dm), .done(done));

  wire [31:0] viol;
  hdmi2_dmac_mon #(.NOMINAL_PS(T), .MIN_BLOCKS(MIN_BLOCKS)) mon (.dm(dm), .done(done), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("EARC E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
