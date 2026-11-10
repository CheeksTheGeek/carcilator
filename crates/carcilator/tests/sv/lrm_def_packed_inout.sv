typedef struct packed {logic [1:0] y;} p_t;
module mh (inout p_t pi, inout p_t po);
  assign po.y = pi.y;
endmodule
module t;
  p_t pi, po;
  mh m (pi, po);
  initial begin
    pi.y = 2'b10;
    #1 $display("%b", po.y);
    $finish;
  end
endmodule
