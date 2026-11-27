// F5 probe: Xilinx BUFGCE_DIV unisim (patched copy), LiteDRAM's use: BUFGCE_DIVIDE=4, CE=1, CLR unconnected.
// iverilog: O toggles at I/4 (200 MHz for I=800 MHz): ~ 40 posedges in 200 ns.
`timescale 1ps/1ps
module tb;
  glbl glbl();
  reg i = 0; always #625 i = ~i;           // 800 MHz
  wire o;
  BUFGCE_DIV #(.BUFGCE_DIVIDE(4)) u (.I(i), .CE(1'b1), .O(o));
  integer ni = 0, no = 0;
  always @(posedge i) ni = ni + 1;
  always @(posedge o) no = no + 1;
  initial begin
    #200000 $display("I edges=%0d O edges=%0d (expect 4:1) first_toggle=%0d second_toggle=%0d div_bin=%0d gsr_muxed=%b ce_en=%b clr_xrm=%b",
        ni, no, u.first_toggle_count, u.second_toggle_count, u.BUFGCE_DIVIDE_BIN, u.gsr_muxed_sync, u.ce_en, u.clr_muxed_xrm);
    $finish;
  end
endmodule
