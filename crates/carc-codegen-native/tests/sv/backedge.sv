// Backward edges at the grain of bits (lane v9-noop). `u` is the same chain as `t` written in the reverse order: a true edge.
// `t` is a prefix chain written one bit per step, each bit read by the next
// step: the steps read `t` before a later writer of `t`, but of other bits, so no pass over the cluster is ever needed to
// settle it. `l` is a latch across the two bits of one variable (`l[0]` reads `l[1]` which a later step writes and the other
// way round): a true backward edge, which must keep running to the fixed point (set / reset pulses, native == interpreter).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic [7:0] in;
  logic [7:0] t;
  logic [7:0] ro;
  logic [7:0] u, ru;
  logic [1:0] l;
  logic s, r;
  logic [1:0] ql;
  always @(posedge clk) begin
    n <= n + 1;
    in <= n * 37 + 5;
    s <= (n % 7 == 2);
    r <= (n % 7 == 5);
  end
  always_comb t[0] = in[0];
  always_comb t[1] = t[0] | in[1];
  always_comb t[2] = t[1] | in[2];
  always_comb t[3] = t[2] | in[3];
  always_comb t[4] = t[3] | in[4];
  always_comb t[5] = t[4] | in[5];
  always_comb t[6] = t[5] | in[6];
  always_comb t[7] = t[6] | in[7];
  always_comb ro = {t[7:4] ^ t[3:0], t[3:0]};
  // the same chain written in the reverse order: every step reads the bit the NEXT step writes, a true backward edge at the
  // grain of bits (one pass settles one bit): the cluster has to run again until it is stable
  always_comb u[7] = u[6] | in[7];
  always_comb u[6] = u[5] | in[6];
  always_comb u[5] = u[4] | in[5];
  always_comb u[4] = u[3] | in[4];
  always_comb u[3] = u[2] | in[3];
  always_comb u[2] = u[1] | in[2];
  always_comb u[1] = u[0] | in[1];
  always_comb u[0] = in[0];
  always_comb ru = u;
  always_comb l[0] = ~(r | l[1]);
  always_comb l[1] = ~(s | l[0]);
  always_comb ql = l;
  always @(negedge clk) begin
    $display("%0d in=%h t=%h ro=%h u=%h ru=%h l=%b ql=%b", n, in, t, ro, u, ru, l, ql);
    if (n == 40) $finish;
  end
endmodule
