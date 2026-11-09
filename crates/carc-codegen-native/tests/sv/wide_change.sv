// Change detection of wide (more than 128 bit) cluster outputs: a whole-value compare of an
// array-typed output and a byte-range compare of a sliced one must see every change.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [63:0] x = 64'h0123456789abcdef;
  reg [31:0] h = 0;
  integer cyc = 0;
  wire [199:0] w200 = {x, x ^ 64'h5555, x[31:0] + 32'd3, 8'h5a};
  wire [447:0] w448 = {w200, w200 ^ {x, x, x, x[7:0]}, w200[100:0], 47'd1};
  wire [199:0] v200 = w200 ^ {x[7:0], w200[191:0]};
  wire [447:0] v448 = w448 + {384'd0, x};
  reg [7:0] a, b, c, e;
  always @(posedge clk) begin
    x <= {x[62:0], x[63] ^ x[60]} + 64'd1;
    a <= a + v200[7:0] + v200[199:192];
    b <= b ^ v448[440:433] ^ v448[7:0];
    c <= c + w448[300:293] + w200[150:143];
    e <= e ^ v448[250:243];
    h <= h * 33 + {8'd0, a, b} + {8'd0, c, e};
    cyc <= cyc + 1;
    if (cyc == 300) begin
      $display("h=%h a=%h b=%h c=%h e=%h", h, a, b, c, e);
      $finish;
    end
  end
  initial begin a = 0; b = 0; c = 0; e = 0; end
endmodule
