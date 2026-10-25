module dtypes(input logic [3:0] i, output logic [7:0] o);
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;
  pair_t p;
  logic [1:0][3:0] pa;
  logic [7:0] m2 [0:1][0:2];
  assign p = {i, i};
  assign pa = p;
  assign o = m2[1][2] ^ p;
endmodule
