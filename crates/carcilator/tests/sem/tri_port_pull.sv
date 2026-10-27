// A tri0/tri1 declared on a child's inout port pulls the net it is connected to (t_tri_gen).
module t;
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
