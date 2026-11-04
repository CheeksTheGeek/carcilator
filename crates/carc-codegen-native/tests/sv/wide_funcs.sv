// A Keccak-f[1600] round written as functions over a 1,600-bit packed value (the shape of
// OpenTitan's keccak_round: `box_t` parameters, locals and results wider than 128 bits).
module t;
  localparam int W = 64;
  typedef logic [4:0][4:0][W-1:0] box_t;

  function automatic logic [W-1:0] rotl(logic [W-1:0] v, int n);
    return (n == 0) ? v : ((v << n) | (v >> (W - n)));
  endfunction

  function automatic box_t theta(box_t s);
    logic [4:0][W-1:0] c, d;
    box_t r;
    for (int x = 0; x < 5; x++) c[x] = s[x][0] ^ s[x][1] ^ s[x][2] ^ s[x][3] ^ s[x][4];
    for (int x = 0; x < 5; x++) d[x] = c[(x + 4) % 5] ^ rotl(c[(x + 1) % 5], 1);
    for (int x = 0; x < 5; x++)
      for (int y = 0; y < 5; y++) r[x][y] = s[x][y] ^ d[x];
    return r;
  endfunction

  function automatic int rot_amt(int x, int y);
    case (x * 5 + y)
      0: return 0;   1: return 36;  2: return 3;   3: return 41;  4: return 18;
      5: return 1;   6: return 44;  7: return 10;  8: return 45;  9: return 2;
      10: return 62; 11: return 6;  12: return 43; 13: return 15; 14: return 61;
      15: return 28; 16: return 55; 17: return 25; 18: return 21; 19: return 56;
      20: return 27; 21: return 20; 22: return 39; 23: return 8;  default: return 14;
    endcase
  endfunction

  function automatic box_t rho_pi(box_t s);
    box_t r;
    for (int x = 0; x < 5; x++)
      for (int y = 0; y < 5; y++) r[y][(2 * x + 3 * y) % 5] = rotl(s[x][y], rot_amt(x, y));
    return r;
  endfunction

  function automatic box_t chi(box_t s);
    box_t r;
    for (int x = 0; x < 5; x++)
      for (int y = 0; y < 5; y++) r[x][y] = s[x][y] ^ (~s[(x + 1) % 5][y] & s[(x + 2) % 5][y]);
    return r;
  endfunction

  function automatic box_t krnd(box_t s, logic [W-1:0] rc);
    box_t r;
    r = chi(rho_pi(theta(s)));
    r[0][0] = r[0][0] ^ rc;
    return r;
  endfunction

  reg clk = 0;
  always #5 clk = ~clk;
  box_t st;
  logic [W-1:0] rc;
  int round = 0;
  logic [31:0] digest = 0;
  box_t nxt;
  always_comb begin
    rc = 64'h0000000000008082 ^ (64'(round) * 64'h9e3779b97f4a7c15);
    nxt = krnd(st, rc);
  end
  always @(posedge clk) begin
    if (round == 0) st <= {25{64'h0123456789abcdef}} ^ {25{64'(32'hdeadbeef)}};
    else st <= nxt;
    round <= round + 1;
    digest <= digest * 31 + nxt[0][0][31:0] + nxt[4][4][63:32];
    if (round == 48) begin
      $display("digest=%h lane=%h", digest, st[2][3]);
      $finish;
    end
  end
endmodule
