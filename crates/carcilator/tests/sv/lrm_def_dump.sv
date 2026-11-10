module t;
  reg x = 0;
  initial begin $dumpfile("lrm_def_dump.vcd"); $dumpvars(0, t); #1 x = 1; #1 $finish; end
endmodule
