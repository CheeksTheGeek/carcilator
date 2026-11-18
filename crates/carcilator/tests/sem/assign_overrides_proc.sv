// LRM 10.6.1/10.6.2: a procedural `assign` overrides procedural writes until `deassign`; a `force`
// on top of it wins, and `release` brings the `assign` back; `deassign` under a `force` keeps the force.
module t;
  logic [3:0] v, w, s = 4'h5;
  initial begin
    v = 0; assign v = 4'h9; v = 4'h1;
    if (v !== 9) $display("FAIL 1 %h", v);
    deassign v; v = 4'h2;
    if (v !== 2) $display("FAIL 2 %h", v);
    w = 0; assign w = s; #1 s = 4'h6; #1 w = 4'h1;
    if (w !== 6) $display("FAIL 3 %h", w);
    force w = 4'hA; #1 if (w !== 4'hA) $display("FAIL 4 %h", w);
    w = 4'h3; if (w !== 4'hA) $display("FAIL 5 %h", w);
    release w; #1 if (w !== 6) $display("FAIL 6 %h", w);
    s = 4'h7; #1 if (w !== 7) $display("FAIL 7 %h", w);
    deassign w; w = 4'h2; if (w !== 2) $display("FAIL 8 %h", w);
    $display("PASS");
    $finish;
  end
endmodule
