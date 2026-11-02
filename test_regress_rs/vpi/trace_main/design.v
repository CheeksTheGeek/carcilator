// Tracing from a testbench main (VerilatedVcdC open/dump/close). Run with --trace.
module t (
    input clk
);
  reg [7:0] cnt = 0;
  reg [69:0] wide = 0;
  wire odd = cnt[0];
  real rl = 0.5;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    wide <= {wide[68:0], 1'b1};
    rl <= rl * 2.0;
    if (cnt == 5) begin
      $write("*-* All Finished *-*\n");
      $finish;
    end
  end
endmodule
