// A 36-bit vector (nine 4-bit entries, like CVA6's scoreboard `clobber_fu`) written one entry per
// assign and read entry by entry by many assigns: only entry 0 ever changes, so the readers of the
// other bytes must not run (slice marks on a variable narrower than 128 bit, CARC_NO_SLICE_NARROW).
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0;
  reg [3:0] r0 = 0;
  reg [3:0] rs [1:8];
  logic [35:0] fu;
  logic [3:0] o [0:35];
  integer i;
  initial for (i = 1; i < 9; i++) rs[i] = i[3:0];
  assign fu[3:0] = r0;
  genvar j, k;
  generate for (j = 1; j < 9; j++) begin : w
    assign fu[4*j +: 4] = rs[j];
  end endgenerate
  generate for (j = 0; j < 9; j++) begin : g
    for (k = 0; k < 4; k++) begin : h
      assign o[4*j+k] = fu[4*j +: 4] + k[3:0];
    end
  end endgenerate
  reg [7:0] acc = 0;
  always @(posedge clk) begin
    r0 <= r0 + 4'd3;
    n <= n + 1;
    acc <= acc + o[0] + o[35 - 1] + o[17] + o[30];
    if (n == 8'd100) begin
      $display("acc=%0d r0=%0d", acc, r0);
      $finish;
    end
  end
endmodule
