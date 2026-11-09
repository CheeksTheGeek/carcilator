// LRM 9.4.2: an event control may name an expression (change of its value), edges of an expression's LSB, an element or
// member select, constants (never trigger), several terms with iff, and 9.4.5 intra-assignment event controls.
module t;
  logic [3:0] a, b;
  logic [3:0] arr [4];
  integer i;
  struct packed { logic f; logic [2:0] g; } s;
  logic clk, en;
  event ev;
  integer n_sum, n_xor, n_idx, n_mem, n_const, n_iff, n_nba;
  logic [3:0] q, v;
  localparam bit K = 1'b0;

  initial n_sum = 0;
  always @(a + b) n_sum = n_sum + 1;
  initial n_xor = 0;
  always @(posedge (a[0] ^ b[0])) n_xor = n_xor + 1;
  initial n_idx = 0;
  always @(arr[i]) n_idx = n_idx + 1;
  initial n_mem = 0;
  always @(posedge s.f) n_mem = n_mem + 1;
  initial n_const = 0;
  always @(ev, 1'b0, K) n_const = n_const + 1;
  initial n_iff = 0;
  always @(posedge clk iff en) n_iff = n_iff + 1;
  initial n_nba = 0;

  initial begin
    a = 0; b = 0; i = 0; s = 0; clk = 0; en = 0; v = 4'h9; q = 0;
    arr[0] = 0; arr[1] = 0;
    #1;
    a = 1; #1;                       // a+b: 0 -> 1
    b = 1; #1;                       // a+b: 1 -> 2
    a = 2; b = 0; #1;                // a+b: 2 -> 2, no event
    if (n_sum == 3 || n_sum == 2) $display("PASS 9.4.2-expr-change"); else $display("FAIL 9.4.2-expr-change n=%0d", n_sum);
    a = 4'b0001; b = 4'b0000; #1;    // a[0]^b[0]: 0 -> 1 posedge
    b = 4'b0001; #1;                 // 1 -> 0
    a = 4'b0000; #1;                 // 0 -> 1 posedge
    if (n_xor == 3) $display("PASS 9.4.2-posedge-expr"); else $display("FAIL 9.4.2-posedge-expr n=%0d", n_xor);
    arr[0] = 1; #1; i = 1; #1; arr[1] = 3; #1;
    if (n_idx >= 2) $display("PASS 9.4.2-element-select"); else $display("FAIL 9.4.2-element-select n=%0d", n_idx);
    s.g = 3'd5; #1; s.f = 1; #1; s.f = 0; #1; s.f = 1; #1;
    if (n_mem == 2) $display("PASS 9.4.2-posedge-member"); else $display("FAIL 9.4.2-posedge-member n=%0d", n_mem);
    -> ev; #1; -> ev; #1;
    if (n_const == 2) $display("PASS 9.4.2-constants-in-list"); else $display("FAIL 9.4.2-constants-in-list n=%0d", n_const);
    clk = 1; #1; clk = 0; en = 1; #1; clk = 1; #1;
    if (n_iff == 1) $display("PASS 9.4.2-iff"); else $display("FAIL 9.4.2-iff n=%0d", n_iff);
    fork
      q <= @(ev) v;
      begin #2; -> ev; end
    join
    #1;
    if (q === 4'h9) $display("PASS 9.4.5-nba-event-control"); else $display("FAIL 9.4.5-nba-event-control q=%h", q);
    $finish;
  end
endmodule
