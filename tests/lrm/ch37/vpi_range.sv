module leaf (input logic i, output logic o);
  assign o = i;
endmodule
module t;
  logic [0:3] asc;
  logic [3:1] mid [3:1];
  logic [5:2] two [4:3][1:0];
  wire [0:2] nw;
  wire [2:0] nd [2:1];
  event ev [1:0];
  typedef logic [0:2] tasc;
  typedef int ua [3:1];
  tasc vt;
  ua vu;
  logic [1:0] ii [1:0];
  logic oo [1:0];
  leaf ld [1:0] (.i(ii[0][0]), .o(oo));
  initial begin asc = 0; mid[1] = 0; two[3][0] = 0; vt = 0; vu[1] = 0; #1 $finish; end
endmodule
