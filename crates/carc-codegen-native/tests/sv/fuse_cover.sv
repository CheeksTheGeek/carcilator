// Coverage locals: `v` is assembled from four constant bit writes and only read afterwards, so
// it holds nothing of its previous value and lives in the cluster function. `p` has a bit nobody
// drives (the old bit survives), `q` is read by the flop: both stay stored.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] a = 1, b = 3;
  reg [31:0] sum = 0;
  integer cyc = 0;
  wire [3:0] v;
  assign v[0] = a[0] ^ b[0];
  assign v[1] = a[1] & b[1];
  assign v[2] = a[2] | b[2];
  assign v[3] = ~a[3];
  wire [3:0] p;
  assign p[0] = v[0] ^ a[4];
  assign p[1] = v[1] | b[4];
  assign p[2] = v[2] & a[5];
  wire [3:0] q;
  assign q[0] = |v;
  assign q[1] = ^v;
  assign q[2] = &v;
  assign q[3] = p[0] ^ p[3];
  always @(posedge clk) begin
    a <= a + 8'd5;
    b <= b ^ {4'b0, q} ^ {4'b0, p};
    sum <= sum * 31 + {28'b0, q};
    cyc <= cyc + 1;
    if (cyc == 60) begin
      $display("sum=%h a=%h b=%h", sum, a, b);
      $finish;
    end
  end
endmodule
