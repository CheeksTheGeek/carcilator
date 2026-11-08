// A shift whose amount is wider than 128 bits (`{248'h0, idx}`), as Chisel emits for `x >> idx` and
// `1 << idx` on a 256-bit vector, stays in the static path.
module top;
  bit clk = 0;
  always #5 clk = ~clk;
  bit [7:0] n = 0;
  bit [255:0] valid = 0;
  bit [3:0] g = 0;
  bit [255:0] bus = 256'h0123456789abcdef_fedcba9876543210_0f1e2d3c4b5a6978_8796a5b4c3d2e1f0;
  wire [255:0] hit = valid >> {248'h0, n[7:4], g};
  wire [255:0] sh = bus >> {248'h0, n[4:0], g[0], 2'h0};
  wire [255:0] big = bus >> {n[0], 255'h0} | bus << {n[1], 100'h0, n};
  always @(posedge clk) begin
    n <= n + 8'd37;
    g <= g + 4'd3;
    valid <= {256{n[0]}} & 256'h1 << {248'h0, n[7:4], g} | valid;
    if (n > 240) $finish;
    $display("%h %h %h %h", valid, hit, sh, big);
  end
endmodule
