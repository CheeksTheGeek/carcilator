// A Z-driven net in a two-state design: the design is elaborated with four-state nets (Z reaches
// the net) and the read is cast to two-state, so Z prints as 0 like Verilator.
module tristate_single_driver;
  logic en;
  logic [3:0] a;
  wire [3:0] y;
  assign y = en ? a : 4'bz;
  initial begin
    a = 4'h5; en = 1;
    #1 $display("%b", y);
    en = 0;
    #1 $display("%b", y);
  end
endmodule
