// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// MRDIMM configuration testbench: the DCK clock of the chosen period and the configuration pins (MRCD generation, operating mode, high-speed
// column select, SPD key byte 3) of one scenario (d5mtool mr), judged by mr_chk (JESD82-542 / 543 fCLOCK matrix, JESD400-5D module type).
// Plusargs: +MR_GEN=<2|3> +MR_MODE=<0 rank|1 mux 1N|2 mux 2N> +MR_HS=<0|1> +MR_SPD=<n> +MR_PER=<DCK period ps>.
// Output: `MOD VIOLATION [..] <rule id>` lines and "MOD E2E DONE".
`timescale 1ps/1ps

module tb;
  integer per = 400, gen_i = 2, mode_i = 0, hs_i = 0, spd_i = 7;
  logic dck = 1'b0;
  logic drst_n = 1'b1;
  wire [31:0] viol;
  initial begin
    if ($value$plusargs("MR_PER=%d", per)) begin end
    if ($value$plusargs("MR_GEN=%d", gen_i)) begin end
    if ($value$plusargs("MR_MODE=%d", mode_i)) begin end
    if ($value$plusargs("MR_HS=%d", hs_i)) begin end
    if ($value$plusargs("MR_SPD=%d", spd_i)) begin end
    #1000;
    repeat (24) begin
      dck = 1'b1;
      #(per / 2);
      dck = 1'b0;
      #(per - per / 2);
    end
    #1000;
    $display("MOD E2E DONE period=%0d ps gen=%0d mode=%0d hs=%0d spd=%0d", per, gen_i, mode_i, hs_i, spd_i);
    $finish;
  end

  wire [1:0] mode = mode_i[1:0];
  wire hs = hs_i[0];
  wire [3:0] spd = spd_i[3:0];
  wire [1:0] gen = gen_i[1:0];
  mr_chk mon (.dck(dck), .mode(mode), .hs(hs), .spd(spd), .gen(gen), .drst_n(drst_n), .viol(viol));
endmodule
