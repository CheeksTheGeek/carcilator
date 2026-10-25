module t; int a, b, c;
initial begin #1; $finish; a = 1; $display("a=%0d", a); b++; if (b > 5) $display("big"); c = 7; $display("c=%0d", c); #1 $display("never"); end
final $display("a=%0d b=%0d c=%0d", a, b, c);
endmodule
