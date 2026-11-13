// v9-bench trick 1 probe: E203-style X checkers. `sirv_gnrl_xchecker` is a clocked concurrent assertion on a reduction-XOR of a
// bus (LRM 16.14, 16.9) and `sirv_gnrl_dffs` has an immediate assertion in always_comb (16.3); E203 instantiates ~480 of them.
// At the LRM default every one becomes a Timed (event-driven) unit; with --legacy-assertions they are static.
// Measure: perf stat -e instructions:u ./Vsim  (default vs --two-state vs --two-state --legacy-assertions).
module xchecker #(parameter DW = 32) (input [DW-1:0] i_dat, input clk);
  CHECK_THE_X_VALUE:
  assert property (@(posedge clk) ((^(i_dat)) !== 1'bx))
  else $fatal(1, "X detected");
endmodule
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [63:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 64'd1;
  generate for (genvar i = 0; i < 400; i++) begin : g
    wire [31:0] d = cnt[31:0] ^ (32'd1 << (i % 32));
    xchecker #(.DW(32)) u (.i_dat(d), .clk(clk));
  end endgenerate
  initial begin
    #400000;
    $display("done %0d", cnt);
    $finish;
  end
endmodule
