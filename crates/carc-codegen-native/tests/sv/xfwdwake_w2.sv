// Lane v9-fwdwake: wide (256-bit) two-state source, byte slices, copy and selection forwards.
// forwarded-select wake reducer, wide source (byte pieces), copy forward + selection forward
module xfwdwake_w2;
  reg clk = 0;
  always #5 clk = !clk;
  reg [7:0] n = 0;
  bit [255:0] x = 0;
  bit [255:0] k = 256'h1;
  bit [255:0] a; assign a = x ^ k;       // comb writer, not a copy
  bit [255:0] c2; assign c2 = a;         // copy forward
  bit [3:0] b; assign b = a[7:4];        // selection forward
  bit [3:0] r; assign r = b ^ a[203:200] ^ c2[71:68];   // narrow + both forwards
  bit [3:0] f1; assign f1 = a[255:252] ^ 4'h3;
  bit [3:0] f2; assign f2 = a[135:132] ^ 4'h5;
  bit [3:0] f3; assign f3 = a[39:36] ^ 4'h6;
  bit [3:0] s = 0;
  bit [19:0] chk = 0;
  always @(posedge clk) begin
    n <= n + 1;
    case (n % 5)
      0: x[7:4] <= x[7:4] ^ 4'hf;
      1: x[203:200] <= x[203:200] ^ 4'hf;
      2: x[71:68] <= x[71:68] ^ 4'h5;
      3: x[255:252] <= x[255:252] ^ 4'h9;
      default: x[135:132] <= x[135:132] ^ 4'h3;
    endcase
    if (n == 7) x[7:4] <= 4'b0001;
    if (n == 8) x[71:68] <= 4'b1000;
    s <= b ^ a[203:200];
    chk <= {chk[15:0], r} ^ {8'b0, s, f1} ^ {12'b0, f2} ^ {16'b0, f3};
  end
  initial begin
    #500;
    $display("r=%b s=%b chk=%b f1=%b f2=%b f3=%b", r, s, chk, f1, f2, f3);
    $finish;
  end
endmodule
