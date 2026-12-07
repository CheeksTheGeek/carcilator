// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SCE-MI 2.4 macro-based interface, hardware side (5.2): SceMiMessageInPort, SceMiMessageOutPort, SceMiClockPort, SceMiClockControl,
// and the service module scemi_mi_host, as an implementation of the infrastructure for Carcilator (DPI to crates/scemi, the
// `scemi_dpi_mi!` wrappers of crates/scemi-carc).
//
// Timing of one uclock cycle (period 2 * SCEMI_UCLK_HALF_PS; uclock rises first at SCEMI_UCLK_HALF_PS), defined here:
//   rising edge      every instance samples the signals it sees (before the edge: transactors use non-blocking assignments);
//   + HALF/2         the infrastructure evaluates the edge (one call per edge, idempotent: the first instance to reach it does the
//                    work) and the host side runs;
//   falling edge     every instance drives what the infrastructure decided for the NEXT rising edge (TransmitReady, Message,
//                    ReceiveReady, CclockEnabled, Ureset, Creset, the cclock level).
// So every output of a macro changes half a uclock after the edge that caused it (5.2.5.2 note: enabled signals may transition on
// negedges); no result depends on the order of the instances.
//
// Every macro generates its own copy of uclock from SCEMI_UCLK_HALF_PS (all copies are identical).
// A cclock edge coincides with a uclock rising edge: a posedge active don't care clock (DutyHi = 0) is `Cclock = uclock & enable`, a
// negedge active don't care clock (DutyLo = 0) is `~(uclock & enable)`, a clock that specifies both edges is
// `uclock ? level_after_the_edge : level_before`; so a DUT flop on Cclock samples the values the transactor's uclock flops held
// before the edge (they update with non-blocking assignments).
//
// Names (defined here): the transactor of a port is the instance that contains it, the port name its instance label; the clock name
// is the instance label of the SceMiClockPort.

`timescale 1ps/1ps

`ifndef SCEMI_UCLK_HALF_PS
`define SCEMI_UCLK_HALF_PS 5000
`endif

`define SCEMI_MI_WIRE_BITS 512

module scemi_mi_clk (output logic uclk);
  initial uclk = 1'b0;
  always #(`SCEMI_UCLK_HALF_PS) uclk = ~uclk;
endmodule

// ---------------------------------------------------------------------------------------------------------------------------
module SceMiMessageInPort #(
  parameter int PortWidth = 1,
  parameter int PortPriority = 0   // no longer used (5.2.3.1)
) (
  output logic TransmitReady,
  input  logic ReceiveReady,
  output logic [PortWidth-1:0] Message
);
  import "DPI-C" function int scemi_mi_reg_in(input string path, input int width);
  import "DPI-C" function void scemi_mi_sample_in(input int id, input bit rr, input bit tr, input bit [`SCEMI_MI_WIRE_BITS-1:0] data);
  import "DPI-C" function void scemi_mi_step(input longint unsigned e, input longint unsigned t);
  import "DPI-C" function void scemi_mi_drive_in(input int id, output bit tr, output bit [`SCEMI_MI_WIRE_BITS-1:0] data);

  if (PortWidth > `SCEMI_MI_WIRE_BITS) begin : g_too_wide
    $error("SceMiMessageInPort %m: PortWidth %0d exceeds %0d bits", PortWidth, `SCEMI_MI_WIRE_BITS);
  end

  logic uclk;
  scemi_mi_clk u_clk (.uclk(uclk));
  int id = -1;
  longint unsigned e = 0;
  bit tr_d;
  bit [`SCEMI_MI_WIRE_BITS-1:0] wide, dd;
  initial begin
    TransmitReady = 1'b0;
    Message = '0;
    id = scemi_mi_reg_in($sformatf("%m"), PortWidth);
  end
  always @(posedge uclk) begin
    wide = '0;
    wide[PortWidth-1:0] = Message;
    scemi_mi_sample_in(id, ReceiveReady, TransmitReady, wide);
    #(`SCEMI_UCLK_HALF_PS / 2);
    scemi_mi_step(e, $time);
    @(negedge uclk);
    scemi_mi_drive_in(id, tr_d, dd);
    TransmitReady = tr_d;
    Message = dd[PortWidth-1:0];
    e = e + 1;
  end
endmodule

// ---------------------------------------------------------------------------------------------------------------------------
module SceMiMessageOutPort #(
  parameter int PortWidth = 1,
  parameter int PortPriority = 0   // no longer used
) (
  input  logic TransmitReady,
  output logic ReceiveReady,
  input  logic [PortWidth-1:0] Message
);
  import "DPI-C" function int scemi_mi_reg_out(input string path, input int width);
  import "DPI-C" function void scemi_mi_sample_out(input int id, input bit tr, input bit rr, input bit [`SCEMI_MI_WIRE_BITS-1:0] data);
  import "DPI-C" function void scemi_mi_step(input longint unsigned e, input longint unsigned t);
  import "DPI-C" function int scemi_mi_drive_out(input int id);

  if (PortWidth > `SCEMI_MI_WIRE_BITS) begin : g_too_wide
    $error("SceMiMessageOutPort %m: PortWidth %0d exceeds %0d bits", PortWidth, `SCEMI_MI_WIRE_BITS);
  end

  logic uclk;
  scemi_mi_clk u_clk (.uclk(uclk));
  int id = -1;
  longint unsigned e = 0;
  bit [`SCEMI_MI_WIRE_BITS-1:0] wide;
  initial begin
    ReceiveReady = 1'b0;
    id = scemi_mi_reg_out($sformatf("%m"), PortWidth);
  end
  always @(posedge uclk) begin
    wide = '0;
    wide[PortWidth-1:0] = Message;
    scemi_mi_sample_out(id, TransmitReady, ReceiveReady, wide);
    #(`SCEMI_UCLK_HALF_PS / 2);
    scemi_mi_step(e, $time);
    @(negedge uclk);
    ReceiveReady = (scemi_mi_drive_out(id) != 0);
    e = e + 1;
  end
endmodule

// ---------------------------------------------------------------------------------------------------------------------------
// FAULT_MIDEDGE = 1 delays the cclock of a posedge active don't care clock by a quarter uclock (the checker self test of 5.2.4.5).
module SceMiClockPort #(
  parameter int ClockNum = 1,
  parameter int RatioNumerator = 1,
  parameter int RatioDenominator = 1,
  parameter int DutyHi = 0,
  parameter int DutyLo = 100,
  parameter int Phase = 0,
  parameter int ResetCycles = 8,
  parameter int FAULT_MIDEDGE = 0
) (
  output logic Cclock,
  output logic Creset
);
  import "DPI-C" function int scemi_mi_reg_clock(input string path, input int num, input int rn, input int rd, input int hi,
                                                 input int lo, input int phase, input int rc);
  import "DPI-C" function void scemi_mi_sample_clock(input int id, input bit creset);
  import "DPI-C" function void scemi_mi_clock_edge(input int id, input longint unsigned t, input bit rising);
  import "DPI-C" function void scemi_mi_step(input longint unsigned e, input longint unsigned t);
  import "DPI-C" function void scemi_mi_drive_clock(input int id, output bit creset, output bit ureset, output bit en_pos,
                                                    output bit en_neg, output bit lvl_next);

  logic uclk, uclk_q;
  scemi_mi_clk u_clk (.uclk(uclk));
  always @(uclk) uclk_q <= #(`SCEMI_UCLK_HALF_PS / 2) uclk;
  int id = -1;
  longint unsigned e = 0;
  bit cr, ur, ep, en, lv;
  logic pos_en_i = 1'b0, neg_en_i = 1'b0, pos_en_d = 1'b0, neg_en_d = 1'b0, lvl_cur = 1'b0, lvl_next = 1'b0;
  // FAULT_MIDEDGE: the enable and the clock are both delayed by a quarter uclock, so the cclock edges are clean but off the uclock edge
  wire pos_en = (FAULT_MIDEDGE != 0) ? pos_en_d : pos_en_i;
  wire neg_en = (FAULT_MIDEDGE != 0) ? neg_en_d : neg_en_i;
  always @(negedge uclk_q) begin
    pos_en_d = pos_en_i;
    neg_en_d = neg_en_i;
  end

  wire uclk_g = (FAULT_MIDEDGE != 0) ? uclk_q : uclk;
  generate
    if (DutyHi == 0) begin : g_pos
      assign Cclock = uclk_g & pos_en;
    end else if (DutyLo == 0) begin : g_neg
      assign Cclock = ~(uclk_g & neg_en);
    end else begin : g_both
      assign Cclock = uclk ? lvl_next : lvl_cur;
    end
  endgenerate

  initial begin
    Creset = 1'b0;
    id = scemi_mi_reg_clock($sformatf("%m"), ClockNum, RatioNumerator, RatioDenominator, DutyHi, DutyLo, Phase, ResetCycles);
  end

  always @(posedge uclk) begin
    scemi_mi_sample_clock(id, Creset);
    #(`SCEMI_UCLK_HALF_PS / 2);
    scemi_mi_step(e, $time);
    lvl_cur = lvl_next;           // uclock is high: Cclock shows lvl_next, so this is not visible
    @(negedge uclk);
    scemi_mi_drive_clock(id, cr, ur, ep, en, lv);
    Creset = cr;
    pos_en_i = ep;
    neg_en_i = en;
    lvl_next = lv;
    e = e + 1;
  end

  // every transition of Cclock is reported with its time (a cclock edge must be on a uclock edge, 5.2.4.5)
  always @(posedge Cclock) scemi_mi_clock_edge(id, $time, 1'b1);
  always @(negedge Cclock) scemi_mi_clock_edge(id, $time, 1'b0);
endmodule

// ---------------------------------------------------------------------------------------------------------------------------
module SceMiClockControl #(
  parameter int ClockNum = 1
) (
  output logic Uclock,
  output logic Ureset,
  input  logic ReadyForCclock,
  output logic CclockEnabled,
  input  logic ReadyForCclockNegEdge,
  output logic CclockNegEdgeEnabled
);
  import "DPI-C" function int scemi_mi_reg_ctl(input int num, input string path);
  import "DPI-C" function void scemi_mi_sample_ctl(input int id, input bit rdy, input bit rdyn, input bit en, input bit enn,
                                                   input bit ureset);
  import "DPI-C" function void scemi_mi_step(input longint unsigned e, input longint unsigned t);
  import "DPI-C" function void scemi_mi_drive_ctl(input int id, output bit ureset, output bit en_pos, output bit en_neg);

  scemi_mi_clk u_clk (.uclk(Uclock));
  int id = -1;
  longint unsigned e = 0;
  bit ur, ep, en;
  initial begin
    Ureset = 1'b1;
    CclockEnabled = 1'b0;
    CclockNegEdgeEnabled = 1'b0;
    id = scemi_mi_reg_ctl(ClockNum, $sformatf("%m"));
  end
  always @(posedge Uclock) begin
    scemi_mi_sample_ctl(id, ReadyForCclock, ReadyForCclockNegEdge, CclockEnabled, CclockNegEdgeEnabled, Ureset);
    #(`SCEMI_UCLK_HALF_PS / 2);
    scemi_mi_step(e, $time);
    @(negedge Uclock);
    scemi_mi_drive_ctl(id, ur, ep, en);
    Ureset = ur;
    CclockEnabled = ep;
    CclockNegEdgeEnabled = en;
    e = e + 1;
  end
endmodule

// ---------------------------------------------------------------------------------------------------------------------------
// The host service of the macro-based example: starts the host programs, ends the run when they report completion.
module scemi_mi_host #(
  parameter int FINISH_WHEN_DONE = 1,
  parameter int WATCHDOG_CYCLES = 0
);
  import "DPI-C" function void scemi_hdl_init();
  import "DPI-C" function void scemi_hdl_finish(input longint unsigned t);
  import "DPI-C" function int scemi_hdl_poll_done();
  import "DPI-C" function void scemi_mi_cfg(input longint unsigned period_ps);

  logic uclk;
  scemi_mi_clk u_clk (.uclk(uclk));
  int cycles = 0;
  int done_cycles = 0;
  initial begin
    scemi_mi_cfg(2 * `SCEMI_UCLK_HALF_PS);
    scemi_hdl_init();
  end
  always @(posedge uclk) begin
    cycles <= cycles + 1;
    if (FINISH_WHEN_DONE != 0 && scemi_hdl_poll_done() != 0) begin
      done_cycles <= done_cycles + 1;
      if (done_cycles == 4) $finish;
    end
    if (WATCHDOG_CYCLES > 0 && cycles == WATCHDOG_CYCLES) begin
      $display("SCEMI WATCHDOG: no completion after %0d uclock cycles", WATCHDOG_CYCLES);
      $finish;
    end
  end
  final scemi_hdl_finish($time);
endmodule
