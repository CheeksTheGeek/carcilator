// An initial block at time 0 reads nets driven by continuous assignments and port connections
// of constants or of other nets: the combinational logic is settled before it runs.
module sub (input x, output y);
  assign y = x;
endmodule

module t;
  wire [2:0] X = 3'b110;
  wire [2:0] Y;
  assign Y = X;
  wire a, b;
  sub s1 (.x(X[1]), .y(a));
  sub s2 (.x(1'b1), .y(b));
  sub subs[3] (.x(X), .y());
  initial begin
    $display("%b %b %b %b %b %b %b", X, Y, a, b, subs[0].x, subs[1].x, subs[2].x);
    $finish;
  end
endmodule
