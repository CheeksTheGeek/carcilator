primitive p (output reg q = 1'b1, input d, input c); table ? (01) : ? : -; endtable endprimitive
module t; reg d = 0, c = 0; wire q; p u (q, d, c); initial begin #1 $display("q=%b", q); $finish; end endmodule
