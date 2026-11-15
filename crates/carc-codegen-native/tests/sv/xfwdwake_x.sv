// Lane v9-fwdwake: four-state source with an X injected only into the forwarded bits: the field-grain X guard of the reader must test them too.
// forwarded-select X guard reducer: a is a reg with never-written X bits, written partly by clocked code
module xfwdwake_x;
  reg clk = 0;
  always #5 clk = !clk;
  reg [7:0] n = 0;
  int unk = 0;
  int h = 0;
  logic [31:0] a = 32'h0000_0000;
  logic [3:0] b; assign b = a[7:4];        // selection forward
  logic [3:0] r; assign r = b ^ a[23:20];  // narrow + forwarded
  logic [3:0] f1; assign f1 = a[31:28] ^ 4'h3;
  logic [3:0] f2; assign f2 = a[15:12] ^ 4'h5;
  logic [15:0] chk = 0;
  always @(posedge clk) begin
    n <= n + 1;
    case (n % 3)
      0: a[7:4] <= a[7:4] + 4'h3;
      1: a[23:20] <= a[23:20] + 4'h5;
      default: a[31:28] <= a[31:28] + 4'h7;
    endcase
    if (n == 7) a[7:4] <= 4'bx01z;
    if (n == 8) a[7:4] <= 4'h6;
    if (n == 11) a[23:20] <= 4'b1xx0;
    if (n == 12) a[23:20] <= 4'h2;
    if ($isunknown(r)) unk <= unk + 1; else h <= h * 5 + r;
    chk <= {chk[11:0], r} ^ {8'b0, f1, f2};
  end
  initial begin
    #500;
    $display("unk=%0d h=%0d r=%h chk=%h f1=%h f2=%h a=%h", unk, h, r, chk, f1, f2, a);
    $finish;
  end
endmodule
