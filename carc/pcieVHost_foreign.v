//=============================================================
// PcieVhost for Carcilator, foreign-module form: the Rust pcieVhost model behind the same module (parameters and ports as
// verilog/pcieVHost/pcieVHost.v of pcieVhost, Copyright (c) Simon Southwell, GPL-3.0-or-later).
//
// The clock tree of the original wrapper (Gen2Clk: clk_div2 + clkmux) stays SystemVerilog; the model is a Carcilator foreign
// module (Carcilator docs/design/foreign.md) clocked on clk_main: PcieVhostCore's body is the Rust type
// pcievhost_carc::PcieVhostCore (crates/pcievhost-carc), evaluated at each rising edge, outputs applied like nonblocking
// assignments. For any other tool PcieVhostCore is an empty black box (the attributes are ignored).
//
// Build: carc/build_foreign.sh <out dir>   (+PVH_SCENARIO=<name> at run time; PVH_TRACE_DIR=<dir> for the G3 trace)
//=============================================================

`ifdef VPROC_SV
`include "allheaders.v"
`endif

`WsTimeScale

(* carc_foreign = "pcievhost_carc::PcieVhostCore", carc_clock = "Clk" *)
module PcieVhostCore
#(
  parameter         LinkWidth          = 16,
  parameter         NodeNum            = 8,
  parameter         EndPoint           = 0,
  parameter         DisableScrambling  = 0,
  parameter         Disable8b10b       = 0
)
(
  input             Clk,
  input             notReset,
  input             ElecIdleIn,
  input       [9:0] LinkIn0,   LinkIn1,   LinkIn2,   LinkIn3,
  input       [9:0] LinkIn4,   LinkIn5,   LinkIn6,   LinkIn7,
  input       [9:0] LinkIn8,   LinkIn9,   LinkIn10,  LinkIn11,
  input       [9:0] LinkIn12,  LinkIn13,  LinkIn14,  LinkIn15,
  output     [15:0] ElecIdleOut,
  output            Gen2ClkSel,
  output      [9:0] LinkOut0,  LinkOut1,  LinkOut2,  LinkOut3,
  output      [9:0] LinkOut4,  LinkOut5,  LinkOut6,  LinkOut7,
  output      [9:0] LinkOut8,  LinkOut9,  LinkOut10, LinkOut11,
  output      [9:0] LinkOut12, LinkOut13, LinkOut14, LinkOut15
);
endmodule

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
  output            Gen2ClkSel,

  output            ClkOut,

`ifdef VERILATOR
  output     [15:0] ElecIdleOut,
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

`ifndef VERILATOR
wire  [15:0] ElecIdleOut;
// (non-Verilator wrappers sense electrical idle as an all-Z lane; the model's LINK_STATE reads bit 0 of it under the
// Verilator wrapper, which is the form this shell is built for)
wire         ElecIdleIn = LinkIn0 === 10'bzzzzzzzzzz;
`endif

reg          clk_div2;
wire         clk_main;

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
    initial clk_div2 = 1'b1;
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

PcieVhostCore #(
  .LinkWidth         (LinkWidth),
  .NodeNum           (NodeNum),
  .EndPoint          (EndPoint),
  .DisableScrambling (DisableScrambling),
  .Disable8b10b      (Disable8b10b)
) core (
  .Clk         (clk_main),
  .notReset    (notReset),
  .ElecIdleIn  (ElecIdleIn),
  .LinkIn0 (LinkIn0),   .LinkIn1 (LinkIn1),   .LinkIn2 (LinkIn2),   .LinkIn3 (LinkIn3),
  .LinkIn4 (LinkIn4),   .LinkIn5 (LinkIn5),   .LinkIn6 (LinkIn6),   .LinkIn7 (LinkIn7),
  .LinkIn8 (LinkIn8),   .LinkIn9 (LinkIn9),   .LinkIn10(LinkIn10),  .LinkIn11(LinkIn11),
  .LinkIn12(LinkIn12),  .LinkIn13(LinkIn13),  .LinkIn14(LinkIn14),  .LinkIn15(LinkIn15),
  .ElecIdleOut (ElecIdleOut),
  .Gen2ClkSel  (Gen2ClkSel),
  .LinkOut0 (LinkOut0),  .LinkOut1 (LinkOut1),  .LinkOut2 (LinkOut2),  .LinkOut3 (LinkOut3),
  .LinkOut4 (LinkOut4),  .LinkOut5 (LinkOut5),  .LinkOut6 (LinkOut6),  .LinkOut7 (LinkOut7),
  .LinkOut8 (LinkOut8),  .LinkOut9 (LinkOut9),  .LinkOut10(LinkOut10), .LinkOut11(LinkOut11),
  .LinkOut12(LinkOut12), .LinkOut13(LinkOut13), .LinkOut14(LinkOut14), .LinkOut15(LinkOut15)
);

endmodule
