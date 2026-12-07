// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCE-MI 2.4 function-based interface, simulator side: the host service module of the function-based example. At every clock edge it
// runs the host side (the host threads that call the exported functions), ends the run when the host programs report completion.
// The DPI functions of a transactor itself (registration, poll, the imports) are its own: see rtl/scemi/func_xactor.sv.
`timescale 1ps/1ps

module scemi_func_host #(
  parameter int FINISH_WHEN_DONE = 1,
  parameter int WATCHDOG_CYCLES = 0
) (
  input bit clk
);
  import "DPI-C" function void scemi_hdl_init();
  import "DPI-C" function void scemi_hdl_service(input longint unsigned t);
  import "DPI-C" function void scemi_hdl_finish(input longint unsigned t);
  import "DPI-C" function int scemi_hdl_poll_done();

  int cycles = 0;
  int done_cycles = 0;
  initial scemi_hdl_init();

  // the host runs at the falling edge: the calls it queues are executed by the poll of the next rising edge
  always @(negedge clk) begin
    scemi_hdl_service($time);
    cycles <= cycles + 1;
    if (FINISH_WHEN_DONE != 0 && scemi_hdl_poll_done() != 0) begin
      done_cycles <= done_cycles + 1;
      if (done_cycles == 4) $finish;
    end
    if (WATCHDOG_CYCLES > 0 && cycles == WATCHDOG_CYCLES) begin
      $display("SCEMI WATCHDOG: no completion after %0d clocks", WATCHDOG_CYCLES);
      $finish;
    end
  end

  final scemi_hdl_finish($time);
endmodule
