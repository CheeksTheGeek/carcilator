module t;
  typedef enum bit [0:2] {red, yellow, blue} primary_colors;
  typedef primary_colors colors;
  typedef time my_time;
  typedef struct packed { bit [1:0] a; bit b; } ps_t;
  typedef ps_t [1:3] parrtype;
  typedef parrtype [2:1] parrtype2;
  typedef parrtype2 unparrtype [6:4];
  unparrtype arr [3:0];
  typedef struct { int ia; logic [7:0] lb; } us_t;
  typedef union packed { logic [7:0] w; bit [7:0] x; } un_t;
  colors c1 = blue;
  primary_colors c0 = red;
  my_time tt = 5;
  us_t us;
  ps_t ps;
  un_t un;
  logic [3:0][7:0] pa;
  logic [7:0] v8;
  int i32 = 3;
  real rl = 1.5;
  string str = "s";
  int da [];
  int aa [string];
  int qq [$];
  initial begin
    da = new[2]; aa["k"] = 1; qq.push_back(1);
    arr[0][4][2][1] = 1; us.ia = 4; ps.a = 1; un.w = 8'h3; pa[1] = 8'h7; v8 = 1;
    #10 $finish;
  end
endmodule
