module decompose_struct(input logic [3:0] in, output logic [3:0] out);
  typedef struct packed {
    logic [3:0] hi;
    logic [3:0] lo;
  } pair_t;
  pair_t a, b;
  assign b = {a.lo + 4'd1, in};
  assign a = b;
  assign out = a.hi;
endmodule
