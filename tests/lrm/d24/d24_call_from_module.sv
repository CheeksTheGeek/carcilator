program p; task automatic tk(); $display("x"); endtask endprogram
module t; initial t.u.tk(); p u(); endmodule
