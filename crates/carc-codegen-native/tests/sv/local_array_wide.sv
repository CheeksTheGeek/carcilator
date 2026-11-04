// A conditional between two unpacked arrays of 256-bit elements (a local temporary array of wide
// elements; aes_cipher_core key_full_d shape).
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  bit [255:0] a [2];
  bit [255:0] b [2];
  bit [255:0] c [2];
  bit [255:0] q [2];
  bit sel;
  int n = 0;
  always_comb begin
    q = sel ? a : b;
  end
  always_comb begin
    case (n % 3)
      0: c = a;
      1: c = sel ? a : b;
      default: c = b;
    endcase
  end
  always @(posedge clk) begin
    n <= n + 1;
    sel <= n[0] ^ n[2];
    a[0] <= {8{32'(n)}} ^ 256'hfeed;
    a[1] <= ~a[0];
    b[0] <= a[1] + 256'(n);
    b[1] <= {a[0][127:0], b[0][255:128]};
    $display("%0d %b %h %h %h %h", n, sel, q[0], q[1], c[0], c[1]);
    if (n == 40) $finish;
  end
endmodule
