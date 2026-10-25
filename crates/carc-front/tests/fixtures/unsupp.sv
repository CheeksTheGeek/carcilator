module unsupp(input logic [3:0] i, output logic [3:0] o);
  logic [3:0] acc;
  always_comb begin
    acc = 4'd0;
    for (int k = 0; k < 4; k++) acc = acc + i;
  end
  assign o = acc;
endmodule
