// Conversions, extension, defaults, loops and edges on vectors where an unknown bit is involved.
module xprop_misc;
  typedef enum logic [1:0] {A, B} e4_t;
  typedef enum {C, D} e2_t;
  typedef struct packed { logic [1:0] f; bit [1:0] g; } sp_t;
  typedef struct { logic [1:0] f; int g; } su_t;
  e4_t e4; e2_t e2; sp_t sp; su_t su;
  logic [3:0] vx = 4'bx, v1x = 4'b1x01, vz = 4'bz;
  logic signed [3:0] sx = 4'bx001, sz = 4'bz001, sn = 4'b1001;
  logic [7:0] r8; logic signed [7:0] rs8; bit b; bit [3:0] b4; int i; integer ig; real rl; logic r1;
  logic [3:0] vec = 4'b0000; int pe = 0, ne = 0, cnt = 0;
  always @(posedge vec) pe++;
  always @(negedge vec) ne++;
  task automatic chk(input string id, input logic ok);
    if (ok === 1'b1) $display("PASS %s", id); else $display("FAIL %s", id);
  endtask
  initial begin
    #1;
    // 6.24 / 11.8: 4-state to 2-state conversion makes x and z zero
    b = vx[0];            chk("assign-x-to-bit", b === 1'b0);
    b4 = v1x;             chk("assign-x-to-bit-vec", b4 === 4'b1001);
    b4 = 4'b1x01;         chk("assign-x-to-bit-vec-lit", b4 === 4'b1001);
    i = v1x;              chk("assign-x-to-int", i === 9);
    i = 4'bzzzz;          chk("assign-z-to-int", i === 0);
    b4 = bit'(v1x);       chk("cast-bit-x", b4[0] === 1'b1 && b4[2] === 1'b0);
    rl = v1x;             chk("assign-x-to-real", rl == 9.0);
    // 11.8.1 sign / zero extension of an unknown bit
    r8 = sx;              chk("sign-ext-by-rhs-signedness", r8 === 8'bxxxx_x001);   // the left side does not decide signedness (11.8.1)
    rs8 = sx;             chk("sign-ext-x", rs8 === 8'bxxxx_x001);
    rs8 = sz;             chk("sign-ext-z", rs8 === 8'bzzzz_z001);
    rs8 = sn;             chk("sign-ext-known", rs8 === 8'b1111_1001);
    r8 = vx;              chk("zero-ext-x-unsigned", r8 === 8'b0000_xxxx);
    r8 = vz;              chk("zero-ext-z-unsigned", r8 === 8'b0000_zzzz);
    // 5.7.1 unsized literals fill, sized ones extend with a leading x/z
    r8 = 'x;              chk("literal-x-fill", r8 === 8'bxxxxxxxx);
    r8 = 'z;              chk("literal-z-fill", r8 === 8'bzzzzzzzz);
    r8 = 4'bx;            chk("literal-sized-x-extends", r8 === 8'b0000xxxx);   // 4'bx is xxxx; the 4-bit value zero-extends
    r8 = 4'b1;            chk("literal-sized-1-zero-extends", r8 === 8'b00000001);
    // 11.4.10: arithmetic shift of an unknown sign bit; signed relational / unary
    rs8 = sx >>> 1;       chk("ashr-x-sign", rs8 === 8'bxxxx_xx00);
    r1 = sx < 0;          chk("signed-lt-x", r1 === 1'bx);
    // 11.4.3 power with an unknown operand
    r8 = v1x ** 2;        chk("pow-x-base", r8 === 8'bxxxxxxxx);
    r8 = 2 ** vx;         chk("pow-x-exp", r8 === 8'bxxxxxxxx);
    // 6.8 defaults of types
    chk("default-enum-4state", e4 === 2'bxx);
    chk("default-enum-2state", e2 === 0);
    chk("default-packed-struct-4state-member", sp[3:2] === 2'bxx);
    chk("default-unpacked-struct", su.f === 2'bxx && su.g === 0);
    // 12.7.2 repeat with an unknown count runs zero times; 12.7 for with unknown bound
    cnt = 0; repeat (vx) cnt++;     chk("repeat-x-zero", cnt === 0);
    cnt = 0; repeat (v1x) cnt++;    chk("repeat-has-x-zero", cnt === 0);
    // 11.4.1 increment of an unknown integer stays unknown
    ig = 'x; ig++;                  chk("incr-x", ig === 'x);
    ig = 'x; ig += 1;               chk("compound-x", ig === 'x);
    // 9.4.2: an edge event is only detected on the LSB of a vector
    vec = 4'b0010; #1 vec = 4'b0000; #1 vec = 4'b0010; #1;
    chk("vec-edge-lsb-only", pe === 0 && ne === 0);
    vec = 4'b0001; #1 vec = 4'b0000; #1;
    chk("vec-edge-lsb", pe === 1 && ne === 1);
    vec = 4'bxxxx; #1 vec = 4'b0000; #1;           // lsb 0 -> x posedge, x -> 0 negedge
    chk("vec-edge-lsb-x", pe === 2 && ne === 2);
    // 11.4.6/11.4.5 two-state operand against x: comparison is x
    i = 5; r1 = (i == 4'bx100);     chk("int-eq-x-known-mismatch", r1 === 1'b0);
    i = 5; r1 = (i == 4'b010x);     chk("int-eq-x-ambiguous", r1 === 1'bx);
    i = 5; r1 = (i == 4'bx101);     chk("int-eq-x-ambiguous-top", r1 === 1'bx);
    // string/system formatting of x inside a concatenation
    chk("concat-keeps-z", {1'b1, vz[0], 1'b0} === 3'b1z0);
    // 11.4.14 streaming keeps x
    r8 = {<<4{8'bx1x0_0xz1}};       chk("stream-keeps-x", r8 === 8'b0xz1_x1x0);
    #2 $finish;
  end
endmodule
