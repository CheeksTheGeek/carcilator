// LRM 18.5: alignment-style bit-pattern constraints on 32/64-bit variables are always solvable.
class C; rand bit [31:0] a, b, c, d; rand bit [63:0] e;
 constraint k { a[11:0] == 0; (b & 32'hFFF) == 0; c % 4096 == 0; d[31:8] == 24'h123456 && d[3:0]==0; e[63:32] == 32'hdeadbeef && e[15:0] == 16'h1234; a > 32'h1000; } endclass
module t; C o = new; int fails = 0;
 initial begin repeat (200) begin if (!o.randomize()) fails++; else if (o.e[63:32] != 32'hdeadbeef || o.e[15:0] != 16'h1234 || o.a[11:0] != 0 || (o.b & 32'hFFF) != 0 || o.c % 4096 != 0 || o.d[31:8] != 24'h123456 || o.d[3:0] != 0) fails += 1000; end
 if (fails == 0 && o.e[63:32] == 32'hdeadbeef && o.e[15:0] == 16'h1234) $display("PASS 18.5-alignment"); else $display("FAIL 18.5-alignment fails=%0d", fails); end
endmodule
