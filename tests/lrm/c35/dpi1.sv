`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  import "DPI-C" function int c_add(input int a, input int b);
  import "DPI-C" function longint c_mul64(input longint a, input longint b);
  import "DPI-C" function real c_half(input real x);
  import "DPI-C" function shortreal c_fneg(input shortreal x);
  import "DPI-C" function byte unsigned c_byteu(input byte unsigned x);
  import "DPI-C" function byte c_bytes(input byte x);
  import "DPI-C" function shortint c_short(input shortint x);
  import "DPI-C" function int c_strlen(input string s);
  import "DPI-C" function string c_greet();
  import "DPI-C" function void c_out(input int a, output int o);
  import "DPI-C" function void c_inout(inout int io);
  import "DPI-C" function bit c_bit(input bit b);
  import "DPI-C" function logic c_logic(input logic l);
  import "DPI-C" function void c_vec(input bit [63:0] i, output bit [63:0] o);
  import "DPI-C" pure function int c_pure(input int x);
  import "DPI-C" context function int c_calls_sv(input int x);
  import "DPI-C" function chandle c_chandle();
  import "DPI-C" function int c_chandle_read(input chandle h);
  import "DPI-C" context function int c_ctx();
  import "DPI-C" context function int c_scopename_len();
  import "DPI-C" function longint c_u64(input longint unsigned x);
  import "DPI-C" c_add = function int renamed_add(input int a, input int b);
  export "DPI-C" function sv_square;
  export "DPI-C" sv_note = task sv_note_t;
  int notes = 0;
  function int sv_square(int x); return x * x; endfunction
  task sv_note_t(); notes++; endtask
  int o; int io; bit [63:0] vo;  chandle h; string s;
  initial begin
    `CHK("35.5.import-int", c_add(2, 3) == 5)
    `CHK("35.5.import-longint", c_mul64(64'h100000000, 3) == 64'h300000000)
    `CHK("35.5.import-real", c_half(5.0) == 2.5)
    `CHK("35.5.import-shortreal", c_fneg(1.5) == -1.5)
    `CHK("35.5.import-byte-unsigned", c_byteu(8'd255) == 8'd0)
    `CHK("35.5.import-byte", c_bytes(-8'sd128) == 8'sd127)
    `CHK("35.5.import-shortint", c_short(16'sd20000) == 16'sh9C40)
    `CHK("35.5.import-string-in", c_strlen("hello") == 5)
    s = c_greet();
    `CHK("35.5.import-string-return", s == "hello from C")
    c_out(4, o);
    `CHK("35.5.import-output-arg", o == 12)
    io = 10; c_inout(io);
    `CHK("35.5.import-inout-arg", io == 15)
    `CHK("35.5.import-bit", c_bit(1'b0) == 1'b1)
    `CHK("35.5.import-logic-x", c_logic(1'bx) === 1'bx)
    `CHK("35.5.import-logic-z", c_logic(1'bz) === 1'bz)
    c_vec(64'h0000_0007_0000_00FF, vo);
    `CHK("35.5.import-packed-vector-bit64", vo == 64'h0000_0007_0000_0100)
    `CHK("35.5.import-pure", c_pure(7) == 49)
    `CHK("35.5.import-rename-cname", renamed_add(1, 2) == 3)
    `CHK("35.7.export-function-called-from-c", c_calls_sv(6) == 37)
    `CHK("35.8.export-task-called-from-c", notes == 1)
    h = c_chandle();
    `CHK("35.5.chandle-roundtrip", h != null && c_chandle_read(h) == 7)
    `CHK("35.5.context-import-scope", c_ctx() == 1)
    `CHK("35.5.context-scope-name", c_scopename_len() == 1)
    `CHK("35.5.longint-unsigned-arg", c_u64(64'hFFFF_FFFF_FFFF_FFFF) == 64'h7FFF_FFFF_FFFF_FFFF)
    $finish;
  end
endmodule
