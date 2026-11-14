// lane v9-otfast: OpenTitan's keccak_2share box functions: a 1600-bit packed [5][5][64] box read and written one bit at a
// time through a three-level index of constant-bounded loop variables (box_to_bitarray / bitarray_to_box), with X and Z bits
// in the state and an out-of-range dynamic index.
module top;
  typedef logic [4:0][4:0][63:0] box_t;
  function automatic box_t to_box(logic [1599:0] s_in);
    automatic box_t box;
    for (int y = 0; y < 5; y++)
      for (int x = 0; x < 5; x++)
        for (int z = 0; z < 64; z++) box[x][y][z] = s_in[64*(5*y+x)+z];
    return box;
  endfunction
  function automatic logic [1599:0] to_bits(box_t st);
    automatic logic [1599:0] ba;
    for (int y = 0; y < 5; y++)
      for (int x = 0; x < 5; x++)
        for (int z = 0; z < 64; z++) ba[64*(5*y+x)+z] = st[x][y][z];
    return ba;
  endfunction
  // an index that leaves the vector for some iterations: those bits read X and writes are dropped
  function automatic logic [1599:0] shifted(logic [1599:0] s_in, int off);
    automatic logic [1599:0] r = '0;
    for (int i = 0; i < 40; i++) r[off+i*3 +: 5] = s_in[i*7+off +: 5];
    return r;
  endfunction
  // the argument is read, then written, then read again: its read must stay a copy (the unsafe variant aliases it)
  function automatic logic [1599:0] rot(logic [1599:0] s);
    automatic logic [1599:0] t;
    t = s;
    s = s << 1;
    return t ^ s;
  endfunction
  logic [1599:0] a, b, c, d;
  logic [1599:0] r4;
  assign r4 = rot(c);
  box_t bx;
  logic [1599:0] r1, r2, r3;
  assign bx = to_box(a);
  assign r1 = to_bits(bx);
  assign r2 = to_bits(to_box(b) ^ to_box(c));
  assign r3 = shifted(d, 1500);
  function automatic logic [1599:0] pat(int n);
    automatic logic [1599:0] p;
    for (int i = 0; i < 25; i++) p[i*64 +: 64] = 64'h9e3779b97f4a7c15 * (i + n + 1);
    return p;
  endfunction
  task automatic show(input int n);
    $display("n=%0d r1=%h", n, r1);
    $display("n=%0d r2=%h", n, r2);
    $display("n=%0d r3=%h eq=%b", n, r3, r1 === a);
    $display("n=%0d r4=%h", n, r4);
  endtask
  initial begin
    #1;
    a = pat(1); b = pat(2); c = pat(3); d = pat(4);
    #1 show(0);
    a[7] = 1'bx; a[800] = 1'bz; b[1599] = 1'bx; c[0] = 1'bz; d[1520] = 1'bx;
    #1 show(1);
    a = pat(5); d = pat(6);
    #1 show(2);
    $finish;
  end
endmodule
