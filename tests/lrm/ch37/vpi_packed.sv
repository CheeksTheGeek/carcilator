module t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } ps_t;
  typedef union packed { logic [7:0] w; ps_t p; } pu_t;
  typedef struct packed { ps_t a; bit [3:0] b; } nest_t;
  ps_t ps = 8'hA5;
  pu_t pu = 8'h3c;
  nest_t ns = 12'h5a3;
  ps_t [1:0][2:0] pa;
  logic [3:0][7:0] pv = 32'h04030201;
  initial begin
    pa = '0; pa[1][2] = 8'h77; pa[0][0] = 8'h11;
    #1 $finish;
  end
endmodule
