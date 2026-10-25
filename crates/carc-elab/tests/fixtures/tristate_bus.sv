// Two enable-gated drivers on one wire: only the enabled one shows, none gives Z (reads 0 in two-state).
module tri_bus;
  logic en0, en1;
  logic [3:0] a, b;
  wire [3:0] bus;
  assign bus = en0 ? a : 4'bz;
  assign bus = en1 ? b : 4'bz;
  initial begin
    a = 4'h3; b = 4'hc; en0 = 1; en1 = 0;
    #1 $display("%b", bus);
    en0 = 0; en1 = 1;
    #1 $display("%b", bus);
    en1 = 0;
    #1 $display("%b", bus);
  end
endmodule
