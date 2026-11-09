`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
primitive inv (o, i); output o; input i; table 0 : 1; 1 : 0; endtable endprimitive
module t;
  reg i = 0; wire o, o2;
  inv #3 u (o, i);
  inv #(2, 5) u2 (o2, i);
  initial begin
    #10 i = 1; #1;
    `CHK("29.8.udp-delay-not-yet", o === 1'b1)
    #3;
    `CHK("29.8.udp-delay-3", o === 1'b0)
    #20 i = 0; #4;
    #2;
    $finish;
  end
endmodule
