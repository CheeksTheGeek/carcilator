// `c ? a : b` with an X or Z condition evaluates both arms and merges them bit by bit
// (LRM 11.4.11); a known condition evaluates one arm only.
module t;
  function logic [3:0] f(logic [3:0] a);
    $write("f%b ", a);
    return a;
  endfunction
  logic c;
  logic [3:0] r;
  initial begin
    c = 1'bx; r = c ? f(4'b1100) : f(4'b1010); $display("r=%b", r);
    c = 1'bz; r = c ? f(4'b0110) : f(4'b0110); $display("r=%b", r);
    c = 1'b1; r = c ? f(4'b0001) : f(4'b1110); $display("r=%b", r);
    c = 1'b0; r = c ? f(4'b0001) : f(4'b1110); $display("r=%b", r);
    $finish;
  end
endmodule
