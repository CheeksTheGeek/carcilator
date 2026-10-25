// variable bit/array selects (bounds guards), wildcard compares, $isunknown, $countbits, x consts
module unknown_sel_t (input logic [3:0] a, input logic [2:0] s, input logic [1:0] t,
                      output logic [3:0] y1, output logic y2, y3, output logic [2:0] y4,
                      output logic [1:0] y5);
  logic [3:0] mem [0:2];
  logic [3:0] vec;
  logic [3:0] mem2 [0:1][0:2];
  assign y1 = {3'b0, a[s]};
  assign y2 = (a ==? 4'b1x0z);
  assign y3 = (a !=? 4'b1x0z) | $isunknown(a);
  assign y4 = $countbits(a, 1'b1, 1'bx);
  assign y5 = a[t +: 2];
  always_comb begin
    vec = a;
    vec[s] = 1'b1;
    mem[t] = a;
    mem2[t[0]][t] = a;
  end
  logic [3:0] r;
  assign r = mem[t] + mem2[t[0]][t] + vec + 4'bx0;
endmodule
