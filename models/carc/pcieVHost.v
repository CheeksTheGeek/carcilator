//=============================================================
// PcieVhost for Carcilator: the Rust pcieVhost model behind the same module (parameters and ports as
// verilog/pcieVHost/pcieVHost.v of pcieVhost, Copyright (c) Simon Southwell, GPL-3.0-or-later).
//
// The C model talked to its wrapper through VProc, one register access at a time. The Rust model owns the
// wrapper's register file (crates/pcievhost/src/bus.rs), so this shell is the clock tree and one DPI call per
// clk_main rising edge: the raw pins in, the raw pins out. Everything else of the original wrapper (lane
// inversion/reversal, electrical idle forcing, clock count, reset state) happens in Rust.
//
// Build: carcilator ... carc/pcieVHost.v carc/dpi.rs --rust-dep pcievhost=crates/pcievhost
//        --rust-dep pcievhost_scenarios=crates/pcievhost-scenarios   (+PVH_SCENARIO=<name> at run time)
//=============================================================

`ifdef VPROC_SV
`include "allheaders.v"
`endif

`WsTimeScale

module PcieVhost
#(
  parameter         LinkWidth          = 16,
  parameter         NodeNum            = 8,
  parameter         EndPoint           = 0,
  parameter         DisableScrambling  = 0,
  parameter         Disable8b10b       = 0,
  parameter         Gen2Clk            = 0
)
(
  input             Clk,
  input             notReset,
  output reg        Gen2ClkSel,

  output            ClkOut,

`ifdef VERILATOR
  output reg [15:0] ElecIdleOut,
  input             ElecIdleIn,
`endif

  input       [9:0] LinkIn0,   LinkIn1,   LinkIn2,   LinkIn3,
  input       [9:0] LinkIn4,   LinkIn5,   LinkIn6,   LinkIn7,
  input       [9:0] LinkIn8,   LinkIn9,   LinkIn10,  LinkIn11,
  input       [9:0] LinkIn12,  LinkIn13,  LinkIn14,  LinkIn15,
  output      [9:0] LinkOut0,  LinkOut1,  LinkOut2,  LinkOut3,
  output      [9:0] LinkOut4,  LinkOut5,  LinkOut6,  LinkOut7,
  output      [9:0] LinkOut8,  LinkOut9,  LinkOut10, LinkOut11,
  output      [9:0] LinkOut12, LinkOut13, LinkOut14, LinkOut15
);

import "DPI-C" function void pvh_init (input int node, input int lanes, input int ep, input int disable_scrambling,
                                       input int disable_8b10b, input string scenario);
// returns 0 run, 1 $stop, 2 $finish, 3 fatal
import "DPI-C" function int  pvh_clock(input int node, input logic [159:0] link_in, input logic [15:0] elec_idle_in,
                                       input logic [15:0] rx_detect, input bit not_reset, output logic [159:0] link_out,
                                       output logic [15:0] elec_idle_out, output bit gen2_sel);

`ifndef VERILATOR
reg   [15:0] ElecIdleOut;
wire  [15:0] ElecIdleInW = {LinkIn15 === 10'bzzzzzzzzzz, LinkIn14 === 10'bzzzzzzzzzz, LinkIn13 === 10'bzzzzzzzzzz, LinkIn12 === 10'bzzzzzzzzzz,
                            LinkIn11 === 10'bzzzzzzzzzz, LinkIn10 === 10'bzzzzzzzzzz, LinkIn9  === 10'bzzzzzzzzzz, LinkIn8  === 10'bzzzzzzzzzz,
                            LinkIn7  === 10'bzzzzzzzzzz, LinkIn6  === 10'bzzzzzzzzzz, LinkIn5  === 10'bzzzzzzzzzz, LinkIn4  === 10'bzzzzzzzzzz,
                            LinkIn3  === 10'bzzzzzzzzzz, LinkIn2  === 10'bzzzzzzzzzz, LinkIn1  === 10'bzzzzzzzzzz, LinkIn0  === 10'bzzzzzzzzzz};
`else
// (the Verilator wrapper's ElecIdleIn is one bit: the partner's 16-bit ElecIdleOut arrives truncated, LINK_STATE reads it
// zero-extended)
wire  [15:0] ElecIdleInW = {15'h0000, ElecIdleIn};
`endif

reg  [159:0] OutBus;
reg          clk_div2;
wire         clk_main;
string       Scenario;

// Flags for not valid data on links
wire  [15:0] RxDetect   = {^LinkOut15 === 1'bx, ^LinkOut14 === 1'bx, ^LinkOut13 === 1'bx, ^LinkOut12 === 1'bx,
                           ^LinkOut11 === 1'bx, ^LinkOut10 === 1'bx, ^LinkOut9  === 1'bx, ^LinkOut8  === 1'bx,
                           ^LinkOut7  === 1'bx, ^LinkOut6  === 1'bx, ^LinkOut5  === 1'bx, ^LinkOut4  === 1'bx,
                           ^LinkOut3  === 1'bx, ^LinkOut2  === 1'bx, ^LinkOut1  === 1'bx, ^LinkOut0  === 1'bx};

// --------------------------------
// Internal clocks (as the original wrapper)
// --------------------------------
generate
  if (Gen2Clk == 0)
  begin
    assign clk_main = Clk;
  end
  else
  begin
    always @(posedge Clk)
    begin
        clk_div2 <= ~clk_div2;
    end

    clkmux clkmux_i
    (
      .aresetn (1'b1),
      .clka    (Clk),
      .clkb    (clk_div2),
      .sel     (Gen2ClkSel),
      .clkout  (clk_main)
    );
  end
endgenerate

assign ClkOut = clk_main;

initial
begin
    OutBus      = 160'h0;
    ElecIdleOut = 16'hffff;
    Gen2ClkSel  = 1'b0;
    clk_div2    = 1'b1;
    if (!$value$plusargs("PVH_SCENARIO=%s", Scenario))
        Scenario = "usercode";
    pvh_init(NodeNum, LinkWidth, EndPoint, DisableScrambling, Disable8b10b, Scenario);
end

// One model clock per clk_main rising edge
always @(posedge clk_main)
begin : model_clock
    reg [159:0] o;
    reg  [15:0] ei;
    bit         g2;
    int         ctl;
    ctl = pvh_clock(NodeNum,
                    {LinkIn15, LinkIn14, LinkIn13, LinkIn12, LinkIn11, LinkIn10, LinkIn9, LinkIn8,
                     LinkIn7,  LinkIn6,  LinkIn5,  LinkIn4,  LinkIn3,  LinkIn2,  LinkIn1, LinkIn0},
                    ElecIdleInW, RxDetect, notReset, o, ei, g2);
    OutBus      = o;
    ElecIdleOut = ei;
    Gen2ClkSel  = g2;
    case (ctl)
      1: $stop;
      2: $finish;
      3: `fatal
      default: ;
    endcase
end

// (electrical idle and the lane mapping are applied in Rust: OutBus is the final pin value of every lane)
assign {LinkOut15, LinkOut14, LinkOut13, LinkOut12, LinkOut11, LinkOut10, LinkOut9, LinkOut8,
        LinkOut7,  LinkOut6,  LinkOut5,  LinkOut4,  LinkOut3,  LinkOut2,  LinkOut1, LinkOut0} = OutBus;

`ifdef PVH_TRACE
// Same trace as the oracle wrapper (carc-models G3): settled outputs at each falling edge
integer pvh_trace_fd;
initial pvh_trace_fd = $fopen($sformatf("pvh_trace_%0d.txt", NodeNum), "w");
final $fclose(pvh_trace_fd);
always @(negedge clk_main)
    $fwrite(pvh_trace_fd, "O %0t %04h %03h %03h %03h %03h %03h %03h %03h %03h %03h %03h %03h %03h %03h %03h %03h %03h\n", $time, ElecIdleOut,
            LinkOut0, LinkOut1, LinkOut2, LinkOut3, LinkOut4, LinkOut5, LinkOut6, LinkOut7,
            LinkOut8, LinkOut9, LinkOut10, LinkOut11, LinkOut12, LinkOut13, LinkOut14, LinkOut15);
`endif

endmodule
