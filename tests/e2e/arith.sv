module tb;
  logic [31:0] a, b, c;
  logic [63:0] w;
  logic signed [15:0] s;
  initial begin
    a = 32'hdead_beef; b = 32'd12345;
    c = (a ^ b) + (a >> 3) - (b << 2);
    w = {a, b} ^ {b, a};
    s = -16'sd300;
    $display("c=%h w=%h s=%0d", c, w, s);
    $display("lt=%b sh=%0d", a < b, s >>> 2);
    $finish;
  end
endmodule
