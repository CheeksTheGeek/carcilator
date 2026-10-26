// A `?` wildcard in a casez item is not a tri-state construct: the design stays two-state.
module casez_wildcard_two_state;
  wire [3:0] w = 4'd5;
  reg [1:0] r;
  always_comb
    casez (w)
      4'b1???: r = 2'd1;
      4'b01??: r = 2'd2;
      default: r = 2'd3;
    endcase
  initial begin
    #1 $display("r=%0d", r);
    $finish;
  end
endmodule
