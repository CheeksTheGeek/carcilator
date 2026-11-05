// a large array (above the native synced-array bound) waited on as a whole by an always @*, written
// element by element: native must not clone the array per store (time) and must equal the interpreter
module top;
  localparam N = 1 << 16;
  typedef struct packed { logic [31:0] a; logic [47:0] b; } ent_t;
  ent_t mem [N];
  logic [15:0] idx = 0;
  ent_t cur;
  int nwake = 0;
  always @* begin cur = mem[idx]; nwake++; if (cur === 80'hx) $display("never"); end
  initial begin
    $readmemh("/dev/null", mem);
    for (int i = 0; i < N; i++) mem[i] = 80'(i) * 80'h10001;
    #1 idx = 16'd5;
    #1 mem[5] = 80'hdead;
    #1 mem[6] = 80'h1;
    #1 $display("cur=%h nwake>0=%b", cur, nwake > 0);
    #1 idx = 16'd6;
    #1 $display("cur=%h", cur);
    $finish;
  end
endmodule
