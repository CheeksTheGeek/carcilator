module t;
  logic [7:0] a = 8'd5, b = 8'd3;
  wire [7:0] y, z, k, m, n, f;
  wire [3:0] p;
  wire r, bs;
  assign y = a + b;
  assign z = ~a;
  assign k = (a > b) ? a : 8'd9;
  assign m = {a[3:0], b[7:4]};
  assign p = a[7:4];
  assign n = 8'd200;
  assign r = &a;
  assign bs = a[2];
  assign f = $clog2(b) + 8'sd1;
  initial #10 $finish;
endmodule
