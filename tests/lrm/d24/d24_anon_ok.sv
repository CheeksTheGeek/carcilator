package pk; program; function automatic int f(); return 5; endfunction endprogram endpackage
program p; import pk::*; initial begin if (f() == 5) $display("ok"); end endprogram
module t; p u(); endmodule
