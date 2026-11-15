// Lane v9-fwdwake: two-state 32-bit source written by a comb gate, read by a comb reader and a clocked reader through a narrow select and a
// forwarded select (`CARC_CLUSTER=1 CARC_SLICE_WIDE_MIN=1`): a change of only the forwarded bits must wake the reader (slice marks).
// forwarded-select wake reducer
module xfwdwake_s;
  reg clk = 0;
  always #5 clk = !clk;
  reg [7:0] n = 0;
  bit [31:0] x = 0;
  bit [31:0] a; assign a = x + 32'h0;   // comb writer (a gate), not a copy
  bit [3:0] b; assign b = a[7:4];       // forwarded select
  bit [3:0] r; assign r = b ^ a[23:20]; // comb reader: narrow a[23:20] + forwarded a[7:4]
  bit [3:0] f1; assign f1 = a[31:28] ^ 4'h3;
  bit [3:0] f2; assign f2 = a[15:12] ^ 4'h5;
  bit [3:0] s = 0;
  bit [15:0] chk = 0;
  always @(posedge clk) begin
    n <= n + 1;
    case (n % 3)
      0: x <= x ^ 32'h0000_00f0;
      1: x <= x ^ 32'h00f0_0000;
      default: x <= x ^ 32'hf000_0000;
    endcase
    s <= b ^ a[23:20];
    chk <= {chk[11:0], r} ^ {8'b0, s, f1} ^ {12'b0, f2};
  end
  initial begin
    #400;
    $display("r=%h s=%h chk=%h f1=%h f2=%h a=%h", r, s, chk, f1, f2, a);
    $finish;
  end
endmodule
