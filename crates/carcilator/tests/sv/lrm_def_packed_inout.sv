typedef struct packed {logic [1:0] y;} p_t;
module mh (inout p_t pi, inout p_t po);
  assign po.y = pi.y;
endmodule
module t;
  p_t pv;
  wire p_t pi, po;
  assign pi = pv;
  mh m (pi, po);
  initial begin
    pv.y = 2'b10;
    #1 $display("%b", po.y);
    $finish;
  end
endmodule
