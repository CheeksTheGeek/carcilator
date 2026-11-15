// lane v9-calip: a 98 464-bit packed struct (Caliptra mldsa_test_vector) with X/Z in high bits, read by always_comb through
// constant and variable-offset part-selects straddling word boundaries, written by tasks, whole and by member.
module top;
  typedef struct packed {
    logic [0:7][31:0] seed;
    logic [0:599][31:0] pubkey;
    logic [0:999][31:0] privkey;
    logic [0:127][31:0] msg;
    logic [0:1156][31:0] signature;
    logic [0:175][31:0] verify_res;
    logic [0:7][31:0] sign_rnd;
  } tv_t;                       // 98464 bits
  tv_t tv;
  function automatic logic [511:0] change_endian(input logic [511:0] x);
    for (int i = 0; i < 16; i++) change_endian[i*32 +: 32] = {x[i*32 +: 8], x[i*32+8 +: 8], x[i*32+16 +: 8], x[i*32+24 +: 8]};
  endfunction
  logic [0:15][31:0] seed_random;
  always_comb seed_random = change_endian({256'h0, tv.seed});
  logic [0:127][31:0] rnd_msg;
  always_comb rnd_msg = tv.msg;
  logic [63:0] pk_pair;
  integer ctr = 0;
  always_comb pk_pair = {tv.pubkey[(ctr*2)+1][7:0], tv.pubkey[(ctr*2)][23:16], tv.pubkey[(ctr*2)+1][31:24], tv.pubkey[ctr*2][15:8], 32'h0};
  logic [31:0] tail;
  always_comb tail = tv.sign_rnd[7];
  integer i;
  logic [31:0] d;
  logic [255:0] s;
  integer fd;
  task automatic load_pk(input logic [0:599][31:0] k);
    tv.pubkey = k;
  endtask
  initial begin
    $display("w=%0d", $bits(tv));
    tv = 'h0;
    tv.seed = 256'h0123456789abcdef_0011223344556677_8899aabbccddeeff_fedcba9876543210;
    #1 $display("%h", seed_random);
    for (i = 0; i < 128; i++) tv.msg[i] = i * 32'h01010101;
    #1 $display("%h %h", rnd_msg[0], rnd_msg[127]);
    tv.pubkey[599] = 32'hxxxx_5555;
    tv.pubkey[3] = 32'hzzzz_0000;
    $display("%h %h", tv.pubkey[599], tv.pubkey[3]);
    for (ctr = 0; ctr < 5; ctr++) begin
      #1 $display("pair %0d %h", ctr, pk_pair);
    end
    ctr = 299; #1 $display("pair %0d %h", ctr, pk_pair);
    ctr = 300; #1 $display("pair-oob %0d %h", ctr, pk_pair);
    tv.privkey[999][7:0] = 8'hxa;
    for (i = 0; i < 1157; i += 100) tv.signature[i] = i;
    tv.signature = {tv.signature[0:1155], 32'hdeadbeef};
    $display("%h %h %h", tv.signature[0], tv.signature[1156], tv.signature[100]);
    d = tv.privkey[999];
    $display("%h %b", d, tv.privkey[999] === 32'hxxxxxxxa);
    $display("cmp %b %b", tv === tv, tv == tv);
    tv.sign_rnd = 'h0;
    tv.sign_rnd[7] = 32'hz1;
    #1 $display("tail %h", tail);
    $fwrite(1, "%h\n", tv.seed);
    s = tv.seed;
    $display("%h", s);
    $display("%h", tv.verify_res[3][15:4]);
    tv.signature = {tv.signature[0:1155], 8'h00};
    $display("%h %h", tv.signature[0], tv.signature[1156]);
    load_pk({600{32'h1234abcd}});
    $display("%h %h", tv.pubkey[0], tv.pubkey[599]);
    tv.verify_res[5][i % 32 +: 4] = 4'hx;
    tv[98463 -: 8] = 8'hxz;
    tv[15 + 65*32 +: 40] = 40'hab_cdef_0123;
    $display("%h", tv.verify_res[5]);
    $display("%b", tv[98463 -: 8]);
    $display("%0d", $countones(tv.msg));
    $display("done");
    $finish;
  end
endmodule
