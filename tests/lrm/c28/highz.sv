`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  wire n5, n6, n7;
  assign (highz1, strong0) n5 = 1'b1;   // 1 with highz1: drives nothing -> z
  assign (strong1, highz0) n6 = 1'b0;   // 0 with highz0: drives nothing -> z
  assign (highz1, strong0) n7 = 1'b0;   // 0 is a strong0 drive
  initial begin
    #1;
    `CHK("28.11.highz1-drives-z", n5 === 1'bz)
    `CHK("28.11.highz0-drives-z", n6 === 1'bz)
    `CHK("28.11.highz1-strong0-zero", n7 === 1'b0)
    $finish;
  end
endmodule
