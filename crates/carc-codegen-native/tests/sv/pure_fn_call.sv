// Event-driven threads (timed initials) calling functions that name no module variable: wide
// arguments and results, a callee, a package function, a narrow result, a signed argument.
package pk;
  function automatic logic [199:0] rot(logic [199:0] a, int n);
    return (a << n) | (a >> (200 - n));
  endfunction
endpackage

module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd3;

  function automatic logic [255:0] smear(logic [255:0] a);
    logic [255:0] r;
    r = a;
    for (int z = 0; z < 256; z++) r[z] = a[z] ^ a[(z + 1) % 256] ^ a[(z + 7) % 256];
    return r;
  endfunction
  function automatic logic [255:0] mix(logic [255:0] a, logic [255:0] b);
    logic [255:0] r;
    for (int i = 0; i < 4; i++) r[i*64 +: 64] = a[i*64 +: 64] ^ {b[i*64 +: 32], b[i*64 + 32 +: 32]};
    return smear(r);
  endfunction
  function automatic logic [7:0] fold(logic [255:0] a);
    logic [7:0] r;
    r = 0;
    for (int i = 0; i < 32; i++) r ^= a[i*8 +: 8];
    return r;
  endfunction
  function automatic signed [15:0] sgn(logic signed [11:0] a, logic signed [11:0] b);
    return a * b;
  endfunction

  logic [255:0] x;
  logic [199:0] y;
  logic [7:0] f;
  logic signed [11:0] s0, s1;
  initial begin
    x = 256'h0123456789abcdef_fedcba9876543210_0f1e2d3c4b5a6978_8796a5b4c3d2e1f0;
    y = 200'h123456789abcdef0123456789abcdef0123456789abcdef01;
    s0 = -12'sd37;
    s1 = 12'sd99;
    for (int k = 0; k < 6; k++) begin
      #3;
      x = mix(x, x << 7 ^ 256'(k));
      y = pk::rot(y, k + 3);
      f = fold(x);
      $display("%0t k=%0d x=%h y=%h f=%h sgn=%0d cnt=%0d", $time, k, x, y, f, sgn(s0, s1), cnt);
      s0 = s0 + 12'sd5;
    end
    $finish;
  end
endmodule
