module t #(parameter int N = 10, parameter int W = $clog2(N)) (input logic [W-1:0] a, output logic [$bits(a)-1:0] y,
          output logic [3:0] x, output logic [3:0] z, output logic o);
  localparam int L = $clog2(1) + $clog2(2) + $clog2(33) + $bits(logic [N:0]);
  localparam logic [3:0] XV = 4'bx01z;
  assign y = a;
  assign x = XV | 4'b0001;
  assign z = 4'bzzzz & a[0];
  assign o = (a === 'x) | (L == 20) | (4'bx === 4'bx);
endmodule
