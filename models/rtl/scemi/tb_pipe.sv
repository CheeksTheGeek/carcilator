// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench of the SCE-MI pipe example: the host service, two pipe transactors with their DUTs. The host program (Rust,
// crates/scemi-carc/src/hosts.rs, selected by +SCEMI_HOST=<names>) streams messages in and checks the results.
//   -G BAD_CFG=1   also instantiate three pipes with illegal parameters (VISIBILITY_MODE 0, BUFFER_MAX_ELEMENTS <= PAYLOAD_MAX_ELEMENTS,
//                  NOTIFICATION_THRESHOLD 3): SCEMI-P-CFG-VIS, SCEMI-P-CFG-BUF, SCEMI-P-CFG-THR at elaboration
`timescale 1ps/1ps

module tb;
  parameter int BAD_CFG = 0;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz
  logic rst = 1'b1;
  initial begin
    repeat (8) @(posedge clk);
    rst <= 1'b0;
  end

  scemi_host #(.TIME_UNIT_PS(1), .WATCHDOG_CYCLES(2000000)) host (.clk(clk));
  xactor_a xa (.clk(clk), .rst(rst));
  xactor_b xb (.clk(clk), .rst(rst));

  if (BAD_CFG != 0) begin : g_bad
    scemi_input_pipe #(.BYTES_PER_ELEMENT(1), .PAYLOAD_MAX_ELEMENTS(1), .VISIBILITY_MODE(0)) bad_vis ();
    scemi_input_pipe #(.BYTES_PER_ELEMENT(1), .PAYLOAD_MAX_ELEMENTS(4), .BUFFER_MAX_ELEMENTS(2), .VISIBILITY_MODE(1)) bad_buf ();
    scemi_output_pipe #(.BYTES_PER_ELEMENT(1), .PAYLOAD_MAX_ELEMENTS(1), .BUFFER_MAX_ELEMENTS(8), .VISIBILITY_MODE(1),
                        .NOTIFICATION_THRESHOLD(3)) bad_thr ();
  end
endmodule
