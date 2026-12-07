// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCE-MI 2.4 transaction pipes, HDL side (section 5.8.2.2): the interfaces scemi_input_pipe and scemi_output_pipe, with the
// blocking tasks built over the non-blocking functions as in the reference models of 5.8.5.4.1, and the host service module.
// The pipe state lives in the Rust crate `scemi` (crates/scemi-carc/src/lib.rs); this file is the SystemVerilog shell.
//
// Notes (the differences from the declarations printed in the standard are listed in docs/ref/scemi/README.md):
//  * BUFFER_MAX_ELEMENTS and NOTIFICATION_THRESHOLD default to 0 here, meaning "implementation default" / "BUFFER_MAX_ELEMENTS".
//  * One DPI import signature is shared by every pipe, so every payload crosses as a vector of SCEMI_PAYLOAD_MAX_BYTES bytes
//    (default 512, the standard's `SCEMI_PAYLOAD_MAX_BYTES`); PAYLOAD_MAX_ELEMENTS * BYTES_PER_ELEMENT must not exceed it.
//  * `pipe_clock` is optional: an unclocked pipe (IS_CLOCKED_INTF == 0) can leave it unconnected.
//  * Time is passed to the Rust side as $time * TIME_UNIT_PS (picoseconds); set TIME_UNIT_PS to the interface's timeunit in ps.
//  * The service module scemi_host must be instantiated once, with a free running clock: it runs the host side (host threads,
//    C-side callbacks) at every posedge and delivers the ok-to-send / ok-to-receive notifies of the C side to the interfaces.

`timescale 1ps/1ps

`ifndef SCEMI_PAYLOAD_MAX_BYTES
`define SCEMI_PAYLOAD_MAX_BYTES 512
`endif

package scemi_infra_pkg;
  // Triggered after every host service: the interfaces then deliver pending notifies from the C side (export DPI-C calls).
  event svc_ev;
endpackage

// ---------------------------------------------------------------------------------------------------------------------------
// Input pipe: C side produces, HDL side consumes (receive / try_receive / can_receive).
// ---------------------------------------------------------------------------------------------------------------------------
interface scemi_input_pipe #(
  parameter BYTES_PER_ELEMENT = 1,
  parameter PAYLOAD_MAX_ELEMENTS = 1,
  parameter BUFFER_MAX_ELEMENTS = 0,
  parameter VISIBILITY_MODE = 0,
  parameter NOTIFICATION_THRESHOLD = 0,
  parameter IS_CLOCKED_INTF = 0,
  parameter TIME_UNIT_PS = 1
) (input bit pipe_clock = 1'b0);

  localparam PAYLOAD_MAX_BITS = PAYLOAD_MAX_ELEMENTS * BYTES_PER_ELEMENT * 8;
  localparam WIRE_BITS = `SCEMI_PAYLOAD_MAX_BYTES * 8;

  if (PAYLOAD_MAX_BITS > WIRE_BITS) begin : g_too_wide
    $error("scemi_input_pipe %m: PAYLOAD_MAX_ELEMENTS * BYTES_PER_ELEMENT = %0d bytes exceeds SCEMI_PAYLOAD_MAX_BYTES = %0d",
           PAYLOAD_MAX_ELEMENTS * BYTES_PER_ELEMENT, `SCEMI_PAYLOAD_MAX_BYTES);
  end

  import "DPI-C" context function int scemi_hdl_pipe_register(input int dir, input int bpe, input int pmax, input int bmax,
                                                              input int vis, input int thr, input int clocked);
  import "DPI-C" context function int scemi_hdl_try_receive(input int pid, input longint unsigned t, input int byte_offset,
                                                             input int num_elements, output bit [WIRE_BITS-1:0] data,
                                                             output bit eom, output bit was_flush);
  import "DPI-C" context function int scemi_hdl_can_receive(input int pid, input longint unsigned t);
  import "DPI-C" context function int scemi_hdl_check_in(input int pid, input longint unsigned t, input int num_elements,
                                                         input int sync_control);
  import "DPI-C" context function void scemi_hdl_dispatch_in(input int pid, input longint unsigned t);
  import "DPI-C" context function void scemi_hdl_sync_in(input int pid);

  int pid = -1;
  event ok_to_receive_event;           // unclocked pipes: updated from the C side through the export below
  event c_notify_ev;                   // a try_* ran: run the C-side callbacks from a separate process (5.8.5.1.2)
  bit is_in_flush_state = 0;           // the pipe was in the Flush state when the last try_receive started

  export "DPI-C" function scemi_pipe_hdl_notify_ok_to_receive;
  function void scemi_pipe_hdl_notify_ok_to_receive();
    -> ok_to_receive_event;
  endfunction

  initial begin
    pid = scemi_hdl_pipe_register(1, BYTES_PER_ELEMENT, PAYLOAD_MAX_ELEMENTS, BUFFER_MAX_ELEMENTS, VISIBILITY_MODE,
                                  NOTIFICATION_THRESHOLD, IS_CLOCKED_INTF);
  end

  // deliver the notify of the C side after every host service
  always @(scemi_infra_pkg::svc_ev) begin
    if (pid >= 0) scemi_hdl_sync_in(pid);
  end

  // unclocked pipes: the C-side callbacks run in a process of their own, triggered just before try_receive returns
  always @(c_notify_ev) begin
    if (pid >= 0) begin
      scemi_hdl_dispatch_in(pid, $time * TIME_UNIT_PS);
      -> scemi_infra_pkg::svc_ev;
    end
  end

  function int try_receive(input int byte_offset, input int num_elements, output bit [PAYLOAD_MAX_BITS-1:0] data,
                           output bit eom);
    bit [WIRE_BITS-1:0] wd;
    bit fl;
    int r;
    data = '0;
    eom = 0;
    if (pid < 0 || scemi_hdl_check_in(pid, $time * TIME_UNIT_PS, num_elements, -1) == 0) return 0;
    r = scemi_hdl_try_receive(pid, $time * TIME_UNIT_PS, byte_offset, num_elements, wd, eom, fl);
    data = wd[PAYLOAD_MAX_BITS-1:0];
    is_in_flush_state = fl;
    if (IS_CLOCKED_INTF == 0) -> c_notify_ev;
    else scemi_hdl_dispatch_in(pid, $time * TIME_UNIT_PS);
    return r;
  endfunction

  function int can_receive();
    return (pid < 0) ? 0 : scemi_hdl_can_receive(pid, $time * TIME_UNIT_PS);
  endfunction

  // Blocking receive (5.8.4.1.1, reference model of 5.8.5.4.1): loops try_receive until the elements are in, an eom arrives or
  // the pipe is flushed; waits for the ok-to-receive event (async) or a clock edge (sync_control 1 posedge, 2 negedge).
  task automatic receive(input int num_elements, output int num_elements_valid, output bit [PAYLOAD_MAX_BITS-1:0] data,
                         output bit eom, input int sync_control = IS_CLOCKED_INTF);
    int need = num_elements;
    int off = 0;
    int got;
    int valid = 0;
    bit [PAYLOAD_MAX_BITS-1:0] tmp;
    bit [PAYLOAD_MAX_BITS-1:0] acc = '0;
    bit e = 0;
    if (pid >= 0) void'(scemi_hdl_check_in(pid, $time * TIME_UNIT_PS, num_elements, sync_control));
    forever begin
      got = try_receive(off, need, tmp, e);
      acc |= tmp;
      valid += got;
      need -= got;
      off += got * BYTES_PER_ELEMENT;
      if (e || is_in_flush_state || need <= 0) break;
      if (sync_control == 1 && IS_CLOCKED_INTF) @(posedge pipe_clock);
      else if (sync_control == 2 && IS_CLOCKED_INTF) @(negedge pipe_clock);
      else @(ok_to_receive_event);
    end
    num_elements_valid = valid;
    data = acc;
    eom = e;
  endtask

  modport receive_if (import receive, try_receive, can_receive);
endinterface

// ---------------------------------------------------------------------------------------------------------------------------
// Output pipe: HDL side produces (send / try_send / flush / try_flush / can_send), C side consumes.
// ---------------------------------------------------------------------------------------------------------------------------
interface scemi_output_pipe #(
  parameter BYTES_PER_ELEMENT = 1,
  parameter PAYLOAD_MAX_ELEMENTS = 1,
  parameter BUFFER_MAX_ELEMENTS = 0,
  parameter VISIBILITY_MODE = 0,
  parameter NOTIFICATION_THRESHOLD = 0,
  parameter IS_CLOCKED_INTF = 0,
  parameter TIME_UNIT_PS = 1
) (input bit pipe_clock = 1'b0);

  localparam PAYLOAD_MAX_BITS = PAYLOAD_MAX_ELEMENTS * BYTES_PER_ELEMENT * 8;
  localparam WIRE_BITS = `SCEMI_PAYLOAD_MAX_BYTES * 8;

  if (PAYLOAD_MAX_BITS > WIRE_BITS) begin : g_too_wide
    $error("scemi_output_pipe %m: PAYLOAD_MAX_ELEMENTS * BYTES_PER_ELEMENT = %0d bytes exceeds SCEMI_PAYLOAD_MAX_BYTES = %0d",
           PAYLOAD_MAX_ELEMENTS * BYTES_PER_ELEMENT, `SCEMI_PAYLOAD_MAX_BYTES);
  end

  import "DPI-C" context function int scemi_hdl_pipe_register(input int dir, input int bpe, input int pmax, input int bmax,
                                                              input int vis, input int thr, input int clocked);
  import "DPI-C" context function int scemi_hdl_try_send(input int pid, input longint unsigned t, input int byte_offset,
                                                          input int num_elements, input bit [WIRE_BITS-1:0] data, input bit eom);
  import "DPI-C" context function int scemi_hdl_try_flush(input int pid, input longint unsigned t);
  import "DPI-C" context function int scemi_hdl_can_send(input int pid, input longint unsigned t);
  import "DPI-C" context function int scemi_hdl_autoflush(input int pid);
  import "DPI-C" context function int scemi_hdl_check_out(input int pid, input longint unsigned t, input int num_elements,
                                                          input int sync_control);
  import "DPI-C" context function void scemi_hdl_dispatch_out(input int pid, input longint unsigned t);
  import "DPI-C" context function void scemi_hdl_sync_out(input int pid);

  int pid = -1;
  event ok_to_send_event;
  event c_notify_ev;

  export "DPI-C" function scemi_pipe_hdl_notify_ok_to_send;
  function void scemi_pipe_hdl_notify_ok_to_send();
    -> ok_to_send_event;
  endfunction

  initial begin
    pid = scemi_hdl_pipe_register(0, BYTES_PER_ELEMENT, PAYLOAD_MAX_ELEMENTS, BUFFER_MAX_ELEMENTS, VISIBILITY_MODE,
                                  NOTIFICATION_THRESHOLD, IS_CLOCKED_INTF);
  end

  always @(scemi_infra_pkg::svc_ev) begin
    if (pid >= 0) scemi_hdl_sync_out(pid);
  end

  always @(c_notify_ev) begin
    if (pid >= 0) begin
      scemi_hdl_dispatch_out(pid, $time * TIME_UNIT_PS);
      -> scemi_infra_pkg::svc_ev;
    end
  end

  function int try_send(input int byte_offset, input int num_elements, input bit [PAYLOAD_MAX_BITS-1:0] data, input bit eom);
    bit [WIRE_BITS-1:0] wd;
    int r;
    wd = '0;
    wd[PAYLOAD_MAX_BITS-1:0] = data;
    if (pid < 0 || scemi_hdl_check_out(pid, $time * TIME_UNIT_PS, num_elements, -1) == 0) return 0;
    r = scemi_hdl_try_send(pid, $time * TIME_UNIT_PS, byte_offset, num_elements, wd, eom);
    if (IS_CLOCKED_INTF == 0) -> c_notify_ev;
    else scemi_hdl_dispatch_out(pid, $time * TIME_UNIT_PS);
    return r;
  endfunction

  function int try_flush();
    int r;
    if (pid < 0) return 1;
    r = scemi_hdl_try_flush(pid, $time * TIME_UNIT_PS);
    if (IS_CLOCKED_INTF == 0) -> c_notify_ev;
    else scemi_hdl_dispatch_out(pid, $time * TIME_UNIT_PS);
    return r;
  endfunction

  function int can_send();
    return (pid < 0) ? 0 : scemi_hdl_can_send(pid, $time * TIME_UNIT_PS);
  endfunction

  // Blocking send (5.8.4.2.1, reference model of 5.8.5.4.1): loops try_send until every element is accepted. The pipe's
  // eom autoflush (5.8.4.3.3), if enabled from the C side, flushes inside try_send.
  task automatic send(input int num_elements, input bit [PAYLOAD_MAX_BITS-1:0] data, input bit eom,
                      input int sync_control = IS_CLOCKED_INTF);
    int need = num_elements;
    int off = 0;
    int sent;
    if (pid >= 0) void'(scemi_hdl_check_out(pid, $time * TIME_UNIT_PS, num_elements, sync_control));
    sent = try_send(off, need, data, eom);
    need -= sent;
    off += sent * BYTES_PER_ELEMENT;
    while (need > 0) begin
      if (sync_control == 1 && IS_CLOCKED_INTF) @(posedge pipe_clock);
      else if (sync_control == 2 && IS_CLOCKED_INTF) @(negedge pipe_clock);
      else @(ok_to_send_event);
      sent = try_send(off, need, data, eom);
      need -= sent;
      off += sent * BYTES_PER_ELEMENT;
    end
    // 5.8.4.3.2: with autoflush a blocking send with eom does not return until the consumer has received everything
    if (eom && pid >= 0 && scemi_hdl_autoflush(pid) != 0) flush(sync_control);
  endtask

  // Blocking flush (5.8.4.2.1): returns when the C side has consumed everything sent before.
  task automatic flush(input int sync_control = IS_CLOCKED_INTF);
    while (try_flush() == 0) begin
      if (sync_control == 1 && IS_CLOCKED_INTF) @(posedge pipe_clock);
      else if (sync_control == 2 && IS_CLOCKED_INTF) @(negedge pipe_clock);
      else @(ok_to_send_event);
    end
  endtask

  modport send_if (import send, flush, try_send, try_flush, can_send);
endinterface

// ---------------------------------------------------------------------------------------------------------------------------
// Host service: instantiate once, with a free running clock. At every posedge the C side runs (host threads that can proceed,
// callbacks of pending notifies) and then every pipe interface delivers the notifies the C side raised.
// ---------------------------------------------------------------------------------------------------------------------------
module scemi_host #(
  parameter TIME_UNIT_PS = 1,
  parameter FINISH_WHEN_DONE = 1,     // $finish a few cycles after every host program has reported completion
  parameter WATCHDOG_CYCLES = 0       // > 0: $finish with a SCEMI WATCHDOG line after that many clocks
) (input bit clk);
  import "DPI-C" function void scemi_hdl_init();
  import "DPI-C" function void scemi_hdl_service(input longint unsigned t);
  import "DPI-C" function void scemi_hdl_finish(input longint unsigned t);
  import "DPI-C" function int scemi_hdl_poll_done();

  int cycles = 0;
  int done_cycles = 0;

  initial scemi_hdl_init();

  always @(posedge clk) begin
    scemi_hdl_service($time * TIME_UNIT_PS);
    -> scemi_infra_pkg::svc_ev;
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

  final scemi_hdl_finish($time * TIME_UNIT_PS);
endmodule
