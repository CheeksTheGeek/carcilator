module top;
  byte q [$];
  int n = 2;
  initial {>>byte{q with [0 +: n]}} = 24'h010203;
endmodule
