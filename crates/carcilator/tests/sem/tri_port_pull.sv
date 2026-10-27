// A tri0/tri1 declared on a child's inout port pulls the net it is connected to (t_tri_gen).
module t;
  t2 t2i ();
  tri z0;
  tri z1;
  t_up up (.z(z1));
  t_down down (.z(z0));
  initial begin
    #1;
    if (z0 === 1'b0 && z1 === 1'b1) $write("PASS\n");
    else $write("FAIL z0=%b z1=%b\n", z0, z1);
    $finish;
  end
endmodule
module t_up (inout tri1 z);
endmodule
module t_down (inout tri0 z);
endmodule
// An output port's own tri1 net pulls the parent net it drives (t_tri_pull01).
module t2;
  tri a;
  tri b;
  t_o1 o1 (.a);
  t_o2 o2 (.b);
  initial begin
    #1;
    if (a === 1'b1 && b === 1'b1) $write("PASS2\n");
    else $write("FAIL2 a=%b b=%b\n", a, b);
  end
endmodule
module t_o1 (output a);
  tri1 a;
  bufif1 (a, 1'b0, 1'b0);
endmodule
module t_o2 (output tri1 b);
  bufif1 (b, 1'b0, 1'b0);
endmodule
