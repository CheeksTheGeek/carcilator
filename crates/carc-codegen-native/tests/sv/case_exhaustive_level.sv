// A level-sensitive block whose `case` names every value of its two-state selector assigns `y` on
// every path: it is not a latch, so it stays on the static path although its selector is computed
// by combinational logic. The result must equal the interpreter's.
module t;
  reg clk = 0;
  reg [1:0] r = 0;
  reg [15:0] sum = 0;
  integer cyc = 0;
  wire s = r[0] ^ r[1];
  reg [1:0] y;
  reg [1:0] z;
  always @(s or r) begin
    case (s)
      1'b0: y = r + 2'd1;
      1'b1: y = ~r;
    endcase
  end
  always @(y or r) begin
    case (r)
      2'd0: z = y;
      2'd1: z = y + 2'd1;
      2'd2: z = ~y;
      2'd3: z = y ^ r;
    endcase
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    r <= r + 1;
    sum <= sum * 3 + {y, z};
    cyc <= cyc + 1;
    if (cyc == 40) begin
      $display("sum=%0d", sum);
      $finish;
    end
  end
endmodule
