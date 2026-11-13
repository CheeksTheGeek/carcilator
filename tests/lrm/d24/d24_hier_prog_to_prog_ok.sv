program a; int v = 7; endprogram
program b; initial begin #1 $display("v=%0d", t.ia.v); end endprogram
module t; a ia(); b ib(); endmodule
