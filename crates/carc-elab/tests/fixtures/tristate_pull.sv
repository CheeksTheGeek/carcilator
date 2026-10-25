// tri1 net driven with Z: the pull-up must show (needs four-state nets and a four-state driver).
module tristate_pull;
  logic en;
  logic [3:0] a;
  tri1 [3:0] y;
  assign y = en ? a : 4'bz;
  initial begin
    a = 4'h5; en = 1;
    #1 $display("%b", y);
    en = 0;
    #1 $display("%b", y);
  end
endmodule
