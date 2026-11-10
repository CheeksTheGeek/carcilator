// PMP-like checks over unpacked four-state arrays indexed by generate variables: the indexes are
// known constants of the fast body (a four-state constant is not only a case label), so the readers
// take it. (A module port of array type, as in VeeR-EL2, is the same after the hierarchy is flattened.)
typedef struct packed { logic r, w, x; logic [1:0] mode; } cfg_t;
typedef enum logic [1:0] {NONE=0, READ=1, WRITE=2, EXEC=3} ty_e;
module tb;
  localparam N = 4, C = 3;
  reg clk = 0;
  always #5 clk = ~clk;
  cfg_t cfg [N];
  ty_e ct [C];
  wire [C-1:0][N-1:0] chk;
  reg [2:0] cnt = 0;
  assign ct[0] = EXEC;
  assign ct[1] = cnt[0] ? WRITE : READ;
  assign ct[2] = NONE;
  for (genvar c = 0; c < C; c++) begin : gc
    for (genvar r = 0; r < N; r++) begin : gr
      assign chk[c][r] = ((ct[c] == EXEC) & cfg[r].x) |
                         ((ct[c] == WRITE) & cfg[r].w) |
                         ((ct[c] == READ) & cfg[r].r);
    end
  end
  always @(posedge clk) begin
    cnt <= cnt + 1;
    if (cnt == 2) begin cfg[0] <= 5'b10110; cfg[1] <= 5'b01001; cfg[2] <= 5'b11111; cfg[3] <= 5'b00100; end
  end
  initial begin repeat (10) begin #10 $display("%b", chk); end $finish; end
endmodule
