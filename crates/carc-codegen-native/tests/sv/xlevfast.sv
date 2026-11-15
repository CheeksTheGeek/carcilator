// Lane v9-c910b: a complete-sensitivity `always @(m[3:0])` (Verilator makes it combinational, so its cluster inlines the unguarded fast
// body) keeps a memo of its event terms for the four-state path (`lvi`/`lp`). The fast branch did not refresh it: after a pass of the
// fast branch the unit's memo still held the value of the last four-state pass, so when the cluster went back to the four-state path
// with the SAME event value the memo compare said "no change" and `o` kept the value the fast branch had stored for the other input.
// ct_idu_id_split_short's `always @(... split_short_inst0_data ...)` in XuanTie-C910 (docs/spikes/v9-c910.md).
// `xv` is the X that sends the cluster to its four-state path every second cycle; `z = xv & en` keeps the output known (an output that holds X
// would send the next pass down the four-state path too and refresh the memo); `o` must follow `m` every cycle (LRM 9.4.2).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg sel;
  reg [7:0] a;
  reg [3:0] xv;
  reg [3:0] cnt;
  reg en;
  initial begin sel = 0; a = 8'd5; xv = 4'd0; cnt = 0; en = 0; end
  always @(posedge clk) begin
    cnt <= cnt + 4'd1;
    en <= (cnt == 4'd14);
    sel <= ~sel;
    xv <= sel ? 4'd0 : 4'bxxxx;
    a <= 8'd5;
  end
  wire [7:0] m = sel ? a : 8'd0;
  wire [3:0] z = xv & {4{en}};
  reg [3:0] o;
  always @(m[3:0]) o = m[3:0] + 4'd3;
  always @(negedge clk) begin
    $display("cyc %0d sel=%b m=%h z=%h o=%h", cnt, sel, m, z, o);
    if (o !== (m[3:0] + 4'd3)) $display("STALE o=%h want %h", o, m[3:0] + 4'd3);
    if (cnt == 4'd9) $finish;
  end
endmodule
