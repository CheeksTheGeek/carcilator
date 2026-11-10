// An input left open with `.i()` is unconnected and its default value is not used (LRM 23.3.2.2); an omitted one takes the default (23.2.2.4).
module d0 #(parameter bit [31:0] P = 32'h12345678) (input logic [31:0] i = P, input logic r, output logic [31:0] o);
  assign o = i;
endmodule
module d1 (input wire [3:0] i = 4'h9, output logic [3:0] o);
  assign o = i;
endmodule
module t;
  wire [31:0] a0, a2, b0, b2; wire [3:0] a1, b1;
  logic r;
  d0 u0(.r(r), .o(a0));
  d0 #(.P(7)) u2(.r(r), .o(a2));
  d1 u1(.o(a1));
  d0 v0(.i(), .r(r), .o(b0));
  d0 #(.P(7)) v2(.i(), .r(r), .o(b2));
  d1 v1(.i(), .o(b1));
  initial begin #1 $display("%h %h %h | %h %h %h", a0, a1, a2, b0, b1, b2); $finish; end
endmodule
